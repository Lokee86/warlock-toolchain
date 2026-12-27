from __future__ import annotations

import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

ADAPTER = Path(__file__).resolve().parents[1]
SMOKE_FIXTURE = ADAPTER / "testdata" / "smoke"
SEMANTIC_FIXTURE = ADAPTER / "testdata" / "semantic"
PROJECT_FIXTURE = ADAPTER / "testdata" / "project-graph"
PROJECT = ADAPTER / "Lexicon.CSharp.csproj"
REQUIRED_RELATIONS = {"calls", "reads", "writes", "depends-on", "extends", "implements", "overrides"}


def dotnet() -> str:
    candidates = [
        os.environ.get("LEXICON_DOTNET"),
        shutil.which("dotnet"),
        r"C:\Program Files\dotnet\dotnet.exe",
        str(Path.home() / ".dotnet" / "dotnet.exe"),
    ]
    for candidate in candidates:
        if candidate and Path(candidate).is_file():
            return candidate
    raise FileNotFoundError("dotnet SDK not found; set LEXICON_DOTNET")


def adapter_env() -> dict[str, str]:
    env = os.environ.copy()
    executable = Path(dotnet()).resolve()
    env["LEXICON_DOTNET"] = str(executable)
    env["DOTNET_ROOT"] = str(executable.parent)
    env["PATH"] = str(executable.parent) + os.pathsep + env.get("PATH", "")
    return env


def prepare_adapter() -> None:
    completed = subprocess.run(
        [dotnet(), "build", str(PROJECT), "--nologo"],
        cwd=ADAPTER,
        env=adapter_env(),
        text=True,
        capture_output=True,
    )
    if completed.returncode != 0:
        raise RuntimeError(completed.stdout + completed.stderr)


def prepare_project_fixture() -> None:
    for project in (
        PROJECT_FIXTURE / "App" / "App.csproj",
        PROJECT_FIXTURE / "Other" / "Other.csproj",
    ):
        completed = subprocess.run(
            [dotnet(), "restore", str(project), "--nologo"],
            cwd=PROJECT_FIXTURE,
            env=adapter_env(),
            text=True,
            capture_output=True,
        )
        if completed.returncode != 0:
            raise RuntimeError(completed.stdout + completed.stderr)


def run_adapter(
    repository: Path,
    output: Path,
    *scope: str,
) -> list[dict[str, object]]:
    packaged = os.environ.get("LEXICON_CSHARP_EXE")
    if packaged:
        command = [
            packaged,
            "--repo",
            str(repository),
            "--output",
            str(output),
            *scope,
        ]
    else:
        command = [
            dotnet(),
            "run",
            "--no-build",
            "--no-restore",
            "--project",
            str(PROJECT),
            "--",
            "--repo",
            str(repository),
            "--output",
            str(output),
            *scope,
        ]
    completed = subprocess.run(
        command,
        cwd=ADAPTER,
        env=adapter_env(),
        text=True,
        capture_output=True,
    )
    if completed.returncode != 0:
        raise RuntimeError(completed.stdout + completed.stderr)
    return [json.loads(line) for line in output.read_text(encoding="utf-8").splitlines() if line]


def assert_valid(records: list[dict[str, object]]) -> None:
    assert records and records[0]["record"] == "lexicon"
    nodes = {record["id"] for record in records if record.get("record") == "node"}
    for edge in (record for record in records if record.get("record") == "edge"):
        assert edge["source"] in nodes, edge
        assert edge["target"] in nodes, edge


def repository_node(records: list[dict[str, object]]) -> dict[str, object]:
    return next(
        record
        for record in records
        if record.get("record") == "node" and record.get("kind") == "repository"
    )


def assert_project_reference_resolution(records: list[dict[str, object]]) -> None:
    nodes = {
        record["id"]: record
        for record in records
        if record.get("record") == "node"
    }
    calls = [
        (nodes[edge["source"]], nodes[edge["target"]])
        for edge in records
        if edge.get("record") == "edge" and edge.get("relation") == "calls"
    ]
    matching = [
        (source, target)
        for source, target in calls
        if source.get("path") == "App/Program.cs"
        and target.get("name") == "Execute"
    ]
    assert matching, "App call to Execute was not resolved"
    assert {target["path"] for _, target in matching} == {"Lib/Worker.cs"}, matching


