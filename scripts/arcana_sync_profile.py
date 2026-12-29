#!/usr/bin/env python3
"""Measure one Arcana init or scan and record exactly its published generation."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path

if __package__:
    from .benchmark_scale import publication_report, run_timed
else:
    from benchmark_scale import publication_report, run_timed


def manifest_fields(path: Path) -> dict[str, str]:
    values: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if "=" in line:
            key, value = line.split("=", 1)
            values[key] = value
    return values


def snapshot_summary(state: Path, stdout: str) -> dict[str, object]:
    report = publication_report(stdout)
    generation = report["generation"]
    root = state / "v2" / "generations" / generation.removeprefix("sha256:")
    directory = root / "graph"
    manifest = json.loads((root / "manifest.json").read_text(encoding="utf-8"))
    identity = (directory / "lexicon.snapshot").read_text(encoding="utf-8").strip()
    if manifest["snapshot_id"] != report["snapshot_id"] or identity != report["snapshot_id"]:
        raise ValueError(f"mismatched analysis and graph for {generation}")
    files = {
        path.name: path.stat().st_size
        for path in sorted(directory.iterdir())
        if path.is_file()
    }
    return {
        "generation": generation,
        "snapshot_id": report["snapshot_id"],
        "directory": str(directory),
        "files": files,
        "total_bytes": sum(files.values()),
        "manifest": manifest_fields(directory / "repository.manifest"),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--init", action="store_true", help="initialize a fresh state base")
    parser.add_argument("--state", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()

    command = [
        str(args.binary.resolve()),
        "init" if args.init else "scan",
        "--repo",
        str(args.repo.resolve()),
        "--state",
        str(args.state.resolve()),
        "--json",
    ]
    measured = run_timed(command, os.environ.copy())
    result = {
        "schema": "arcana.profile.v2",
        "command": command,
        "wall_seconds": float(measured["wall_ms"]) / 1000,
        "peak_process_tree_rss_bytes": measured["peak_rss_bytes"],
        "process_tree_rss_complete": measured["rss_complete"],
        "stdout": measured["stdout"],
        "stderr": measured["stderr"],
        "snapshot": snapshot_summary(args.state, str(measured["stdout"])),
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
