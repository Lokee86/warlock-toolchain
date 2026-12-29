from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import tempfile
import time
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]


def bundle_parser(description: str) -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=description)
    parser.add_argument("--distribution", type=Path, default=ROOT / "build")
    parser.add_argument("--binary", type=Path, help="override the Arcana executable")
    parser.add_argument("--adapters", type=Path, help="override the packaged adapter directory")
    return parser


def bundle(args: argparse.Namespace) -> tuple[Path, Path]:
    executable = "arcana.exe" if os.name == "nt" else "arcana"
    binary = (args.binary or args.distribution / "bin" / executable).resolve()
    adapters = (args.adapters or args.distribution / "adapters").resolve()
    if not binary.is_file() or not adapters.is_dir():
        raise RuntimeError(f"Arcana bundle unavailable: {binary}, {adapters}")
    return binary, adapters


def run(binary: Path, *arguments: str, cwd: Path | None = None) -> str:
    result = subprocess.run(
        [str(binary), *arguments], cwd=cwd, capture_output=True, text=True, timeout=120
    )
    if result.returncode != 0:
        raise RuntimeError(result.stdout + result.stderr)
    return result.stdout


def wait_for_change(path: Path, previous: bytes, watch: subprocess.Popen[bytes]) -> None:
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if watch.poll() is not None:
            raise RuntimeError(f"watch exited with status {watch.returncode}")
        if path.exists() and path.read_bytes() != previous:
            return
        time.sleep(0.1)
    raise RuntimeError(f"file did not change: {path}")


def load_snapshot(root: Path) -> tuple[str, dict[str, object]]:
    generation = (root / "CURRENT").read_text(encoding="utf-8").strip()
    generation_dir = root / "generations" / generation.removeprefix("sha256:")
    publication = json.loads((generation_dir / "manifest.json").read_text(encoding="utf-8"))
    snapshot_id = publication["snapshot_id"]
    graph_snapshot = (generation_dir / "graph" / "lexicon.snapshot").read_text(encoding="utf-8").strip()
    if graph_snapshot != snapshot_id:
        raise RuntimeError("CURRENT graph and fact snapshot differ")
    manifest_path = root / "snapshots" / f"{snapshot_id.removeprefix('sha256:')}.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    return snapshot_id, manifest


def validate_snapshot(root: Path) -> tuple[str, dict[str, object]]:
    snapshot_id, manifest = load_snapshot(root)
    for language in manifest["languages"]:
        object_ids = [file["object_id"] for file in language["files"]]
        shared = language.get("shared_object_id")
        if shared:
            object_ids.append(shared)
        for object_id in object_ids:
            digest = object_id.removeprefix("sha256:")
            if not (root / "objects" / digest[:2] / digest[2:]).is_file():
                raise RuntimeError(f"missing fact object: {object_id}")
    return snapshot_id, manifest


def file_objects(manifest: dict[str, object]) -> dict[tuple[str, str], str]:
    result: dict[tuple[str, str], str] = {}
    for language in manifest["languages"]:
        for file in language["files"]:
            result[(language["language"], file["path"])] = file["object_id"]
    return result


def make_repository(temporary: Path) -> tuple[Path, Path]:
    repository = temporary / "repository"
    repository.mkdir()
    source = repository / "main.py"
    source.write_text("def answer():\n    return 42\n", encoding="utf-8")
    (repository / "helper.py").write_text("def helper():\n    return 7\n", encoding="utf-8")
    (repository / "main.rb").write_text("def answer = 42\n", encoding="utf-8")
    (repository / "main.gd").write_text("extends Node\nfunc answer():\n    return 42\n", encoding="utf-8")
    (repository / "main.lss").write_text("Public Function Answer() As Integer\n    Answer = 42\nEnd Function\n", encoding="utf-8")
    (repository / "main.go").write_text("package smoke\n\nfunc Answer() int { return 42 }\n", encoding="utf-8")
    (repository / "go.mod").write_text("module example.com/smoke\n\ngo 1.26\n", encoding="utf-8")
    (repository / "main.c").write_text("int answer(void) { return 42; }\n", encoding="utf-8")
    (repository / "app.ts").write_text("export function answer(): number { return 42; }\n", encoding="utf-8")
    (repository / "package.json").write_text('{"name":"lexicon-smoke","private":true}\n', encoding="utf-8")
    (repository / "src").mkdir()
    (repository / "src" / "lib.rs").write_text("pub fn answer() -> i32 { 42 }\n", encoding="utf-8")
    (repository / "Cargo.toml").write_text(
        '[package]\nname = "lexicon-smoke"\nversion = "0.1.0"\nedition = "2024"\n',
        encoding="utf-8",
    )

    return repository, source


