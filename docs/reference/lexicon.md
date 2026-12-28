# Lexicon reference

Parent index: [Reference](INDEX.md)

New checkouts use `.warlock/lexicon` and `.warlock/arcana`. Existing `.lexicon` and `.arcana` directories remain supported. See [state layout and migration](state-and-migration.md).

## Purpose

Define the current direct Lexicon command surface, generated repository state, scan lifecycle, semantic lookup workflow, Arcana handoff, and implementation ownership.

## Overview

Lexicon converts repository source into immutable normalized semantic facts. As of `0.2.0`, the native Rust `lexicon` library and `lexicon-cli` executable are the production Lexicon runtime; legacy Go engine code and Go language adapters have been retired (only `adapters/go-semantic/` remains in Go to invoke Go's type checker for Go repositories).

Grimoire is retired. Operators and consumers invoke Lexicon directly, and Arcana consumes published Lexicon snapshots through the explicit snapshot/consumer boundary.

For a task-oriented first-use guide, start with the [Lexicon operator how-to](../../lexicon/docs/HOWTO.md). For exact command semantics, use [Lexicon application](../../lexicon/docs/APPLICATION.md).

## Command access

Use the standalone executable:

```text
lexicon <command> ...
```

The active command families are:

| Command | Purpose |
| --- | --- |
| `init` | Initialize `.warlock/lexicon/`, select languages, analyze the repository, and publish the first snapshot. |
| `scan` | Reconcile source changes and publish or confirm the current immutable snapshot. |
| `rebuild` | Force complete analysis for all or selected enabled languages. |
| `demon` | Optionally watch the repository and feed changes into the same scan transaction. |
| `languages` | Inspect or change enabled languages. |
| `status` | Report repository, snapshot, enabled/detected languages, and consumers. |
| `doctor` | Validate repository state, adapters, storage, and consumer configuration. |
| `export` | Reconstruct verified JSONL from an immutable snapshot. |
| `gc` | Remove unreachable immutable state and orphaned interstack proofs while preserving current, retained and pinned snapshots. Use `--dry-run` to preview proof IDs. |
| `consumer` | Manage deterministic post-publication consumers such as Arcana. |
| `inspect` | Analyze loose artifact files statelessly (ephemeral staging, no `.warlock/lexicon/` writes) and emit a `lexicon.artifact-inspect.v1` report with verification capabilities and context notes. |
| `grep` | Search verified source lines in the selected snapshot and group matches by enclosing symbol. |
| `version` | Report build identity. |

Lexicon also provides direct bounded semantic lookup commands (`find`, `show`, `refs`, and `calls`) with automatic pre-query freshness refresh and flat snapshot-bound lookup indexes.

Run `lexicon inspect --language <lang> <file>... [--repo PATH] [--json] [--adapters PATH]` for stateless artifact inspection. Rust artifacts without a `Cargo.toml` are staged behind a synthesized ephemeral manifest (reported as a `context_notes` entry with `effective_exports` downgraded to `unknown`), and supplied `.rs` files unreachable from a crate root are reported explicitly.

Run `lexicon grep PATTERN [--repo PATH] [--snapshot ID] [--in PATH] [--fixed] [--ignore-case] [--limit N] [--json]` for regex or literal search. Grep reads the selected manifest (default `CURRENT`) without a refresh. It counts mismatched, unavailable and oversized (over 64 MiB) sources in `truncated.files`. To search edits, scan and use the updated `CURRENT`. An older snapshot still requires matching source bytes. The [search contract](../../lexicon/docs/APPLICATION.md#commands) covers ranking, limits and grouping.

Use Arcana for deeper graph traversal, reachability, impact, paths, call chains, and architecture-community analysis.

## Normal operator path

First use:

```text
lexicon init --repo /path/to/repository
lexicon status --repo /path/to/repository
lexicon doctor --repo /path/to/repository
```

After source changes:

```text
lexicon scan --repo /path/to/repository
```

For bounded semantic lookups directly against the published snapshot, use `lexicon find`, `lexicon show`, `lexicon refs`, and `lexicon calls`. For deeper graph traversal, impact analysis, and paths, synchronize Arcana from the published Lexicon snapshot and use Arcana's validated query protocol.

Text output from `lexicon calls` and `lexicon refs` warns about unresolved incoming candidates that match the selected name, including qualified calls like `worker.run`. The warning is heuristic. Use `--json` for the existing array of results.

## State layout

```text
.warlock/lexicon/
  config.json
  CURRENT
  LOCK
  PENDING
  source-state-v1
  interstack-proofs/
  lookup-index/
  consumers/
  consumer-state/
  objects/
  snapshots/
```

If both Lexicon directories exist, set `LEXICON_STATE_DIR` to a trusted store before scans, query refreshes, writes or consumer execution. See [state selection and migration](state-and-migration.md) before clearing an override.

Full analysis removes ignored directory nodes and their incident relationships before publication, even if an adapter enumerated the directory. Go discovery also skips permanent exclusions such as `target/` before reading module files. This changes the adapter fingerprint. Expect the first scan after upgrading to reanalyze existing snapshots. Warlock's [own ignore rules](../../.lexiconignore) exclude MSBuild output only under the C# adapter tree.

`.warlock/lexicon/` is generated Lexicon state and is automatically added to `.gitignore`. Lexicon also permanently ignores Warlock/suite state folders (`.warlock/`, `.lexicon/`, `.arcana/`, `.pitlord/`, `.archivist/`, etc.) as well as common VCS, editor, and AI-agent metadata folders (`.git/`, `.obsidian/`, `.vscode/`, `.idea/`, `.claude/`, `.cursor/`, `.codex/`, `.gemini/`, `.hermes/`, `.mercury/`, etc.), as well as compiler cache directories such as `.blood/` for Blood repositories. A repository-root `.lexiconignore` is different: it is authored repository configuration and may be committed when its exclusions are shared project policy. The TypeScript adapter helper applies the same permanent exclusions and `.lexiconignore` rules during its own repository rescan (including versioned Go `pkg/mod/` caches and toolchain state directories such as `.devenv/`, `.direnv/`, `.gocache/`, and `.gopath/`), so ignored trees never reach `ts.createProgram`; if a remaining source still triggers a compiler stack overflow, the adapter reports the file or program size and points to `.lexiconignore`. The native Rust adapter honors `.lexiconignore` during both `Cargo.toml` manifest discovery and `.rs` source discovery, and filters `cargo metadata` packages against accepted manifests (note that Cargo itself still reads workspace members declared in an active root `Cargo.toml`, so an invalid ignored workspace member can still make that workspace unloadable). When `cargo metadata` cannot load a nested manifest, such as a test fixture inside a workspace that does not list it, the adapter skips that manifest, keeps its `.rs` files as file facts without assigning them to an enclosing loaded crate (preserving independently loaded child manifests and explicit module paths), and records a repository-level `compiler-analysis-failed` unresolved fact whose expression is the manifest's repository-relative path. A repository-root manifest that Cargo cannot load still fails the Rust scan, as does a repository where no manifest loads. With Rust enabled, full and targeted inventories reject colliding Cargo manifest keys. If Cargo recovers without a source change, run `lexicon rebuild --languages rust` to refresh previously skipped manifests. A normal scan can reuse the degraded snapshot. Non-UTF-8 manifest diagnostics use an escaped native path.

`CURRENT` names the published immutable snapshot. Readers resolve it and then read the referenced manifest and objects. `source-state-v1` tracks racy-stat-guarded file stamps and SHA-256 content hashes directly against the working tree without duplicating source files into `.lexicon/repo/` (legacy `.lexicon/repo/` mirrors upgrade cleanly on the next scan).

The interstack cache stores a checksum and per-file contributions in `interstack-proofs/<digest>.json`. Before reusing contributions, a scan checks the current eligible file inventory against the manifest. It updates affected constant and HTTP consumers and falls back to full resolution for untracked sources or possible changes to Rails handlers. Missing or damaged proofs, changed shared objects and unsafe global dependencies trigger full analysis. Garbage collection keeps proofs for retained snapshots and consumer pins.

Legacy mirror publication uses `StateRepository::try_has_staged_changes`. A failed Git diff stops publication before amendment. The older boolean probe remains conservative for callers that cannot report errors.

## Scan lifecycle

A normal scan:

1. resolves the repository and configuration;
2. scans the relevant working tree against `.warlock/lexicon/source-state-v1` (skipping racy-stat-verified clean files under monotonic clocks, graduating settled stamps on no-op scans, and hashing changed or explicitly targeted candidates in parallel while enforcing best-effort lexical and symlink/reparse repository boundaries for local non-adversarial working trees, not kernel-enforced `openat2` isolation against concurrent symlink races);
3. calculates source/configuration changes (`A`/`M`/`D`/`R100`);
4. selects complete or safely scoped analysis (including incremental `A`/`D`/`R` without full rebuilds for scoped adapters, staging under the repository basename);
5. executes the registered native Rust and external language adapters;
6. validates and materializes immutable fact objects;
7. publishes or confirms the immutable snapshot;
8. advances `CURRENT` atomically when publication changes;
9. invokes registered consumers in deterministic order.

A consumer failure does not invalidate the already-published Lexicon snapshot.

The [C# adapter](../../lexicon/adapters/csharp/README.md#project-loading) excludes Warlock state and installed bundles during discovery. The packaged C# adapter ships the Roslyn `BuildHost-*` runtime directories that `dotnet publish` emits; MSBuild mode requires them next to the executable, and CI smoke-tests a restored SDK project against the packaged adapter asserting `analysis_mode=msbuild`. The [Rust adapter](../../lexicon/adapters/rust/README.md#error-handlers) keeps handler identity stable across line shifts and checks that guarded cleanup resolves to a standard filesystem removal before recording recovery.

## Arcana handoff

Register Arcana after Lexicon has a valid snapshot:

```text
cd /path/to/repository
arcana sync --register
```

Later successful Lexicon scans can invoke the registered one-shot Arcana sync. Explicit `arcana sync` remains valid.

`.warlock/arcana/` is Arcana-owned generated state and should also normally be ignored.

The [Rust adapter](../../lexicon/adapters/rust/README.md#calls-in-macro-arguments) records resolved function and path calls inside expression-like macro arguments. These edges describe the written arguments. Custom expansion can change which calls execute.

When the [Rust adapter](../../lexicon/adapters/rust/README.md) knows a callee invokes a function argument as a callback, it records a `possible-calls` edge from the enclosing caller to the closure or named target so impact traversal can reach callback bodies.

The [Rust adapter](../../lexicon/adapters/rust/README.md) resolves local Cargo path dependencies to the dependency's importable library target. `depends-on` edges do not claim runtime coupling to that package's helper binaries, tests, examples or benches.

The Kotlin adapter treats XML comments and CDATA sections in `pom.xml` as non-markup content, so dependencies declared inside them are not indexed.

The Ruby adapter reads single- or double-quoted `gem` calls in a `Gemfile`, classifies `group :test` entries as `test` dependencies rather than runtime, and ignores `#` comment lines in manifests.

## Runtime ownership

As of `0.2.0`, the Rust `lexicon` crate and separate `lexicon-cli` crate are the sole Lexicon implementation. The legacy Go engine (`cmd/`, `internal/`, `go.mod`) and legacy Go adapters (`c-family`, `gdscript`, `generic`, `java`, `kotlin`, `lotusscript`) are retired; only `lexicon/adapters/go-semantic/` remains in Go to invoke Go's type checker for Go repositories.

Migration history and remaining external adapter boundaries are recorded in [Rust migration](../../lexicon/docs/RUST_MIGRATION.md).

Linked hosts can bind scans to an explicit adapter root, suppress automatic subprocess dispatch, and run the exact consumer definition approved by the operator. Lookup tools use a published snapshot without an implicit refresh. [Warlock manual](../../warlock-operations/MANUAL.md)

## Code map

| Concern | Current implementation | Verification |
| --- | --- | --- |
| CLI host and command dispatch | `lexicon-cli/src/` | `lexicon-cli/tests/`, module tests |
| Public library and repository lifecycle | `lexicon/src/api/`, `lexicon/src/repository/`, `lexicon/src/scan/` | `lexicon/tests/public_api.rs`, scan/repository tests |
| Targeted scans, ignore reloads and source state recovery | `lexicon/src/repository/source_state.rs`, `lexicon/src/scan/direct.rs`, `lexicon/src/watch/` | `lexicon/tests/source_state_scan.rs`, `lexicon/tests/watch_daemon.rs`, source state unit tests |
| Configuration and repository policy | `lexicon/src/config/`, `lexicon/src/repository/` | config/private-state/repository-policy tests |
| Fact schema and version | `lexicon/src/facts/model.rs` (re-exported by the crate) | facts contract tests |
| Python binding lookup and import resolution | `lexicon/src/adapters/python/resolve/bindings.rs`, `lexicon/src/adapters/python/resolve/imports.rs` | Python adapter tests |
| Python semantic error handling and async outcomes | `lexicon/src/adapters/python/extract/imports.rs` tracks visible asyncio bindings and loop assignments. `lexicon/src/adapters/python/semantic/` records discarded tasks and explicit `pass` suppression. An assertion alone cannot establish propagation. | `lexicon/tests/python_adapter.rs` |
| Immutable objects, snapshots, export, GC | `lexicon/src/storage/` | storage/publication/recovery/export/GC tests |
| Consumers | `lexicon/src/consumer/`, `lexicon-cli/src/commands_consumer.rs` | consumer execution and CLI tests |
| Semantic lookup | `lexicon/src/lookup/`, `lexicon-cli/src/commands_lookup.rs` | lookup tests |
| Language adapters & bridges | `lexicon/src/adapters/` (including Rust bridges for `go-semantic`, Roslyn `csharp`, and `typescript`) | adapter-specific Rust and integration tests |
| Ruby superclass resolution | `lexicon/src/adapters/ruby/parser.rs`, `lexicon/src/adapters/ruby/parser_visit.rs` (resolves scoped and absolute names against declared types, refreshes subclass owners during incremental scans and emits `missing-target` for external superclasses) | `lexicon/tests/ruby_adapter.rs` |
| Rust workspace and source filtering | `lexicon/src/adapters/rust/discovery.rs` | Ignore tests use case-only siblings where supported and distinct names on case-insensitive volumes and Windows. |
| Rust name resolution and semantic fixpoint | `lexicon/src/adapters/rust/` (`lexicon/src/adapters/rust/resolve.rs`, `lexicon/src/adapters/rust/imports.rs`, `lexicon/src/adapters/rust/items.rs`, `lexicon/src/adapters/rust/declarations.rs`, `lexicon/src/adapters/rust/declaration_special.rs`, `lexicon/src/adapters/rust/type_resolution.rs`, `lexicon/src/adapters/rust/semantic.rs`, `lexicon/src/adapters/rust/model.rs`, `lexicon/src/adapters/rust/flow.rs`, `lexicon/src/adapters/rust/expr_eval.rs`, `lexicon/src/adapters/rust/expr_values.rs`, `lexicon/src/adapters/rust/expr_calls.rs`, `lexicon/src/adapters/rust/call_support.rs`, `lexicon/src/adapters/rust/expr_callbacks.rs`) | `lexicon/tests/rust_adapter.rs` (same-package short-name fallback, explicit and re-exported builtin/external import precedence (unindexed imports with unknown namespaces suppress conflicting glob guesses), binding and constructor visibility through glob re-exports, integer-literal indexing of the first 32 known positions in immutable local arrays including shadowed bindings (later positions, named constants, computed indices and conditionally shadowed locals retain possible call targets across builds), bounded element propagation, generic `Self` propagation, and concrete parameter/return isolation) |
| External runtimes & parity suites | `lexicon/adapters/` | external helper and parity suites |
| Versioned contracts | [lexicon/spec](../../lexicon/spec) | contract/golden compatibility tests |

## Related docs

- [Lexicon operator how-to](../../lexicon/docs/HOWTO.md)
- [Lexicon application](../../lexicon/docs/APPLICATION.md)
- [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md)
- [Rust migration](../../lexicon/docs/RUST_MIGRATION.md)
- [Arcana operator how-to](../../arcana/docs/HOWTO.md)
- [Installation](installation.md)

## Notes

A missing or ambiguous node selector in `show`, `refs` or `calls` returns exit code 1 (`operational_error`), even if the selector contains text such as `corrupt_file` or `timed out`.

See [CLI diagnostics and exit classes](diagnostics.md) for stderr format selection and process exit codes. Interactive non-JSON commands (excluding `demon`) show a stderr spinner with elapsed time unless `WARLOCK_NO_PROGRESS=1` is set.

Direct source inspection remains authoritative for implementation details. Lexicon supplies deterministic semantic evidence; Arcana owns graph traversal; higher-level agent/task orchestration belongs to consumers such as Warlock.
