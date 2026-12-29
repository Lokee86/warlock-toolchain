"""Enforce direct Rust imports and compare Pitlord findings with the PR base."""

import argparse
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from graphlib import TopologicalSorter

ROOT = Path(__file__).resolve().parents[1]
POLICIES = ROOT / "tools/pitlord"
# The standalone adapter's parser fixtures are intentionally incomplete Cargo projects.
SOURCES = ("*.rs", "Cargo.toml", "*/Cargo.toml", "Cargo.lock", "*/Cargo.lock",
           ":(exclude)lexicon/adapters/rust/tests/fixtures/**")


def stage(destination, base=None, *, sources=SOURCES):
    destination.mkdir(parents=True)
    if base:
        # Keep committed LF bytes when a renamed file moves under eol=lf.
        data = subprocess.check_output(
            ["git", "-c", "core.autocrlf=false", "archive", base, "--", *sources], cwd=ROOT,
        )
        with tarfile.open(fileobj=io.BytesIO(data)) as archive:
            if any(not (m.isfile() or m.isdir()) for m in archive):
                raise ValueError("Unexpected link in baseline")
            # Extracting files creates parents. Windows extended paths reject
            # the raw slash-separated names used for tar directory metadata.
            archive.extractall(destination, members=(m for m in archive if m.isfile()), filter="data")
        return
    files = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", *sources],
        cwd=ROOT,
    )
    for name in os.fsdecode(files).split("\0"):
        if not name:
            continue
        source = ROOT / name
        if source.is_symlink() or not source.resolve().is_relative_to(ROOT):
            raise ValueError(f"Unexpected source link: {name}")
        if source.exists():
            target = destination / name
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, target)


def packages(root):
    result = []
    for manifest in ("Cargo.toml", "lexicon/adapters/rust/Cargo.toml"):
        metadata = subprocess.check_output(
            ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version=1",
             "--manifest-path", manifest], cwd=root,
        )
        result.extend(json.loads(metadata)["packages"])
    return result


def validate_crate(root, crate, paths, allowed, nested):
    name = crate["name"]
    path = paths[name]
    for target in crate["targets"]:
        src = Path(target["src_path"]).resolve()
        if not src.is_relative_to(root / path) or any(src.is_relative_to(root / n) for n in nested):
            raise ValueError(f"{path}/Cargo.toml: target outside its own crate: {src}")
    for dep in crate["dependencies"]:
        target = dep["name"]
        if not dep.get("path") and target not in paths:
            continue
        # Pitlord sees normalized fact constructors in fixtures and examples.
        # Runtime code must still go through arcana-index.
        if (name, target) == ("arcana", "lexicon") and dep["kind"] != "dev":
            raise ValueError(f"{path}/Cargo.toml: arcana -> lexicon is restricted to dev-dependencies")
        # Cargo can drop the Windows extended-path prefix on dependencies.
        if (target not in allowed[name] or not dep.get("path")
                or not Path(dep["path"]).samefile(root / paths[target])):
            raise ValueError(f"{path}/Cargo.toml: forbidden {dep['kind'] or 'normal'} dependency "
                             f"{name} -> {target} (allowed: {', '.join(allowed[name]) or 'none'})")


def import_policy(root, crates, allowed):
    """Use Cargo's real package names even for renamed and inactive dependencies."""
    paths = {c["name"]: Path(c["manifest_path"]).parent.relative_to(root).as_posix() for c in crates}
    if len(paths) != len(crates) or paths.keys() != allowed.keys():
        raise ValueError(f"Crate inventory differs from imports.json: {sorted(paths.keys() ^ allowed.keys())}")
    manifests = {path.parent.relative_to(root).as_posix() for path in root.rglob("Cargo.toml")}
    if manifests != {".", *paths.values()}:
        raise ValueError(f"Unclassified manifests: {sorted(manifests - {'.', *paths.values()})}")
    for name, targets in allowed.items():
        if not isinstance(targets, list) or not set(targets) <= paths.keys():
            raise ValueError(f"Invalid import list for {name}: {targets}")
    TopologicalSorter(allowed).prepare()

    areas = []
    rules = [{"id": "no-crate-cycles", "type": "forbid_area_cycles"},
             {"id": "unique-crate-owner", "type": "require_ownership", "scope_paths": sorted(paths.values())}]
    for crate in sorted(crates, key=lambda c: c["name"]):
        name = crate["name"]
        path = paths[name]
        nested = [p for p in paths.values() if p.startswith(path + "/")]
        areas.append({"id": name, "paths": [path], "exclude_paths": sorted(nested)})
        validate_crate(root, crate, paths, allowed, nested)
        forbidden = sorted(paths.keys() - {name, *allowed[name]})
        if forbidden:
            rules.append({"id": f"{name}-imports", "type": "forbid_dependency", "from_areas": [name],
                          "to_areas": forbidden,
                          "message": f"{name} must use only its approved direct dependencies"})
    return {"version": 1, "areas": areas, "rules": rules}


def annotate(level, message, path="", line=1):
    def escape(value):
        return value.replace("%", "%25").replace("\n", "%0A").replace("\r", "%0D")

    location = ""
    if path:
        file = escape(path).replace(":", "%3A").replace(",", "%2C")
        location = f" file={file},line={line}"
    print(f"::{level}{location}::{escape(message)}")


