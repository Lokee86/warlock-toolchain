#!/usr/bin/env python3
"""Root build, test, install, and release workflow for Warlock."""

from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
import platform
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path
from typing import Iterable, Sequence

if __package__:
    from .install import BUNDLE_COMPONENTS as BUILD_COMPONENTS, add_man_options, install
else:
    from install import BUNDLE_COMPONENTS as BUILD_COMPONENTS, add_man_options, install

ROOT = Path(__file__).resolve().parents[1]
PITLORD_VERSION = "v0.1.2"
DEFAULT_BUILD = ROOT / "build"
DEFAULT_DIST = ROOT / "dist"
LEGAL_FILES = ("LICENSE.md", "LICENSING.md", "THIRD_PARTY_NOTICES.md")
VERSION_PATTERN = re.compile(r"^[0-9A-Za-z][0-9A-Za-z.+_-]*$")
ARCANA_PROTOCOL = "arcana.query.v1"
ARCANA_PROTOCOL_VERSION = 1
ARCANA_REQUIRED_OPERATIONS = {
    "stats", "export_graph", "search_nodes", "neighbors", "impact", "paths", "operational_role"
}


def executable_name(name: str, platform_name: str | None = None) -> str:
    return name + ".exe" if (platform_name or platform.system()).lower() == "windows" else name


def pitlord_command() -> str:
    configured = os.environ.get("PITLORD")
    if configured:
        return configured
    for candidate in (
        ROOT / "target" / "release" / executable_name("pitlord"),
        ROOT / "target" / "debug" / executable_name("pitlord"),
    ):
        if candidate.is_file():
            return str(candidate)
    found = shutil.which("pitlord")
    if found:
        return found
    sibling = ROOT.parent / "pitlord" / "bin" / executable_name("pitlord")
    if sibling.is_file():
        return str(sibling)
    raise FileNotFoundError(
        "Pitlord is required; build the workspace binary with "
        "`cargo build --release --locked -p pitlord-cli` or set PITLORD"
    )


def target_label(platform_name: str | None = None, machine: str | None = None) -> str:
    system = (platform_name or platform.system()).lower()
    machine_name = (machine or platform.machine()).lower().replace(" ", "-")
    aliases = {"amd64": "x86_64", "x64": "x86_64", "arm64": "aarch64"}
    return f"{system}-{aliases.get(machine_name, machine_name)}"


def validate_version(version: str) -> str:
    if not VERSION_PATTERN.fullmatch(version):
        raise ValueError("version must contain only letters, numbers, '.', '+', '_', or '-'")
    return version


def validate_jobs(jobs: int) -> int:
    if jobs < 1:
        raise ValueError("jobs must be at least 1")
    return jobs


def bounded_env(jobs: int) -> dict[str, str]:
    jobs = validate_jobs(jobs)
    environment = os.environ.copy()
    environment["GOMAXPROCS"] = str(jobs)
    environment["CARGO_BUILD_JOBS"] = str(jobs)
    environment["RUST_TEST_THREADS"] = str(jobs)
    return environment


def run(command: Sequence[str], cwd: Path, env: dict[str, str] | None = None) -> None:
    print("+", " ".join(str(part) for part in command))
    subprocess.run(list(command), cwd=cwd, env=env, check=True)


def cargo_command() -> str:
    found = shutil.which("cargo")
    if found:
        return found
    candidate = Path.home() / ".cargo" / "bin" / executable_name("cargo")
    if candidate.is_file():
        return str(candidate)
    raise FileNotFoundError("cargo executable not found on PATH or in ~/.cargo/bin")


def copy_file(source: Path, destination: Path) -> None:
    if not source.is_file():
        raise FileNotFoundError(f"expected build output was not found: {source}")
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, destination)


def write_utf8(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content.encode("utf-8"))


GENERATED_MARKER = ".warlock-generated"


