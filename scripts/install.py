#!/usr/bin/env python3
"""Install Warlock toolchain executables from a release bundle or Cargo workspace checkout."""

from __future__ import annotations

import argparse
import os
import platform
import shutil
from pathlib import Path


def executable_name(name: str) -> str:
    return name + ".exe" if platform.system().lower() == "windows" else name


def default_bin_dir() -> Path:
    if platform.system().lower() == "windows":
        local_app_data = os.environ.get("LOCALAPPDATA")
        base = Path(local_app_data) if local_app_data else Path.home() / "AppData" / "Local"
        return base / "warlock" / "bin"
    return Path.home() / ".local" / "bin"


def default_skill_roots() -> tuple[Path, ...]:
    return (
        Path.home() / ".agents" / "skills",
        Path.home() / ".hermes" / "skills",
    )


def resolve_layout(source: Path) -> tuple[Path, Path, Path, bool]:
    """Return `(source_bin, adapters_dir, skill_file, is_workspace)` for a bundle or checkout."""
    source = source.resolve()
    if (source / "bin").is_dir():
        return (
            source / "bin",
            source / "adapters",
            source / "skills" / "lexicon-arcana" / "SKILL.md",
            False,
        )
    repo_root = (
        source
        if (source / "Cargo.toml").is_file()
        else source.parent
        if (source.parent / "Cargo.toml").is_file()
        else None
    )
    if repo_root is not None:
        return (
            repo_root / "target" / "release",
            repo_root / "lexicon" / "adapters",
            repo_root / "skills" / "lexicon-arcana" / "SKILL.md",
            True,
        )
    return (
        source / "bin",
        source / "adapters",
        source / "skills" / "lexicon-arcana" / "SKILL.md",
        False,
    )


def copy_file(source: Path, destination: Path) -> None:
    if not source.is_file():
        raise FileNotFoundError(source)
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, destination)


def resolve_components(components: list[str], source_bin: Path | None = None) -> list[str]:
    selected = list(dict.fromkeys(components))
    if not selected:
        defaults = ["lexicon", "arcana"]
        if source_bin is not None:
            defaults.extend(
                name
                for name in ("pitlord", "warlock-mcp")
                if (source_bin / executable_name(name)).is_file()
            )
        return defaults
    allowed = {"lexicon", "arcana", "pitlord", "warlock-mcp"}
    if any(component not in allowed for component in selected):
        raise ValueError("components must contain only lexicon, arcana, pitlord, or warlock-mcp")
    return selected


def is_on_path(directory: Path) -> bool:
    target = os.path.normcase(str(directory.resolve()))
    for entry in os.environ.get("PATH", "").split(os.pathsep):
        if not entry:
            continue
        try:
            if os.path.normcase(str(Path(entry).resolve())) == target:
                return True
        except OSError:
            continue
    return False


def install(
    source: Path,
    bin_dir: Path,
    components: list[str],
    skill_roots: list[Path] | tuple[Path, ...] | None = None,
    adapters_dir: Path | None = None,
) -> None:
    source_bin, adapters, skill, is_workspace = resolve_layout(source)
    bin_dir = bin_dir.resolve()
    selected = resolve_components(components, source_bin)
    names = [executable_name(name) for name in selected]
    for name in names:
        if not (source_bin / name).is_file():
            hint = (
                " (build first with: cargo build --release --locked -p lexicon-cli -p arcana -p pitlord-cli)"
                if is_workspace
                else ""
            )
            raise FileNotFoundError(f"missing executable {source_bin / name}{hint}")

    bin_dir.mkdir(parents=True, exist_ok=True)
    for name in names:
        copy_file(source_bin / name, bin_dir / name)

    if "lexicon" in selected and adapters.is_dir():
        destination = (adapters_dir.resolve() if adapters_dir is not None else bin_dir / "adapters")
        if destination.exists():
            shutil.rmtree(destination)
        shutil.copytree(adapters, destination)
    elif "lexicon" in selected and not is_workspace:
        raise FileNotFoundError(f"combined bundle is missing {adapters}")

    if {"lexicon", "arcana"}.issubset(selected):
        if not skill.is_file():
            raise FileNotFoundError(f"missing skill file {skill}")
        for skills_dir in default_skill_roots() if skill_roots is None else skill_roots:
            copy_file(skill, Path(skills_dir) / "lexicon-arcana" / "SKILL.md")

    print(f"installed {', '.join(selected)} to {bin_dir}")
    if not is_on_path(bin_dir):
        print(f"note: add {bin_dir} to your PATH to run commands directly")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--source",
        type=Path,
        default=Path(__file__).resolve().parent,
        help="release bundle or repository checkout; defaults to current bundle/checkout",
    )
    parser.add_argument(
        "--bin-dir",
        type=Path,
        default=None,
        help=f"directory receiving executables (default: {default_bin_dir()})",
    )
    parser.add_argument(
        "--adapters-dir",
        type=Path,
        default=None,
        help="directory receiving Lexicon external adapters (default: <bin-dir>/adapters)",
    )
    parser.add_argument(
        "--component",
        action="append",
        choices=("lexicon", "arcana", "pitlord", "warlock-mcp"),
        dest="components",
        help="component to install; repeatable; defaults to bundled/built components",
    )
    parser.add_argument(
        "--skills-dir",
        action="append",
        type=Path,
        dest="skills_dirs",
        help="agent skills root receiving lexicon-arcana/SKILL.md; repeatable; defaults to ~/.agents/skills and ~/.hermes/skills",
    )
    parser.add_argument(
        "--skip-skills",
        action="store_true",
        help="install binaries without installing the Lexicon + Arcana agent skill",
    )
    args = parser.parse_args()
    try:
        bin_dir = args.bin_dir if args.bin_dir is not None else default_bin_dir()
        skill_roots = () if args.skip_skills else args.skills_dirs
        install(
            args.source,
            bin_dir,
            args.components or [],
            skill_roots,
            adapters_dir=args.adapters_dir,
        )
    except (OSError, ValueError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
