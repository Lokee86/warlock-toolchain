#!/usr/bin/env python3
"""Reproducible scale benchmark for Lexicon + Arcana release binaries.

Generates a deterministic git-initialized multi-language corpus in a temporary
directory and measures cold initialization plus incremental edit/add/rename/
delete scans, asserting that scoped adapters never fall back to full analysis.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

if __package__:
    from .process_rss import TreeRssSampler
else:
    from process_rss import TreeRssSampler

ROOT = Path(__file__).resolve().parents[1]
SUPPORTED_LANGUAGES = ("rust", "python", "blood")
PRESETS = {"quick": 60, "scale": 1500}
DEFAULT_FILES = 300
PERF = re.compile(r"^\[lexicon-perf\] stage=([^ ]+) elapsed_ms=([0-9.]+)(.*)$")
EXE_SUFFIX = ".exe" if os.name == "nt" else ""


# --------------------------------------------------------------------------
# Deterministic corpus generation
# --------------------------------------------------------------------------


def rust_module(index: int, total: int) -> str:
    lines = [
        f"//! Scale benchmark module m{index:04}.",
        "",
    ]
    if index + 1 < total:
        lines.append(f"use crate::m{index + 1:04}::offset_{index + 1:04};")
    else:
        lines.append("use std::fmt::Write as _;")
    lines += [
        "",
        f"pub struct Metrics{index:04} {{",
        "    pub count: u32,",
        "    pub label: String,",
        "}",
        "",
        f"impl Metrics{index:04} {{",
        "    pub fn new(count: u32) -> Self {",
        '        Self { count, label: format!("module") }',
        "    }",
        "",
        "    pub fn bump(&mut self, delta: u32) -> u32 {",
        "        self.count += delta;",
        "        self.count",
        "    }",
        "}",
        "",
        f"pub fn offset_{index:04}() -> u32 {{",
        f"    {index}",
        "}",
        "",
        f"pub fn parse_{index:04}(input: &str) -> Result<u32, String> {{",
        "    let value = input.trim().parse::<u32>().map_err(|err| err.to_string())?;",
        "    if value > u32::MAX / 2 {",
        '        return Err(format!("value {value} out of range"));',
        "    }",
    ]
    if index + 1 < total:
        lines.append(f"    Ok(value + offset_{index + 1:04}())")
    else:
        lines.append('    let mut out = String::new();\n    let _ = write!(out, "{value}");\n    Ok(value + out.len() as u32)')
    lines += [
        "}",
        "",
        f"pub fn run_{index:04}(input: u32) -> u32 {{",
        f"    let mut metrics = Metrics{index:04}::new(input);",
        f"    let parsed = parse_{index:04}(&input.to_string()).unwrap_or_default();",
        "    metrics.bump(parsed);",
        f"    helper_{index:04}_0(metrics.count)",
        "}",
    ]
    helper = 0
    while len(lines) < 63:
        lines += [
            "",
            f"fn helper_{index:04}_{helper}(seed: u32) -> u32 {{",
            f"    seed.wrapping_mul(31).wrapping_add({helper})",
            "}",
        ]
        helper += 1
    return "\n".join(lines) + "\n"


def python_module(index: int, total: int) -> str:
    lines = [
        f'"""Scale benchmark module m{index:04}."""',
        "",
    ]
    if index + 1 < total:
        lines.append(f"from pkg import m{index + 1:04}")
        lines.append("")
    lines += [
        f"def offset_{index:04}() -> int:",
        f"    return {index}",
        "",
        "",
        f"def normalize_{index:04}(value: object) -> int:",
        "    try:",
        "        result = int(value)",  # type: ignore[arg-type]
    ]
    if index + 1 < total:
        lines.append(f"        result += m{index + 1:04}.offset_{index + 1:04}()")
    lines += [
        "    except (TypeError, ValueError):",
        "        return -1",
        "    if result < 0:",
        '        raise ValueError("negative result")',
        "    return result",
        "",
        "",
        f"class Metrics{index:04}:",
        "    def __init__(self, count: int) -> None:",
        "        self.count = count",
        '        self.label = "module"',
        "",
        "    def bump(self, delta: int) -> int:",
        "        self.count += delta",
        "        return self.count",
        "",
        "",
        f"def run_{index:04}(value: int) -> int:",
        f"    metrics = Metrics{index:04}(value)",
        f"    metrics.bump(normalize_{index:04}(value))",
        f"    return helper_{index:04}_0(metrics.count)",
    ]
    helper = 0
    while len(lines) < 63:
        lines += [
            "",
            "",
            f"def helper_{index:04}_{helper}(seed: int) -> int:",
            f"    return seed * 31 + {helper}",
        ]
        helper += 1
    return "\n".join(lines) + "\n"


def blood_module(index: int) -> str:
    lines = [
        f"namespace bench.m{index:04};",
        "",
        f"const BASE_{index:04}: i32 = {index};",
        "",
        f"fn offset_{index:04}() -> i32 {{",
        f"    BASE_{index:04}",
        "}",
        "",
        f"struct Metrics{index:04} {{",
        "    count: i32,",
        "    total: i32,",
        "}",
    ]
    helper = 0
    while len(lines) < 63:
        lines += [
            "",
            f"fn helper_{index:04}_{helper}(seed: i32) -> i32 {{",
            f"    seed + {helper}",
            "}",
        ]
        helper += 1
    return "\n".join(lines) + "\n"


def write_source(root: Path, relative: str, content: str) -> Path:
    path = root.joinpath(*relative.split("/"))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8", newline="\n")
    return path


def per_language_files(total: int, languages: list[str]) -> dict[str, int]:
    base, extra = divmod(total, len(languages))
    return {
        language: base + (1 if position < extra else 0)
        for position, language in enumerate(languages)
    }


def generate_corpus(root: Path, files: int, languages: list[str]) -> dict[str, int]:
    """Write the deterministic corpus; returns source line counts per language."""
    counts = per_language_files(files, languages)
    loc: dict[str, int] = {}
    for language, count in counts.items():
        lines = 0
        if language == "rust":
            write_source(root, "Cargo.toml", '[package]\nname = "bench"\nversion = "0.1.0"\nedition = "2021"\n')
            modules = "".join(f"pub mod m{index:04};\n" for index in range(count))
            lines += write_source(root, "src/lib.rs", f"//! Scale benchmark crate.\n\n{modules}").read_text(encoding="utf-8").count("\n")
            for index in range(count):
                content = rust_module(index, count)
                lines += content.count("\n")
                write_source(root, f"src/m{index:04}.rs", content)
        elif language == "python":
            write_source(root, "pyproject.toml", '[project]\nname = "bench"\nversion = "0.1.0"\n')
            write_source(root, "pkg/__init__.py", "")
            for index in range(count):
                content = python_module(index, count)
                lines += content.count("\n")
                write_source(root, f"pkg/m{index:04}.py", content)
        elif language == "blood":
            write_source(root, "workspace.blood", 'Workspace {\n    members: ["pkg"],\n}\n')
            write_source(
                root,
                "pkg/package.blood",
                'Package {\n    name: "pkg",\n    entry: "src/main.blood",\n}\n',
            )
            lines += 2
            write_source(root, "pkg/src/main.blood", "namespace bench.main;\nfn main() {}\n")
            for index in range(count):
                content = blood_module(index)
                lines += content.count("\n")
                write_source(root, f"pkg/src/m{index:04}.blood", content)
        loc[language] = lines
    return loc


def git_init(root: Path) -> None:
    def git(*arguments: str) -> None:
        subprocess.run(
            ["git", "-C", str(root), *arguments],
            check=True,
            capture_output=True,
            text=True,
        )

    git("init", "-q")
    git("add", "-A")
    git(
        "-c",
        "user.name=bench",
        "-c",
        "user.email=bench@example.com",
        "commit",
        "-qm",
        "corpus",
    )


# --------------------------------------------------------------------------
# Measurement plumbing
# --------------------------------------------------------------------------


def run_timed(
    command: list[str],
    env: dict[str, str],
) -> dict[str, object]:
    """Run *command*, sampling process-tree peak RSS; returns measurements."""
    with tempfile.TemporaryDirectory(prefix="benchmark-scale-io-") as raw:
        stdout_path = Path(raw) / "stdout.txt"
        stderr_path = Path(raw) / "stderr.txt"
        started = time.perf_counter()
        with stdout_path.open("w", encoding="utf-8") as stdout, stderr_path.open(
            "w", encoding="utf-8"
        ) as stderr:
            process = subprocess.Popen(
                command,
                env=env,
                stdout=stdout,
                stderr=stderr,
                text=True,
            )
            sampler = TreeRssSampler(process)
            try:
                return_code = process.wait()
                wall_ms = (time.perf_counter() - started) * 1000.0
            finally:
                peak_rss, complete = sampler.stop()
        stderr_text = stderr_path.read_text(encoding="utf-8")
    if return_code != 0:
        raise RuntimeError(
            f"command failed ({return_code}): {' '.join(command)}\n{stderr_text}"
        )
    return {
        "wall_ms": wall_ms,
        "peak_rss_mb": round((peak_rss or 0) / (1024 * 1024), 1),
        "rss_complete": complete,
        "stderr": stderr_text,
    }


def adapter_modes(perf_stderr: str) -> dict[str, set[str]]:
    """Map each language to the adapter modes observed in perf output."""
    modes: dict[str, set[str]] = {}
    for line in perf_stderr.splitlines():
        match = PERF.match(line.strip())
        if not match:
            continue
        stage = match.group(1)
        if not stage.startswith("scan.adapter."):
            continue
        _prefix, language, mode = stage.rsplit(".", 2)
        modes.setdefault(language, set()).add(mode)
    return modes


def incremental_violations(modes: dict[str, set[str]], languages: list[str]) -> list[str]:
    failures: list[str] = []
    for language in languages:
        seen = modes.get(language, set())
        if "incremental" not in seen:
            failures.append(f"{language}: missing scan.adapter.{language}.incremental stage")
        if "full" in seen:
            failures.append(f"{language}: unexpected scan.adapter.{language}.full fallback")
    return failures


# --------------------------------------------------------------------------
# Binary resolution and benchmark driver
# --------------------------------------------------------------------------


def resolve_binary(name: str, explicit: str | None) -> Path:
    if explicit:
        path = Path(explicit)
        if not path.is_file():
            raise SystemExit(f"{name} binary not found: {path}")
        return path
    bundled = ROOT / "build" / "bin" / f"{name}{EXE_SUFFIX}"
    release = ROOT / "target" / "release" / f"{name}{EXE_SUFFIX}"
    for candidate in (bundled, release):
        if candidate.is_file():
            return candidate
    raise SystemExit(
        f"{name} binary not found; build it or pass --{name} (checked {bundled}, {release})"
    )


def lexicon_env() -> dict[str, str]:
    env = os.environ.copy()
    for key in ("LEXICON_STATE_DIR", "ARCANA_STATE_DIR", "WARLOCK_STATE_DIR"):
        env.pop(key, None)
    env["LEXICON_PERF"] = "1"
    return env


def mutation_files(language: str) -> tuple[str, str]:
    return {
        "rust": ("src/added0.rs", "src/renamed0.rs"),
        "python": ("pkg/added0.py", "pkg/renamed0.py"),
        "blood": ("pkg/src/added0.blood", "pkg/src/renamed0.blood"),
    }[language]


def added_source(language: str) -> str:
    return {
        "rust": "pub fn added() -> u32 {\n    42\n}\n",
        "python": "def added() -> int:\n    return 42\n",
        "blood": "namespace bench.added0;\nfn added() -> i32 {\n    42\n}\n",
    }[language]


def edit_source(root: Path, language: str) -> None:
    path, comment = {
        "rust": ("src/m0000.rs", "// marker_edit_m0000"),
        "python": ("pkg/m0000.py", "# marker_edit_m0000"),
        "blood": ("pkg/src/m0000.blood", "// marker_edit_m0000"),
    }[language]
    target = root.joinpath(*path.split("/"))
    content = target.read_text(encoding="utf-8")
    target.write_text(f"{content}\n{comment}\n", encoding="utf-8", newline="\n")


def scan_and_sync(
    corpus: Path,
    lexicon: Path,
    arcana: Path,
    languages: list[str],
    label: str,
) -> dict[str, object]:
    env = lexicon_env()
    lexicon_run = run_timed([str(lexicon), "scan", "--repo", str(corpus)], env)
    modes = adapter_modes(str(lexicon_run["stderr"]))
    violations = incremental_violations(modes, languages)
    if violations:
        raise RuntimeError(f"{label}: incremental violations: {'; '.join(violations)}")
    arcana_run = run_timed([str(arcana), "sync", "--repo", str(corpus)], env)
    return {
        "phase": label,
        "lexicon_ms": round(float(lexicon_run["wall_ms"]), 1),
        "lexicon_rss_mb": lexicon_run["peak_rss_mb"],
        "lexicon_modes": {language: sorted(modes.get(language, ())) for language in languages},
        "arcana_ms": round(float(arcana_run["wall_ms"]), 1),
        "arcana_rss_mb": arcana_run["peak_rss_mb"],
    }


def run_benchmark(args: argparse.Namespace) -> dict[str, object]:
    languages = args.languages
    files = args.files
    lexicon = resolve_binary("lexicon", args.lexicon)
    arcana = resolve_binary("arcana", args.arcana)
    env = lexicon_env()

    with tempfile.TemporaryDirectory(prefix="lexicon-scale-") as raw:
        corpus = Path(raw) / "corpus"
        corpus.mkdir(parents=True)
        loc = generate_corpus(corpus, files, languages)
        total_loc = sum(loc.values())
        git_init(corpus)

        phases: list[dict[str, object]] = []

        init_run = run_timed(
            [
                str(lexicon),
                "init",
                "--repo",
                str(corpus),
                "--languages",
                ",".join(languages),
            ],
            env,
        )
        scan_run = run_timed([str(lexicon), "scan", "--repo", str(corpus)], env)
        cold_ms = float(init_run["wall_ms"]) + float(scan_run["wall_ms"])
        phases.append(
            {
                "phase": "cold init+scan",
                "lexicon_ms": round(cold_ms, 1),
                "lexicon_rss_mb": max(
                    float(init_run["peak_rss_mb"]), float(scan_run["peak_rss_mb"])
                ),
                "lexicon_modes": {
                    language: sorted(adapter_modes(str(init_run["stderr"])).get(language, ()))
                    for language in languages
                },
                "loc_per_s": round(total_loc / (cold_ms / 1000.0)),
            }
        )

        sync_run = run_timed([str(arcana), "sync", "--repo", str(corpus)], env)
        phases.append(
            {
                "phase": "cold arcana sync",
                "arcana_ms": round(float(sync_run["wall_ms"]), 1),
                "arcana_rss_mb": sync_run["peak_rss_mb"],
            }
        )

        for language in languages:
            edit_source(corpus, language)
        phases.append(scan_and_sync(corpus, lexicon, arcana, languages, "edit (M)"))

        added = {}
        for language in languages:
            added_path, _ = mutation_files(language)
            added[language] = write_source(corpus, added_path, added_source(language))
        phases.append(scan_and_sync(corpus, lexicon, arcana, languages, "add (A)"))

        for language in languages:
            added_path, renamed_path = mutation_files(language)
            corpus.joinpath(*added_path.split("/")).rename(corpus.joinpath(*renamed_path.split("/")))
        phases.append(scan_and_sync(corpus, lexicon, arcana, languages, "rename (R)"))

        for language in languages:
            _added_path, renamed_path = mutation_files(language)
            corpus.joinpath(*renamed_path.split("/")).unlink()
        phases.append(scan_and_sync(corpus, lexicon, arcana, languages, "delete (D)"))

    return {
        "files": files,
        "languages": languages,
        "loc": total_loc,
        "lexicon": str(lexicon),
        "arcana": str(arcana),
        "phases": phases,
    }


# --------------------------------------------------------------------------
# Output
# --------------------------------------------------------------------------


def markdown_table(result: dict[str, object]) -> str:
    lines = [
        "| Phase | Lexicon ms | LOC/s | Lexicon peak RSS MB | Arcana ms | Arcana peak RSS MB |",
        "| --- | ---: | ---: | ---: | ---: | ---: |",
    ]
    for phase in result["phases"]:  # type: ignore[index]
        lines.append(
            "| {phase} | {lexicon_ms} | {loc} | {lexicon_rss} | {arcana_ms} | {arcana_rss} |".format(
                phase=phase["phase"],
                lexicon_ms=phase.get("lexicon_ms", "—"),
                loc=phase.get("loc_per_s", "—"),
                lexicon_rss=phase.get("lexicon_rss_mb", "—"),
                arcana_ms=phase.get("arcana_ms", "—"),
                arcana_rss=phase.get("arcana_rss_mb", "—"),
            )
        )
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--files", type=int, default=None)
    parser.add_argument("--quick", action="store_true", help=f"preset: {PRESETS['quick']} files")
    parser.add_argument("--scale", action="store_true", help=f"preset: {PRESETS['scale']} files")
    parser.add_argument("--languages", type=str, default=",".join(SUPPORTED_LANGUAGES))
    parser.add_argument("--lexicon", type=str, default=None)
    parser.add_argument("--arcana", type=str, default=None)
    parser.add_argument("--json", type=Path, default=None)
    parser.add_argument("--markdown", action="store_true")
    args = parser.parse_args()

    if args.files is None:
        args.files = PRESETS["scale"] if args.scale else PRESETS["quick"] if args.quick else DEFAULT_FILES
    languages = [item.strip() for item in args.languages.split(",") if item.strip()]
    unknown = [language for language in languages if language not in SUPPORTED_LANGUAGES]
    if unknown:
        parser.error(f"unsupported languages: {', '.join(unknown)} (supported: {', '.join(SUPPORTED_LANGUAGES)})")
    if not languages:
        parser.error("--languages selects at least one language")
    args.languages = languages

    result = run_benchmark(args)
    if args.json:
        args.json.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    if args.markdown:
        print(markdown_table(result))
    else:
        print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