def checked_output(path: Path) -> Path:
    """Reject aliases before resolving the destination."""
    path = path if path.is_absolute() else Path.cwd() / path
    if sys.platform == "darwin":
        # macOS exposes system temporary directories through these fixed aliases.
        for alias in (Path("/var"), Path("/tmp")):
            target = Path("/private") / alias.name
            if (path == alias or alias in path.parents) and alias.resolve() == target:
                path = target / path.relative_to(alias)
                break
    for part in (*reversed(path.parents), path):
        try:
            info = part.lstat()
        except FileNotFoundError:
            continue
        if stat.S_ISLNK(info.st_mode) or getattr(info, "st_file_attributes", 0) & 0x400:
            raise ValueError(f"output must not contain symlinks or junctions: {part}")
    return path.resolve()


def generated_digest(root: Path) -> str:
    """Hash names and contents without following links."""
    digest = hashlib.sha256()

    def visit(directory: Path) -> None:
        for path in sorted(directory.iterdir()):
            if directory == root and path.name == GENERATED_MARKER:
                continue
            info = path.lstat()
            name = path.relative_to(root).as_posix().encode("utf-8", "surrogateescape")
            digest.update(len(name).to_bytes(8, "big") + name)
            if stat.S_ISLNK(info.st_mode):
                # Record the link itself. npm creates relative links in node_modules/.bin.
                target = os.fsencode(os.readlink(path))
                digest.update(b"L" + len(target).to_bytes(8, "big") + target)
                continue
            if getattr(info, "st_file_attributes", 0) & 0x400:
                raise ValueError(f"generated output contains a link: {path}")
            digest.update(stat.S_IMODE(info.st_mode).to_bytes(4, "big"))
            if stat.S_ISDIR(info.st_mode):
                digest.update(b"D")
                visit(path)
            elif stat.S_ISREG(info.st_mode):
                with path.open("rb") as file:
                    digest.update(b"F" + hashlib.file_digest(file, "sha256").digest())
            else:
                raise ValueError(f"generated output contains a special file: {path}")

    visit(root)
    return digest.hexdigest()


@contextmanager
def generated_output(path: Path, kind: str, protected: Sequence[Path] = ()):
    path = checked_output(path)
    if path == ROOT or path in ROOT.parents:
        raise ValueError(f"output would replace the source tree: {path}")
    for source in protected:
        source = source.resolve()
        if path == source or path in source.parents or source in path.parents:
            raise ValueError(f"output overlaps an input: {path}")
    identity = hashlib.sha256(f"{ROOT}\0{kind}\0{path}".encode()).hexdigest()
    marker = path / GENERATED_MARKER
    if path.exists():
        if not path.is_dir():
            raise ValueError(f"output is not a directory: {path}")
        if any(path.iterdir()):
            checked_output(marker)
            if not marker.is_file() or marker.read_text(encoding="ascii") != (
                identity + "\n" + generated_digest(path) + "\n"
            ):
                raise ValueError(f"refusing to replace unrecognized or modified output: {path}")
            shutil.rmtree(path)
    path.mkdir(parents=True, exist_ok=True)
    try:
        yield path
    finally:
        # A failed build can be retried if its partial output is still unchanged.
        digest = generated_digest(path)
        with marker.open("x", encoding="ascii") as file:
            file.write(identity + "\n" + digest + "\n")


def build(
    version: str,
    output: Path,
    jobs: int = 1,
    components: Sequence[str] = BUILD_COMPONENTS,
) -> Path:
    """Build selected owning components into one disposable, CPU-bounded layout."""
    validate_version(version)
    jobs = validate_jobs(jobs)
    selected = resolve_install_components(components)
    with generated_output(output, "build") as destination:
        return _build(version, destination, jobs, selected)