def check_incremental(binary, selection, state, source, repository, initial_id, initial_manifest):
    source.write_text("def answer():\n    return 43\n", encoding="utf-8")
    updated = json.loads(run(binary, "scan", *selection, "--json"))
    updated_id, updated_manifest = validate_snapshot(state)
    if updated["languages"] != ["python"] or updated["changed"] != 1:
        raise RuntimeError(f"unexpected Python scan report: {updated}")
    if updated_id == initial_id or updated["snapshot_id"] != updated_id:
        raise RuntimeError("source change did not publish a new snapshot")
    initial_objects = file_objects(initial_manifest)
    updated_objects = file_objects(updated_manifest)
    if initial_objects[("ruby", "main.rb")] != updated_objects[("ruby", "main.rb")]:
        raise RuntimeError("unchanged Ruby fact object was not reused")
    if initial_objects[("python", "helper.py")] != updated_objects[("python", "helper.py")]:
        raise RuntimeError("unchanged Python fact object was not reused")

    incremental_updates = (
        ("c-family", repository / "main.c", "int answer(void) { return 43; }\n"),
        ("ruby", repository / "main.rb", "def answer = 43\n"),
        ("gdscript", repository / "main.gd", "extends Node\nfunc answer():\n    return 43\n"),
        ("go", repository / "main.go", "package smoke\n\nfunc Answer() int { return 43 }\n"),
        ("typescript", repository / "app.ts", "export function answer(): number { return 43; }\n"),
        ("rust", repository / "src" / "lib.rs", "pub fn answer() -> i32 { 43 }\n"),
    )
    for language, path, content in incremental_updates:
        path.write_text(content, encoding="utf-8")
        result = json.loads(run(binary, "scan", *selection, "--json"))
        next_id, _ = validate_snapshot(state)
        if result["languages"] != [language] or result["changed"] != 1:
            raise RuntimeError(f"unexpected {language} scan report: {result}")
        if next_id == updated_id or result["snapshot_id"] != next_id:
            raise RuntimeError(f"edit did not publish {language} facts")
        updated_id = next_id



def main() -> int:
    args = bundle_parser("Exercise Arcana publication and watch end to end.").parse_args()
    binary, adapters = bundle(args)
    with tempfile.TemporaryDirectory(prefix="arcana-smoke-") as directory:
        temporary = Path(directory)
        repository, source = make_repository(temporary)

        state_base = temporary / "analysis"
        state = state_base / "v2"
        selection = ("--repo", str(repository), "--state", str(state_base))
        initialized = json.loads(run(binary, "init", *selection, "--adapters", str(adapters), "--json"))
        initial_id, initial_manifest = validate_snapshot(state)
        if initialized["snapshot_id"] != initial_id:
            raise RuntimeError("init report disagrees with CURRENT")
        languages = {entry["language"] for entry in initial_manifest["languages"]}
        expected = {"c-family", "gdscript", "go", "interstack", "lotusscript", "python", "ruby", "rust", "typescript"}
        if languages != expected:
            raise RuntimeError(f"unexpected snapshot languages: {sorted(languages)}")

        check_incremental(binary, selection, state, source, repository, initial_id, initial_manifest)

        current_path = state / "CURRENT"
        banner = temporary / "watch.log"
        with banner.open("wb") as output:
            watch = subprocess.Popen(
                [str(binary), "watch", *selection, "--debounce", "50ms", "--reconcile", "5s"],
                stdout=output,
            )
        try:
            wait_for_change(banner, b"", watch)
            if not banner.read_bytes().startswith(b"Arcana watching "):
                raise RuntimeError("watch did not report readiness")
            before_snapshot = current_path.read_bytes()
            source.write_text("def answer():\n    return 44\n", encoding="utf-8")
            wait_for_change(current_path, before_snapshot, watch)
            _, watched = validate_snapshot(state)
            digest = "sha256:" + hashlib.sha256(source.read_bytes()).hexdigest()
            if not any(entry["path"] == source.name and entry["content_id"] == digest
                       for language in watched["languages"] for entry in language["files"]):
                raise RuntimeError("watch did not publish the new Python source")
        finally:
            watch.terminate()
            try:
                watch.wait(timeout=5)
            except subprocess.TimeoutExpired:
                watch.kill()
                watch.wait(timeout=5)

        expected_paths = {"main.py", "helper.py", "main.rb", "main.gd", "main.lss", "main.go",
                          "go.mod", "main.c", "app.ts", "package.json", "src", "src/lib.rs", "Cargo.toml"}
        actual_paths = {path.relative_to(repository).as_posix() for path in repository.rglob("*")}
        if actual_paths != expected_paths:
            raise RuntimeError(f"Arcana changed the source tree: {actual_paths ^ expected_paths}")

    print("Arcana publication and watch smoke test passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
