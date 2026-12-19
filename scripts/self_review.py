"""Review Warlock with one toolchain on both sides of a Git change."""

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading

import check_architecture as gate
from workflow import DEFAULT_BUILD, ROOT, executable_name, verify_versions

RATCHET = "cyclomatic-complexity,swallowed-error,unobserved-outcome,dependency-knots"
STATE_DIRS = (".warlock", ".lexicon", ".arcana", ".archivist")


def git(*args):
    return subprocess.check_output(["git", "-c", "core.safecrlf=false", *args], cwd=ROOT)


def revision(ref):
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}").decode().strip()


def changed_files(base):
    tracked = git("diff", "--name-only", "--no-renames", "-z", base, "--")
    added = git("ls-files", "--others", "--exclude-standard", "-z")
    return sorted({os.fsdecode(p) for p in (tracked + added).split(b"\0") if p})


def save(path, data):
    path.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")


def run(repo, *args, data=None):
    return subprocess.check_output(args, cwd=repo, input=data, timeout=300)


def snapshot(repo):
    state = repo / ".warlock"
    lex = (state / "lexicon/CURRENT").read_text().strip()
    graph = (state / "arcana/CURRENT").read_text().strip()
    if lex != graph or not re.fullmatch(r"sha256:[0-9a-f]{64}", lex):
        raise ValueError("Lexicon and Arcana must publish the same valid snapshot")
    return state / "arcana/snapshots" / lex[7:]


def index(repo, bundle):
    if any((repo / folder).exists() for folder in STATE_DIRS):
        raise ValueError("Refusing to use pre-existing state or consumer hooks in staged sources")
    lex = bundle / "bin" / executable_name("lexicon")
    arc = bundle / "bin" / executable_name("arcana")
    run(repo, lex, "init", "--adapters", bundle / "adapters")
    run(repo, arc, "sync", "--fail-on-warnings", "--register")
    current = snapshot(repo)
    run(repo, lex, "doctor")
    run(repo, lex, "scan")
    if snapshot(repo) != current:
        raise ValueError("A no-op scan changed the snapshot")
    return current


def query(repo, arcana, snap, requests):
    if not requests:
        return []
    lines = (json.dumps(dict(q, id=i)) + "\n" for i, q in enumerate(requests, 1))
    raw = run(repo, arcana, "protocol", "--snapshot", snap, data="".join(lines).encode())
    rows = [json.loads(line) for line in raw.splitlines()]
    if len(rows) != len(requests):
        raise ValueError("Incomplete Arcana response")
    for i, row in enumerate(rows, 1):
        if row.get("id") != i or not row.get("ok"):
            raise ValueError(f"Arcana query {i} failed: {row.get('error')}")
    return [r["result"] for r in rows]


def impact(repo, arcana, snap, paths):
    # File nodes cover changed declarations together. Query the base too so
    # deletions and former dependents are visible without reusing node IDs.
    requests = [dict(op="resolve_file", path=p, limit=1) for p in paths]
    resolved = query(repo, arcana, snap, requests)
    targets = {p: r["nodes"][0]["node_id"] for p, r in zip(paths, resolved) if r["nodes"]}
    requests = [dict(op="impact", node_id=n, max_depth=3, limit=25) for n in targets.values()]
    results = query(repo, arcana, snap, requests)
    return {p: {"count": r["count"], "truncated": r["truncated"], "dependents": [
        {"path": d["node"]["path"], "symbol": d["node"]["name"], "depth": d["depth"]}
        for d in r["dependents"]
    ]} for p, r in zip(targets, results)}


def scan(repo, pitlord, analyzers, *flags):
    check = subprocess.run([pitlord, "scan", "--analyzers", analyzers, "--format", "json", *flags],
                           cwd=repo, stdout=subprocess.PIPE, timeout=300)
    if check.returncode not in (0, 1):
        check.check_returncode()
    result = json.loads(check.stdout)
    if check.returncode and not ("--ratchet" in flags and result["summary"]["guard"]):
        check.check_returncode()
    if len(result["findings"]) != result["summary"]["finding_count"]:
        raise ValueError("Incomplete Pitlord findings")
    return result


def regressions(base, current, pitlord, ratchet):
    # A fresh baseline belongs only to this comparison. Never seed from the PR.
    args = ("--ratchet", ratchet)
    scan(base, pitlord, RATCHET, *args, "--ratchet-seed")
    # An empty base can leave the file absent. Pitlord then compares against
    # an empty ratchet, treating every candidate finding as new.
    # Advisory regressions can exit zero. Enforce the structured result.
    return scan(current, pitlord, RATCHET, *args)["findings"]