def assert_hidden_compile_input_is_excluded(directory: Path) -> None:
    repo = directory / "explicit-compile"
    repo.mkdir()
    project = repo / "Visible.csproj"
    project.write_text(
        """<Project Sdk="Microsoft.NET.Sdk">
        <PropertyGroup><TargetFramework>net8.0</TargetFramework></PropertyGroup>
        <ItemGroup><Compile Include=".warlock/tools/Hidden.cs" Condition="Exists('.warlock/tools/Hidden.cs')" /></ItemGroup>
        </Project>""",
        encoding="utf-8",
    )
    (repo / "Caller.cs").write_text("class Caller { void Call() => Hidden.Run(); }", encoding="utf-8")
    subprocess.run([dotnet(), "restore", str(project), "--nologo"], cwd=repo, env=adapter_env(), check=True)
    modes = ("files", "msbuild")
    clean = {mode: run_adapter(repo, directory / f"{mode}-clean.jsonl", "--project-loading", mode)
             for mode in modes}
    hidden = repo / ".warlock" / "tools" / "Hidden.cs"
    hidden.parent.mkdir(parents=True)
    hidden.write_text("class Hidden { public static void Run() {} }", encoding="utf-8")
    for mode in modes:
        result = run_adapter(repo, directory / f"{mode}-hidden.jsonl", "--project-loading", mode)
        assert_valid(result)
        assert repository_node(result)["attributes"]["analysis_mode"] == mode
        assert result == clean[mode], f"explicit bundle input changed {mode} graph"


def nodes_named(nodes: list[dict[str, object]], name: str) -> list[dict[str, object]]:
    return [node for node in nodes if node["name"] == name]


def contained_targets(
    records: list[dict[str, object]], source_id: object
) -> set[object]:
    return {
        record["target"]
        for record in records
        if record.get("record") == "edge"
        and record.get("relation") == "contains"
        and record.get("source") == source_id
    }


def assert_chained_async_outcome(
    nodes: list[dict[str, object]], records: list[dict[str, object]]
) -> None:
    # `LoadAsync().ContinueWith(t => Process(t));` shares one start position;
    # the outer operation's identity anchors at the `ContinueWith` member
    # name while its span covers the full invocation expression.
    lines = (SEMANTIC_FIXTURE / "Program.cs").read_text(encoding="utf-8").splitlines()
    line = next(index + 1 for index, text in enumerate(lines) if ".ContinueWith(" in text)
    inner_column = lines[line - 1].index("LoadAsync") + 1
    outer_column = lines[line - 1].index("ContinueWith") + 1
    inner_id = f"@semantic/outcome-operation/csharp/Program.cs:{line}:{inner_column}"
    outer_id = f"@semantic/outcome-operation/csharp/Program.cs:{line}:{outer_column}"

    outcomes = {
        node["qualified_name"]: node
        for node in nodes_named(nodes, "outcome-operation:csharp:async")
    }
    inner = outcomes.get(inner_id)
    outer = outcomes.get(outer_id)
    assert inner is not None, (inner_id, sorted(outcomes))
    assert outer is not None, (outer_id, sorted(outcomes))
    assert inner["id"] != outer["id"]

    span = outer["span"]
    assert (span["start_line"], span["start_column"]) == (line, inner_column), span
    assert span["end_column"] > lines[line - 1].index("Process(t)"), span

    consume_ids = {node["id"] for node in nodes_named(nodes, "outcome-action:consume")}
    assert contained_targets(records, inner["id"]) & consume_ids
    assert not contained_targets(records, outer["id"]) & consume_ids


def assert_semantic_facts(records: list[dict[str, object]]) -> None:
    nodes = [
        record
        for record in records
        if record.get("record") == "node" and record.get("kind") == "protocol"
    ]
    assert not any(node.get("path") == "Generated.g.cs" for node in nodes)

    names = [node["name"] for node in nodes]
    assert "semantic-capabilities:csharp:control-flow,error-handling,calls,source-spans,outcome-obligations" in names
    assert len(nodes_named(nodes, "error-handler:csharp")) == 3
    assert "error-action:propagate" in names
    assert "error-action:record" in names
    assert "error-flow:continuation" in names

    outcomes = nodes_named(nodes, "outcome-operation:csharp:async")
    consumes = nodes_named(nodes, "outcome-action:consume")
    assert len(outcomes) >= 4, outcomes
    # Bare `DoWorkAsync();` and the discarded `LoadAsync().ContinueWith(...)`
    # continuation are the only unobserved outcomes.
    assert len(consumes) == len(outcomes) - 2, (len(outcomes), len(consumes))
    assert_chained_async_outcome(nodes, records)


