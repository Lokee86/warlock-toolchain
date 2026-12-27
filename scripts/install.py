#!/usr/bin/env python3
"""Install Warlock toolchain executables from a release bundle or Cargo workspace checkout."""

from __future__ import annotations

import argparse
import filecmp
import tempfile
import os
import platform
import shlex
import shutil
from collections.abc import Sequence
from contextlib import ExitStack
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


def default_man_dir(bin_dir: Path) -> Path:
    if bin_dir.name in ("bin", "sbin"):
        return bin_dir.parent / "share" / "man" / "man1"
    manual_root = bin_dir / "man"
    if redirected(manual_root) or (manual_root.exists() and not manual_root.is_dir()):
        return bin_dir / "share" / "man" / "man1"
    # man-db tries this before a sibling share/man from another installation.
    return manual_root / "man1"


def resolve_layout(source: Path) -> tuple[Path, Path, Path, Path, bool]:
    """Return `(source_bin, adapters_dir, skill_file, man_dir, is_workspace)` for a bundle or checkout."""
    source = source.resolve()
    if source.name == "scripts" and (source.parent / "Cargo.toml").is_file():
        source = source.parent
    workspace = (source / "Cargo.toml").is_file()
    payload = source / "build" if workspace else source
    binaries = payload / "bin"
    man_dir = payload / "share" / "man" / "man1"
    if workspace and not binaries.is_dir():
        binaries = source / "target" / "release"
        man_dir = source / "man"
    elif not man_dir.is_dir() and payload.name == "build" and (payload.parent / "Cargo.toml").is_file():
        man_dir = payload.parent / "man"
    return (
        binaries,
        payload / "adapters",
        source / "skills" / "lexicon-arcana" / "SKILL.md",
        man_dir,
        workspace,
    )


def redirected(path: Path) -> bool:
    return path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction())


def same_payload(source: Path, destination: Path) -> bool:
    if redirected(destination):
        return False
    if source.is_file():
        return destination.is_file() and filecmp.cmp(source, destination, shallow=False)
    if not source.is_dir() or not destination.is_dir():
        return False
    names = {item.name for item in source.iterdir()}
    return names == {item.name for item in destination.iterdir()} and all(
        same_payload(source / name, destination / name) for name in names
    )


def overlap(first: Path, second: Path) -> bool:
    return first.is_relative_to(second) or second.is_relative_to(first)


def resolve_components(components: Sequence[str] | None, source_bin: Path | None = None) -> list[str]:
    selected = list(dict.fromkeys(components or ()))
    if not selected:
        defaults = ["lexicon", "arcana"]
        if source_bin is not None:
            defaults.extend(
                name
                for name in ("pitlord", "warlock-mcp", "scribe", "warlock")
                if (source_bin / executable_name(name)).is_file()
            )
        return defaults
    allowed = {"lexicon", "arcana", "pitlord", "warlock-mcp", "scribe", "warlock"}
    if any(component not in allowed for component in selected):
        raise ValueError("components must contain only lexicon, arcana, pitlord, warlock-mcp, scribe, or warlock")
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


def prepare_executable(path: Path) -> None:
    if platform.system() != "Windows":
        # Some ZIP extractors discard executable mode bits.
        path.chmod(path.stat().st_mode | 0o100)
        if not os.access(path, os.X_OK):
            raise ValueError(f"cannot execute {path}; choose a destination that permits execution")


def stage_directory(destination: Path, stages: set[Path]) -> Path:
    stage = Path(tempfile.mkdtemp(dir=destination.parent))
    stages.add(stage)
    return stage


def publish_adapters(staged: Path, destination: Path) -> None:
    empty = destination.is_dir()
    if empty:
        destination.rmdir()  # Only succeeds while still empty.
    try:
        staged.rename(destination)
    except BaseException:
        if empty:
            destination.mkdir(exist_ok=True)
        raise


def rollback(installed: list[tuple[Path, Path | None]], stages: set[Path]) -> None:
    failures = []
    for dst, backup in reversed(installed):
        try:
            if backup is None:
                dst.unlink(missing_ok=True)
            else:
                backup.replace(dst)
        except OSError as error:
            if backup is not None:
                stages.discard(backup.parent)  # Leave a recovery copy.
            recovery = f" (recovery copy at {backup})" if backup else ""
            failures.append(f"{dst}: {error}{recovery}")
    if failures:
        raise OSError("incomplete installation rollback: " + "; ".join(failures))


