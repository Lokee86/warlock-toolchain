"""Regression tests for the CI architecture gate, using real Cargo metadata."""

from contextlib import redirect_stdout
from graphlib import CycleError
import io
import json
from pathlib import Path
import unittest
from unittest.mock import call, patch

import check_architecture as gate
from self_review import review_directory


class Indexing(unittest.TestCase):
    @patch("check_architecture.subprocess.run")
    def test_unified_bundle(self, run):
        repo, binaries = Path("current"), Path("bin")
        gate.index(repo, binaries, None)
        run.assert_called_once_with([
            binaries / "arcana", "init", "--state", repo / ".warlock/arcana",
            "--repo", repo, "--languages", "rust", "--adapters", gate.ROOT / "lexicon/adapters",
        ], check=True)

    @patch("check_architecture.subprocess.run")
    def test_pinned_checker_uses_its_own_adapters_and_syncs_staged_repo(self, run):
        repo, binaries, adapters = Path("base"), Path("bin"), Path("../checker/lexicon/adapters")
        gate.index(repo, binaries, adapters)
        self.assertEqual(run.call_args_list, [
            call([binaries / "lexicon", "init", "--repo", repo, "--languages", "rust",
                  "--adapters", adapters.resolve()], check=True),
            call([binaries / "arcana", "sync"], cwd=repo, check=True),
        ])


class Imports(unittest.TestCase):
    def setUp(self):
        scratch = review_directory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name).resolve()
        (self.root / "Cargo.toml").write_text(
            '[workspace]\nresolver = "3"\nmembers = ["lexicon", "arcana", "app"]\n'
            'exclude = ["lexicon/adapters/rust"]\n'
            '[workspace.dependencies]\nother = { package = "arcana", path = "arcana" }\n'
        )
        for name in ("lexicon", "arcana", "app", "lexicon/adapters/rust"):
            crate = self.root / name
            (crate / "src").mkdir(parents=True)
            (crate / "src/lib.rs").touch()
            (crate / "Cargo.toml").write_text(
                f'[package]\nname = "{crate.name}"\nversion = "0.1.0"\nedition = "2021"\n'
            )
        with (self.root / "lexicon/adapters/rust/Cargo.toml").open("a") as f:
            f.write("[workspace]\n")
        self.allowed = {"lexicon": [], "arcana": [], "app": ["lexicon"], "rust": []}

    def policy(self):
        return gate.import_policy(self.root, gate.packages(self.root), self.allowed)

    def test_known_edges_and_exclusive_areas(self):
        with (self.root / "app/Cargo.toml").open("a") as f:
            f.write('[dependencies]\nalias = { package = "lexicon", path = "../lexicon" }\n')
        policy = self.policy()
        areas = {a["id"]: a for a in policy["areas"]}
        self.assertEqual(areas["lexicon"]["exclude_paths"], ["lexicon/adapters/rust"])
        rules = {r["id"]: r for r in policy["rules"]}
        self.assertEqual(rules["app-imports"]["to_areas"], ["arcana", "rust"])
        self.assertIn("app", rules["lexicon-imports"]["to_areas"])
        self.assertEqual(rules["no-crate-cycles"]["type"], "forbid_area_cycles")

    def test_approved_name_at_another_path_is_rejected(self):
        with (self.root / "app/Cargo.toml").open("a") as f:
            f.write('[dependencies]\nlexicon = { path = "../lexicon" }\n')
        crates = gate.packages(self.root)
        app = next(crate for crate in crates if crate["name"] == "app")
        app["dependencies"][0]["path"] = str(self.root / "arcana")
        with self.assertRaisesRegex(ValueError, "app -> lexicon"):
            gate.import_policy(self.root, crates, self.allowed)

    def test_renamed_optional_target_build_and_dev_imports(self):
        manifest = self.root / "lexicon/Cargo.toml"
        original = manifest.read_text()
        for section in ("dependencies", "dev-dependencies", "build-dependencies",
                        "target.'cfg(windows)'.dependencies"):
            with self.subTest(section=section):
                manifest.write_text(original + f'[{section}]\nother.workspace = true\n')
                with self.assertRaisesRegex(ValueError, "lexicon -> arcana"):
                    self.policy()
        manifest.write_text(original + '[dependencies]\nother = { workspace = true, optional = true }\n')
        with self.assertRaisesRegex(ValueError, "lexicon -> arcana"):
            self.policy()

    def test_unknown_crate_and_cycle_fail_closed(self):
        del self.allowed["app"]
        with self.assertRaisesRegex(ValueError, "inventory"):
            self.policy()
        self.allowed["app"] = ["arcana"]
        self.allowed["arcana"] = ["app"]
        with self.assertRaises(CycleError):
            self.policy()

    def test_shared_source_target_is_rejected(self):
        with (self.root / "app/Cargo.toml").open("a") as f:
            f.write('[lib]\npath = "../arcana/src/lib.rs"\n')
        with self.assertRaisesRegex(ValueError, "outside its own crate"):
            self.policy()

    def test_arcana_can_construct_lexicon_fixtures_only_in_dev_targets(self):
        self.allowed["arcana"] = ["lexicon"]
        manifest = self.root / "arcana/Cargo.toml"
        package = manifest.read_text()
        for kind in ("dev-dependencies", "dependencies", "build-dependencies"):
            manifest.write_text(package + f'[{kind}]\nfacts = {{ package = "lexicon", path = "../lexicon" }}\n')
            if kind == "dev-dependencies":
                self.policy()
            else:
                with self.assertRaisesRegex(ValueError, "restricted to dev-dependencies"):
                    self.policy()

    def test_tool_boundaries(self):
        allowed = json.loads((gate.POLICIES / "imports.json").read_text())
        self.assertEqual(allowed["tree-sitter-blood"], [])
        for leaf in ("arcana-graph", "lexicon-rust-adapter", "warlock-cli-support"):
            self.assertEqual(allowed[leaf], [])
        self.assertEqual({name for name, deps in allowed.items() if "warlock-cli-support" in deps}, {
            "arcana", "pitlord-cli", "archivist-cli", "warlock-cli", "warlock-ui", "warlock-mcp",
        })
        self.assertEqual(allowed["arcana"], ["arcana-graph", "arcana-index", "lexicon", "warlock-cli-support"])
        self.assertEqual(allowed["lexicon"], ["tree-sitter-blood"])
        self.assertEqual(allowed["pitlord-core"], ["lexicon", "tree-sitter-blood"])
        self.assertNotIn("lexicon-cli", allowed)
        self.assertEqual(allowed["cerberus"], [])
        self.assertEqual([name for name, deps in allowed.items() if "cerberus" in deps], ["warlock-operations"])
        self.assertEqual(allowed["arcana-index"], ["lexicon"])
        self.assertEqual(allowed["warlock-ui"], ["arcana", "warlock-cli-support"])
        self.assertEqual(allowed["warlock-cli"], ["arcana", "warlock-cli-support"])
        self.assertNotIn("lexicon", allowed["warlock-operations"])
        self.assertEqual(allowed["warlock-mcp"], ["warlock-operations", "warlock-cli-support"])
        for name, targets in allowed.items():
            if name.startswith("pitlord-"):
                external = [t for t in targets if not t.startswith("pitlord-")]
                expected = (
                    ["arcana"]
                    if name == "pitlord-arcana"
                    else ["lexicon", "tree-sitter-blood"]
                    if name == "pitlord-core"
                    else ["warlock-cli-support"]
                    if name == "pitlord-cli"
                    else []
                )
                self.assertEqual(external, expected)
            if name != "warlock-operations":
                self.assertFalse(set(targets) & {"lexicon-cli", "pitlord-cli", "warlock-mcp"})

    def test_missing_graph_data_cannot_pass(self):
        report = {"areas": [{"id": key, "kind_counts": {"file": 1}} for key in self.allowed],
                  "dependencies": [{"source_area": "app", "target_area": "lexicon"}],
                  "summary": {"relationships_scanned": 100}}
        gate.verify_coverage(report, self.allowed)
        with self.assertRaisesRegex(ValueError, "Incomplete Rust graph"):
            gate.verify_coverage(dict(report, areas=[]), self.allowed)
        with self.assertRaisesRegex(ValueError, "stale import"):
            gate.verify_coverage(dict(report, dependencies=[]), self.allowed)


