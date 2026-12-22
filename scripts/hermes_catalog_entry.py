#!/usr/bin/env python3
"""Print the Hermes catalogue entry for the exact Warlock source pin."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[1]
PACKAGE = "integrations/hermes"
REPO = "https://github.com/Lokee86/warlock-toolchain"
DISCLOSURE = (
    "Local repository analysis, architecture policy and documentation management with Lexicon, Arcana, "
    "Pitlord and Archivist. Starts a separately installed Warlock v{version} stdio MCP server as your user "
    "on a trusted checkout. No telemetry or self-updater. Disclosure — Reads the checkout and generated state. "
    "With approval it can write .warlock/ or legacy indexes, update .gitignore, save policies, baselines "
    "and profile artifacts, clean up snapshots, and edit or move Markdown files and rewrite links. "
    "Indexing can run language adapters. A watcher can run approved consumer commands until stopped or "
    "disconnected. Cargo Clippy can run project build scripts and resolve dependencies. Optional embeddings "
    "send graph or query text to your configured HTTP endpoint."
)


def git(*args):
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, encoding="utf-8",
                          check=True, timeout=30).stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("sha", help="Full commit SHA containing the reviewed Hermes package")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}", args.sha):
        parser.error("Use a full 40-character lowercase Git commit SHA.")
    try:
        kind = git("cat-file", "-t", args.sha).strip()
        if kind != "commit":
            parser.error("The SHA must identify a commit.")
        manifest = json.loads(git("show", f"{args.sha}:{PACKAGE}/plugin.json"))
        launcher = git("show", f"{args.sha}:{PACKAGE}/launch.py")
        pin = re.search(r'^WARLOCK_VERSION = "(\d+\.\d+\.\d+)"$', launcher, re.MULTILINE)
        if not pin:
            parser.error("The pinned launcher must declare an exact Warlock version.")
        version = pin.group(1)
        for file in ("README.md", "mcp.json", "skills/archivist/SKILL.md"):
            git("cat-file", "-e", f"{args.sha}:{PACKAGE}/{file}")
    except (subprocess.CalledProcessError, json.JSONDecodeError):
        parser.error("The selected commit must contain the complete Hermes package.")
    entry = {
        "name": manifest["name"], "title": "Warlock", "repo": REPO, "sha": args.sha, "subdir": PACKAGE,
        "description": DISCLOSURE.format(version=version), "maintainer": "Lokee86", "tier": "community", "category": "tools",
        "version": manifest["version"], "requires_hermes": ">=1.0.0",
        "docs_url": f"{REPO}/tree/{args.sha}/{PACKAGE}", "readme": True,
        "platforms": ["windows", "linux", "macos"],
        "known_issues": [
            f"Requires the official Warlock v{version} bundle, uv, and an installed Python interpreter on the Hermes backend.",
            "Warlock bundles support Windows and Linux x86-64, plus macOS Apple Silicon and Intel.",
            "Index changes and other effectful tools need an interactive MCP approval channel.",
        ],
    }
    if version == "0.5.4":
        entry["known_issues"].append(
            "Interrupted Archivist moves or undos can leave files and undo history out of sync. Inspect changes before retrying."
        )
    sys.stdout.reconfigure(encoding="utf-8")
    for key, value in entry.items():
        print(f"{key}: {json.dumps(value, ensure_ascii=False)}")
    print("capabilities:")
    for key in ("provides_tools", "provides_hooks", "provides_middleware", "requires_env"):
        print(f"  {key}: []")


if __name__ == "__main__":
    main()