def lock_destination(dst: Path, stack: ExitStack) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    lock = dst.with_name(f".{dst.name}.warlock-install.lock")
    try:
        lock.mkdir()
    except FileExistsError as error:
        raise OSError(f"install lock already exists: {lock}") from error
    stack.callback(lock.rmdir)


def publish(files: list[tuple[Path, Path]], source_bin: Path,
            payload: tuple[Path, Path, tuple[Path, ...]] | None) -> None:
    # Hold every destination through rollback, including skills shared by
    # installations in different bin directories. Never wait on another lock.
    with ExitStack() as stack:
        staged_adapters = None
        for dst in dict.fromkeys(dst.resolve() for _, dst in files):
            lock_destination(dst, stack)
        if payload:
            adapters, destination, helpers = payload
            lock_destination(destination, stack)
            stage = stack.enter_context(tempfile.TemporaryDirectory(dir=destination.parent))
            tree = Path(stage) / "adapters"
            shutil.copytree(adapters, tree)
            for helper in helpers:
                prepare_executable(tree / helper)
            staged_adapters = (tree, destination)
        publish_files(files, source_bin, staged_adapters)


def publish_files(files: list[tuple[Path, Path]], source_bin: Path,
                  adapters: tuple[Path, Path] | None) -> None:
    stages: set[Path] = set()
    pending = []
    installed = []
    try:
        for src, dst in files:
            stage = stage_directory(dst, stages)
            staged = stage / dst.name
            shutil.copy2(src, staged)
            if src.parent == source_bin:
                prepare_executable(staged)
            backup = stage / "previous" if dst.exists() else None
            if backup:
                shutil.copy2(dst, backup)
            pending.append((staged, dst, backup))

        for staged, dst, backup in pending:
            staged.replace(dst)
            installed.append((dst, backup))
        if adapters:
            publish_adapters(*adapters)
    except BaseException as original:
        try:
            rollback(installed, stages)
        except OSError as recovery:
            raise OSError(f"installation failed: {original}. {recovery}") from original
        raise
    finally:
        for stage in stages:
            for item in stage.iterdir():
                if platform.system() == "Windows":
                    item.chmod(0o600)
                item.unlink()
            stage.rmdir()


def plan_man_files(
    man_source: Path,
    bin_dir: Path,
    selected: list[str],
    man_dir: Path | None,
    skip_man: bool,
) -> list[tuple[Path, Path]]:
    if skip_man or not man_source.is_dir():
        return []
    if man_dir is None and platform.system().lower() == "windows":
        return []
    resolved = man_dir.resolve() if man_dir is not None else default_man_dir(bin_dir)
    return [
        (man_source / f"{name}.1", resolved / f"{name}.1")
        for name in selected
        if (man_source / f"{name}.1").is_file()
    ]