class Findings(unittest.TestCase):
    def test_baseline_new_and_shrinking_knots(self):
        def knot(size):
            return {"id": str(size), "detector": "dependency-knots", "scope": {"path": "demo.rs"},
                    "summary": f"{size} files form a cyclic dependency knot"}

        with redirect_stdout(io.StringIO()) as log:
            self.assertFalse(gate.report_changes([knot(3)], [knot(3)]))
            self.assertFalse(gate.report_changes([knot(3)], [knot(2)]))
            self.assertTrue(gate.report_changes([knot(3)], [knot(4)]))
            self.assertTrue(gate.report_changes([], [knot(2)]))
        self.assertEqual(log.getvalue().count("::error "), 2)

    def test_increased_impact_and_new_semantic_findings_warn(self):
        def impact(count):
            return {"id": "impact", "detector": "impact-blast-radius", "summary": "Broad exposure",
                    "scope": {"path": "lib.rs"},
                    "evidence": [{"kind": "transitive-dependents", "message": f"{count} transitive dependents"}]}

        finding = {"id": "handler", "detector": "swallowed-error", "summary": "Unhandled\n::error::",
                   "location": {"path": "lib.rs", "start_line": 19}}
        with redirect_stdout(io.StringIO()) as log:
            self.assertFalse(gate.report_changes([impact(5)], [impact(6), finding]))
        self.assertIn("(5 to 6)", log.getvalue())
        self.assertIn("::warning file=lib.rs,line=19::", log.getvalue())
        self.assertNotIn("\n::error::", log.getvalue())
