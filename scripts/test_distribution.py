#!/usr/bin/env python3
"""Tests for scripts/sync_distribution.py and the root install.sh/install.ps1
one-command installers (live local HTTP server, synthetic bundle)."""

from __future__ import annotations

import contextlib
import functools
import hashlib
import http.server
import io
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sync_distribution as sd  # noqa: E402
import open_sync_pr as osp  # noqa: E402
import submit_hermes_catalog as catalog  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parent.parent
VERSION = "0.9.0-rc1"
DIGESTS = {
    "darwin-aarch64": "a" * 64,
    "darwin-x86_64": "b" * 64,
    "linux-x86_64": "c" * 64,
    "windows-x86_64": "d" * 64,
}
INSTALL_STUB = (
    "import json, os, sys\n"
    "path = os.environ.get('WARLOCK_INSTALL_MARKER')\n"
    "if path:\n"
    "    with open(path, 'w', encoding='utf-8') as fh:\n"
    "        json.dump({'argv': sys.argv[1:]}, fh)\n"
)


def checksums_text(digests: dict[str, str], version: str = VERSION) -> str:
    return "".join(
        f"{digest}  {sd.bundle_name(version, target)}\n"
        for target, digest in digests.items()
    )


def write_sums(directory: Path, digests: dict[str, str]) -> Path:
    path = directory / "SHA256SUMS.txt"
    path.write_text(checksums_text(digests), encoding="utf-8")
    return path


class ChecksumTests(unittest.TestCase):
    def test_parse_checksums_all_targets(self):
        with tempfile.TemporaryDirectory() as tmp:
            sums = write_sums(Path(tmp), DIGESTS)
            self.assertEqual(sd.parse_checksums(sums), DIGESTS)

    def test_missing_target_fails_closed(self):
        digests = {k: v for k, v in DIGESTS.items() if k != "darwin-aarch64"}
        with tempfile.TemporaryDirectory() as tmp:
            sums = write_sums(Path(tmp), digests)
            with self.assertRaises(ValueError):
                sd.parse_checksums(sums)

    def test_malformed_digest_fails_closed(self):
        digests = dict(DIGESTS, **{"linux-x86_64": "not-a-digest"})
        with tempfile.TemporaryDirectory() as tmp:
            sums = write_sums(Path(tmp), digests)
            with self.assertRaises(ValueError):
                sd.parse_checksums(sums)

    def test_version_mismatch_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            sums = write_sums(Path(tmp), DIGESTS)
            parsed = sd.parse_checksums(sums, expected_version=VERSION)
            self.assertEqual(parsed, DIGESTS)
            path = Path(tmp) / "SHA256SUMS.txt"
            path.write_text(
                checksums_text(DIGESTS, version="0.5.0"), encoding="utf-8"
            )
            with self.assertRaises(ValueError):
                sd.parse_checksums(path, expected_version=VERSION)


