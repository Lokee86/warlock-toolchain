#!/usr/bin/env python3
"""Render package-manager manifests (Homebrew, Scoop, winget) from a release
SHA256SUMS.txt and optionally sync the pinned Hermes plugin release versions.

Stdlib only. Usage:
    python scripts/sync_distribution.py --version 0.6.0 --checksums SHA256SUMS.txt
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

DEFAULT_REPO = "Lokee86/warlock-toolchain"
REQUIRED_TARGETS = (
    "darwin-aarch64",
    "darwin-x86_64",
    "linux-x86_64",
    "windows-x86_64",
)
TOOLS = ("lexicon", "arcana", "pitlord", "scribe", "warlock-mcp", "warlock")
DIGEST_RE = re.compile(r"^[0-9a-fA-F]{64}$")
BUNDLE_RE = re.compile(
    r"^lexicon-arcana-bundle-(?P<version>[^\s]+)-(?P<target>"
    + "|".join(REQUIRED_TARGETS)
    + r")\.zip$"
)
PIN_RE = re.compile(r'^WARLOCK_VERSION = "[^"]*"', re.MULTILINE)
DESCRIPTION = (
    "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, "
    "and the Warlock MCP server"
)
REPO_ROOT = Path(__file__).resolve().parent.parent


def bundle_name(version: str, target: str) -> str:
    return f"lexicon-arcana-bundle-{version}-{target}.zip"


def bundle_url(repo: str, version: str, target: str) -> str:
    return (
        f"https://github.com/{repo}/releases/download/"
        f"v{version}/{bundle_name(version, target)}"
    )


def parse_checksums(path: Path, expected_version: str | None = None) -> dict[str, str]:
    """Parse SHA256SUMS.txt into {target: lowercase digest}; fail closed.

    When ``expected_version`` is set, bundle entries for any other version are
    rejected so manifests can never pin a stale release's digests.
    """
    digests: dict[str, str] = {}
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line:
            continue
        fields = line.split()
        if len(fields) != 2:
            raise ValueError(f"{path}:{lineno}: expected '<sha256>  <archive>'")
        digest, name = fields
        match = BUNDLE_RE.match(name.lstrip("*"))
        if not match:
            continue
        target = match.group("target")
        if expected_version and match.group("version") != expected_version:
            raise ValueError(
                f"{path}:{lineno}: {name} is version "
                f"{match.group('version')}, expected {expected_version}"
            )
        if not DIGEST_RE.match(digest):
            raise ValueError(f"{path}:{lineno}: malformed digest {digest!r}")
        if target in digests:
            raise ValueError(f"{path}:{lineno}: duplicate target {target}")
        digests[target] = digest.lower()
    missing = [target for target in REQUIRED_TARGETS if target not in digests]
    if missing:
        raise ValueError(f"{path}: missing digests for {', '.join(missing)}")
    return digests


def render_homebrew(version: str, digests: dict[str, str], repo: str) -> str:
    url = {t: bundle_url(repo, version, t) for t in REQUIRED_TARGETS[:3]}
    links = "\n".join(
        f'    (bin/"{tool}").write_env_script libexec/"bin/{tool}", {{}}'
        for tool in TOOLS
    )
    return f'''class WarlockToolchain < Formula
  desc "{DESCRIPTION}"
  homepage "https://github.com/{repo}"
  version "{version}"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "{url['darwin-aarch64']}"
      sha256 "{digests['darwin-aarch64']}"
    end
    on_intel do
      url "{url['darwin-x86_64']}"
      sha256 "{digests['darwin-x86_64']}"
    end
  end

  on_linux do
    on_intel do
      url "{url['linux-x86_64']}"
      sha256 "{digests['linux-x86_64']}"
    end
  end

  def install
    libexec.install "bin", "adapters"
{links}
    man1.install Dir["share/man/man1/*.1"] if File.directory?("share/man/man1")
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/warlock-mcp --version")
    assert_match version.to_s, shell_output("#{{bin}}/lexicon version")
  end
end
'''


def render_scoop(version: str, digests: dict[str, str], repo: str) -> str:
    homepage = f"https://github.com/{repo}"
    manifest = {
        "version": version,
        "description": DESCRIPTION,
        "homepage": homepage,
        "license": "Apache-2.0",
        "architecture": {
            "64bit": {
                "url": bundle_url(repo, version, "windows-x86_64"),
                "hash": digests["windows-x86_64"],
            }
        },
        "bin": [f"bin/{tool}.exe" for tool in TOOLS],
        "checkver": {"github": homepage},
        "autoupdate": {
            "architecture": {
                "64bit": {
                    "url": (
                        f"{homepage}/releases/download/v$version/"
                        "lexicon-arcana-bundle-$version-windows-x86_64.zip"
                    )
                }
            }
        },
    }
    return json.dumps(manifest, indent=2) + "\n"


def render_winget(version: str, digests: dict[str, str], repo: str) -> str:
    nested = "\n".join(
        f"      - RelativeFilePath: bin/{tool}.exe\n"
        f"        PortableCommandAlias: {tool}"
        for tool in TOOLS
    )
    return f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.singleton.1.6.0.schema.json
PackageIdentifier: Lokee86.WarlockToolchain
PackageVersion: {version}
PackageLocale: en-US
PackageName: Warlock Toolchain
Publisher: Lokee86
PackageUrl: https://github.com/{repo}
License: Apache-2.0
ShortDescription: "Fast, honest repository intelligence: Lexicon, Arcana, Pitlord, Archivist, and Warlock MCP"
Installers:
  - Architecture: x64
    InstallerType: zip
    NestedInstallerType: portable
    NestedInstallerFiles:
{nested}
    InstallerUrl: {bundle_url(repo, version, 'windows-x86_64')}
    InstallerSha256: {digests['windows-x86_64'].upper()}
ManifestType: singleton
ManifestVersion: 1.6.0
"""