def _build(version: str, output: Path, jobs: int, components: Sequence[str]) -> Path:
    selected = components
    build_env = bounded_env(jobs)
    bin_dir = output / "bin"
    bin_dir.mkdir(parents=True)
    for name in LEGAL_FILES:
        copy_file(ROOT / name, output / name)

    cargo = cargo_command()
    release_env = build_env.copy()
    release_env["ARCANA_RELEASE_VERSION"] = version
    release_env["PITLORD_VERSION"] = version
    release_env["WARLOCK_MCP_VERSION"] = version
    release_env["SCRIBE_VERSION"] = version

    build = [cargo, "build", "--jobs", str(jobs), "--release", "--locked"]
    # MCP already links Arcana and Scribe. Share their dependency build.
    packages = {"arcana": "arcana", "warlock-mcp": "warlock-mcp", "scribe": "archivist-cli"}
    shared = [f"--package={package}" for name, package in packages.items() if name in selected]
    if shared:
        run([*build, *shared], ROOT, release_env)
    # Pitlord's standalone docs feature must stay out of the MCP build.
    if "pitlord" in selected:
        run([*build, "--package=pitlord-cli"], ROOT, release_env)

    for name in selected:
        binary = executable_name(name)
        copy_file(ROOT / "target" / "release" / binary, bin_dir / binary)

    if "arcana" in selected:
        package_lexicon_adapters(output, cargo, jobs, build_env)
        verify_arcana_protocol(output)
        verify_arcana_publication(output)
        copy_file(
            ROOT / "skills" / "lexicon-arcana" / "SKILL.md",
            output / "skills" / "lexicon-arcana" / "SKILL.md",
        )

    for name in selected:
        copy_file(ROOT / "man" / f"{name}.1", output / "share" / "man" / "man1" / f"{name}.1")
    verify_versions(output, version, selected)
    write_utf8(output / "VERSION", version + "\n")
    return output


def package_lexicon_adapters(
    output: Path,
    cargo: str,
    jobs: int,
    environment: dict[str, str],
) -> None:
    """Prepare runtime adapter resources without requiring a source checkout."""
    source = ROOT / "lexicon" / "adapters"
    destination = output / "adapters"
    shutil.copytree(
        source,
        destination,
        ignore=shutil.ignore_patterns(
            "__pycache__", "*.pyc", ".pytest_cache", ".tools", "bin", "obj",
            "target", "node_modules", "dist", "runtime.facts.jsonl"
        ),
    )
    semantic_runtime = destination / "go-semantic"
    if semantic_runtime.exists():
        shutil.rmtree(semantic_runtime)
    semantic_runtime.mkdir(parents=True)
    copy_file(source / "go-semantic" / "VERSION", semantic_runtime / "VERSION")
    semantic_helper = semantic_runtime / executable_name("lexicon-go-semantic")
    run(
        [
            "go", "build", "-p", str(jobs), "-trimpath", "-buildvcs=false",
            "-o", str(semantic_helper), ".",
        ],
        source / "go-semantic",
        environment,
    )
    verify_go_semantic_helper(semantic_helper)

    build_csharp(ROOT / "lexicon", destination / "csharp")
    rust_manifest = source / "rust" / "Cargo.toml"
    if rust_manifest.is_file():
        run(
            [
                cargo, "build", "--jobs", str(jobs), "--release", "--locked",
                "--manifest-path", str(rust_manifest),
            ],
            ROOT,
            environment,
        )
        copy_file(
            source / "rust" / "target" / "release" / executable_name("lexicon-rust-adapter"),
            destination / "rust" / executable_name("lexicon-rust"),
        )

    typescript = destination / "typescript"
    if (typescript / "package-lock.json").is_file():
        npm = shutil.which("npm") or shutil.which("npm.cmd")
        if not npm:
            raise FileNotFoundError("npm executable not found on PATH")
        run([npm, "ci", "--silent"], typescript, environment)
        run([npm, "run", "build", "--silent"], typescript, environment)


def dotnet_executable() -> str:
    configured = os.environ.get("LEXICON_DOTNET")
    if configured:
        if not Path(configured).is_file():
            raise FileNotFoundError(f"LEXICON_DOTNET does not exist: {configured}")
        return configured
    found = shutil.which("dotnet")
    if found:
        return found
    candidates = (
        Path("C:/Program Files/dotnet/dotnet.exe"),
        Path.home() / ".dotnet" / "dotnet",
    )
    for candidate in candidates:
        if candidate.is_file():
            return str(candidate)
    raise FileNotFoundError("dotnet executable not found")