def smoke_packaged_msbuild() -> int:
    if not os.environ.get("LEXICON_CSHARP_EXE"):
        raise RuntimeError("LEXICON_CSHARP_EXE must point at a packaged lexicon-csharp executable")
    prepare_project_fixture()
    with tempfile.TemporaryDirectory(prefix="lexicon-csharp-packaged-") as temporary:
        output = Path(temporary) / "msbuild.jsonl"
        result = run_adapter(
            PROJECT_FIXTURE,
            output,
            "--project-loading",
            "msbuild",
        )
        assert_valid(result)
        attributes = repository_node(result)["attributes"]
        assert attributes["analysis_mode"] == "msbuild", attributes
        assert attributes["project_count"] >= 3, attributes
        assert_project_reference_resolution(result)
    print("C# packaged adapter MSBuild smoke passed")
    return 0


def main() -> int:
    if os.environ.get("LEXICON_CSHARP_EXE"):
        return smoke_packaged_msbuild()
    prepare_adapter()
    prepare_project_fixture()
    with tempfile.TemporaryDirectory(prefix="lexicon-csharp-test-") as temporary:
        directory = Path(temporary)
        assert_hidden_compile_input_is_excluded(directory)
        first_path = directory / "first.jsonl"
        second_path = directory / "second.jsonl"
        incremental_path = directory / "incremental.jsonl"
        project_path = directory / "project.jsonl"
        project_second_path = directory / "project-second.jsonl"
        fallback_path = directory / "fallback.jsonl"
        sharded_path = directory / "sharded.jsonl"

        checkout = directory / "checkout"
        shutil.copytree(SMOKE_FIXTURE, checkout)
        clean = run_adapter(checkout, directory / "clean.jsonl")
        bundled = checkout / ".warlock" / "tools" / "adapters" / "csharp"
        bundled.mkdir(parents=True)
        (bundled / "Hidden.cs").write_text("class Hidden {}", encoding="utf-8")
        (bundled / "Hidden.csproj").write_text("<Project />", encoding="utf-8")
        assert run_adapter(checkout, directory / "bundled.jsonl") == clean

        first = run_adapter(SMOKE_FIXTURE, first_path)
        second = run_adapter(SMOKE_FIXTURE, second_path)
        assert first_path.read_bytes() == second_path.read_bytes()
        assert_valid(first)
        relations = {record["relation"] for record in first if record.get("record") == "edge"}
        assert REQUIRED_RELATIONS <= relations, sorted(REQUIRED_RELATIONS - relations)
        assert repository_node(first)["attributes"]["analysis_mode"] == "files"

        incremental = run_adapter(
            SMOKE_FIXTURE,
            incremental_path,
            "--changed-file",
            "Program.cs",
        )
        assert_valid(incremental)
        header = incremental[0]
        assert header["mode"] == "incremental"
        assert header["changed_files"] == ["Program.cs"]
        assert header["removed_files"] == []
        assert header["shared_complete"] is True

        project = run_adapter(
            PROJECT_FIXTURE,
            project_path,
            "--project-loading",
            "msbuild",
        )
        assert_valid(project)
        attributes = repository_node(project)["attributes"]
        assert attributes["analysis_mode"] == "msbuild", attributes
        assert attributes["project_count"] >= 3, attributes
        assert_project_reference_resolution(project)
        project_second = run_adapter(
            PROJECT_FIXTURE,
            project_second_path,
            "--project-loading",
            "msbuild",
        )
        assert project_path.read_bytes() == project_second_path.read_bytes()
        assert_project_reference_resolution(project_second)

        fallback = run_adapter(
            PROJECT_FIXTURE,
            fallback_path,
            "--project-loading",
            "files",
        )
        assert_valid(fallback)
        assert repository_node(fallback)["attributes"]["analysis_mode"] == "files"

        sharded_root = directory / "sharded"
        sharded_root.mkdir()
        for index in range(513):
            (sharded_root / f"Type{index:04d}.cs").write_text(
                f"internal static class Type{index:04d} {{ internal static int Value => {index}; }}\n",
                encoding="utf-8",
            )
        sharded = run_adapter(
            sharded_root,
            sharded_path,
            "--project-loading",
            "files",
        )
        assert_valid(sharded)
        sharded_attributes = repository_node(sharded)["attributes"]
        assert sharded_attributes["analysis_mode"] == "files"
        assert sharded_attributes["compilation_count"] == 2, sharded_attributes

        semantic = run_adapter(SEMANTIC_FIXTURE, directory / "semantic.jsonl")
        assert_valid(semantic)
        assert_semantic_facts(semantic)

    print("C# adapter smoke, MSBuild graph, sharding, determinism, relation, and incremental checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
