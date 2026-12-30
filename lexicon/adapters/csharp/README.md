# C# adapter

The C# adapter uses Roslyn syntax trees, semantic models, and optional MSBuild project evaluation to emit Lexicon facts-v1 JSONL.

## Coverage

- repository, file, namespace, type, interface, method, constructor, field/property/event, parameter, and local-variable nodes
- containment and definition edges
- `depends-on` edges from `using` directives
- `extends`, `implements`, and `overrides` edges
- definite and bounded candidate call edges
- explicit unresolved and ambiguous call records
- field, property, parameter, and local-variable reads and writes
- `semantic-facts-v1` protocol nodes: `error-handler:csharp` for `catch` clauses with classified `propagate`/`record`/`recover` actions and `intentional-suppression`/`fallback`/`continuation` flows on empty catches, and `outcome-operation:csharp:async` for `Task`/`ValueTask`-returning invocations with a contained `outcome-action:consume` when the result is provably observed (awaited, `.Result`/`.Wait()`/`.GetAwaiter()`/`.ContinueWith(...)`, returned, assigned, passed as an argument, or explicitly discarded via `_ =`); generated sources (`.g.cs`, `.g.i.cs`, `.designer.cs`, `.generated.cs`, or generated-marker headers) emit no semantic protocol nodes
- deterministic full and owner-filtered incremental output

## Project loading

The file walker and MSBuild document filter exclude Warlock state directories (`.warlock/`, `.lexicon/`, `.arcana/`, `.archivist/` and `.pitlord/`). MSBuild removes state projects and documents from its solution before compiling. This prevents an explicit `Compile` inclusion from resolving calls to hidden code. A local bundle under `.warlock/tools/` must leave the source graph unchanged, even when it contains C# project files. [Discovery](Discovery.cs) applies the exclusions. The [adapter tests](tests/test_adapter.py) compare the emitted records with and without an installed bundle.

`--project-loading auto` is the default. When the repository contains C# projects and a compatible .NET SDK is available, the adapter loads restored project state through `MSBuildWorkspace`. This supplies project references, package metadata references, target-framework configuration, generated compile inputs, and per-project Roslyn compilations.

The adapter does not invoke `restore`, a normal build, or analyzed application code. Project assets must already exist. The design-time build reads the existing restore paths and writes standard generated compiler inputs and caches into per-project temporary directories outside the checkout. The adapter sets `CustomBeforeMicrosoftCSharpTargets` to redirect these outputs and imports the SDK's conventional `Custom.Before.Microsoft.CSharp.targets` if present. An explicit project override of `CustomBeforeMicrosoftCSharpTargets` does not run during analysis. Repository-defined MSBuild targets still run as part of design-time evaluation and control their own side effects.

If project loading is unavailable or fails completely, `auto` falls back to bounded file compilations grouped by the nearest project directory and capped at 512 files each. If only some source files are absent from loaded projects, only those files use the conservative sharded fallback while project-owned files retain project semantics. This prevents a failed project load from creating one repository-wide Roslyn compilation that retains semantic state for every source file.

On Windows, the adapter keeps its child processes in a kill-on-close job object, so a Roslyn `BuildHost` worker left behind by a failed pipe connection terminates when the adapter exits. The Rust host also waits for the C# adapter and closes its worker processes on exit. If local permissions block the Roslyn named pipe, `--project-loading msbuild` returns a concise error promptly without a stranded worker, while `auto` returns file-based evidence with an MSBuild diagnostic. Use the recorded analysis mode and workspace diagnostics to distinguish this case from a successful project load.

Use `--project-loading msbuild` to require a project graph and fail when none can be loaded. Use `--project-loading files` to force bounded project-directory/file-shard compilation. The repository node records the selected mode, compilation count, loaded-project count, fallback-file count, selected target framework, and bounded workspace diagnostics.

When projects target several frameworks, the adapter selects the newest literal target framework declared by the repository. Set `LEXICON_CSHARP_TARGET_FRAMEWORK` to force another target. `LEXICON_DOTNET` may point at the SDK executable when `dotnet` is not on `PATH`; `DOTNET_ROOT` is also honored.

Packaged adapters ship the Roslyn `BuildHost-*` runtime directories that `dotnet publish` emits alongside `lexicon-csharp`; `MSBuildWorkspace` requires them in msbuild mode. `LEXICON_CSHARP_EXE` points [the adapter tests](tests/test_adapter.py) at a packaged executable for an installed-bundle MSBuild smoke check.

Source symbol identities include their containing assembly. This prevents unrelated projects that declare the same qualified type name from collapsing into one node.

## Run

```text
dotnet run --project adapters/csharp/Lexicon.CSharp.csproj -- \
  --repo <repository> \
  --output <facts.jsonl> \
  --project-loading auto
```

Incremental scope uses repeated `--changed-file` and `--removed-file` arguments with normalized repository-relative paths. Project loading still uses complete repository context before owner-filtered emission.

## Code map

| Concern | Primary implementation | Verification |
| --- | --- | --- |
| CLI and project-loading selection | `Program.cs`, `Discovery.cs`, `MsBuildDiscovery.cs`, `ProcessJob.cs` | `tests/test_adapter.py` |
| Roslyn declarations and symbols | `Analysis.cs`, `AnalysisSymbols.cs`, `Facts.cs` | smoke and project-graph fixtures |
| Calls, inheritance, overrides, reads, and writes | `AnalysisRelations.cs`, `AnalysisDataflow.cs` | relation and endpoint assertions |
| `semantic-facts-v1` protocol nodes | `AnalysisSemanticFacts.cs` | `testdata/semantic/` fixture + `tests/test_adapter.py` |
| Rust host bridge | `lexicon/src/adapters/csharp/` | `lexicon/tests/csharp_adapter.rs`, `lexicon/tests/doctor_report.rs` |
| Packaged runtime | `Lexicon.CSharp.csproj`, `scripts/workflow.py` | release workflow tests |

## Test

```text
python adapters/csharp/tests/test_adapter.py
```

The permanent fixture verifies file mode, restored project loading, cross-project call resolution, duplicate qualified names in separate assemblies, repository-relative paths, valid edge endpoints, incremental headers, and byte determinism.

On Windows, the tests also simulate a denied BuildHost pipe to verify prompt explicit-mode failure, worker cleanup, and the automatic-mode fallback diagnostic. The test driver reads adapter output after exit without waiting for inherited pipe handles, so a failed launch still reports the actual process error.

On Unix hosts, the Rust bridge retries transient `ETXTBSY` subprocess startup races when parallel tests or installations invoke a newly materialized adapter binary.