def dotnet_runtime_identifier() -> str:
    architecture = platform.machine().lower()
    if architecture in {"amd64", "x86_64"}:
        architecture = "x64"
    elif architecture in {"arm64", "aarch64"}:
        architecture = "arm64"
    else:
        raise RuntimeError(f"unsupported .NET architecture: {architecture}")

    if sys.platform == "win32":
        operating_system = "win"
    elif sys.platform == "darwin":
        operating_system = "osx"
    elif sys.platform.startswith("linux"):
        operating_system = "linux"
    else:
        raise RuntimeError(f"unsupported .NET platform: {sys.platform}")
    return f"{operating_system}-{architecture}"


def build_csharp(repo: Path, output: Path) -> None:
    source = repo / "adapters" / "csharp"
    with tempfile.TemporaryDirectory(prefix="lexicon-csharp-") as temporary:
        work = Path(temporary) / "adapter"
        shutil.copytree(source, work, ignore=shutil.ignore_patterns("bin", "obj"))
        publish = Path(temporary) / "publish"
        run(
            [
                dotnet_executable(),
                "publish",
                "Lexicon.CSharp.csproj",
                "--configuration",
                "Release",
                "--nologo",
                "--output",
                str(publish),
                "--self-contained",
                "true",
                "--runtime",
                dotnet_runtime_identifier(),
                "-p:AssemblyName=lexicon-csharp",
                "-p:ContinuousIntegrationBuild=true",
                "-p:DebugSymbols=false",
                "-p:DebugType=None",
                "-p:Deterministic=true",
                "-p:UseAppHost=true",
            ],
            work,
        )
        executable = publish / executable_name("lexicon-csharp")
        if not executable.is_file():
            raise FileNotFoundError(f"dotnet publish did not produce {executable.name}")
        output.mkdir(parents=True, exist_ok=True)
        # Roslyn starts its MSBuild worker from a nested runtime directory.
        host = Path("BuildHost-netcore/Microsoft.CodeAnalysis.Workspaces.MSBuild.BuildHost.dll")
        if not (publish / host).is_file():
            raise FileNotFoundError(f"dotnet publish did not produce {host}")
        for path in sorted(publish.rglob("*")):
            if path.is_file() and path.suffix.lower() != ".pdb":
                copy_file(path, output / path.relative_to(publish))


def go_semantic_helper_version() -> str:
    version = (ROOT / "lexicon" / "adapters" / "go-semantic" / "VERSION").read_text(
        encoding="utf-8"
    ).strip()
    if not version:
        raise RuntimeError("Go semantic helper VERSION is empty")
    return version


def verify_go_semantic_helper(helper: Path) -> None:
    expected = f"lexicon-go-semantic {go_semantic_helper_version()}"
    completed = subprocess.run(
        [helper, "--version"],
        cwd=helper.parent,
        check=True,
        capture_output=True,
        text=True,
    )
    actual = completed.stdout.strip()
    if actual != expected:
        raise RuntimeError(f"{helper} reported {actual!r}; expected {expected!r}")


def verify_versions(build_root: Path, version: str, components: Sequence[str] = BUILD_COMPONENTS) -> None:
    """Exercise version commands for every selected build component."""
    expected = {
        "arcana": ("--version", f"Arcana {version}"),
        "pitlord": ("version", f"pitlord {version}"),
        "warlock-mcp": ("--version", f"warlock-mcp {version}"),
        "scribe": ("--version", f"scribe {version}"),
    }
    commands = [
        ([build_root / "bin" / executable_name(name), argument], value)
        for name in components
        for argument, value in [expected[name]]
    ]
    for command, expected_value in commands:
        completed = subprocess.run(command, cwd=build_root, check=True, capture_output=True, text=True)
        actual = completed.stdout.strip()
        if actual != expected_value:
            raise RuntimeError(f"{command[0]} reported {actual!r}; expected {expected_value!r}")