def manifests(version: str, digests: dict[str, str], repo: str) -> dict[str, str]:
    """Relative manifest path -> rendered content."""
    return {
        "homebrew/warlock-toolchain.rb": render_homebrew(version, digests, repo),
        "scoop/warlock-toolchain.json": render_scoop(version, digests, repo),
        "winget/Lokee86.WarlockToolchain.yaml": render_winget(
            version, digests, repo
        ),
    }


def write_manifests(out_dir: Path, entries: dict[str, str], check: bool) -> list[str]:
    """Write (or verify) manifests; return human-readable status lines."""
    results = []
    drift = []
    for relative, content in sorted(entries.items()):
        target = out_dir / relative
        if check:
            current = target.read_text(encoding="utf-8") if target.is_file() else None
            if current != content:
                drift.append(relative)
            results.append(f"check {relative}: {'drift' if current != content else 'ok'}")
        else:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content, encoding="utf-8", newline="\n")
            results.append(f"wrote {target}")
    if drift:
        raise ValueError("manifest drift: " + ", ".join(drift))
    return results


def hermes_plan(
    root: Path, version: str, plugin_version: str | None
) -> dict[str, str]:
    """relpath -> updated content for every Hermes pin file."""
    launch = root / "integrations/hermes/launch.py"
    match = PIN_RE.search(launch.read_text(encoding="utf-8"))
    old = match.group(0).split('"')[1] if match else None
    plugin = root / "integrations/hermes/plugin.json"
    old_plugin = json.loads(plugin.read_text(encoding="utf-8")).get("version")
    plan: dict[str, str] = {}
    pin = f'WARLOCK_VERSION = "{version}"'
    for name in ("integrations/hermes/launch.py", "tests/test_hermes_warlock.py"):
        text = (root / name).read_text(encoding="utf-8")
        plan[name] = PIN_RE.sub(pin, text, count=1)
    readme = (root / "integrations/hermes/README.md").read_text(encoding="utf-8")
    if old:
        readme = readme.replace(f"v{old}", f"v{version}")
        readme = readme.replace(f"warlock-mcp {old}", f"warlock-mcp {version}")
    if plugin_version and old_plugin:
        readme = readme.replace(f"plugin {old_plugin}", f"plugin {plugin_version}")
        plan["integrations/hermes/plugin.json"] = re.sub(
            r'"version": "[^"]*"',
            f'"version": "{plugin_version}"',
            plugin.read_text(encoding="utf-8"),
            count=1,
        )
    plan["integrations/hermes/README.md"] = readme
    return plan


def sync_hermes(root: Path, version: str, plugin_version: str | None) -> list[Path]:
    """Write the pinned Warlock release (and optionally plugin) versions."""
    changed = []
    for name, content in hermes_plan(root, version, plugin_version).items():
        path = root / name
        if path.read_text(encoding="utf-8") != content:
            path.write_text(content, encoding="utf-8", newline="\n")
            changed.append(path)
    return changed


def check_hermes(root: Path, version: str, plugin_version: str | None) -> list[str]:
    """Recomputed Hermes pin files that differ on disk (read-only)."""
    return [
        name
        for name, content in hermes_plan(root, version, plugin_version).items()
        if (root / name).read_text(encoding="utf-8") != content
    ]


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--version", required=True, help="release version (no leading v)")
    parser.add_argument(
        "--checksums", required=True, type=Path, help="release SHA256SUMS.txt"
    )
    parser.add_argument("--repo", default=DEFAULT_REPO, help="OWNER/REPO slug")
    parser.add_argument(
        "--out-dir",
        type=Path,
        default=REPO_ROOT / "packaging",
        help="manifest output root (default: <repo>/packaging)",
    )
    parser.add_argument("--check", action="store_true", help="verify without writing")
    parser.add_argument("--sync-hermes", action="store_true", help="re-pin Hermes plugin")
    parser.add_argument("--hermes-plugin-version", default=None)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    version = args.version.lstrip("v")
    try:
        digests = parse_checksums(args.checksums, version)
        entries = manifests(version, digests, args.repo)
        for line in write_manifests(args.out_dir, entries, args.check):
            print(line)
        if args.sync_hermes:
            if args.check:
                drift = check_hermes(REPO_ROOT, version, args.hermes_plugin_version)
                for name in drift:
                    print(f"check {name}: drift")
                if drift:
                    raise ValueError("hermes pin drift: " + ", ".join(drift))
            else:
                for path in sync_hermes(
                    REPO_ROOT, version, args.hermes_plugin_version
                ):
                    print(f"updated {path}")
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f"sync_distribution: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
