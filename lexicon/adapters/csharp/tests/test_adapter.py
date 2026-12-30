from __future__ import annotations

import argparse
import ctypes
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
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


def run_logged(
    command: list[str], *, cwd: Path, env: dict[str, str],
) -> subprocess.CompletedProcess[str]:
    # A failed MSBuild launch can leave a worker holding inherited pipe
    # handles. Read the log after the process exits, without waiting for EOF.
    with tempfile.TemporaryFile(mode="w+", encoding="utf-8", errors="replace") as log:
        completed = subprocess.run(
            command, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT,
        )
        log.seek(0)
        return subprocess.CompletedProcess(
            completed.args, completed.returncode, log.read(), None,
        )


def prepare_adapter() -> None:
    completed = run_logged(
        [dotnet(), "build", str(PROJECT), "--nologo"],
        cwd=ADAPTER,
        env=adapter_env(),
    )
    if completed.returncode != 0:
        raise RuntimeError(completed.stdout)


def prepare_project_fixture() -> None:
    for project in (
        PROJECT_FIXTURE / "App" / "App.csproj",
        PROJECT_FIXTURE / "Other" / "Other.csproj",
    ):
        completed = run_logged(
            [dotnet(), "restore", str(project), "--nologo"],
            cwd=PROJECT_FIXTURE,
            env=adapter_env(),
        )
        if completed.returncode != 0:
            raise RuntimeError(completed.stdout)


def run_adapter(
    repository: Path,
    output: Path,
    *scope: str,
    executable: Path | None = None,
    env: dict[str, str] | None = None,
) -> list[dict[str, object]]:
    command = [str(executable)] if executable is not None else [
        dotnet(), "run", "--no-build", "--no-restore", "--project", str(PROJECT), "--",
    ]
    command.extend(["--repo", str(repository), "--output", str(output), *scope])
    completed = run_logged(command, cwd=ADAPTER, env=env or adapter_env())
    if completed.returncode != 0:
        raise RuntimeError(completed.stdout)
    return [json.loads(line) for line in output.read_text(encoding="utf-8").splitlines() if line]


def process_exists(pid: int) -> bool:
    if os.name != "nt":
        try:
            os.kill(pid, 0)
            return True
        except OSError:
            return False
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.OpenProcess.restype = ctypes.c_void_p
    kernel32.OpenProcess.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_uint32]
    kernel32.GetExitCodeProcess.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint32)]
    kernel32.CloseHandle.argtypes = [ctypes.c_void_p]
    handle = kernel32.OpenProcess(0x1000, 0, pid)
    if not handle:
        return False
    try:
        exit_code = ctypes.c_uint32()
        if not kernel32.GetExitCodeProcess(handle, ctypes.byref(exit_code)):
            return False
        return exit_code.value == 259
    finally:
        kernel32.CloseHandle(handle)


def terminate_process(pid: int) -> None:
    if os.name != "nt":
        try:
            os.kill(pid, 15)
        except OSError:
            pass
        return
    subprocess.run(["taskkill", "/PID", str(pid), "/F"], capture_output=True)


