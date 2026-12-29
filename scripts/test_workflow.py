#!/usr/bin/env python3
"""Deterministic smoke checks for the Lexicon + Arcana release workflow."""

from __future__ import annotations

import hashlib
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

import check_docs
import install as bundle_installer
import workflow


def run_smoke() -> None:
    suite = unittest.defaultTestLoader.loadTestsFromTestCase(WorkflowSmokeTests)
    result = unittest.TextTestRunner(verbosity=2).run(suite)
    if not result.wasSuccessful():
        raise RuntimeError("workflow smoke checks failed")


def adapter_payload(root: Path) -> None:
    (root / "python").mkdir(parents=True, exist_ok=True)
    for path in (
        root / "go-semantic" / bundle_installer.executable_name("lexicon-go-semantic"),
        root / "csharp" / bundle_installer.executable_name("lexicon-csharp"),
        root / "typescript/dist/cli.js",
        root / "typescript/node_modules/typescript/lib/typescript.js",
    ):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(b"helper")


class WorkflowSmokeTests(unittest.TestCase):
    def test_windows_package_and_install_layout(self) -> None:
        with (
            tempfile.TemporaryDirectory(prefix="lexicon-arcana-workflow-") as temporary,
            mock.patch("platform.system", return_value="Windows"),
        ):
            root = Path(temporary)
            build = root / "build"
            (build / "bin").mkdir(parents=True)
            (build / "adapters" / "python").mkdir(parents=True)
            (build / "adapters" / "python" / "adapter.py").write_text("pass\n", encoding="utf-8")
            adapter_payload(build / "adapters")
            (build / "skills" / "lexicon-arcana").mkdir(parents=True)
            (build / "skills" / "lexicon-arcana" / "SKILL.md").write_text(
                "---\nname: lexicon-arcana\n---\n", encoding="utf-8"
            )
            for name in ("lexicon.exe", "arcana.exe", "pitlord.exe", "warlock-mcp.exe", "scribe.exe", "warlock.exe"):
                (build / "bin" / name).write_bytes(name.encode())

            release_root = workflow.package_artifacts(
                build, root / "dist", "1.2.3", platform_name="Windows", machine="AMD64"
            )
            checksum_text = (release_root / "SHA256SUMS.txt").read_bytes()
            self.assertNotIn(b"\r", checksum_text)
            archives = sorted(release_root.glob("*.zip"))
            self.assertEqual(len(archives), 4)
            for line in checksum_text.decode().splitlines():
                digest, _, name = line.partition("  ")
                self.assertEqual(digest, hashlib.sha256((release_root / name).read_bytes()).hexdigest())

            combined = release_root / "lexicon-arcana-bundle-1.2.3-windows-x86_64.zip"
            with zipfile.ZipFile(combined) as archive:
                names = archive.namelist()
                self.assertIn("bin/lexicon.exe", names)
                self.assertIn("bin/arcana.exe", names)
                self.assertIn("bin/pitlord.exe", names)
                self.assertIn("bin/warlock-mcp.exe", names)
                self.assertIn("bin/scribe.exe", names)
                self.assertIn("bin/warlock.exe", names)
                self.assertTrue(archive.getinfo("bin/scribe.exe").external_attr >> 16 & 0o111)
                self.assertIn("adapters/python/adapter.py", names)
                self.assertIn("adapters/go-semantic/lexicon-go-semantic.exe", names)
                self.assertNotIn("adapters/go/lexicon-go.exe", names)
                self.assertIn("install.py", names)
                self.assertIn("skills/lexicon-arcana/SKILL.md", names)
                self.assertNotIn("bin/grimoire.exe", names)
                self.assertFalse(any(name.startswith("native/") for name in names))
                self.assertFalse(any(name.startswith("skills/grimoire/") for name in names))

            extracted = root / "extracted"
            with zipfile.ZipFile(combined) as archive:
                archive.extractall(extracted)
            installed = root / "installed"
            skills = root / "skills"
            bundle_installer.install(extracted, installed, [], [skills])
            self.assertTrue((installed / "lexicon.exe").is_file())
            self.assertTrue((installed / "arcana.exe").is_file())
            self.assertTrue((installed / "pitlord.exe").is_file())
            self.assertTrue((installed / "warlock-mcp.exe").is_file())
            self.assertTrue((installed / "warlock.exe").is_file())
            self.assertEqual((installed / "scribe.exe").read_bytes(), b"scribe.exe")
            self.assertTrue((installed / "adapters" / "python" / "adapter.py").is_file())
            self.assertTrue(
                (installed / "adapters" / "go-semantic" / "lexicon-go-semantic.exe").is_file()
            )
            self.assertTrue((skills / "lexicon-arcana" / "SKILL.md").is_file())
            self.assertTrue((installed / "man" / "man1" / "lexicon.1").is_file())
            self.assertFalse((installed / "grimoire.exe").exists())

            workflow.install(build, root / "full", skill_roots=[])
            self.assertTrue((root / "full" / "scribe.exe").is_file())
            (build / "bin" / "scribe.exe").unlink()
            workflow.install(build, root / "legacy", skill_roots=[])
            self.assertTrue((root / "legacy" / "warlock-mcp.exe").is_file())
            self.assertFalse((root / "legacy" / "scribe.exe").exists())

            subset = root / "lexicon-only"
            subset_skills = root / "subset-skills"
            workflow.install(build, subset, ("lexicon",), [subset_skills])
            self.assertTrue((subset / "lexicon.exe").is_file())
            self.assertFalse((subset / "arcana.exe").exists())
            self.assertFalse((subset_skills / "lexicon-arcana" / "SKILL.md").exists())

    def test_lexicon_adapter_packaging_builds_semantic_helper_runtime_payload(self) -> None:
        def fake_copytree(_source: Path, destination: Path, **_kwargs: object) -> None:
            (destination / "go-semantic").mkdir(parents=True)
            (destination / "go-semantic" / "source.go").write_text("package main\n", encoding="utf-8")

        with tempfile.TemporaryDirectory(prefix="lexicon-adapter-cutover-") as temporary, \
                mock.patch.object(workflow.shutil, "copytree", side_effect=fake_copytree), \
                mock.patch.object(workflow, "run") as run, \
                mock.patch.object(workflow, "verify_go_semantic_helper") as verify_helper, \
                mock.patch.object(workflow, "build_csharp"), \
                mock.patch.object(workflow, "copy_file") as copy_file:
            output = Path(temporary) / "build"
            workflow.package_lexicon_adapters(
                output,
                "cargo",
                2,
                {},
            )

            adapter_root = workflow.ROOT / "lexicon" / "adapters"
            working_directories = [call.args[1] for call in run.call_args_list]
            self.assertIn(adapter_root / "go-semantic", working_directories)
            for retired in ("go", "c-family", "gdscript", "java", "kotlin", "lotusscript", "generic"):
                self.assertNotIn(adapter_root / retired, working_directories)
            self.assertFalse((output / "adapters" / "go").exists())
            self.assertFalse((output / "adapters" / "go-semantic" / "source.go").exists())
            self.assertTrue((output / "adapters" / "go-semantic").is_dir())
            copy_file.assert_any_call(
                adapter_root / "go-semantic" / "VERSION",
                output / "adapters" / "go-semantic" / "VERSION",
            )
            verify_helper.assert_called_once_with(
                output / "adapters" / "go-semantic" / workflow.executable_name("lexicon-go-semantic")
            )

    def test_go_semantic_helper_version_verifier(self) -> None:
        helper = Path("lexicon-go-semantic.exe")
        expected = f"lexicon-go-semantic {workflow.go_semantic_helper_version()}"
        with mock.patch.object(
            workflow.subprocess,
            "run",
            return_value=mock.Mock(returncode=0, stdout=expected + "\n", stderr=""),
        ) as run:
            workflow.verify_go_semantic_helper(helper)
            run.assert_called_once_with(
                [helper, "--version"],
                cwd=helper.parent,
                check=True,
                capture_output=True,
                text=True,
            )

        with mock.patch.object(
            workflow.subprocess,
            "run",
            return_value=mock.Mock(returncode=0, stdout="lexicon-go-semantic stale\n", stderr=""),
        ):
            with self.assertRaisesRegex(RuntimeError, "reported .* expected"):
                workflow.verify_go_semantic_helper(helper)

    def test_build_fixture_does_not_initialize_live_state(self) -> None:
        overrides = {"LEXICON_STATE_DIR": "live-lexicon", "ARCANA_STATE_DIR": "live-arcana"}
        with mock.patch.dict(os.environ, overrides), mock.patch.object(
            workflow.subprocess, "run", side_effect=FileNotFoundError("fixture command")
        ) as run:
            with self.assertRaisesRegex(FileNotFoundError, "fixture command"):
                workflow.verify_lexicon_snapshot_sync(Path("build"))
            self.assertFalse(overrides.keys() & run.call_args.kwargs["env"].keys())
            for key, value in overrides.items():
                self.assertEqual(os.environ[key], value)

    def test_build_defaults_to_surviving_components(self) -> None:
        with tempfile.TemporaryDirectory(prefix="lexicon-arcana-build-") as temporary, \
                mock.patch.object(workflow, "copy_file"), \
                mock.patch.object(workflow, "run") as run, \
                mock.patch.object(workflow, "cargo_command", return_value="cargo"), \
                mock.patch.object(workflow, "package_lexicon_adapters") as adapters, \
                mock.patch.object(workflow, "verify_arcana_protocol") as protocol, \
                mock.patch.object(workflow, "verify_lexicon_snapshot_sync") as sync, \
                mock.patch.object(workflow, "verify_versions") as versions:
            workflow.build("benchmark-test", Path(temporary) / "build")

        adapters.assert_called_once()
        protocol.assert_called_once()
        sync.assert_called_once_with(protocol.call_args.args[0])
        versions.assert_called_once_with(mock.ANY, "benchmark-test", ["lexicon", "arcana", "pitlord", "warlock-mcp", "scribe", "warlock"])
        commands = [call.args[0] for call in run.call_args_list]
        joined = [" ".join(str(part) for part in command) for command in commands]
        self.assertTrue(any("lexicon-cli" in command and "cargo" in command for command in joined))
        self.assertTrue(any("archivist-cli" in command for command in joined))
        self.assertFalse(any("./cmd/lexicon" in command for command in commands))
        self.assertFalse(any("./cmd/grimoire" in command for command in commands))
        self.assertFalse(any(workflow.executable_name("grimoire") in command for command in commands))

    def test_component_tests_are_cpu_bounded_by_default(self) -> None:
        calls: list[tuple[list[str], Path, dict[str, str] | None]] = []

        def record(command: list[str], cwd: Path, env: dict[str, str] | None = None) -> None:
            calls.append((list(command), cwd, env))

        with mock.patch.object(workflow, "cargo_command", return_value="cargo"), \
                mock.patch.object(workflow, "pitlord_command", return_value="pitlord"), \
                mock.patch.object(workflow.shutil, "which", return_value="npm"), \
                mock.patch.object(workflow, "run", side_effect=record):
            workflow.test()

        self.assertEqual(len(calls), 12)
        self.assertEqual(calls[0][0], ["pitlord", "validate", "--policy", "tools/pitlord/policy.json"])
        self.assertEqual(calls[2][0], [str(workflow.sys.executable), "scripts/check_docs.py"])
        self.assertEqual(calls[3][1], workflow.ROOT / "lexicon" / "adapters" / "go-semantic")
        self.assertEqual(calls[4][0], [str(workflow.sys.executable), "lexicon/adapters/csharp/tests/test_adapter.py"])
        typescript = workflow.ROOT / "lexicon" / "adapters" / "typescript"
        self.assertEqual(calls[5][:2], (["npm", "ci", "--silent"], typescript))
        self.assertEqual(calls[6][:2], (["npm", "test", "--silent"], typescript))
        self.assertIn("lexicon/Cargo.toml", " ".join(calls[7][0]).replace("\\", "/"))
        self.assertIn("lexicon-cli/Cargo.toml", " ".join(calls[8][0]).replace("\\", "/"))
        self.assertIn("arcana/Cargo.toml", " ".join(calls[9][0]).replace("\\", "/"))
        self.assertIn("lexicon/adapters/rust/Cargo.toml", " ".join(calls[10][0]).replace("\\", "/"))
        self.assertIn("pitlord-cli", " ".join(calls[11][0]))
        self.assertIn("warlock-cli-support", calls[11][0])
        with mock.patch.object(workflow, "cargo_command", return_value="cargo"), \
                mock.patch.object(workflow, "pitlord_command", side_effect=AssertionError), \
                mock.patch.object(workflow.shutil, "which", return_value="npm"), \
                mock.patch.object(workflow, "run") as run:
            self.assertEqual(workflow.main(["test", "--components-only"]), 0)
            self.assertEqual([call.args[0] for call in run.call_args_list], [cmd for cmd, _, _ in calls[3:]])
        for _, _, environment in calls:
            self.assertEqual(environment["GOMAXPROCS"], "1")
            self.assertEqual(environment["CARGO_BUILD_JOBS"], "1")
            self.assertEqual(environment["RUST_TEST_THREADS"], "1")

    def test_arcana_protocol_verification_rejects_incomplete_capabilities(self) -> None:
        responses = [
            mock.Mock(returncode=0, stdout="", stderr=""),
            mock.Mock(
                returncode=0,
                stdout='{"ok":true,"result":{"protocol":"arcana.query.v1","version":1,"operations":["stats"]}}\n',
                stderr="",
            ),
        ]
        with tempfile.TemporaryDirectory(prefix="arcana-protocol-") as temporary:
            build = Path(temporary)
            (build / "bin").mkdir(parents=True)
            (build / "bin" / workflow.executable_name("arcana")).write_bytes(b"arcana")
            with mock.patch.object(workflow.subprocess, "run", side_effect=responses):
                with self.assertRaisesRegex(RuntimeError, "missing required operations"):
                    workflow.verify_arcana_protocol(build)

    def test_release_jobs_default_and_override(self) -> None:
        selected = workflow.parse_args(["build", "--component", "lexicon", "--component", "arcana"])
        self.assertEqual(selected.components, ["lexicon", "arcana"])
        default = workflow.parse_args(["release", "--version", "1.2.3"])
        self.assertEqual(default.jobs, 1)
        overridden = workflow.parse_args(["release", "--version", "1.2.3", "--jobs", "3"])
        self.assertEqual(overridden.jobs, 3)
        with self.assertRaises(ValueError):
            workflow.validate_jobs(0)
        with self.assertRaises(ValueError):
            workflow.resolve_install_components(("grimoire",))
        skipped = workflow.parse_args([
            "install", "--bin-dir", "bin", "--skip-skills"
        ])
        self.assertTrue(skipped.skip_skills)

    def test_version_validation_rejects_path_values(self) -> None:
        with self.assertRaises(ValueError):
            workflow.validate_version("../outside")

    def test_install_rolls_back_late_replacement_failure(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            source = root / "package"
            (source / "bin").mkdir(parents=True)
            out = root / "bin"
            out.mkdir()
            selected = ["lexicon", "arcana", "pitlord"]
            adapter_payload(source / "adapters")
            first, added, locked = [out / bundle_installer.executable_name(name) for name in selected]
            for dst in (first, added, locked):
                (source / "bin" / dst.name).write_bytes(b"new")
            first.write_bytes(b"old")
            locked.write_bytes(b"old")
            replace = Path.replace


            def fail_late(staged, target):
                if target.name == locked.name:
                    raise PermissionError("in use")
                return replace(staged, target)


            with mock.patch.object(Path, "replace", fail_late), self.assertRaises(PermissionError):
                bundle_installer.install(source, out, selected, skill_roots=[])
            self.assertEqual(first.read_bytes(), b"old")
            self.assertEqual(locked.read_bytes(), b"old")
            self.assertEqual(set(out.iterdir()), {first, locked})

            adapters = out / "adapters"
            adapters.mkdir()
            (source / "adapters" / "python").chmod(0o555)
            with mock.patch.object(Path, "rename", side_effect=PermissionError("busy")), self.assertRaises(PermissionError):
                bundle_installer.install(source, out, selected, skill_roots=[])
            self.assertEqual(first.read_bytes(), b"old")
            self.assertEqual(locked.read_bytes(), b"old")
            self.assertEqual(set(out.iterdir()), {first, locked, adapters})
            self.assertEqual(list(adapters.iterdir()), [])

    def test_install_excludes_other_publishers_and_preserves_recovery_copy(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw).resolve()
            (root / "bin").mkdir()
            out = root / "out"
            out.mkdir()
            selected = ["arcana", "pitlord"]
            first, second = [out / bundle_installer.executable_name(name) for name in selected]
            for dst in (first, second):
                (root / "bin" / dst.name).write_bytes(b"new")
                dst.write_bytes(b"old")
            replace = Path.replace

            def overlap(staged, target):
                if target == second:
                    with self.assertRaisesRegex(OSError, "install lock"):
                        bundle_installer.install(root, out, ["arcana"])
                    raise PermissionError("publication blocked")
                if staged.name == "previous":
                    raise PermissionError("restore blocked")
                return replace(staged, target)

            with mock.patch.object(Path, "replace", overlap), self.assertRaisesRegex(
                OSError, "publication blocked.*restore blocked.*recovery copy"
            ):
                bundle_installer.install(root, out, selected)
            backup, = out.glob("*/previous")
            self.assertEqual(backup.read_bytes(), b"old")
            bundle_installer.install(root, out, selected)
            self.assertEqual(second.read_bytes(), b"new")

    def test_install_preflights_sources_and_preserves_destinations(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            repo = root / "repo"
            (repo / "build/bin").mkdir(parents=True)
            (repo / "Cargo.toml").touch()
            name = bundle_installer.executable_name("lexicon")
            (repo / "build/bin" / name).write_bytes(b"new")
            (repo / "build/bin" / bundle_installer.executable_name("arcana")).touch()
            adapters = repo / "build/adapters"
            out = root / "out"
            out.mkdir()
            command = out / name
            command.write_bytes(b"old")
            custom = root / "custom"
            custom.mkdir()
            (custom / "unrelated").write_bytes(b"keep")

            def install(target: Path) -> None:
                bundle_installer.install(repo, out, ["lexicon"], adapters_dir=target)

            adapter_payload(adapters)
            with self.assertRaisesRegex(ValueError, "next build"):
                bundle_installer.install(repo, repo / "build/tools", ["arcana"])
            for target in [
                out, root, command, adapters, adapters / "sub", repo / "build/custom", repo / "lexicon/adapters", custom,
            ]:
                with self.subTest(target=target), self.assertRaises(ValueError):
                    install(target)
                self.assertEqual(command.read_bytes(), b"old")
                self.assertEqual((custom / "unrelated").read_bytes(), b"keep")

            with self.assertRaisesRegex(FileNotFoundError, "SKILL"):
                bundle_installer.install(repo, out, [], [root / "skills"])
            for missing in (adapters / "typescript/dist/cli.js",
                            adapters / "go-semantic" / bundle_installer.executable_name("lexicon-go-semantic")):
                missing.unlink()
                with self.assertRaisesRegex(FileNotFoundError, "workflow.py build"):
                    install(out / "adapters")
                adapter_payload(adapters)
            self.assertFalse((out / "adapters").exists())
            if os.name == "posix":
                # Simulate a noexec mount even on hosts that support execution.
                with mock.patch("os.access", return_value=False), self.assertRaisesRegex(ValueError, "cannot execute"):
                    install(out / "adapters")
            self.assertFalse((out / "adapters").exists())
            self.assertEqual(command.read_bytes(), b"old")
            install(out / "adapters")
            install(out / "adapters")
            self.assertEqual(command.read_bytes(), b"new")
            if os.name == "posix":
                self.assertTrue(os.access(command, os.X_OK))
                for helper in ["go-semantic/lexicon-go-semantic", "csharp/lexicon-csharp"]:
                    path = out / "adapters" / helper
                    self.assertTrue(os.access(path, os.X_OK))
                    path.chmod(0o644)
                    with self.assertRaisesRegex(ValueError, "not executable"):
                        install(out / "adapters")
                    path.chmod(0o755)

    def test_installer_preserves_a_linked_standalone_command(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            name = bundle_installer.executable_name("arcana")
            (root / "bin").mkdir()
            (root / "bin" / name).write_bytes(b"new")
            standalone = root / "standalone"
            standalone.write_bytes(b"old")
            link = root / name
            try:
                link.symlink_to(standalone)
            except OSError as error:
                self.skipTest(str(error))
            with self.assertRaisesRegex(ValueError, "link"):
                bundle_installer.install(root, root, ["arcana"])
            self.assertTrue(link.is_symlink())
            self.assertEqual(standalone.read_bytes(), b"old")

    def test_installer_supports_workspace_checkout_and_custom_adapters_dir(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            repo = root / "repo"
            scripts_dir = repo / "scripts"
            scripts_dir.mkdir(parents=True)
            (repo / "bin").mkdir()
            (repo / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            (repo / "man").mkdir()
            (repo / "man/arcana.1").write_bytes(b"manual")
            (repo / "build/share/man/man1").mkdir(parents=True)
            (repo / "build/share/man/man1/arcana.1").write_bytes(b"unrelated build")
            release = repo / "target" / "release"
            release.mkdir(parents=True)
            for name in ("lexicon", "arcana", "pitlord"):
                (release / bundle_installer.executable_name(name)).write_bytes(b"bin")
            adapter_payload(repo / "build" / "adapters")
            skill = repo / "skills" / "lexicon-arcana" / "SKILL.md"
            skill.parent.mkdir(parents=True)
            skill.write_text("# skill\n", encoding="utf-8")

            bin_dir = root / "bin"
            adapters_dir = root / "share" / "warlock" / "adapters"
            skills_dir = root / "skills"
            bundle_installer.install(
                scripts_dir,
                bin_dir,
                [],
                [skills_dir],
                adapters_dir=adapters_dir,
                man_dir=root / "manuals",
            )
            self.assertEqual((root / "manuals/arcana.1").read_bytes(), b"manual")
            self.assertTrue((bin_dir / bundle_installer.executable_name("lexicon")).is_file())
            self.assertTrue((bin_dir / bundle_installer.executable_name("arcana")).is_file())
            self.assertTrue((bin_dir / bundle_installer.executable_name("pitlord")).is_file())
            self.assertTrue((adapters_dir / "typescript/dist/cli.js").is_file())
            self.assertFalse((bin_dir / "adapters").exists())
            self.assertTrue((skills_dir / "lexicon-arcana" / "SKILL.md").is_file())
            self.assertEqual(bundle_installer.default_bin_dir().name, "bin")

    def test_manual_requires_exact_section_headings(self) -> None:
        with tempfile.TemporaryDirectory() as raw, mock.patch.object(check_docs, "ROOT", Path(raw)), \
                mock.patch.object(check_docs, "REQUIRED_DOCUMENTS", ()), \
                mock.patch.object(check_docs, "REQUIRED_MAN_PAGES", ("test.1",)):
            page = Path(raw) / "test.1"
            page.write_text(".TH TEST 1\n.SH NAMES\n.SH SYNOPSIS\n.SH DESCRIPTION\n.SH SEE ALSO\n", encoding="utf-8")
            self.assertEqual(check_docs.validate_required_documents(), ["test.1: missing required section .SH NAME"])

    def test_component_build_and_workflow_install_include_manual(self) -> None:
        with (
            tempfile.TemporaryDirectory() as raw,
            mock.patch("platform.system", return_value="Linux"),
            mock.patch.object(workflow, "ROOT", Path(raw)),
            mock.patch.object(workflow, "LEGAL_FILES", ()),
            mock.patch.object(workflow, "cargo_command", return_value="cargo"),
            mock.patch.object(workflow, "run"),
            mock.patch.object(workflow, "verify_versions"),
        ):
            root = Path(raw)
            (root / "target/release").mkdir(parents=True)
            (root / "target/release/pitlord").write_bytes(b"bin")
            (root / "man").mkdir()
            (root / "man/pitlord.1").write_bytes(b"manual")
            build = workflow.build("dev", root / "custom-build", components=["pitlord"])
            self.assertEqual((build / "share/man/man1/pitlord.1").read_bytes(), b"manual")
            args = ["install", "--source", str(build), "--component", "pitlord", "--bin-dir", str(root / "bin")]
            self.assertEqual(workflow.main(args), 0)
            self.assertEqual((root / "share/man/man1/pitlord.1").read_bytes(), b"manual")
            custom = root / "manuals"
            self.assertEqual(workflow.main([*args, "--man-dir", str(custom), "--skip-man"]), 0)
            self.assertFalse(custom.exists())
            self.assertEqual(workflow.main([*args, "--man-dir", str(custom)]), 0)
            self.assertEqual((custom / "pitlord.1").read_bytes(), b"manual")

    def test_existing_build_falls_back_to_checkout_manual(self) -> None:
        with tempfile.TemporaryDirectory() as raw, mock.patch("platform.system", return_value="Linux"):
            root = Path(raw)
            (root / "Cargo.toml").touch()
            (root / "build/bin").mkdir(parents=True)
            (root / "build/bin/arcana").write_bytes(b"bin")
            (root / "man").mkdir()
            (root / "man/arcana.1").write_bytes(b"manual")
            bundle_installer.install(root / "build", root / "tools", ["arcana"])
            self.assertEqual((root / "tools/man/man1/arcana.1").read_bytes(), b"manual")

    def test_custom_bin_preserves_existing_man_executable(self) -> None:
        with tempfile.TemporaryDirectory() as raw, mock.patch("platform.system", return_value="Linux"):
            root = Path(raw)
            (root / "bin").mkdir()
            (root / "bin/arcana").write_bytes(b"arcana")
            (root / "share/man/man1").mkdir(parents=True)
            (root / "share/man/man1/arcana.1").write_bytes(b"manual")
            tools = root / "tools"
            tools.mkdir()
            (tools / "man").write_bytes(b"existing command")
            (tools / "man").chmod(0o755)
            bundle_installer.install(root, tools, ["arcana"])
            self.assertEqual((tools / "man").read_bytes(), b"existing command")
            self.assertEqual((tools / "arcana").read_bytes(), b"arcana")
            self.assertEqual((tools / "share/man/man1/arcana.1").read_bytes(), b"manual")

    def test_checkout_prefers_manual_staged_with_binary(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            (root / "Cargo.toml").touch()
            (root / "build/bin").mkdir(parents=True)
            (root / "build/bin" / bundle_installer.executable_name("arcana")).touch()
            (root / "build/share/man/man1").mkdir(parents=True)
            (root / "build/share/man/man1/arcana.1").write_bytes(b"built")
            (root / "man").mkdir()
            (root / "man/arcana.1").write_bytes(b"edited later")
            bundle_installer.install(root / "scripts", root / "out", ["arcana"], man_dir=root / "manuals")
            self.assertEqual((root / "manuals/arcana.1").read_bytes(), b"built")

    def test_conventional_binary_directories_share_manual_prefix(self) -> None:
        prefix = Path("/usr/local")
        for name in ("bin", "sbin"):
            self.assertEqual(bundle_installer.default_man_dir(prefix / name), prefix / "share/man/man1")

    @unittest.skipUnless(sys.platform.startswith("linux") and shutil.which("man"), "requires Linux man")
    def test_man_finds_and_renders_installed_manual_from_path(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            (root / "Cargo.toml").touch()
            (root / "build/bin").mkdir(parents=True)
            (root / "build/bin/arcana").touch()
            (root / "man").mkdir()
            shutil.copyfile(workflow.ROOT / "man/arcana.1", root / "man/arcana.1")
            competing = root / "custom/share/man/man1/arcana.1"
            competing.parent.mkdir(parents=True)
            competing.write_bytes(b"old manual")
            for directory in ("standard/bin", "custom/tools"):
                bin_dir = root / directory
                workflow.install(root, bin_dir, ["arcana"])
                env = dict(os.environ, PATH=f"{bin_dir}:{os.environ['PATH']}", MANPAGER="cat", LC_ALL="C")
                env.pop("MANPATH", None)
                page = subprocess.check_output(["man", "-w", "arcana"], env=env, text=True)
                self.assertEqual(Path(page.strip()), bundle_installer.default_man_dir(bin_dir) / "arcana.1")
                self.assertIn(b"repository graph engine", subprocess.check_output(["man", "arcana"], env=env))
            self.assertEqual(competing.read_bytes(), b"old manual")

    @unittest.skipUnless(sys.platform.startswith("linux") and shutil.which("man"), "requires Linux man")
    def test_direct_lookup_preserves_linked_manual(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            (root / "bin").mkdir()
            (root / "bin/arcana").touch()
            (root / "share/man/man1").mkdir(parents=True)
            shutil.copyfile(workflow.ROOT / "man/arcana.1", root / "share/man/man1/arcana.1")
            old = root / "older/man1/arcana.1"
            old.parent.mkdir(parents=True)
            old.write_bytes(b"old manual")
            tools = root / "custom/tools"
            tools.mkdir(parents=True)
            (tools / "man").symlink_to(old.parent.parent, target_is_directory=True)
            with mock.patch("builtins.print") as output:
                bundle_installer.install(root, tools, ["arcana"])
            lines = [call.args[0] for call in output.call_args_list]
            self.assertTrue(any("man may prefer older pages" in line for line in lines))
            prefix = "read directly with "
            command = shlex.split(next(line.removeprefix(prefix) for line in lines if line.startswith(prefix)))
            self.assertEqual(command, ["man", "-M", str(tools / "share/man"), "arcana"])
            env = dict(os.environ, PATH=f"{tools}:{os.environ['PATH']}", LC_ALL="C", MANPAGER="cat")
            self.assertIn(b"repository graph engine", subprocess.check_output(command, env=env))
            self.assertTrue((tools / "man").is_symlink())
            self.assertEqual(old.read_bytes(), b"old manual")

    def test_installer_publishes_component_man_pages_into_man_dir(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            (root / "bin").mkdir()
            (root / "share" / "man" / "man1").mkdir(parents=True)
            selected = ["arcana", "pitlord"]
            for name in (*selected, "lexicon"):
                (root / "bin" / bundle_installer.executable_name(name)).write_bytes(name.encode())
                (root / "share" / "man" / "man1" / f"{name}.1").write_text(
                    f'.TH {name.upper()} 1 "Warlock Toolchain" "Warlock Toolchain" "User Commands"\n',
                    encoding="utf-8",
                )
            man_dir = root / "man-out"
            bundle_installer.install(root, root / "out", selected, skill_roots=[], man_dir=man_dir)
            self.assertTrue((man_dir / "arcana.1").is_file())
            self.assertTrue((man_dir / "pitlord.1").is_file())
            # Unselected components do not get their man page installed.
            self.assertFalse((man_dir / "lexicon.1").exists())

    def test_installer_skip_man_and_platform_gating(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            (root / "bin").mkdir()
            (root / "share" / "man" / "man1").mkdir(parents=True)
            (root / "bin" / bundle_installer.executable_name("arcana")).write_bytes(b"arcana")
            (root / "share" / "man" / "man1" / "arcana.1").write_text(
                '.TH ARCANA 1 "Warlock Toolchain" "Warlock Toolchain" "User Commands"\n',
                encoding="utf-8",
            )
            man_dir = root / "man-out"
            out = root / "out"
            bundle_installer.install(root, out, ["arcana"], skill_roots=[], man_dir=man_dir, skip_man=True)
            self.assertFalse(man_dir.exists())
            # Default install publishes pages on all platforms including Windows; --skip-man opts out.
            with mock.patch("platform.system", return_value="Windows"):
                (root / "bin" / "arcana.exe").write_bytes(b"arcana")
                win_out = root / "win-out"
                bundle_installer.install(root, win_out, ["arcana"], skill_roots=[], skip_man=True)
                self.assertFalse((win_out / "man").exists())
                bundle_installer.install(root, win_out, ["arcana"], skill_roots=[])
                self.assertTrue((win_out / "man" / "man1" / "arcana.1").is_file())
            bundle_installer.install(root, out, ["arcana"], skill_roots=[], man_dir=man_dir)
            self.assertTrue((man_dir / "arcana.1").is_file())


if __name__ == "__main__":
    run_smoke()