def verify_arcana_protocol(build_root: Path) -> None:
    """Require the built Arcana binary to satisfy the integration protocol contract."""
    arcana = build_root / "bin" / executable_name("arcana")
    with tempfile.TemporaryDirectory(prefix="warlock-protocol-") as temporary:
        root = Path(temporary)
        facts = root / "facts.tsv"
        snapshot = root / "snapshot"
        write_utf8(facts, "version\t4\n")
        subprocess.run(
            [arcana, "import-facts", "--facts", str(facts), "--output", str(snapshot)],
            cwd=build_root,
            check=True,
            capture_output=True,
            text=True,
        )
        request = json.dumps({"id": "build-capabilities", "op": "capabilities"}) + "\n"
        completed = subprocess.run(
            [arcana, "protocol", "--snapshot", str(snapshot)],
            cwd=build_root,
            input=request,
            check=True,
            capture_output=True,
            text=True,
        )
    try:
        response = json.loads(completed.stdout.strip())
    except json.JSONDecodeError as error:
        raise RuntimeError("Arcana capabilities response is malformed") from error
    if response.get("ok") is not True:
        message = response.get("error", {}).get("message", "unknown protocol error")
        raise RuntimeError(f"Arcana capabilities request failed: {message}")
    try:
        result = response["result"]
        protocol = result["protocol"]
        version = result["version"]
        operations = set(result["operations"])
    except (KeyError, TypeError) as error:
        raise RuntimeError("Arcana capabilities response is malformed") from error
    if protocol != ARCANA_PROTOCOL or version != ARCANA_PROTOCOL_VERSION:
        raise RuntimeError(
            f"Arcana protocol {protocol!r} version {version!r} is incompatible with "
            f"{ARCANA_PROTOCOL!r} version {ARCANA_PROTOCOL_VERSION}"
        )
    missing = sorted(ARCANA_REQUIRED_OPERATIONS - operations)
    if missing:
        raise RuntimeError("Arcana protocol is missing required operations: " + ", ".join(missing))


def verify_arcana_publication(build_root: Path) -> None:
    """Require a complete, repeatable Rust analysis from one packaged command."""
    arcana = build_root.resolve() / "bin" / executable_name("arcana")
    environment = os.environ.copy()
    for key in ("LEXICON_STATE_DIR", "ARCANA_STATE_DIR", "LEXICON_ADAPTERS"):
        environment.pop(key, None)
    with tempfile.TemporaryDirectory(prefix="warlock-publication-") as temporary:
        repo = Path(temporary)
        write_utf8(repo / "Cargo.toml",
                   '[package]\nname = "snapshot_smoke"\nversion = "0.1.0"\nedition = "2024"\n')
        source = repo / "src/lib.rs"
        write_utf8(source, "pub fn answer() -> u32 { 42 }\n")

        def invoke(*args):
            probe = subprocess.run(
                [arcana, *args, "--repo", repo, "--json"], cwd=repo, env=environment,
                capture_output=True, text=True, check=True, timeout=60,
            )
            return json.loads(probe.stdout)

        first = invoke("init", "--adapters", build_root.resolve() / "adapters", "--languages", "rust")
        state = repo / ".warlock/arcana/v2"
        status = invoke("status")
        if status["generation"] != first["generation"] or status["snapshot_id"] != first["snapshot_id"]:
            raise RuntimeError("Arcana status does not identify the new publication")
        manifest_path = state / "snapshots" / (first["snapshot_id"].removeprefix("sha256:") + ".json")
        manifest = json.loads(manifest_path.read_bytes())
        if not any(e["language"] == "rust" and e.get("dependency_index_id") for e in manifest["languages"]):
            raise RuntimeError("Missing Rust dependency index")
        if not (Path(status["snapshot"]) / "repository.manifest").is_file():
            raise RuntimeError("Missing published Arcana graph")
        again = invoke("scan")
        if again["outcome"] != "unchanged" or first["generation"] != again["generation"]:
            raise RuntimeError("A no-op scan changed the generation")
        write_utf8(source, "pub fn another() -> u32 { 43 }\n")
        changed = invoke("scan")
        if changed["generation"] == first["generation"] or changed["generation"] != (state / "CURRENT").read_text().strip():
            raise RuntimeError("Edited sources failed to publish a fresh generation")