def verify_coverage(analysis, allowed):
    indexed = {a["id"] for a in analysis["areas"] if a["kind_counts"].get("file")}
    expected = {(src, dst) for src, targets in allowed.items() for dst in targets}
    observed = {(edge["source_area"], edge["target_area"]) for edge in analysis["dependencies"]
                if edge["target_area"] != "<external>"}
    if indexed != allowed.keys() or not analysis["summary"]["relationships_scanned"]:
        raise ValueError(f"Incomplete Rust graph, missing areas: {sorted(allowed.keys() - indexed)}")
    if expected != observed:
        raise ValueError(f"Check graph coverage and remove stale import permissions. "
                         f"Missing: {sorted(expected - observed)}. Unexpected: {sorted(observed - expected)}")


def check_graph(pitlord, root, policy, allowed, output):
    config = output / "boundaries.json"
    config.write_text(json.dumps(policy, indent=2), encoding="utf-8")
    subprocess.run([pitlord, "validate", "--policy", config], check=True)
    args = ["--repo", root, "--policy", config]
    check = subprocess.run([pitlord, "check", *args, "--format", "sarif"], stdout=subprocess.PIPE, timeout=120)
    (output / "boundaries.sarif").write_bytes(check.stdout)
    if check.returncode == 1:
        for result in json.loads(check.stdout)["runs"][0]["results"][:10]:
            location = result["locations"][0]["physicalLocation"]
            annotate("error", result["ruleId"] + ": " + result["message"]["text"],
                     location["artifactLocation"]["uri"], location.get("region", {}).get("startLine", 1))
    check.check_returncode()
    report = subprocess.check_output([pitlord, "analyze", *args, "--format", "json"], timeout=120)
    (output / "areas.json").write_bytes(report)
    analysis = json.loads(report)
    print("Pitlord areas:", analysis["summary"])
    verify_coverage(analysis, allowed)


def dependent_count(finding):
    # The blast-radius ID stays constant when more files depend on the same file.
    for item in finding.get("evidence", []):
        if item["kind"] in {"direct-fan-in", "transitive-dependents"}:
            count = re.match(r"\d+", item["message"])
            if count:
                return int(count[0])
    return 0


def report_changes(previous, current):
    old = {f["id"]: f for f in previous}
    # Pitlord keys knots by their entire membership. Let a known knot shrink in place.
    knots = {f["scope"]["path"]: int(f["summary"].split()[0])
             for f in previous if f["detector"] == "dependency-knots"}
    blocked = warnings = 0
    for f in current:
        before = old.get(f["id"])
        if before and dependent_count(f) <= dependent_count(before):
            continue
        knot = f["detector"] == "dependency-knots"
        if knot and int(f["summary"].split()[0]) < knots.get(f["scope"]["path"], 0):
            continue
        location = f.get("location") or f["scope"]
        detail = f["summary"]
        if before:
            detail += f" ({dependent_count(before)} to {dependent_count(f)})"
        annotate("error" if knot else "warning", f["detector"] + ": " + detail,
                 location["path"], location.get("start_line", 1))
        if knot:
            blocked += 1
        else:
            warnings += 1
    print(f"Pitlord findings: {len(previous)} base, {len(current)} current, "
          f"{blocked} new knots, {warnings} new or increased advisories")
    return blocked > 0


def index(repo, binaries, legacy_adapters):
    source = ["--repo", repo, "--languages", "rust", "--adapters"]
    if legacy_adapters is not None:
        # The independent CI checker is pinned to Warlock v0.5.4.
        subprocess.run([binaries / "lexicon", "init", *source, legacy_adapters.resolve()], check=True)
        subprocess.run([binaries / "arcana", "sync"], cwd=repo, check=True)
    else:
        subprocess.run([binaries / "arcana", "init", "--state", repo / ".warlock/arcana",
                        *source, ROOT / "lexicon/adapters"], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir", type=Path, required=True)
    parser.add_argument("--legacy-adapters", type=Path, help="Use the split CLIs and adapters from the pinned checker")
    parser.add_argument("--base", help="Full commit SHA to compare against")
    parser.add_argument("--output", type=Path, default=ROOT / ".tmp/pitlord")
    args = parser.parse_args()
    output = args.output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    binaries = args.bin_dir.resolve()
    pitlord = binaries / "pitlord"
    policy = POLICIES / "policy.json"
    subprocess.run([pitlord, "validate", "--policy", policy], check=True)
    subprocess.run([pitlord, "check", "--repo", ROOT, "--policy", policy], check=True, timeout=120)

    def scan(repo, fmt):
        return subprocess.check_output([pitlord, "scan", "--repo", repo, "--analyzers",
                                        "architecture,semantic", "--format", fmt], timeout=240)

    with tempfile.TemporaryDirectory(prefix="warlock-") as tmp:
        repo = Path(tmp) / "current"
        stage(repo)
        allowed = json.loads((POLICIES / "imports.json").read_text(encoding="utf-8"))
        boundaries = import_policy(repo, packages(repo), allowed)
        index(repo, binaries, args.legacy_adapters)
        check_graph(pitlord, repo, boundaries, allowed, output)
        current = json.loads(scan(repo, "json"))["findings"]
        (output / "scan.sarif").write_bytes(scan(repo, "sarif"))
        base = args.base
        if not base or base == "0" * 40:
            print(f"No comparison revision. Recorded {len(current)} advisory findings.")
            return 0
        if not re.fullmatch("[0-9a-f]{40}", base):
            raise ValueError("Expected a full Git commit SHA for --base")
        previous = Path(tmp) / "base"
        stage(previous, base)
        index(previous, binaries, args.legacy_adapters)
        return int(report_changes(json.loads(scan(previous, "json"))["findings"], current))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        annotate("error", str(exc))
        sys.exit(1)
