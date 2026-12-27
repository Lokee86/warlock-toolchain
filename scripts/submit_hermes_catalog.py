"""Submit one previously validated Warlock entry from a clean Hermes main checkout."""

import argparse
import json
from pathlib import Path
import re
import subprocess

from sync_distribution import version_parts

UPSTREAM = "NousResearch/hermes-agent"
FORK = "https://github.com/Lokee86/hermes-agent.git"
ENTRY = "plugin-catalog/warlock.yaml"
SOURCE = "https://github.com/Lokee86/warlock-toolchain"


def field(entry, key):
    """Read the JSON scalars emitted by hermes_catalog_entry.py. Stop on format drift."""
    match = re.search(rf"^{key}: (.+)$", entry, re.MULTILINE)
    if not match:
        raise ValueError(f"missing {key} in {ENTRY}")
    return json.loads(match.group(1))


def proposal(current, candidate, run_url):
    version = field(candidate, "version")
    if version_parts(version) <= version_parts(field(current, "version")):
        return None
    before, after = field(current, "sha"), field(candidate, "sha")
    if not all(re.fullmatch("[a-f0-9]{40}", sha) for sha in (before, after)):
        raise ValueError("catalogue entries require full commit SHAs")
    body = f"""Update only `{ENTRY}` to Warlock plugin {version}.

[Review the changes]({SOURCE}/compare/{before}...{after}) · [Pinned package]({SOURCE}/tree/{after}/integrations/hermes)

## Validation

[Hermes plugin checks]({run_url}) ran the catalogue validator on Linux and the stock
Hermes MCP suite on Linux, Windows and both macOS architectures.

## Installation and disclosure

{field(candidate, "description")}

The launcher requires uv, Python and a matching local bundle. It stores no
credentials. Review the pinned README before enabling the server.
"""
    return version, body


def run(root, *args):
    return subprocess.run(args, cwd=root, capture_output=True, text=True,
                          check=True, timeout=120).stdout.strip()


def push(root, branch):
    # Reuse a previous push after a failed PR request only if its entire tree matches.
    auth = ("git", "-c", "credential.helper=", "-c", "credential.helper=!gh auth git-credential")
    ref = f"refs/heads/{branch}"
    if run(root, *auth, "ls-remote", FORK, ref):
        run(root, *auth, "fetch", "--depth=1", FORK, ref)
        run(root, "git", "diff", "--exit-code", "--quiet", "FETCH_HEAD", "HEAD")
    else:
        run(root, *auth, "push", FORK, f"HEAD:{ref}")


def submit(root, candidate, run_url):
    target = root / ENTRY
    plan = proposal(target.read_text(encoding="utf-8"), candidate, run_url)
    if not plan:
        print("Hermes already lists this plugin version or newer.")
        return
    version, body = plan
    branch = f"catalog/warlock-{version}"
    head = f"Lokee86:{branch}"
    previous = run(root, "gh", "api", f"repos/{UPSTREAM}/pulls?state=all&head={head}",
                   "--jq", ".[0].html_url // empty")
    if previous:
        print(f"Already submitted for review: {previous}")
        return
    title = f"fix(plugin-catalog): update Warlock to {version}"
    target.write_text(candidate, encoding="utf-8", newline="\n")
    run(root, "git", "-c", "user.name=github-actions[bot]",
        "-c", "user.email=41898282+github-actions[bot]@users.noreply.github.com",
        "commit", "-m", title, "--", ENTRY)
    push(root, branch)
    print(run(root, "gh", "pr", "create", "--repo", UPSTREAM, "--base", "main",
              "--head", head, "--title", title, "--body", body))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("run_url")
    args = parser.parse_args()
    try:
        submit(args.checkout, args.candidate.read_text(encoding="utf-8"), args.run_url)
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.stderr or "Existing branch differs from the proposed catalogue update.")