def test(jobs: int = 1, *, components_only: bool = False) -> None:
    """Run policy, documentation, and component suites with bounded parallelism."""
    jobs = validate_jobs(jobs)
    environment = bounded_env(jobs)
    cargo = cargo_command()
    if not components_only:
        pitlord = pitlord_command()
        policy = "tools/pitlord/policy.json"
        run([pitlord, "validate", "--policy", policy], ROOT, environment)
        run([pitlord, "check", "--repo", ".", "--policy", policy, "--timeout", "2m"], ROOT, environment)
        run([sys.executable, "scripts/check_docs.py"], ROOT, environment)
    go_test = ["go", "test", "-p", str(jobs), "-parallel", str(jobs), "./..."]
    run(go_test, ROOT / "lexicon" / "adapters" / "go-semantic", environment)
    run(
        [sys.executable, "lexicon/adapters/csharp/tests/test_adapter.py"],
        ROOT,
        environment,
    )
    typescript = ROOT / "lexicon" / "adapters" / "typescript"
    npm = shutil.which("npm") or shutil.which("npm.cmd")
    if not npm:
        raise FileNotFoundError("npm executable not found on PATH")
    run([npm, "ci", "--silent"], typescript, environment)
    run([npm, "test", "--silent"], typescript, environment)
    for manifest in (
        ROOT / "lexicon" / "Cargo.toml",
        ROOT / "arcana" / "index" / "Cargo.toml",
        ROOT / "arcana" / "graph" / "Cargo.toml",
        ROOT / "arcana" / "Cargo.toml",
        ROOT / "lexicon" / "adapters" / "rust" / "Cargo.toml",
    ):
        run([
            cargo, "test", "--jobs", str(jobs), "--all-targets", "--locked",
            "--manifest-path", str(manifest),
            "--", "--test-threads", str(jobs),
        ], ROOT, environment)
    run([
        cargo, "test", "--jobs", str(jobs), "--all-targets", "--locked",
        "-p", "archivist-*",
        "-p", "pitlord-core", "-p", "pitlord-arcana", "-p", "pitlord-policy",
        "-p", "pitlord-scan", "-p", "pitlord-docguard", "-p", "pitlord-calibrate",
        "-p", "pitlord-report", "-p", "pitlord-cli", "-p", "warlock-operations", "-p", "warlock-mcp",
        "-p", "warlock-cli", "-p", "warlock-cli-support",
        "--", "--test-threads", str(jobs),
    ], ROOT, environment)
    # The macOS command checks use the standalone launcher beside the MCP host.
    if sys.platform == "darwin":
        run([cargo, "build", "--locked", "--jobs", str(jobs), "-p", "cerberus"], ROOT, environment)
    run([
        cargo, "test", "--jobs", str(jobs), "--all-targets", "--locked",
        "-p", "cerberus", "-p", "warlock-operations", "-p", "warlock-mcp",
        "--features", "warlock-mcp/cerberus", "--", "--test-threads", str(jobs),
    ], ROOT, environment)


def resolve_install_components(components: Sequence[str]) -> list[str]:
    selected = list(dict.fromkeys(components))
    if not selected or any(component not in BUILD_COMPONENTS for component in selected):
        raise ValueError(f"components must contain one or more of: {', '.join(BUILD_COMPONENTS)}")
    return selected


