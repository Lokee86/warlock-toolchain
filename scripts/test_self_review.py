"""Regression tests for the Warlock repository review."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import self_review as review


class ReviewTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name).resolve()

    def test_comparison_uses_same_name_and_real_working_tree(self):
        repo = self.root / "warlock"
        repo.mkdir()

        def git(*args):
            subprocess.run(["git", *args], cwd=repo, check=True, stdout=subprocess.PIPE)

        git("init", "-q")
        (repo / ".gitignore").write_text(".warlock/\n")
        (repo / "old.go").write_text("package old\n")
        git("add", ".")
        git("-c", "user.name=Test", "-c", "user.email=test@example.org", "-c", "commit.gpgSign=false",
            "commit", "-qm", "base")
        (repo / "old.go").rename(repo / "new.go")
        (repo / ".warlock").mkdir()
        (repo / ".warlock/cache.go").touch()
        with patch.object(review, "ROOT", repo), patch.object(review.gate, "ROOT", repo):
            base = review.revision("HEAD")
            self.assertEqual(review.changed_files(base), ["new.go", "old.go"])
            old, new = review.stage_revisions(self.root / "staged", base)
        self.assertEqual(old.name, new.name)
        self.assertTrue((old / "old.go").exists())
        self.assertFalse((new / "old.go").exists())
        self.assertTrue((new / "new.go").exists())
        self.assertFalse((new / ".warlock").exists())

    def test_snapshot_requires_equal_valid_ids(self):
        for tool in ("lexicon", "arcana"):
            (self.root / ".warlock" / tool).mkdir(parents=True)
        lex = self.root / ".warlock/lexicon/CURRENT"
        arc = self.root / ".warlock/arcana/CURRENT"
        for a, b in (("bad", "bad"), ("sha256:" + "a" * 64, "sha256:" + "b" * 64)):
            lex.write_text(a)
            arc.write_text(b)
            with self.assertRaises(ValueError):
                review.snapshot(self.root)

    def test_impact_resolves_deletion_in_base_only(self):
        with patch.object(review, "query") as query:
            query.side_effect = [
                [{"nodes": [{"node_id": 7}]}],
                [{"count": 1, "truncated": False, "dependents": [
                    {"node": {"name": "caller", "path": "caller.rs"}, "depth": 1}]}],
                [{"nodes": []}], [],
            ]
            old = review.impact("before", "arc", "old", ["removed.rs"])
            new = review.impact("after", "arc", "new", ["removed.rs"])
        self.assertEqual(old["removed.rs"]["dependents"][0]["symbol"], "caller")
        self.assertFalse(new)
        self.assertEqual(query.call_args_list[1].args[2], "old")
        self.assertEqual(query.call_args_list[1].args[3][0]["node_id"], 7)

    def test_incomplete_impact_fails_closed(self):
        with patch.object(review, "run", return_value=b""):
            with self.assertRaisesRegex(ValueError, "Incomplete Arcana"):
                review.impact("repo", "arc", "snap", ["changed.rs"])

    def test_only_base_seeds_and_advisory_regressions_count(self):
        with patch.object(review, "scan") as scan:
            scan.side_effect = [{"findings": []}, {"findings": [{"disposition": "advisory"}]}]
            result = review.regressions("before", "after", "pitlord", self.root / "baseline.json")
        base, candidate = scan.call_args_list
        self.assertEqual(base.args[0], "before")
        self.assertEqual(candidate.args[0], "after")
        self.assertEqual(base.args[1:-1], candidate.args[1:])
        self.assertEqual(base.args[-1], "--ratchet-seed")
        self.assertEqual(len(result), 1)

    def test_guard_failures_keep_evidence_but_command_errors_abort(self):
        result = dict(summary=dict(guard=1, finding_count=1), findings=[{"id": "new"}])
        check = subprocess.CompletedProcess(["pitlord"], 1, json.dumps(result).encode())
        with patch.object(subprocess, "run", return_value=check):
            self.assertEqual(review.scan(".", "pitlord", "semantic", "--ratchet", "base"), result)
            check.returncode = 2
            with self.assertRaises(subprocess.CalledProcessError):
                review.scan(".", "pitlord", "semantic", "--ratchet", "base")

    def test_bundle_replacement_cannot_change_staged_tools(self):
        source = self.root / "build"
        for directory in ("bin", "adapters"):
            (source / directory).mkdir(parents=True)
            (source / directory / "tool").write_text("original")
        staged = self.root / "staged"
        digest = review.stage_bundle(source, staged)
        (source / "bin/tool").write_text("different build, same version")
        self.assertEqual(review.bundle_digest(staged), digest)
        self.assertNotEqual(review.bundle_digest(source), digest)

    def test_rebuild_during_bundle_copy_aborts_review(self):
        source = self.root / "build"
        (source / "bin").mkdir(parents=True)
        (source / "adapters").mkdir()
        adapter = source / "adapters/tool"
        adapter.write_text("original")
        copy = review.shutil.copytree

        def rebuild(src, dst, **kwargs):
            adapter.write_text("replacement")
            return copy(src, dst, **kwargs)

        with patch.object(review.shutil, "copytree", side_effect=rebuild):
            with self.assertRaisesRegex(ValueError, "changed while being copied"):
                review.stage_bundle(source, self.root / "staged")

    def test_overlapping_runs_keep_separate_reports(self):
        with patch.object(review, "ROOT", self.root):
            first = review.prepare_output()
            (first / "impact.json").write_text("first")
            second = review.prepare_output()
            (second / "impact.json").write_text("second")
            self.assertNotEqual(first, second)
            self.assertEqual((first / "impact.json").read_text(), "first")
            self.assertFalse((second / "report.md").exists())

    def test_explicit_output_cannot_clobber_existing_reports(self):
        output = review.prepare_output(self.root / "ci")
        (output / "report.md").write_text("keep")
        with self.assertRaises(FileExistsError):
            review.prepare_output(output)
        self.assertEqual((output / "report.md").read_text(), "keep")
