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
        git("config", "core.autocrlf", "true")
        (repo / ".gitignore").write_text(".warlock/\n")
        (repo / "old.go").write_bytes(b"package old\n")
        nested = Path("engine/src/stable.go")
        (repo / nested).parent.mkdir(parents=True)
        (repo / nested).write_bytes(b"package stable\n")
        git("add", ".")
        git("-c", "user.name=Test", "-c", "user.email=test@example.org", "-c", "commit.gpgSign=false",
            "commit", "-qm", "base")
        (repo / "old.go").rename(repo / "new.go")
        (repo / ".warlock").mkdir()
        (repo / ".warlock/cache.go").touch()
        with patch.object(review, "ROOT", repo), patch.object(review.gate, "ROOT", repo):
            base = review.revision("HEAD")
            self.assertEqual(review.changed_files(base), ["new.go", "old.go"])
            self.assertEqual(review.renamed_files(base), {})
            old, new = review.stage_revisions(self.root / "staged", base)
            git("add", "-A")
            self.assertEqual(review.renamed_files(base), {"new.go": "old.go"})
            # Both archive extraction and working-tree copy must survive long
            # destinations on Windows, including cleanup of both staged trees.
            with review.review_directory() as temporary:
                deep = Path(temporary) / ("long" * 55)
                before, after = review.stage_revisions(deep, base)
                self.assertGreater(len(str(before / nested)), 260)
                self.assertEqual((before / nested).read_bytes(), (after / nested).read_bytes())
                self.assertEqual((before / "old.go").read_bytes(), (after / "new.go").read_bytes())
            self.assertFalse(Path(temporary).exists())
        self.assertEqual(old.name, new.name)
        self.assertTrue((old / "old.go").exists())
        self.assertFalse((new / "old.go").exists())
        self.assertTrue((new / "new.go").exists())
        self.assertFalse((new / ".warlock").exists())

    def test_snapshot_validates_both_identities_and_managed_head(self):
        state = self.root / ".warlock/arcana/v2"
        graph = state / "graph"
        graph.mkdir(parents=True)
        (graph / "repository.manifest").touch()
        generation = "sha256:" + "a" * 64
        semantic = "sha256:" + "b" * 64
        (state / "CURRENT").write_text(generation)
        status = dict(initialized=True, generation=generation, snapshot_id=semantic,
                      snapshot=str(graph), stale=False, recovery_pending=False)
        with patch.object(review, "run", return_value=json.dumps(status)):
            self.assertEqual(review.snapshot(self.root, "arcana"), status)
        for override in (dict(generation=semantic), dict(snapshot_id="bad"), dict(stale=True),
                         dict(recovery_pending=True), dict(initialized=False), dict(snapshot=str(state))):
            with self.subTest(override=override), patch.object(
                review, "run", return_value=json.dumps({**status, **override})
            ), self.assertRaises(ValueError):
                review.snapshot(self.root, "arcana")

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

    def test_only_identical_unique_moved_complexity_is_separated(self):
        old, new = self.root / "old", self.root / "new"
        old.mkdir()
        new.mkdir()
        body = b"fn existing() {\n    run();\n}\n"
        (old / "a.rs").write_bytes(body)
        (new / "b.rs").write_bytes(body)

        def finding(path, start):
            return {"id": path, "detector": "cyclomatic-complexity", "severity": "high",
                    "scope": {"name": "existing", "kind": "function", "path": path},
                    "location": {"path": path, "start_line": start, "end_line": start + 2},
                    "disposition": "advisory", "evidence": [{"message": "cyclomatic_complexity=29"}]}

        before, after = finding("a.rs", 1), finding("b.rs", 1)
        def classify(*items, base=(before,), moves=None):
            with patch.object(review, "scan", return_value={"findings": base}):
                return review.moved_complexity(old, new, "pitlord",
                                               {"b.rs": "a.rs"} if moves is None else moves, items)

        other = dict(after, id="error", detector="swallowed-error")
        moves = classify(after, other)
        self.assertEqual(len(moves), 1)
        self.assertEqual(moves[0]["base"], before)
        self.assertEqual(moves[0]["current"], after)
        self.assertFalse(classify(after, moves={}))
        self.assertFalse(classify(after, base=()))
        self.assertFalse(classify(after, base=(before, dict(before, id="also"))))
        self.assertFalse(classify(after, dict(after, id="another")))
        for changed in [dict(after, disposition="guard"), dict(after, severity="error"),
                        dict(after, scope=dict(after["scope"], name="different")),
                        dict(after, evidence=[{"message": "cyclomatic_complexity=30"}])]:
            self.assertFalse(classify(changed))
        # Identical method text under different owners cannot inherit a ceiling.
        (old / "a.rs").write_bytes(b"impl Old {\n" + body + b"}\n")
        (new / "b.rs").write_bytes(b"impl New {\n" + body + b"}\n")
        self.assertFalse(classify(finding("b.rs", 2), base=(finding("a.rs", 2),)))
        (old / "a.rs").write_bytes(body)
        (new / "b.rs").write_bytes(body.replace(b"run()", b"new()"))
        self.assertFalse(classify(after))

    def test_recheck_carries_only_base_ceiling_and_keeps_other_guards(self):
        path = self.root / "base.json"
        entry = {"detector": "cyclomatic-complexity", "path": "a.rs", "symbol": "f", "metric": 31}
        seed = {"entries": {"old": entry}, "dependency_knots_tracked": True}
        review.save(path, seed)
        move = {"base": {"id": "old", "scope": {"name": "f", "path": "a.rs"}},
                "current": {"id": "new", "scope": {"name": "f", "path": "b.rs"}}}
        other = {"id": "other"}
        raw = [{"id": "new"}, other]
        with patch.object(review, "scan", return_value={"findings": [other]}) as scan:
            self.assertEqual(review.recheck_moves(".", "pitlord", path, raw, [move]), [other])
            self.assertEqual(scan.call_args.args[2:4], (review.RATCHET, "--ratchet"))
            mapped = json.loads(scan.call_args.args[-1].read_bytes())
            self.assertEqual(mapped, dict(seed, entries={"new": dict(entry, path="b.rs")}))
            self.assertEqual(json.loads(path.read_bytes()), seed)
            scan.return_value = {"findings": []}
            with self.assertRaisesRegex(ValueError, "unrelated"):
                review.recheck_moves(".", "pitlord", path, raw, [move])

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