def _fixed_zip(source: Path, archive: Path) -> None:
    archive.parent.mkdir(parents=True, exist_ok=True)
    executable_names = {*BUILD_COMPONENTS, "install.py"}
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as output:
        for path in sorted(source.rglob("*")):
            if not path.is_file():
                continue
            relative = path.relative_to(source).as_posix()
            info = zipfile.ZipInfo(relative, date_time=(1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            executable = (
                path.name in executable_names
                or path.suffix.lower() == ".exe"
                or bool(path.stat().st_mode & 0o111)
            )
            mode = 0o100755 if executable else 0o100644
            info.external_attr = mode << 16
            output.writestr(info, path.read_bytes())


def _stage_files(stage: Path, files: Iterable[tuple[Path, str]], version: str) -> None:
    stage.mkdir(parents=True, exist_ok=True)
    for source, relative in files:
        copy_file(source, stage / relative)
    write_utf8(stage / "VERSION", version + "\n")


def package_artifacts(build_root: Path, output: Path, version: str, platform_name: str | None = None, machine: str | None = None) -> Path:
    """Create independent component archives, a combined archive, and SHA-256 sums."""
    validate_version(version)
    build_root = build_root.resolve()
    with generated_output(output / version, "release", (build_root,)) as release_root:
        return _package_artifacts(build_root, release_root, version, platform_name, machine)


def _package_artifacts(build_root: Path, release_root: Path, version: str, platform_name: str | None, machine: str | None) -> Path:
    target = target_label(platform_name, machine)
    exe = lambda name: executable_name(name, platform_name)
    archives: list[Path] = []

    with tempfile.TemporaryDirectory(prefix="warlock-release-") as temporary:
        staging = Path(temporary)
        common_legal = [(ROOT / name, name) for name in LEGAL_FILES]
        specs = {
            "arcana": [(build_root / "bin" / exe("arcana"), exe("arcana")), *common_legal],
        }
        pitlord = build_root / "bin" / exe("pitlord")
        if pitlord.is_file():
            specs["pitlord"] = [(pitlord, pitlord.name), *common_legal]
        man_dir = ROOT / "man"
        for component, files in specs.items():
            component_stage = staging / component
            page = man_dir / f"{component}.1"
            if page.is_file():
                files = [*files, (page, f"share/man/man1/{component}.1")]
            _stage_files(component_stage, files, version)
            if component == "arcana":
                shutil.copytree(build_root / "adapters", component_stage / "adapters")
            archive = release_root / f"{component}-{version}-{target}.zip"
            _fixed_zip(component_stage, archive)
            archives.append(archive)

        combined_stage = staging / "combined"
        _stage_files(combined_stage, common_legal, version)
        for name in BUILD_COMPONENTS:
            binary = build_root / "bin" / exe(name)
            if binary.is_file():
                copy_file(binary, combined_stage / "bin" / binary.name)
                copy_file(man_dir / f"{name}.1", combined_stage / "share" / "man" / "man1" / f"{name}.1")
        for relative in ("adapters", "skills"):
            shutil.copytree(build_root / relative, combined_stage / relative)
        copy_file(ROOT / "scripts" / "install.py", combined_stage / "install.py")
        combined_archive = release_root / f"warlock-bundle-{version}-{target}.zip"
        _fixed_zip(combined_stage, combined_archive)
        archives.append(combined_archive)

    manifest = {
        "version": version,
        "target": target,
        "artifacts": [archive.name for archive in archives],
        "combined_layout": {
            "executables": "bin/",
            "lexicon_adapters": "adapters/",
            "agent_skills": "skills/",
            "manpages": "share/man/man1/",
            "installer": "install.py",
        },
    }
    write_utf8(release_root / "release-manifest.json", json.dumps(manifest, indent=2) + "\n")
    checksum_lines = []
    for archive in sorted(archives):
        checksum = hashlib.sha256(archive.read_bytes()).hexdigest()
        checksum_lines.append(f"{checksum}  {archive.name}")
    write_utf8(release_root / "SHA256SUMS.txt", "\n".join(checksum_lines) + "\n")
    return release_root


def release(version: str, output: Path, jobs: int = 1) -> Path:
    validate_version(version)
    jobs = validate_jobs(jobs)
    output = checked_output(output)
    with tempfile.TemporaryDirectory(prefix="warlock-release-build-") as temporary:
        build_root = build(version, Path(temporary) / "build", jobs)
        release_root = package_artifacts(build_root, output, version)
        archive = release_root / f"warlock-bundle-{version}-{target_label()}.zip"
        unpacked = Path(temporary) / "unpacked"
        installed = Path(temporary) / "installed"
        with zipfile.ZipFile(archive) as bundle:
            bundle.extractall(unpacked)
        subprocess.run(
            [sys.executable, unpacked / "install.py", "--bin-dir", installed / "bin",
             "--skills-dir", installed / "skills",
             "--man-dir", installed / "share" / "man" / "man1"],
            check=True,
        )
        verify_versions(installed, version)
        run([str(installed / "bin" / executable_name("warlock-mcp")),
             "doctor", "--bundle", str(installed), "--json"], installed)
        if os.name == "nt":
            run([sys.executable, "lexicon/adapters/csharp/tests/test_adapter.py",
                 "--installed-bin", str(installed / "bin")], ROOT)
        skill = Path("skills/lexicon-arcana/SKILL.md")
        if (installed / skill).read_bytes() != (ROOT / skill).read_bytes():
            raise RuntimeError("installed Arcana skill differs from the release source")
        return release_root


def parse_args(argv: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    build_parser = subparsers.add_parser("build", help="build selected components into one disposable layout")
    build_parser.add_argument("--version", default="dev")
    build_parser.add_argument("--output", type=Path, default=DEFAULT_BUILD)
    build_parser.add_argument("--jobs", type=int, default=1, help="maximum build workers; defaults to 1")
    build_parser.add_argument("--component", action="append", choices=BUILD_COMPONENTS, dest="components", help="component to build; repeatable; defaults to all components")

    test_parser = subparsers.add_parser("test", help="run all component-owned test suites")
    test_parser.add_argument("--components-only", action="store_true", help="run the component suites when CI checks policy and docs separately")
    test_parser.add_argument("--jobs", type=int, default=1, help="maximum package and test workers; defaults to 1")

    install_parser = subparsers.add_parser("install", help="install a combined build into a selected bin directory")
    install_parser.add_argument("--source", type=Path, default=DEFAULT_BUILD)
    install_parser.add_argument("--bin-dir", type=Path, required=True)
    install_parser.add_argument("--component", action="append", choices=BUILD_COMPONENTS, dest="components", help="component to install; repeatable; includes MCP and scribe when bundled by default")
    install_parser.add_argument("--skills-dir", action="append", type=Path, dest="skills_dirs", help="agent skills root receiving lexicon-arcana/SKILL.md; repeatable; defaults to ~/.agents/skills and ~/.hermes/skills")
    install_parser.add_argument("--skip-skills", action="store_true", help="install binaries without installing the Arcana agent skill")
    add_man_options(install_parser)

    release_parser = subparsers.add_parser("release", help="test, build, package, and checksum a release")
    release_parser.add_argument("--version", required=True)
    release_parser.add_argument("--output", type=Path, default=DEFAULT_DIST)
    release_parser.add_argument("--jobs", type=int, default=1, help="maximum build and test workers; defaults to 1")

    subparsers.add_parser("smoke", help="run deterministic workflow packaging and install smoke checks")
    return parser.parse_args(argv)


def main(argv: Sequence[str] | None = None) -> int:
    args = parse_args(argv or sys.argv[1:])
    try:
        if args.command == "build":
            build(args.version, args.output, args.jobs, args.components or BUILD_COMPONENTS)
        elif args.command == "test":
            test(args.jobs, components_only=args.components_only)
        elif args.command == "install":
            skill_roots = () if args.skip_skills else args.skills_dirs
            install(
                args.source,
                args.bin_dir,
                args.components,
                skill_roots,
                man_dir=args.man_dir,
                skip_man=args.skip_man,
            )
        elif args.command == "release":
            test(args.jobs)
            release(args.version, args.output, args.jobs)
        elif args.command == "smoke":
            from test_workflow import run_smoke
            run_smoke()
    except (OSError, RuntimeError, ValueError, subprocess.SubprocessError) as error:
        print(f"workflow: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
