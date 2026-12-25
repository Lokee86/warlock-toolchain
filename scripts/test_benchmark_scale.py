#!/usr/bin/env python3
"""Unit tests for scripts/benchmark_scale.py."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import benchmark_scale


def tree_digest(root: Path) -> dict[str, str]:
    digests: dict[str, str] = {}
    for path in sorted(root.rglob("*")):
        if path.is_file():
            digests[str(path.relative_to(root)).replace("\\", "/")] = hashlib.sha256(
                path.read_bytes()
            ).hexdigest()
    return digests


class CorpusTests(unittest.TestCase):
    def test_corpus_generation_is_deterministic(self) -> None:
        with tempfile.TemporaryDirectory() as first, tempfile.TemporaryDirectory() as second:
            benchmark_scale.generate_corpus(Path(first), 30, ["rust", "python", "blood"])
            benchmark_scale.generate_corpus(Path(second), 30, ["rust", "python", "blood"])
            self.assertEqual(tree_digest(Path(first)), tree_digest(Path(second)))

    def test_corpus_file_count_and_loc(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            loc = benchmark_scale.generate_corpus(root, 60, ["rust", "python", "blood"])
            self.assertEqual(len(list(root.glob("src/*.rs"))), 21)  # 20 modules + lib.rs
            self.assertEqual(len(list(root.glob("pkg/*.py"))), 21)  # 20 modules + __init__.py
            self.assertEqual(len(list(root.glob("pkg/src/*.blood"))), 21)
            self.assertGreater(loc["rust"], 20 * 60)  # 60 files / 3 languages
            for generated in ("src/m0000.rs", "pkg/m0000.py", "pkg/src/m0000.blood"):
                self.assertTrue(root.joinpath(*generated.split("/")).is_file())

    def test_language_subset_only_generates_selected(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            benchmark_scale.generate_corpus(root, 10, ["python"])
            self.assertTrue((root / "pyproject.toml").is_file())
            self.assertFalse((root / "Cargo.toml").exists())
            self.assertFalse((root / "workspace.blood").exists())


class PerfParserTests(unittest.TestCase):
    STDERR = "\n".join(
        [
            "[lexicon-perf] stage=scan.planning elapsed_ms=1.000 analysis_plans=3",
            "[lexicon-perf] stage=scan.adapter.rust.incremental elapsed_ms=4.200 requested_changed_files=1 requested_removed_files=0 failed=0",
            "[lexicon-perf] stage=scan.adapter.python.incremental elapsed_ms=3.900 requested_changed_files=1 requested_removed_files=0 failed=0",
            "[lexicon-perf] stage=scan.adapter.blood.incremental elapsed_ms=2.100 requested_changed_files=0 requested_removed_files=1 failed=0",
            "[lexicon-perf] stage=scan.total elapsed_ms=20.000 analysis_plans=3 published=1",
        ]
    )

    def test_adapter_modes_groups_by_language(self) -> None:
        modes = benchmark_scale.adapter_modes(self.STDERR)
        self.assertEqual(modes["rust"], {"incremental"})
        self.assertEqual(modes["python"], {"incremental"})
        self.assertEqual(modes["blood"], {"incremental"})

    def test_incremental_violations_clean_when_all_incremental(self) -> None:
        modes = benchmark_scale.adapter_modes(self.STDERR)
        self.assertEqual(
            benchmark_scale.incremental_violations(modes, ["rust", "python", "blood"]),
            [],
        )

    def test_incremental_violations_detect_full_fallback_and_missing(self) -> None:
        stderr = self.STDERR + "\n[lexicon-perf] stage=scan.adapter.rust.full elapsed_ms=9.0\n"
        modes = benchmark_scale.adapter_modes(stderr)
        violations = benchmark_scale.incremental_violations(modes, ["rust", "go"])
        self.assertTrue(any("rust" in item and "full" in item for item in violations))
        self.assertTrue(any("go" in item and "missing" in item for item in violations))


class EnvironmentTests(unittest.TestCase):
    def test_lexicon_env_strips_state_dirs(self) -> None:
        with mock.patch.dict(
            os.environ,
            {
                "LEXICON_STATE_DIR": "/tmp/lexicon-state",
                "ARCANA_STATE_DIR": "/tmp/arcana-state",
                "WARLOCK_STATE_DIR": "/tmp/warlock-state",
            },
        ):
            env = benchmark_scale.lexicon_env()
        for key in ("LEXICON_STATE_DIR", "ARCANA_STATE_DIR", "WARLOCK_STATE_DIR"):
            self.assertNotIn(key, env)
        self.assertEqual(env["LEXICON_PERF"], "1")


class RunTimedTests(unittest.TestCase):
    def test_wall_clock_is_not_inflated_by_rss_polling(self) -> None:
        result = benchmark_scale.run_timed(
            [sys.executable, "-c", "import time; time.sleep(0.25)"],
            dict(os.environ),
        )
        # The 50ms RSS polling loop must not extend the measured wall time
        # after the subprocess exits; allow generous headroom for spawn cost.
        self.assertGreaterEqual(result["wall_ms"], 200)
        self.assertLess(result["wall_ms"], 450)


LEXICON = ROOT / "target" / "release" / ("lexicon.exe" if sys.platform == "win32" else "lexicon")
ARCANA = ROOT / "target" / "release" / ("arcana.exe" if sys.platform == "win32" else "arcana")


@unittest.skipUnless(LEXICON.is_file() and ARCANA.is_file(), "release binaries required")
class QuickEndToEndTests(unittest.TestCase):
    def test_quick_run_measures_all_phases_incrementally(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            output = Path(raw) / "result.json"
            subprocess.run(
                [
                    sys.executable,
                    str(ROOT / "scripts" / "benchmark_scale.py"),
                    "--quick",
                    "--json",
                    str(output),
                ],
                check=True,
                capture_output=True,
                text=True,
                timeout=600,
            )
            result = json.loads(output.read_text(encoding="utf-8"))
        phases = [phase["phase"] for phase in result["phases"]]
        self.assertEqual(
            phases,
            ["cold init+scan", "cold arcana sync", "edit (M)", "add (A)", "rename (R)", "delete (D)"],
        )
        for phase in result["phases"][2:]:
            for language, modes in phase["lexicon_modes"].items():
                self.assertEqual(modes, ["incremental"], f"{phase['phase']} {language}: {modes}")


if __name__ == "__main__":
    unittest.main(verbosity=2)