def mcp_status(repo, bundle):
    # Verify the MCP client sees the snapshot used by the CLI.
    command = [bundle / "bin" / executable_name("warlock-mcp"), "--repo", repo,
               "--bundle", bundle, "--data-dir", repo / ".warlock/reports"]
    with subprocess.Popen(command, cwd=repo, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, encoding="utf-8") as server:
        def send(method, params, request_id=None):
            message = dict(jsonrpc="2.0", method=method, params=params)
            if request_id is not None:
                message["id"] = request_id
            print(json.dumps(message), file=server.stdin, flush=True)
            if request_id is not None:
                response = json.loads(server.stdout.readline())
                if response.get("id") != request_id or "error" in response:
                    raise ValueError(f"Warlock MCP failed {method}")
                return response["result"]

        timeout = threading.Timer(60, server.kill)
        timeout.start()
        try:
            send("initialize", dict(protocolVersion="2025-11-25", capabilities={},
                                    clientInfo=dict(name="warlock-self-review", version="1")), 1)
            send("notifications/initialized", {})
            catalog = send("tools/list", {}, 2)["tools"]
            required = {"warlock_status", "warlock_lexicon_doctor", "warlock_arcana_impact",
                        "warlock_pitlord_scan", "warlock_archivist_check"}
            missing = required.difference(tool["name"] for tool in catalog)
            if missing:
                raise ValueError(f"Missing MCP tools: {sorted(missing)}")
            status = send("tools/call", dict(name="warlock_status", arguments={}), 3)
            state = status["structuredContent"]["state"]
            if status.get("isError") or not state["graph_matches_lexicon"] or (
                    state["arcana"] != "sha256:" + snapshot(repo).name):
                raise ValueError("Warlock MCP reported a different snapshot")
            return len(catalog)
        finally:
            server.stdin.close()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()
            timeout.cancel()


def markdown(report, affected, delta):
    lines = ["## Warlock self-review", "",
             f"Compared `{report['base'][:12]}` with the working tree at `{report['head'][:12]}`.",
             f"Warlock {safe(report['version'])} listed {report['tools']} MCP tools. "
             f"Lexicon and Arcana agree on a graph of {report['nodes']:,} nodes and {report['edges']:,} edges.",
             f"Pitlord found {report['cycles']} dependency cycles across {report['areas']} areas.",
             f"Archivist reported {report['docs']} documentation findings.",
             "", "### Pitlord", "",
             f"{report['advisories']} findings overall. **{report['regressions']} ratchet regressions.**",
             "", "| Detector | Findings |", "| --- | ---: |"]
    for kind, count in sorted(report["counts"].items()):
        lines.append(f"| {kind} | {count} |")
    for finding in delta[:20]:
        where = finding.get("location") or finding["scope"]
        lines.append(f"\n- {finding['detector']} in `{safe(where['path'])}` at line {where.get('start_line', 1)}")
    lines += ["", "### Change impact", "",
              f"{report['changed']} changed paths. Showing up to 20 indexed paths with dependents, "
              "up to three edges away. See impact.json for both snapshots.", ""]
    shown = 0
    for side in ("current", "base"):
        for path, row in affected[side].items():
            if row["dependents"] and shown < 20:
                sample = dict.fromkeys(f"{d['path']}#{d['symbol']}" for d in row["dependents"])
                examples = ", ".join(f"`{safe(p)}`" for p in list(sample)[:3])
                lines.append(f"- {side} `{safe(path)}` -> {examples}")
                shown += 1
    if not shown:
        lines.append("No dependents returned for indexed changes.")
    return "\n".join(lines) + "\n"


def safe(path):
    return re.sub(r"[^A-Za-z0-9_./+# -]", "_", path)


def bundle_digest(bundle):
    digest = hashlib.sha256()
    for name in ("bin", "adapters"):
        for path in sorted((bundle / name).rglob("*")):
            if path.is_symlink() and not path.resolve(strict=True).is_relative_to(bundle):
                raise ValueError(f"Tool link escapes bundle: {path}")
            if path.is_file():
                digest.update(path.relative_to(bundle).as_posix().encode() + b"\0")
                with path.open("rb") as stream:
                    digest.update(hashlib.file_digest(stream, "sha256").digest())
    return digest.hexdigest()