class ManifestTests(unittest.TestCase):
    def test_homebrew_renders_urls_and_digests(self):
        text = sd.render_homebrew(VERSION, DIGESTS, sd.DEFAULT_REPO)
        self.assertIn("class WarlockToolchain < Formula", text)
        self.assertIn(f'version "{VERSION}"', text)
        for target in ("darwin-aarch64", "darwin-x86_64", "linux-x86_64"):
            self.assertIn(DIGESTS[target], text)
            self.assertIn(sd.bundle_url(sd.DEFAULT_REPO, VERSION, target), text)
        for tool in sd.TOOLS:
            self.assertIn(f'libexec/"bin/{tool}"', text)
        self.assertIn('libexec.install "bin", "adapters"', text)

    def test_scoop_renders_valid_json(self):
        manifest = json.loads(sd.render_scoop(VERSION, DIGESTS, sd.DEFAULT_REPO))
        self.assertEqual(manifest["version"], VERSION)
        self.assertEqual(manifest["license"], "Apache-2.0")
        arch = manifest["architecture"]["64bit"]
        self.assertEqual(arch["hash"], DIGESTS["windows-x86_64"])
        self.assertEqual(
            arch["url"],
            sd.bundle_url(sd.DEFAULT_REPO, VERSION, "windows-x86_64"),
        )
        self.assertEqual(
            manifest["bin"], [f"bin/{tool}.exe" for tool in sd.TOOLS]
        )
        self.assertIn("checkver", manifest)
        self.assertIn("autoupdate", manifest)

    def test_winget_renders_portable_manifest(self):
        text = sd.render_winget(VERSION, DIGESTS, sd.DEFAULT_REPO)
        self.assertIn("PackageIdentifier: Lokee86.WarlockToolchain", text)
        self.assertIn("PackageLocale: en-US", text)
        self.assertIn('ShortDescription: "Repository analysis, review and documentation', text)
        try:
            import yaml  # type: ignore
        except ImportError:
            yaml = None
        if yaml is not None:
            parsed = yaml.safe_load(text.split("\n", 1)[1])
            self.assertEqual(parsed["ManifestType"], "singleton")
            self.assertEqual(parsed["ManifestVersion"], "1.6.0")
            self.assertEqual(
                parsed["PackageVersion"], VERSION
            )
        self.assertIn(f"PackageVersion: {VERSION}", text)
        self.assertIn("InstallerType: zip", text)
        self.assertIn("NestedInstallerType: portable", text)
        self.assertIn(
            f"InstallerSha256: {DIGESTS['windows-x86_64'].upper()}", text
        )
        self.assertIn("ManifestType: singleton", text)
        self.assertIn("ManifestVersion: 1.6.0", text)
        for tool in sd.TOOLS:
            self.assertIn(f"RelativeFilePath: bin/{tool}.exe", text)

    def test_committed_manifests_match_renderer(self):
        packaging = REPO_ROOT / "packaging"
        scoop = json.loads(
            (packaging / "scoop/warlock-toolchain.json").read_text(
                encoding="utf-8"
            )
        )
        brew = (packaging / "homebrew/warlock-toolchain.rb").read_text(
            encoding="utf-8"
        )
        winget = (packaging / "winget/Lokee86.WarlockToolchain.yaml").read_text(
            encoding="utf-8"
        )
        version = scoop["version"]
        ci = json.loads((packaging / "hermes/release.json").read_text(encoding="utf-8"))
        for name in ("integrations/hermes/launch.py", "tests/test_hermes_warlock.py"):
            self.assertEqual(sd.read_hermes_pin(REPO_ROOT / name)[0], ci["version"], name)
        self.assertEqual(set(ci["sha256"]), set(sd.REQUIRED_TARGETS))
        for value in ci["sha256"].values():
            self.assertRegex(value, sd.DIGEST_RE)
        brew_version = re.search(r'^  version "(.+)"$', brew, re.M)
        self.assertIsNotNone(brew_version, "Homebrew formula missing version")
        self.assertEqual(brew_version.group(1), version)
        winget_version = re.search(r"^PackageVersion: (.+)$", winget, re.M)
        self.assertIsNotNone(winget_version, "winget manifest missing PackageVersion")
        self.assertEqual(winget_version.group(1).strip(), version)

        digests: dict[str, str] = {}
        for target, sha in re.findall(
            r'bundle-[^"]*-(darwin-aarch64|darwin-x86_64|linux-x86_64)\.zip"\s*\n'
            r'\s*sha256 "([0-9a-fA-F]{64})"',
            brew,
        ):
            digests[target] = sha
        self.assertEqual(
            sorted(digests), sorted(sd.REQUIRED_TARGETS[:3]),
            "Homebrew formula must carry a sha256 per darwin/linux target",
        )
        scoop_windows = scoop["architecture"]["64bit"]["hash"]
        winget_pair = re.search(
            r"InstallerUrl: .*windows-x86_64\.zip\s*\n"
            r"\s*InstallerSha256: ([0-9a-fA-F]{64})",
            winget,
        )
        self.assertIsNotNone(
            winget_pair, "winget manifest missing windows-x86_64 installer"
        )
        self.assertEqual(winget_pair.group(1).lower(), scoop_windows.lower())
        digests["windows-x86_64"] = scoop_windows
        self.assertEqual(sorted(digests), sorted(sd.REQUIRED_TARGETS))
        if ci["version"] == version:
            self.assertEqual(ci["sha256"], digests)
        for target, sha in digests.items():
            self.assertTrue(
                sd.DIGEST_RE.match(sha), f"{target} digest is not 64-hex: {sha!r}"
            )

        for relative, expected in sd.manifests(version, digests, sd.DEFAULT_REPO).items():
            self.assertEqual((packaging / relative).read_text(encoding="utf-8"), expected, relative)

    def test_release_before_unified_cli_has_no_missing_executables(self):
        for version in ("0.7.1", "0.7.2"):
            entries = sd.manifests(version, DIGESTS, sd.DEFAULT_REPO)
            self.assertNotIn('bin/"warlock"', entries["homebrew/warlock-toolchain.rb"])
            self.assertNotIn("bin/warlock.exe", entries["scoop/warlock-toolchain.json"])
            self.assertNotIn("bin/warlock.exe", entries["winget/Lokee86.WarlockToolchain.yaml"])
            self.assertIn("bin/warlock-mcp.exe", entries["winget/Lokee86.WarlockToolchain.yaml"])
        self.assertNotIn("cerberus", sd.bundle_tools("0.7.1"))
        self.assertNotIn("cerberus", sd.bundle_tools("0.7.2"))
        self.assertNotIn("cerberus", sd.bundle_tools("0.8.0"))
        self.assertNotIn("warlock", sd.bundle_tools("0.7.2"))

    def test_release_layouts_exclude_optional_frontends(self):
        historical_tools = {"lexicon", "arcana", "pitlord", "scribe", "warlock-mcp"}
        for version, expected in (
            ("0.7.2", historical_tools),
            ("0.7.3", historical_tools),
            ("0.8.0", {"arcana", "pitlord", "scribe", "warlock-mcp"}),
        ):
            with self.subTest(version=version):
                self.assertEqual(set(sd.bundle_tools(version)), expected)
                entries = sd.manifests(version, DIGESTS, sd.DEFAULT_REPO)
                brew = entries["homebrew/warlock-toolchain.rb"]
                scoop = json.loads(entries["scoop/warlock-toolchain.json"])
                winget = entries["winget/Lokee86.WarlockToolchain.yaml"]
                for tool in expected:
                    self.assertIn(f'libexec/"bin/{tool}"', brew)
                    self.assertIn(f"RelativeFilePath: bin/{tool}.exe", winget)
                for tool in {"lexicon", "warlock", "warlock-ui", "cerberus"} - expected:
                    self.assertNotIn(f'libexec/"bin/{tool}"', brew)
                    self.assertNotIn(f"bin/{tool}.exe", scoop["bin"])
                    self.assertNotIn(f"RelativeFilePath: bin/{tool}.exe", winget)
                self.assertEqual(set(scoop["bin"]), {f"bin/{tool}.exe" for tool in expected})

    def test_prerelease_suffix_does_not_change_tool_selection(self):
        for stable in ("0.7.2", "0.7.3"):
            for suffix in (".rc1", "-rc.1"):
                version = stable + suffix
                with self.subTest(version=version):
                    entries = sd.manifests(version, DIGESTS, sd.DEFAULT_REPO)
                    self.assertIn(
                        f"lexicon-arcana-bundle-{version}-",
                        entries["homebrew/warlock-toolchain.rb"],
                    )
                    self.assertEqual(sd.bundle_tools(version), sd.bundle_tools(stable))
        for version in ("0.8.0-rc.1", "0.8.0", "1.0.0"):
            self.assertNotIn("lexicon", sd.bundle_tools(version))
            self.assertNotIn("cerberus", sd.bundle_tools(version))
            self.assertTrue(sd.bundle_name(version, "linux-x86_64").startswith("warlock-bundle-"))


