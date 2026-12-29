from __future__ import annotations

import json
import os
import sys
import tempfile
from pathlib import Path

from smoke_app import bundle, bundle_parser, run


def main(argv: list[str]) -> int:
    args = bundle_parser("Exercise Arcana operator commands end to end.").parse_args(argv)
    binary, adapters = bundle(args)
    os.environ.pop("ARCANA_STATE_DIR", None)
    with tempfile.TemporaryDirectory(prefix="arcana-operations-") as directory:
        temporary = Path(directory)
        repository = temporary / "repository"
        repository.mkdir()
        (repository / "main.py").write_text("def answer():\n    return 42\n", encoding="utf-8")
        (repository / "main.go").write_text("package smoke\n\nfunc Answer() int { return 42 }\n", encoding="utf-8")
        (repository / "go.mod").write_text("module example.com/smoke\n\ngo 1.26\n", encoding="utf-8")

        initialized = run(
            binary,
            "init",
            "--repo",
            str(repository),
            "--adapters",
            str(adapters),
            "--languages",
            "python,go",
            "--json",
        )
        if set(json.loads(initialized)["languages"]) != {"go", "python"}:
            raise RuntimeError(f"unexpected init output: {initialized}")

        nested = repository / "nested" / "working"
        nested.mkdir(parents=True)
        status = json.loads(run(binary, "status", "--json", cwd=nested))
        if status["enabled_languages"] != ["go", "python"]:
            raise RuntimeError(f"unexpected status output: {status}")

        run(binary, "doctor", cwd=nested)
        run(binary, "rebuild", "--languages", "go,python", cwd=nested)
        run(binary, "languages", "set", "--languages", "go,python", cwd=nested)

        export = temporary / "export"
        run(binary, "export", "--output", str(export), cwd=nested)
        for language in ("go", "python"):
            if not (export / f"{language}.jsonl").is_file():
                raise RuntimeError(f"export did not write {language}.jsonl")

        consumer_code = "import os; assert os.environ['ARCANA_GENERATION'].startswith('sha256:')"
        run(
            binary,
            "consumer",
            "add",
            "--name",
            "smoke",
            "--command",
            sys.executable,
            "--arg=-c",
            "--arg",
            consumer_code,
            "--timeout",
            "10s",
            cwd=nested,
        )
        listed = run(binary, "consumer", "list", cwd=nested)
        if listed.strip() != "smoke":
            raise RuntimeError(f"unexpected consumer list: {listed}")
        run(binary, "consumer", "run", "--name", "smoke", cwd=nested)
        run(binary, "gc", "--retain", "2", "--dry-run", cwd=nested)
        run(binary, "consumer", "remove", "--name", "smoke", cwd=nested)

    print("Arcana operational smoke test passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