def stage_bundle(source, destination):
    # The build command replaces its output directory. A shared version
    # string such as "dev" cannot distinguish successive local builds.
    expected = bundle_digest(source)
    for name in ("bin", "adapters"):
        shutil.copytree(source / name, destination / name, symlinks=True)
    if bundle_digest(destination) != expected:
        raise ValueError("The Warlock bundle changed while being copied. Finish building and retry.")
    return expected


def stage_revisions(temporary, base):
    # Go falls back to the checkout name for repositories without a root module.
    previous, repo = (temporary / side / ROOT.name for side in ("base", "current"))
    gate.stage(previous, base, sources=(".",))
    gate.stage(repo, sources=(".",))
    return previous, repo


def review(source, base, output, temporary):
    bundle = temporary / "tools"
    bundle_sha256 = stage_bundle(source, bundle)
    crates = temporary / "crates"
    pitlord = bundle / "bin" / executable_name("pitlord")
    arcana = bundle / "bin" / executable_name("arcana")
    version = run(bundle, arcana, "--version").decode().strip().removeprefix("Arcana ")
    verify_versions(bundle, version)
    paths = changed_files(base)
    previous, repo = stage_revisions(temporary, base)
    print(f"Indexing base {base} and candidate with Warlock {version}", flush=True)
    old = index(previous, bundle)
    current = index(repo, bundle)
    tools = mcp_status(repo, bundle)
    stats, hidden = query(repo, arcana, current, [
        dict(op="stats"), dict(op="architecture_summary", path_prefix=".warlock/", limit=1),
    ])
    if hidden["node_count"]:
        raise ValueError("Tool state leaked into the source graph")

    gate.stage(crates)
    allowed = json.loads((repo / "tools/pitlord/imports.json").read_text(encoding="utf-8"))
    policy = gate.import_policy(crates, gate.packages(crates), allowed)
    run(repo, pitlord, "check", "--repo", repo, "--policy", repo / "tools/pitlord/policy.json")
    gate.check_graph(pitlord, repo, policy, allowed, output)
    areas = json.loads((output / "areas.json").read_bytes())["summary"]

    findings = scan(repo, pitlord, "architecture,semantic")
    save(output / "scan.json", findings)
    delta = regressions(previous, repo, pitlord, temporary / "base-ratchet.json")
    save(output / "regressions.json", delta)
    affected = {"base": impact(previous, arcana, old, paths),
                "current": impact(repo, arcana, current, paths)}
    save(output / "impact.json", affected)

    check = subprocess.run([bundle / "bin" / executable_name("scribe"), "check", "--repo", repo,
                            "--arcana", current, "--json"], cwd=repo, stdout=subprocess.PIPE, timeout=180)
    (output / "docs.json").write_bytes(check.stdout)
    docs = json.loads(check.stdout)
    if check.returncode not in (0, 1) or "count" not in docs:
        raise ValueError("Archivist could not finish documentation checks")
    report = dict(base=base, head=revision("HEAD"), version=version, bundle_sha256=bundle_sha256, tools=tools,
                  snapshots={"base": old.name, "current": current.name},
                  nodes=stats["node_count"], edges=stats["edge_count"], regressions=len(delta),
                  areas=areas["area_count"], cycles=areas["cycle_count"], changed=len(paths),
                  docs=docs["count"], advisories=len(findings["findings"]),
                  counts=Counter(f["detector"] for f in findings["findings"]))
    save(output / "summary.json", report)
    text = markdown(report, affected, delta)
    (output / "report.md").write_text(text, encoding="utf-8")
    print(text)
    return int(bool(delta or check.returncode or docs["count"]))


def prepare_output(output=None):
    if output is not None:
        output = output.absolute()
        output.mkdir(parents=True, exist_ok=False)
        return output
    parent = ROOT / ".warlock/self-review"
    if parent.resolve() != parent:
        raise ValueError("Review output must stay in the checkout")
    parent.mkdir(parents=True, exist_ok=True)
    return Path(tempfile.mkdtemp(dir=parent, prefix="run-"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, default=DEFAULT_BUILD)
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--output", type=Path, help="Fresh report directory (must not exist)")
    args = parser.parse_args()
    for name in ("LEXICON_STATE_DIR", "ARCANA_STATE_DIR", "LEXICON_ADAPTERS"):
        os.environ.pop(name, None)
    base = revision(args.base)
    output = prepare_output(args.output)
    print(f"Review directory {output}", flush=True)
    with tempfile.TemporaryDirectory(prefix="warlock-review-") as temporary:
        return review(args.bundle.resolve(), base, output, Path(temporary).resolve())


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"Warlock self-review failed: {error}")