class SyncPullRequestTests(unittest.TestCase):
    def setUp(self):
        self.summary = tempfile.NamedTemporaryFile(
            delete=False, mode="w", encoding="utf-8"
        )
        self.summary.close()
        self.addCleanup(lambda: Path(self.summary.name).unlink(missing_ok=True))
        environment = patch.dict(
            os.environ,
            {
                "GITHUB_STEP_SUMMARY": self.summary.name,
                "GITHUB_SERVER_URL": "https://github.com",
            },
        )
        environment.start()
        self.addCleanup(environment.stop)

    def summary_text(self) -> str:
        return Path(self.summary.name).read_text(encoding="utf-8")

    @patch.object(osp, "gh")
    def test_existing_open_pr_is_reused(self, gh):
        gh.return_value = subprocess.CompletedProcess(
            ["gh"], 0,
            stdout='[{"number": 12, "url": "https://github.com/Lokee86/warlock-toolchain/pull/12"}]',
            stderr="",
        )
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(osp.open_pr(sd.DEFAULT_REPO, "0.8.0"), 0)
        gh.assert_called_once()
        self.assertEqual(gh.call_args.args[:2], ("pr", "list"))
        self.assertIn("pull/12", output.getvalue())
        self.assertEqual(self.summary_text(), "")

    @patch.object(osp, "gh")
    def test_creates_pr_and_writes_summary(self, gh):
        gh.side_effect = [
            subprocess.CompletedProcess(["gh"], 0, stdout="[]", stderr=""),
            subprocess.CompletedProcess(
                ["gh"], 0,
                stdout="https://github.com/Lokee86/warlock-toolchain/pull/200\n",
                stderr="",
            ),
        ]
        with contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(osp.open_pr(sd.DEFAULT_REPO, "v0.8.0"), 0)
        create = gh.call_args_list[1].args
        self.assertEqual(
            create[:6],
            ("pr", "create", "--repo", sd.DEFAULT_REPO, "--base", "main"),
        )
        self.assertIn("chore/sync-distribution-v0.8.0", create)
        self.assertIn("Sync distribution manifests and Hermes pin to v0.8.0", create)
        body = create[create.index("--body") + 1]
        self.assertIn("Automated post-release sync for `v0.8.0`", body)
        self.assertIn("pull/200", output.getvalue())
        summary = self.summary_text()
        self.assertIn(
            "compare/main...chore/sync-distribution-v0.8.0?expand=1", summary
        )
        self.assertIn("pull/200", summary)

    @patch.object(osp, "gh")
    def test_failed_creation_reports_permission_and_manual_fallback(self, gh):
        failure = subprocess.CalledProcessError(
            1,
            ["gh", "pr", "create"],
            stderr="GitHub Actions is not permitted to create or approve pull requests",
        )
        gh.side_effect = [
            subprocess.CompletedProcess(["gh"], 0, stdout="[]", stderr=""),
            failure,
        ]
        with contextlib.redirect_stderr(io.StringIO()) as error:
            self.assertEqual(osp.open_pr(sd.DEFAULT_REPO, "v0.8.0"), 1)
        message = error.getvalue()
        self.assertIn("not permitted", message)
        self.assertIn("WARLOCK_RELEASE_TOKEN", message)
        self.assertIn(
            "gh pr create --repo Lokee86/warlock-toolchain --base main "
            "--head chore/sync-distribution-v0.8.0",
            message,
        )
        summary = self.summary_text()
        self.assertIn(
            "compare/main...chore/sync-distribution-v0.8.0?expand=1", summary
        )
        self.assertIn(
            "gh pr create --repo Lokee86/warlock-toolchain --base main "
            "--head chore/sync-distribution-v0.8.0",
            summary,
        )
        self.assertIn("Allow GitHub Actions", summary)

    def test_tag_validation_and_naming(self):
        self.assertEqual(osp.branch_name("0.8.0"), "chore/sync-distribution-v0.8.0")
        self.assertEqual(osp.branch_name("v0.8.0"), "chore/sync-distribution-v0.8.0")
        self.assertEqual(
            osp.pr_title("0.8.0"),
            "Sync distribution manifests and Hermes pin to v0.8.0",
        )
        self.assertIn("`v0.8.0`", osp.pr_body("0.8.0"))
        with self.assertRaises(ValueError):
            osp.branch_name("0.8.0-rc1")
        with self.assertRaises(ValueError):
            osp.normalize_tag("v0.8")
        with contextlib.redirect_stderr(io.StringIO()) as error:
            self.assertEqual(osp.main(["--tag", "v0.8.0-rc1"]), 1)
        self.assertIn("stable three-part version", error.getvalue())

    def test_release_workflow_wires_sync_pr_path(self):
        workflow = (REPO_ROOT / ".github/workflows/release.yml").read_text(
            encoding="utf-8"
        )
        sync = workflow.split("  sync-distribution:", 1)[1]
        self.assertIn("contents: write", sync)
        self.assertIn("pull-requests: write", sync)
        self.assertIn("secrets.WARLOCK_RELEASE_TOKEN || github.token", sync)
        self.assertIn(
            'python scripts/open_sync_pr.py --tag "${TAG}" --branch "${BRANCH}"',
            sync,
        )
        self.assertLess(
            sync.index("git push origin"), sync.index("scripts/open_sync_pr.py")
        )


