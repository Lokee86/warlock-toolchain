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
TOOLS = ("arcana", "pitlord", "scribe", "warlock-mcp")
DIGEST_RE = re.compile(r"^[0-9a-fA-F]{64}$")
BUNDLE_RE = re.compile(
    r"^(?:warlock|lexicon-arcana)-bundle-(?P<version>[^\s]+)-(?P<target>"
    + "|".join(REQUIRED_TARGETS)
    + r")\.zip$"
)
PIN_RE = re.compile(r'^WARLOCK_VERSION = "([^"\n]+)"$', re.MULTILINE)
HISTORICAL_DESCRIPTION = (
    "Repository intelligence toolchain: Lexicon, Arcana, Pitlord, Scribe, "
    "and the Warlock MCP server"
)
REPO_ROOT = Path(__file__).resolve().parent.parent


def release_core(version: str) -> tuple[int, ...]:
    core = re.fullmatch(r"([0-9]+\.[0-9]+\.[0-9]+)(?:[-.][0-9A-Za-z.-]+)?", version)
    if not core:
        raise ValueError(f"invalid release version {version!r}")
    return version_parts(core[1])


def prefix(version: str) -> str:
    return "warlock" if release_core(version) >= (0, 8, 0) else "lexicon-arcana"


def description(version: str) -> str:
    if release_core(version) < (0, 8, 0):
        return HISTORICAL_DESCRIPTION
    return "Repository analysis, review and documentation with Arcana, Pitlord and Scribe"


def bundle_name(version: str, target: str) -> str:
    return f"{prefix(version)}-bundle-{version}-{target}.zip"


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
        if name.lstrip("*") != bundle_name(match.group("version"), target):
            raise ValueError(f"{path}:{lineno}: unexpected archive name {name}")
        if not DIGEST_RE.match(digest):
            raise ValueError(f"{path}:{lineno}: malformed digest {digest!r}")
        if target in digests:
            raise ValueError(f"{path}:{lineno}: duplicate target {target}")
        digests[target] = digest.lower()
    missing = [target for target in REQUIRED_TARGETS if target not in digests]
    if missing:
        raise ValueError(f"{path}: missing digests for {', '.join(missing)}")
    return digests


def bundle_tools(version: str) -> tuple[str, ...]:
    """Select the executable layout for each release line."""
    core = release_core(version)
    if core < (0, 8, 0):
        return ("lexicon", "arcana", "pitlord", "scribe", "warlock-mcp")
    return TOOLS


def render_homebrew(version: str, digests: dict[str, str], repo: str) -> str:
    url = {t: bundle_url(repo, version, t) for t in REQUIRED_TARGETS[:3]}
    links = "\n".join(
        f'    (bin/"{tool}").write_env_script libexec/"bin/{tool}", {{}}'
        for tool in bundle_tools(version)
    )
    return f'''class WarlockToolchain < Formula
  desc "{description(version)}"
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
    assert_match version.to_s, shell_output("#{{bin}}/{'lexicon version' if release_core(version) < (0, 8, 0) else 'arcana --version'}")
  end
end
'''