def install(
    source: Path,
    bin_dir: Path,
    components: Sequence[str] | None = None,
    skill_roots: list[Path] | tuple[Path, ...] | None = None,
    adapters_dir: Path | None = None,
    man_dir: Path | None = None,
    skip_man: bool = False,
) -> None:
    source_bin, adapters, skill, man_source, is_workspace = resolve_layout(source)
    bin_dir = bin_dir.resolve()
    selected = resolve_components(components, source_bin)
    files = [(source_bin / executable_name(name), bin_dir / executable_name(name)) for name in selected]
    if {"lexicon", "arcana"}.issubset(selected):
        roots = default_skill_roots() if skill_roots is None else skill_roots
        files.extend((skill, root / "lexicon-arcana" / "SKILL.md") for root in roots)
    manuals = plan_man_files(man_source, bin_dir, selected, man_dir, skip_man)
    files.extend(manuals)
    hint = " (run python scripts/workflow.py build first)" if is_workspace else ""
    for src, dst in files:
        if not src.is_file():
            raise FileNotFoundError(f"missing install input {src}{hint}")
        if redirected(dst) or (dst.exists() and not dst.is_file()):
            raise ValueError(f"refusing to overwrite a link or non-file: {dst}")
        if is_workspace and dst.resolve().is_relative_to(adapters.parent.resolve()):
            raise ValueError(f"installation would be removed on the next build: {dst}")
        if dst.resolve() == src.resolve():
            raise ValueError(f"source and destination are identical: {dst}")
        if any(not parent.is_dir() and (parent.exists() or redirected(parent)) for parent in dst.parents):
            raise ValueError(f"invalid installation directory for {dst}")

    payload = None
    if "lexicon" in selected:
        helpers = (
            Path("go-semantic") / executable_name("lexicon-go-semantic"),
            Path("csharp") / executable_name("lexicon-csharp"),
        )
        for entry in (
            *helpers,
            Path("typescript/dist/cli.js"),
            Path("typescript/node_modules/typescript/lib/typescript.js"),
        ):
            if not (adapters / entry).is_file():
                raise FileNotFoundError(f"missing packaged adapter {adapters / entry}{hint}")
        if not (adapters / "python").is_dir():
            raise FileNotFoundError(f"missing adapter directory {adapters / 'python'}{hint}")

        target = adapters_dir if adapters_dir is not None else bin_dir / "adapters"
        if redirected(target):
            raise ValueError(f"refusing to replace an adapter link: {target}")
        destination = target.resolve()
        protected = [adapters, source_bin, skill, *(dst for _, dst in files)]
        if is_workspace:
            protected.extend([adapters.parent, adapters.parents[1] / "lexicon" / "adapters"])
        if any(overlap(destination, path.resolve()) for path in protected) or any(
            dst.resolve().is_relative_to(adapters.resolve()) for _, dst in files
        ):
            raise ValueError(f"adapter destination overlaps source or installation files: {target}")
        # Never remove a user-provided tree. An identical payload can be reused.
        if destination.is_dir() and any(destination.iterdir()):
            if not same_payload(adapters, destination):
                raise ValueError(f"choose an empty --adapters-dir to preserve {target}")
            if platform.system() != "Windows":
                for helper in helpers:
                    if not os.access(destination / helper, os.X_OK):
                        raise ValueError(f"helper is not executable: {destination / helper}; choose an empty --adapters-dir")
        else:
            if destination.exists() and not destination.is_dir():
                raise ValueError(f"adapter destination is not a directory: {target}")
            payload = (adapters, destination, helpers)

    publish(files, source_bin, payload)

    if "lexicon" in selected:
        print(f"run lexicon init --adapters \"{destination}\" in each repository to select these adapters")
        print("LEXICON_ADAPTERS also applies at init. Existing scans use the saved adapter path.")
        print("Before upgrading, back up config.json. A failed init can still change the saved path.")
    report_install(selected, bin_dir, manuals)


def report_install(selected: list[str], bin_dir: Path, manuals: list[tuple[Path, Path]]) -> None:
    print(f"installed {', '.join(selected)} to {bin_dir}")
    if manuals:
        page = manuals[0][1]
        print(f"manuals installed to {page.parent}")
        local_man = bin_dir / "man"
        if page.parent.parent == bin_dir / "share/man" and redirected(local_man) and local_man.is_dir():
            print(f"note: man may prefer older pages in the linked directory {local_man}")
        command = ["man", "-M", str(page.parent.parent), page.stem] if page.parent.name == "man1" else ["man", str(page)]
        print(f"read directly with {shlex.join(command)}")
    if not is_on_path(bin_dir):
        print(f"note: add {bin_dir} to your PATH to run commands directly")


def add_man_options(parser: argparse.ArgumentParser) -> None:
    parser.add_argument(
        "--man-dir",
        type=Path,
        default=None,
        help="directory receiving Unix man pages (default: share/man/man1 beside bin or sbin, man/man1 inside other directories)",
    )
    parser.add_argument(
        "--skip-man",
        action="store_true",
        help="install binaries without installing Unix man pages",
    )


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
        choices=("lexicon", "arcana", "pitlord", "warlock-mcp", "scribe", "warlock"),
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
    add_man_options(parser)
    args = parser.parse_args()
    try:
        bin_dir = args.bin_dir if args.bin_dir is not None else default_bin_dir()
        skill_roots = () if args.skip_skills else args.skills_dirs
        install(
            args.source,
            bin_dir,
            args.components,
            skill_roots,
            adapters_dir=args.adapters_dir,
            man_dir=args.man_dir,
            skip_man=args.skip_man,
        )
    except (OSError, ValueError) as error:
        parser.error(str(error))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