class CheckModeTests(unittest.TestCase):
    def test_check_passes_then_detects_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sums = write_sums(root, DIGESTS)
            out = root / "packaging"
            base = ["--version", VERSION, "--checksums", str(sums), "--out-dir", str(out)]
            self.assertEqual(sd.main(base), 0)
            self.assertEqual(sd.main(base + ["--check"]), 0)
            ci = out / "hermes/release.json"
            self.assertFalse(ci.exists())
            ci.parent.mkdir()
            ci.write_text("{}", encoding="utf-8")
            self.assertEqual(sd.main(base), 0)
            self.assertEqual(ci.read_text(), "{}")
            scoop = out / "scoop" / "warlock-toolchain.json"
            scoop.write_text(scoop.read_text() + "\n# drift\n", encoding="utf-8")
            self.assertEqual(sd.main(base + ["--check"]), 1)


class HermesSyncTests(unittest.TestCase):
    def make_root(self, tmp: Path) -> Path:
        (tmp / "integrations/hermes").mkdir(parents=True)
        (tmp / "tests").mkdir()
        (tmp / "integrations/hermes/launch.py").write_text(
            'WARLOCK_VERSION = "0.5.5"\n', encoding="utf-8"
        )
        (tmp / "tests/test_hermes_warlock.py").write_text(
            'WARLOCK_VERSION = "0.5.5"\n', encoding="utf-8"
        )
        (tmp / "integrations/hermes/plugin.json").write_text(
            '{\n  "name": "warlock",\n  "version": "0.2.1"\n}\n',
            encoding="utf-8",
        )
        (tmp / "integrations/hermes/README.md").write_text(
            "Install the Warlock v0.5.5 bundle. Expects warlock-mcp 0.5.5.\n"
            "When the catalogue lists plugin 0.2.1, install it.\n",
            encoding="utf-8",
        )
        return tmp

    def test_unified_release_preserves_historical_toolset(self):
        readme = sd.hermes_plan(REPO_ROOT, "0.8.0", None)["integrations/hermes/README.md"]
        self.assertIn("/releases/tag/v0.8.0", readme)
        self.assertIn("Warlock 0.7.3 exposes toolset `0.1.0`", readme)

    def test_sync_hermes_updates_pins(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.make_root(Path(tmp))
            changed = sd.sync_hermes(root, "0.9.0", "0.3.0")
            self.assertEqual(len(changed), 4)
            launch = (root / "integrations/hermes/launch.py").read_text()
            self.assertIn('WARLOCK_VERSION = "0.9.0"', launch)
            test = (root / "tests/test_hermes_warlock.py").read_text()
            self.assertIn('WARLOCK_VERSION = "0.9.0"', test)
            readme = (root / "integrations/hermes/README.md").read_text()
            self.assertIn("v0.9.0", readme)
            self.assertIn("warlock-mcp 0.9.0", readme)
            self.assertIn("plugin 0.3.0", readme)
            plugin = json.loads(
                (root / "integrations/hermes/plugin.json").read_text()
            )
            self.assertEqual(plugin["version"], "0.3.0")

    def test_check_sync_hermes_is_read_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.make_root(Path(tmp))
            sums = write_sums(root, DIGESTS)
            out = root / "packaging"
            before = {
                p.name: p.read_text(encoding="utf-8")
                for p in (root / "integrations/hermes").iterdir()
            }
            base = [
                "--version", VERSION, "--checksums", str(sums),
                "--out-dir", str(out),
            ]
            self.assertEqual(sd.main(base), 0)  # seed manifests for --check
            old_root = sd.REPO_ROOT
            sd.REPO_ROOT = root
            try:
                # --check --sync-hermes: drift reported, nothing written.
                self.assertEqual(sd.main(base + ["--check", "--sync-hermes"]), 1)
                launch = root / "integrations/hermes/launch.py"
                self.assertIn('"0.5.5"', launch.read_text(encoding="utf-8"))
                # Real sync writes; --check then passes.
                self.assertEqual(sd.main(base + ["--sync-hermes"]), 0)
                self.assertIn(f'"{VERSION}"', launch.read_text(encoding="utf-8"))
                self.assertEqual(sd.main(base + ["--check", "--sync-hermes"]), 0)
                ci = out / "hermes/release.json"
                self.assertEqual(json.loads(ci.read_text()), {"version": VERSION, "sha256": DIGESTS})
                ci.write_text("{}", encoding="utf-8")
                self.assertEqual(sd.main(base + ["--check", "--sync-hermes"]), 1)
                self.assertEqual(ci.read_text(), "{}")
            finally:
                sd.REPO_ROOT = old_root
            after = {
                p.name: p.read_text(encoding="utf-8")
                for p in (root / "integrations/hermes").iterdir()
            }
            self.assertNotEqual(before["launch.py"], after["launch.py"])

    def test_auto_bumps_once_and_refuses_rollbacks(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.make_root(Path(tmp))
            self.assertEqual(len(sd.sync_hermes(root, "0.7.1", "auto")), 4)
            self.assertEqual(sd.check_hermes(root, "0.7.1", "auto"), [])
            self.assertEqual(sd.sync_hermes(root, "0.7.1", "auto"), [])
            self.assertIn("plugin 0.2.2", (root / "integrations/hermes/README.md").read_text())
            manifest = root / "integrations/hermes/plugin.json"
            self.assertEqual(json.loads(manifest.read_text())["version"], "0.2.2")
            with self.assertRaisesRegex(ValueError, "roll Hermes back"):
                sd.sync_hermes(root, "0.7.0", "auto")
            self.assertEqual(sd.next_plugin_version("0.7.9", "0.7.10", "0.2.9"), "0.2.10")

    def test_failed_write_restores_pins_and_retry_bumps(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.make_root(Path(tmp))
            blocked = root / "tests/test_hermes_warlock.py"
            original_write = Path.write_text

            def fail_on_tests(self, content, *args, **kwargs):
                if self == blocked:
                    raise OSError("simulated write failure")
                return original_write(self, content, *args, **kwargs)

            with patch.object(Path, "write_text", fail_on_tests):
                with self.assertRaises(OSError):
                    sd.sync_hermes(root, "0.9.0", "auto")
            for name in (
                "integrations/hermes/launch.py",
                "tests/test_hermes_warlock.py",
            ):
                self.assertIn(
                    '"0.5.5"',
                    (root / name).read_text(encoding="utf-8"),
                    name,
                )
            changed = sd.sync_hermes(root, "0.9.0", "auto")
            self.assertEqual(len(changed), 4)
            manifest = root / "integrations/hermes/plugin.json"
            self.assertEqual(
                json.loads(manifest.read_text(encoding="utf-8"))["version"],
                "0.2.2",
            )
            self.assertEqual(sd.check_hermes(root, "0.9.0", "auto"), [])

    def test_missing_pin_fails_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.make_root(Path(tmp))
            (root / "tests/test_hermes_warlock.py").write_text("", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "WARLOCK_VERSION"):
                sd.check_hermes(root, "0.7.1", "auto")

    def test_sync_hermes_release_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = self.make_root(Path(tmp))
            sd.sync_hermes(root, "0.9.0", None)
            plugin = json.loads(
                (root / "integrations/hermes/plugin.json").read_text()
            )
            self.assertEqual(plugin["version"], "0.2.1")
            readme = (root / "integrations/hermes/README.md").read_text()
            self.assertIn("plugin 0.2.1", readme)


class CatalogSubmissionTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.entry = self.root / catalog.ENTRY
        self.entry.parent.mkdir()
        self.current = 'version: "0.2.9"\nsha: "' + "a" * 40 + '"\n'
        self.entry.write_text(self.current, encoding="utf-8")
        self.candidate = 'version: "0.2.10"\ndescription: "Disclosure"\nsha: "' + "b" * 40 + '"\n'

    @patch.object(catalog, "run")
    def test_current_or_older_plugin_never_pushed(self, run):
        for candidate in (self.current, self.current.replace("0.2.9", "0.2.8")):
            catalog.submit(self.root, candidate, "run")
        run.assert_not_called()

    @patch.object(catalog, "run", return_value="https://github.com/example/pull/1")
    def test_already_submitted_version_does_not_push(self, run):
        catalog.submit(self.root, self.candidate, "run")
        self.assertEqual(run.call_count, 1)
        self.assertIn("state=all&head=Lokee86:catalog/warlock-0.2.10", run.call_args.args[3])
        self.assertEqual(self.entry.read_text(encoding="utf-8"), self.current)

    @patch.object(catalog, "run", return_value="")
    def test_new_version_pushes_only_to_fork_and_opens_upstream_pr(self, run):
        catalog.submit(self.root, self.candidate, "run")
        self.assertEqual(self.entry.read_text(encoding="utf-8"), self.candidate)
        calls = [call.args for call in run.call_args_list]
        push = next(args for args in calls if "push" in args)
        self.assertEqual(push[-2:], (catalog.FORK, "HEAD:refs/heads/catalog/warlock-0.2.10"))
        self.assertEqual(calls[-1][1:6], ("gh", "pr", "create", "--repo", catalog.UPSTREAM))
        self.assertIn("Disclosure", calls[-1][-1])
        self.assertIn("b" * 40, calls[-1][-1])

    @patch.object(catalog, "run", return_value="existing-ref")
    def test_retry_checks_existing_tree_without_force_push(self, run):
        catalog.push(self.root, "existing")
        self.assertEqual(run.call_args.args[1:3], ("git", "diff"))
        self.assertFalse(any("push" in call.args for call in run.call_args_list))


def make_bundle(directory: Path, target: str) -> tuple[str, str]:
    """Write a synthetic bundle ZIP + return (filename, sha256 hex)."""
    name = sd.bundle_name(VERSION, target)
    payload = directory / name
    with zipfile.ZipFile(payload, "w") as bundle:
        bundle.writestr("install.py", INSTALL_STUB)
    return name, hashlib.sha256(payload.read_bytes()).hexdigest()


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def serve(directory: Path) -> tuple[http.server.ThreadingHTTPServer, str]:
    handler = functools.partial(QuietHandler, directory=str(directory))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}"


def installer_env(marker: Path) -> dict[str, str]:
    env = os.environ.copy()
    env["WARLOCK_INSTALL_MARKER"] = str(marker)
    return env


def marker_argv(marker: Path) -> list[str]:
    return json.loads(marker.read_text(encoding="utf-8"))["argv"]


@unittest.skipUnless(platform.system() == "Windows", "Windows-only installer")
class PowerShellInstallerTests(unittest.TestCase):
    def run_ps1(self, *args: str, marker: Path) -> subprocess.CompletedProcess:
        return subprocess.run(
            [
                "powershell",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(REPO_ROOT / "install.ps1"),
                *args,
            ],
            capture_output=True,
            text=True,
            env=installer_env(marker),
            timeout=120,
        )

    def test_help_and_dry_run(self):
        with tempfile.TemporaryDirectory() as tmp:
            marker = Path(tmp) / "marker.json"
            help_run = self.run_ps1("-Help", marker=marker)
            self.assertEqual(help_run.returncode, 0, help_run.stderr)
            dry = self.run_ps1(
                "-Version", VERSION, "-BaseUrl", "http://127.0.0.1:1",
                "-DryRun", marker=marker,
            )
            self.assertEqual(dry.returncode, 0, dry.stderr)
            self.assertIn(f"warlock-bundle-{VERSION}-windows-x86_64.zip",
                          dry.stdout)

    def test_remote_http_base_url_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = self.run_ps1(
                "-Version", VERSION, "-BaseUrl", "http://example.com/x",
                marker=Path(tmp) / "m.json",
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("insecure", result.stderr + result.stdout)
        with tempfile.TemporaryDirectory() as tmp:
            ok = self.run_ps1(
                "-Version", VERSION, "-BaseUrl", "http://localhost:1",
                "-DryRun", marker=Path(tmp) / "m.json",
            )
            self.assertEqual(ok.returncode, 0, ok.stderr)

    def test_install_and_checksum_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            site, staging, bin_dir = root / "site", root / "run", root / "bin"
            site.mkdir(); staging.mkdir()
            man_dir = root / "man pages"
            name, digest = make_bundle(site, "windows-x86_64")
            write_sums(site, {t: DIGESTS[t] for t in sd.REQUIRED_TARGETS[:3]}
                       | {"windows-x86_64": digest})
            server, base = serve(site)
            marker = staging / "marker.json"
            try:
                ok = self.run_ps1(
                    "-Version", VERSION, "-BaseUrl", base,
                    "-BinDir", str(bin_dir), "-ManDir", str(man_dir),
                    "-SkipMan", marker=marker,
                )
                self.assertEqual(ok.returncode, 0, ok.stderr)
                argv = marker_argv(marker)
                self.assertIn("--bin-dir", argv)
                self.assertIn(str(bin_dir), argv)
                self.assertEqual(argv[argv.index("--man-dir") + 1], str(man_dir))
                self.assertIn("--skip-man", argv)

                sums = site / "SHA256SUMS.txt"
                sums.write_text(sums.read_text().replace(digest, "0" * 64))
                marker.unlink()
                bad = self.run_ps1(
                    "-Version", VERSION, "-BaseUrl", base,
                    "-BinDir", str(bin_dir), marker=marker,
                )
                self.assertNotEqual(bad.returncode, 0)
                self.assertIn("checksum mismatch", bad.stderr + bad.stdout)
                self.assertFalse(marker.exists())
            finally:
                server.shutdown(); server.server_close()


def posix_target() -> str | None:
    system, machine = platform.system(), platform.machine().lower()
    if system == "Linux" and machine in ("x86_64", "amd64"):
        return "linux-x86_64"
    if system == "Darwin":
        return {"arm64": "darwin-aarch64", "aarch64": "darwin-aarch64",
                "x86_64": "darwin-x86_64"}.get(machine)
    return None


class ShInstallerTests(unittest.TestCase):
    def setUp(self):
        self.sh = shutil.which("sh")
        if not self.sh:
            self.skipTest("POSIX sh not on PATH")

    def run_sh(self, *args: str, marker: Path) -> subprocess.CompletedProcess:
        return subprocess.run(
            [self.sh, str(REPO_ROOT / "install.sh"), *args],
            capture_output=True,
            text=True,
            env=installer_env(marker),
            timeout=120,
        )

    def test_help(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = self.run_sh("--help", marker=Path(tmp) / "m.json")
            self.assertEqual(result.returncode, 0)
            self.assertIn("--version", result.stdout)

    def test_remote_http_base_url_rejected(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = self.run_sh(
                "--version", VERSION, "--base-url", "http://example.com/x",
                marker=Path(tmp) / "m.json",
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn("insecure", result.stderr)
        with tempfile.TemporaryDirectory() as tmp:
            # Loopback must pass the URL guard (later checks may still fail,
            # e.g. unsupported platform inside Git Bash on Windows).
            ok = self.run_sh(
                "--version", VERSION, "--base-url", "http://localhost:1",
                "--dry-run", marker=Path(tmp) / "m.json",
            )
            self.assertNotIn("insecure", ok.stderr)

    @unittest.skipUnless(
        posix_target() and shutil.which("curl") or posix_target() and shutil.which("wget"),
        "requires a supported POSIX platform with curl or wget",
    )
    def test_install_and_checksum_failure(self):
        target = posix_target()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            site, staging, bin_dir = root / "site", root / "run", root / "bin"
            site.mkdir(); staging.mkdir()
            name, digest = make_bundle(site, target)
            sums_digests = {t: DIGESTS[t] for t in sd.REQUIRED_TARGETS}
            sums_digests[target] = digest
            write_sums(site, sums_digests)
            server, base = serve(site)
            marker = staging / "marker.json"
            try:
                dry = self.run_sh(
                    "--version", VERSION, "--base-url", base, "--dry-run",
                    marker=marker,
                )
                self.assertEqual(dry.returncode, 0, dry.stderr)
                self.assertIn(name, dry.stdout)

                ok = self.run_sh(
                    "--version", VERSION, "--base-url", base,
                    "--bin-dir", str(bin_dir), marker=marker,
                )
                self.assertEqual(ok.returncode, 0, ok.stderr)
                argv = marker_argv(marker)
                self.assertIn("--bin-dir", argv)
                self.assertIn(str(bin_dir), argv)

                sums = site / "SHA256SUMS.txt"
                sums.write_text(sums.read_text().replace(digest, "0" * 64))
                marker.unlink()
                bad = self.run_sh(
                    "--version", VERSION, "--base-url", base,
                    "--bin-dir", str(bin_dir), marker=marker,
                )
                self.assertNotEqual(bad.returncode, 0)
                self.assertIn("mismatch", bad.stderr)
                self.assertFalse(marker.exists())
            finally:
                server.shutdown(); server.server_close()

    @unittest.skipUnless(os.name == "nt", "fail-closed platform check")
    def test_windows_platform_fails_closed(self):
        if not self.sh:
            self.skipTest("sh not on PATH")
        with tempfile.TemporaryDirectory() as tmp:
            result = self.run_sh(
                "--version", VERSION, "--base-url", "http://127.0.0.1:1",
                marker=Path(tmp) / "m.json",
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn("unsupported platform", result.stderr)


if __name__ == "__main__":
    unittest.main()