def wait_for_process_exit(pid: int, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not process_exists(pid):
            return True
        time.sleep(0.05)
    return not process_exists(pid)


def assert_run_logged_surfaces_error_with_orphaned_handle_holder() -> None:
    with tempfile.TemporaryDirectory(prefix="lexicon-csharp-log-") as folder:
        pid_file = Path(folder) / "worker.pid"
        script = (
            "import subprocess, sys\n"
            "worker = subprocess.Popen(\n"
            "    [sys.executable, '-c', 'import time; time.sleep(5)'],\n"
            "    stdout=sys.stdout, stderr=sys.stderr,\n"
            ")\n"
            "open(sys.argv[1], 'w').write(str(worker.pid))\n"
            "sys.stderr.write('adapter failed\\n')\n"
            "sys.exit(23)\n"
        )
        started = time.monotonic()
        try:
            completed = run_logged(
                [sys.executable, "-c", script, str(pid_file)],
                cwd=ADAPTER,
                env=os.environ.copy(),
            )
            elapsed = time.monotonic() - started
            assert completed.returncode == 23, completed.returncode
            assert "adapter failed" in completed.stdout, completed.stdout
            assert elapsed < 2.5, elapsed
        finally:
            if pid_file.is_file():
                terminate_process(int(pid_file.read_text()))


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


def assert_arcana_repository(arcana, adapter_args, env, plain, repo, directory):
    def run_arcana(*args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run([arcana, *args], env=env, check=True, capture_output=True, text=True)

    initialized = json.loads(run_arcana(
        "init", "--repo", plain, *adapter_args, "--languages", "csharp", "--json",
    ).stdout)
    assert initialized["outcome"] == "published", initialized
    assert not list((repo / "obj").rglob("*.cs"))
    unchanged = json.loads(run_arcana("scan", "--repo", plain, "--json").stdout)
    assert unchanged["outcome"] == "unchanged", unchanged
    assert unchanged["generation"] == initialized["generation"], (initialized, unchanged)
    assert not list((repo / "obj").rglob("*.cs"))
    exported = directory / "exported"
    run_arcana("export", "--repo", plain, "--output", str(exported), "--languages", "csharp")
    records = [json.loads(line) for line in (exported / "csharp.jsonl").read_text(
        encoding="utf-8",
    ).splitlines()]
    assert_valid(records)
    attributes = repository_node(records)["attributes"]
    assert attributes["analysis_mode"] == "msbuild", attributes
    assert attributes["project_count"] == 1, attributes
    assert attributes["target_framework"] == "net8.0", attributes
    assert attributes["workspace_diagnostic_count"] == 0, attributes
    nodes = {record["id"]: record for record in records if record.get("record") == "node"}
    symbols = {node["name"] for node in nodes.values() if node.get("path") == "Class1.cs"}
    assert {"Example", "Count", "Run"} <= symbols, symbols
    assert any(
        nodes[edge["source"]].get("name") == "Run" and nodes[edge["target"]].get("name") == "Count"
        for edge in records if edge.get("record") == "edge" and edge.get("relation") == "calls"
    ), "Run call to Count was not resolved"



def assert_windows_repository_paths(directory: Path, installed_bin: Path | None = None) -> None:
    if os.name != "nt":
        return
    repo = directory / "path-sample"
    repo.mkdir()
    project = repo / "Sample.csproj"
    project.write_text(
        '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup>'
        '<TargetFramework>net8.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings>'
        '</PropertyGroup></Project>',
        encoding="utf-8",
    )
    (repo / "Class1.cs").write_text(
        'public class Example { public int Count() => new List<string>().Count; '
        'public static int Run() => new Example().Count(); }\n', encoding="utf-8",
    )
    subprocess.run(
        [dotnet(), "restore", str(project), "--nologo"],
        cwd=repo, env=adapter_env(), check=True,
    )

    assert not list((repo / "obj").rglob("*.cs"))
    # Rust canonicalize() returns the extended spelling on Windows.
    plain = str(repo.resolve())
    extended = "\\\\?\\" + plain if not plain.startswith("\\\\") else "\\\\?\\UNC\\" + plain[2:]
    binary = installed_bin / "adapters/csharp/lexicon-csharp.exe" if installed_bin else None
    # Initialize before any direct helper invocation can populate obj/.
    env = adapter_env()
    for key in ("ARCANA_STATE_DIR", "LEXICON_ADAPTERS", "LEXICON_CSHARP_ADAPTER"):
        env.pop(key, None)
    if installed_bin:
        arcana = str(installed_bin / "arcana.exe")
        adapter_args = []
    else:
        arcana = os.environ.get("LEXICON_TEST_ARCANA")
        if arcana:
            adapter = ADAPTER / "bin" / "Debug" / "net8.0" / "lexicon-csharp.exe"
            assert adapter.is_file(), adapter
            adapter_args = ["--adapters", str(ADAPTER.parent)]
            env["LEXICON_CSHARP_ADAPTER"] = str(adapter)
    if arcana:
        assert_arcana_repository(arcana, adapter_args, env, plain, repo, directory)

    ordinary = run_adapter(repo, directory / "ordinary.jsonl", "--project-loading", "msbuild",
                           executable=binary)
    extended_records = run_adapter(
        Path(extended), directory / "extended.jsonl", "--project-loading", "msbuild", executable=binary,
    )
    for records in (ordinary, extended_records):
        attributes = repository_node(records)["attributes"]
        assert attributes["analysis_mode"] == "msbuild", attributes
        assert attributes["project_count"] == 1, attributes
        assert attributes["target_framework"] == "net8.0", attributes
        assert attributes["workspace_diagnostic_count"] == 0, attributes
    assert ordinary == extended_records
    assert not list((repo / "obj").rglob("*.cs"))


FAKE_BUILD_HOST_PROGRAM = """using System.IO.Pipes;
using System.Security.AccessControl;
using System.Security.Principal;

var pipeName = string.Empty;
for (var index = 0; index < args.Length - 1; index++)
{
    if (args[index] == "--pipe")
    {
        pipeName = args[index + 1];
    }
}

var pidFile = Environment.GetEnvironmentVariable("LEXICON_TEST_FAKE_HOST_PID_FILE");
if (!string.IsNullOrEmpty(pidFile))
{
    File.WriteAllText(pidFile, Environment.ProcessId.ToString());
}

if (string.IsNullOrEmpty(pipeName))
{
    return 2;
}

var security = new PipeSecurity();
security.AddAccessRule(new PipeAccessRule(
    new SecurityIdentifier(WellKnownSidType.WorldSid, null),
    PipeAccessRights.FullControl,
    AccessControlType.Deny));
using var server = NamedPipeServerStreamAcl.Create(
    pipeName,
    PipeDirection.InOut,
    1,
    PipeTransmissionMode.Byte,
    PipeOptions.Asynchronous,
    4096,
    4096,
    security);
Console.Error.WriteLine("fake build host holding denied pipe");
Console.Error.Flush();
Thread.Sleep(TimeSpan.FromMinutes(2));
return 0;
"""


def build_fake_build_host(directory: Path) -> Path:
    directory.mkdir(parents=True)
    project = directory / "FakeBuildHost.csproj"
    project.write_text(
        """<Project Sdk="Microsoft.NET.Sdk">
        <PropertyGroup>
          <OutputType>Exe</OutputType>
          <TargetFramework>net8.0</TargetFramework>
          <AssemblyName>dotnet</AssemblyName>
          <ImplicitUsings>enable</ImplicitUsings>
          <Nullable>enable</Nullable>
          <NoWarn>CA1416</NoWarn>
        </PropertyGroup>
        </Project>""",
        encoding="utf-8",
    )
    (directory / "Program.cs").write_text(FAKE_BUILD_HOST_PROGRAM, encoding="utf-8")
    output = directory / "bin"
    completed = run_logged(
        [dotnet(), "build", str(project), "-c", "Release", "-o", str(output), "--nologo"],
        cwd=directory,
        env=adapter_env(),
    )
    if completed.returncode != 0:
        raise RuntimeError(completed.stdout)
    return output


def assert_windows_denied_msbuild_pipe(
    directory: Path, executable: Path | None = None,
) -> None:
    if os.name != "nt":
        return
    binary = executable or ADAPTER / "bin" / "Debug" / "net8.0" / "lexicon-csharp.exe"
    assert binary.is_file(), binary
    fake_dotnet = build_fake_build_host(directory / "fake-build-host")
    repo = directory / "denied-pipe"
    repo.mkdir()
    project = repo / "Sample.csproj"
    project.write_text(
        '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup>'
        '<TargetFramework>net8.0</TargetFramework>'
        '</PropertyGroup></Project>',
        encoding="utf-8",
    )
    (repo / "Class1.cs").write_text("public class Example {}\n", encoding="utf-8")
    subprocess.run(
        [dotnet(), "restore", str(project), "--nologo"],
        cwd=repo, env=adapter_env(), check=True,
    )
    env = adapter_env()
    env["PATH"] = str(fake_dotnet) + os.pathsep + env.get("PATH", "")

    explicit_pid_file = directory / "denied-pipe-explicit.pid"
    explicit_env = {**env, "LEXICON_TEST_FAKE_HOST_PID_FILE": str(explicit_pid_file)}
    command = [
        str(binary),
        "--repo",
        str(repo),
        "--output",
        str(directory / "denied-pipe-explicit.jsonl"),
        "--project-loading",
        "msbuild",
    ]
    started = time.monotonic()
    completed = run_logged(command, cwd=ADAPTER, env=explicit_env)
    elapsed = time.monotonic() - started
    worker_pid = int(explicit_pid_file.read_text()) if explicit_pid_file.is_file() else None
    try:
        assert completed.returncode != 0, completed.stdout
        assert "error:" in completed.stdout, completed.stdout
        assert "Unhandled exception" not in completed.stdout, completed.stdout
        assert elapsed < 15, elapsed
        assert not (directory / "denied-pipe-explicit.jsonl").exists()
        assert worker_pid is not None, "fake BuildHost did not start"
        assert wait_for_process_exit(worker_pid), f"stranded BuildHost worker {worker_pid}"
    finally:
        if worker_pid is not None:
            terminate_process(worker_pid)

    auto_pid_file = directory / "denied-pipe-auto.pid"
    auto_env = {**env, "LEXICON_TEST_FAKE_HOST_PID_FILE": str(auto_pid_file)}
    records = run_adapter(
        repo,
        directory / "denied-pipe-auto.jsonl",
        "--project-loading",
        "auto",
        executable=binary,
        env=auto_env,
    )
    auto_worker = int(auto_pid_file.read_text()) if auto_pid_file.is_file() else None
    try:
        assert_valid(records)
        attributes = repository_node(records)["attributes"]
        assert attributes["analysis_mode"] == "files", attributes
        assert attributes["workspace_diagnostic_count"] == 1, attributes
        assert attributes["workspace_diagnostic_sample"] == [
            "MSBuild project loading failed: System.UnauthorizedAccessException"
        ], attributes
        assert auto_worker is not None, "fake BuildHost did not start"
        assert wait_for_process_exit(auto_worker), f"stranded BuildHost worker {auto_worker}"
    finally:
        if auto_worker is not None:
            terminate_process(auto_worker)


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


def assert_msbuild_project(output: Path, executable: Path | None = None) -> None:
    project = run_adapter(PROJECT_FIXTURE, output, "--project-loading", "msbuild", executable=executable)
    assert_valid(project)
    attributes = repository_node(project)["attributes"]
    assert attributes["analysis_mode"] == "msbuild", attributes
    assert attributes["project_count"] >= 3, attributes
    assert_project_reference_resolution(project)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--installed-bin", type=Path)
    args = parser.parse_args()
    assert_run_logged_surfaces_error_with_orphaned_handle_holder()
    if args.installed_bin:
        if os.name != "nt":
            parser.error("--installed-bin is a Windows MSBuild smoke test")
        with tempfile.TemporaryDirectory(prefix="msbuild-smoke-") as folder:
            directory = Path(folder)
            installed = args.installed_bin.resolve()
            assert_windows_repository_paths(directory, installed)
            assert_windows_denied_msbuild_pipe(
                directory, installed / "adapters/csharp/lexicon-csharp.exe",
            )
        print("Installed C# adapter and Arcana loaded a real MSBuild project")
        return 0
    if packaged := os.environ.get("LEXICON_CSHARP_EXE"):
        prepare_project_fixture()
        packaged_executable = Path(packaged).resolve(strict=True)
        with tempfile.TemporaryDirectory(prefix="lexicon-csharp-packaged-") as temporary:
            directory = Path(temporary)
            assert_msbuild_project(directory / "msbuild.jsonl", packaged_executable)
            assert_windows_denied_msbuild_pipe(directory, packaged_executable)
        print("Packaged C# adapter resolved MSBuild project references")
        return 0
    prepare_adapter()
    prepare_project_fixture()
    with tempfile.TemporaryDirectory(prefix="lexicon-csharp-test-") as temporary:
        directory = Path(temporary)
        assert_hidden_compile_input_is_excluded(directory)
        assert_windows_repository_paths(directory)
        assert_windows_denied_msbuild_pipe(directory)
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

        assert_msbuild_project(project_path)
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