def render_scoop(version: str, digests: dict[str, str], repo: str) -> str:
    homepage = f"https://github.com/{repo}"
    manifest = {
        "version": version,
        "description": description(version),
        "homepage": homepage,
        "license": "Apache-2.0",
        "architecture": {
            "64bit": {
                "url": bundle_url(repo, version, "windows-x86_64"),
                "hash": digests["windows-x86_64"],
            }
        },
        "bin": [f"bin/{tool}.exe" for tool in bundle_tools(version)],
        "checkver": {"github": homepage},
        "autoupdate": {
            "architecture": {
                "64bit": {
                    "url": (
                        f"{homepage}/releases/download/v$version/"
                        f"{prefix(version)}-bundle-$version-windows-x86_64.zip"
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
        for tool in bundle_tools(version)
    )
    return f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.singleton.1.6.0.schema.json
PackageIdentifier: Lokee86.WarlockToolchain
PackageVersion: {version}
PackageLocale: en-US
PackageName: Warlock Toolchain
Publisher: Lokee86
PackageUrl: https://github.com/{repo}
License: Apache-2.0
ShortDescription: "{'Fast, honest repository intelligence: Lexicon, Arcana, Pitlord, Archivist, and Warlock MCP' if release_core(version) < (0, 8, 0) else description(version)}"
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


def version_parts(version: str) -> tuple[int, ...]:
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError(f"expected a stable three-part version, got {version!r}")
    return tuple(map(int, version.split(".")))


def next_plugin_version(old: str, new: str, plugin: str) -> str:
    """Bump once per release, even when a sync is retried."""
    major, minor, patch = version_parts(plugin)
    if version_parts(new) < version_parts(old):
        raise ValueError(f"refusing to roll Hermes back from {old} to {new}")
    return plugin if new == old else f"{major}.{minor}.{patch + 1}"


def read_hermes_pin(path: Path) -> tuple[str, str]:
    text = path.read_text(encoding="utf-8")
    pins = PIN_RE.findall(text)
    if len(pins) != 1:
        raise ValueError(f"{path} needs exactly one WARLOCK_VERSION pin")
    return pins[0], text


def hermes_plan(
    root: Path, version: str, plugin_version: str | None
) -> dict[str, str]:
    """relpath -> updated content for every Hermes pin file."""
    launch = root / "integrations/hermes/launch.py"
    plugin = root / "integrations/hermes/plugin.json"
    manifest = json.loads(plugin.read_text(encoding="utf-8"))
    old_plugin = manifest.get("version")
    if not isinstance(old_plugin, str):
        raise ValueError("Hermes plugin.json must have a version")
    plan: dict[str, str] = {}
    old, launcher = read_hermes_pin(launch)
    _, tests = read_hermes_pin(root / "tests/test_hermes_warlock.py")
    pin = f'WARLOCK_VERSION = "{version}"'
    plan["integrations/hermes/launch.py"] = PIN_RE.sub(pin, launcher)
    plan["tests/test_hermes_warlock.py"] = PIN_RE.sub(pin, tests)
    if plugin_version == "auto":
        plugin_version = next_plugin_version(old, version, old_plugin)
    readme = (root / "integrations/hermes/README.md").read_text(encoding="utf-8")
    readme = readme.replace(f"v{old}", f"v{version}")
    readme = readme.replace(f"warlock-mcp {old}", f"warlock-mcp {version}")
    if plugin_version:
        version_parts(plugin_version)
        readme = readme.replace(f"plugin {old_plugin}", f"plugin {plugin_version}")
        manifest["version"] = plugin_version
        plan["integrations/hermes/plugin.json"] = json.dumps(
            manifest, indent=2, ensure_ascii=False
        ) + "\n"
    plan["integrations/hermes/README.md"] = readme
    return plan


def sync_hermes(root: Path, version: str, plugin_version: str | None) -> list[Path]:
    """Write the pinned Warlock release (and optionally plugin) versions.

    Every pin file advances or none do: when a write fails midway, files
    already updated are restored so a retry replans from a consistent
    tree instead of seeing the launcher pin ahead of plugin.json and
    losing an automatic plugin bump.
    """
    originals: dict[Path, bytes] = {}
    changed = []
    try:
        for name, content in hermes_plan(root, version, plugin_version).items():
            path = root / name
            if path.read_text(encoding="utf-8") != content:
                originals[path] = path.read_bytes()
                path.write_text(content, encoding="utf-8", newline="\n")
                changed.append(path)
    except Exception:
        for path, original in reversed(list(originals.items())):
            try:
                path.write_bytes(original)
            except OSError:
                print(
                    f"sync_distribution: could not restore {path}", file=sys.stderr
                )
        raise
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
    parser.add_argument("--hermes-plugin-version", help="exact plugin version or auto for a patch bump on a new release")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    version = args.version.lstrip("v")
    try:
        digests = parse_checksums(args.checksums, version)
        entries = manifests(version, digests, args.repo)
        if args.sync_hermes:
            entries["hermes/release.json"] = json.dumps(
                {"version": version, "sha256": dict(sorted(digests.items()))}, indent=2
            ) + "\n"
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
        for line in write_manifests(args.out_dir, entries, args.check):
            print(line)
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f"sync_distribution: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
