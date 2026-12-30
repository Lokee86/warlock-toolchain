#!/usr/bin/env python3
"""Open or reuse the post-release distribution sync pull request.

The release workflow pushes `chore/sync-distribution-<tag>` before calling this
script. Maintainers can run the same command locally after reviewing a pushed
branch when GitHub Actions is not permitted to create pull requests.

Stdlib only. Usage:
    python scripts/open_sync_pr.py --tag v0.8.0
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from sync_distribution import DEFAULT_REPO, version_parts  # noqa: E402


def normalize_tag(tag: str) -> str:
    value = tag.strip()
    if value.startswith("v"):
        value = value[1:]
    version_parts(value)
    return f"v{value}"


def branch_name(tag: str) -> str:
    return f"chore/sync-distribution-{normalize_tag(tag)}"


def pr_title(tag: str) -> str:
    return f"Sync distribution manifests and Hermes pin to {normalize_tag(tag)}"


def pr_body(tag: str) -> str:
    return (
        f"Automated post-release sync for `{normalize_tag(tag)}`. "
        "Refresh package manifests, Hermes plugin and verified CI bundle hashes "
        "from the published checksums."
    )


def manual_command(repo: str, tag: str, branch: str) -> str:
    return (
        f"gh pr create --repo {repo} --base main --head {branch} "
        f"--title {shlex.quote(pr_title(tag))} "
        f"--body {shlex.quote(pr_body(tag))}"
    )


def gh(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["gh", *args],
        capture_output=True,
        text=True,
        check=True,
        timeout=120,
    )


def write_summary(markdown: str) -> None:
    path = os.environ.get("GITHUB_STEP_SUMMARY")
    if not path:
        return
    with open(path, "a", encoding="utf-8") as summary:
        summary.write(markdown.rstrip() + "\n")


def error_detail(error: Exception) -> str:
    if isinstance(error, subprocess.CalledProcessError):
        return (error.stderr or error.stdout or str(error)).strip()
    return str(error).strip()


def open_pr(repo: str, tag: str, branch: str | None = None) -> int:
    normalized = normalize_tag(tag)
    branch = branch or branch_name(normalized)
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
    compare = f"{server}/{repo}/compare/main...{branch}?expand=1"
    try:
        listing = gh(
            "pr", "list", "--repo", repo, "--head", branch,
            "--state", "open", "--json", "number,url",
        )
        existing = json.loads(listing.stdout or "[]")
        if not isinstance(existing, list):
            raise ValueError("unexpected gh pr list response")
        if existing:
            first = existing[0] if isinstance(existing[0], dict) else {}
            url = first.get("url", "")
            print(f"Existing sync PR: {url}" if url else "Existing sync PR found.")
            return 0
        write_summary(f"Review [the sync branch]({compare}).")
        created = gh(
            "pr", "create", "--repo", repo, "--base", "main",
            "--head", branch, "--title", pr_title(normalized),
            "--body", pr_body(normalized),
        )
    except (subprocess.SubprocessError, ValueError, json.JSONDecodeError) as error:
        detail = error_detail(error)
        if detail:
            print(detail, file=sys.stderr)
        command = manual_command(repo, normalized, branch)
        print(
            "The sync branch was pushed. Check PR permissions for "
            "WARLOCK_RELEASE_TOKEN or the Actions PR setting "
            "(Settings -> Actions -> General -> Allow GitHub Actions to create "
            "and approve pull requests). Review the branch and open the PR "
            "manually:",
            file=sys.stderr,
        )
        print(command, file=sys.stderr)
        write_summary(
            f"Review [the sync branch]({compare}).\n\n"
            "PR creation failed. Open it manually after review:\n\n"
            f"```bash\n{command}\n```\n\n"
            "Permanent fix: enable **Settings → Actions → General → Allow GitHub "
            "Actions to create and approve pull requests**, or set the "
            "`WARLOCK_RELEASE_TOKEN` Actions secret. See "
            "`docs/development/release-workflow.md`."
        )
        return 1
    url = (created.stdout or "").strip()
    print(url or f"Opened sync PR for {branch}.")
    write_summary(f"Opened sync PR: {url}" if url else f"Opened sync PR for {branch}.")
    return 0


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True, help="stable release tag, with or without v")
    parser.add_argument("--repo", default=DEFAULT_REPO, help="OWNER/REPO slug")
    parser.add_argument("--branch", help="sync branch name (default: chore/sync-distribution-<tag>)")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    try:
        return open_pr(args.repo, args.tag, args.branch)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        print(f"open_sync_pr: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
