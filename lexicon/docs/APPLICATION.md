# Lexicon application

Parent index: [Lexicon Documentation](README.md)

Without overrides, new checkouts use `.warlock/lexicon` and `.warlock/arcana`. Existing `.lexicon` and `.arcana` directories remain supported. See [state layout and migration](../../docs/reference/state-and-migration.md).

## Purpose

This document defines Lexicon's executable behavior, command surface, runtime model, private state, publication transactions, consumers, recovery, garbage collection, export, and watch operation.

Fact-object persistence uses deterministic binary v2 (`LXOBJ\0\2\0`) for new writes. Readers retain compatibility with binary v1 and legacy JSON objects; see [fact-object v2](../spec/objects-v2.md).

## Overview

Lexicon coordinates language adapters and publishes immutable normalized snapshots under one writer lock. It preserves component ownership by keeping language semantics inside adapters and graph behavior outside Lexicon.

Lexicon keeps the most recently observed relevant repository state. It does not follow the source repository's commits, index, staging area, or branches.

## Runtime model

Lexicon is primarily a one-shot Rust CLI (`lexicon-cli`) backed by the `lexicon` Rust library. It provides `init`, `scan`, `demon`, `rebuild`, `languages`, `export`, `gc`, `consumer`, `status`, `doctor`, `find`, `show`, `refs`, `calls`, and `version` as bounded operations across all supported languages (including C# via the packaged Roslyn adapter).

`lexicon demon` is an optional watch mode. It remains active only to translate filesystem events and periodic reconciliation into the same locked scan transaction used by `lexicon scan`. Snapshot consumers do not depend on the watch process and can read any published snapshot after Lexicon exits.

Hosts can pin the absolute path of either built-in store (`<repo>/.warlock/lexicon` or `<repo>/.lexicon`) with `Lexicon::initialize_at` and `Lexicon::open_at`. These methods reject other paths to prevent indexing generated state. For custom stores set `LEXICON_STATE_DIR` and use `Lexicon::initialize` and `Lexicon::open`. The handle keeps that path for scans and status even if another layout appears. The gateway checks paths at operation boundaries. Stop writers before moving state and reopen the gateway after a move. Path checks cannot protect against concurrent replacement of filesystem entries.

When `--repo` is omitted, initialized commands walk upward from the current directory until they find `config.json` under the active Lexicon state root. `lexicon init` uses an already initialized ancestor when present; otherwise it initializes the current directory. An explicit `--repo` always selects that directory directly.

## Concurrency

A scan may execute independent language plans concurrently. A weighted scheduler limits their combined reserved work to the process-wide `GOMAXPROCS` CPU budget.

Adapters advertising partitioned execution receive repository-size-dependent logical shard, active worker, and merge fan-in values. Adapter-local semantic work may execute in shard-local scanners, merge through a deterministic reduction tree, and then run repository-wide resolution. Logical shard count is independent from active worker count. `LEXICON_MAX_WORKERS` may lower the worker ceiling for constrained machines or CI.

Concurrency must not change output. Identical source, adapter versions, schema, and analysis configuration must produce byte-identical facts regardless of valid worker count or merge shape.

Library hosts can pass a cancellation callback to `Lexicon::scan_with_cancel`. Keep it fast and avoid re-entering the scanner because it runs under the writer lock. If cancelled after discovery or analysis, the scan skips consumer notification. Check `ScanOutcome::Cancelled { recovered }` for the ID of any pending snapshot published during recovery. `ScanOutcome::Completed` carries the normal scan report. Once finalization starts, the call completes publication and normal consumer handling. Hosts that manage their own consumers can use `without_registered_consumers` and check cancellation again before dispatch.

## Post-publication consumers

Lexicon can invoke deterministic one-shot consumers after a successful scan has published or confirmed the current immutable snapshot. Consumer definitions belong in `<lexicon-store>/consumers/*.json` under the active Lexicon root. A new checkout normally uses `.warlock/lexicon/consumers/`. A checkout using `.lexicon` must keep its definitions under `.lexicon/consumers/`. Creating an empty preferred tree would hide the legacy configuration.

Treat adapter paths and registered commands as executable configuration. When both `.lexicon` and `.warlock/lexicon` exist, standalone initialization, scans, query refreshes, configuration changes, garbage collection and consumer writes or runs require an explicit `LEXICON_STATE_DIR`. `config::writable_state_root` checks this before opening a writable handle. Read-only discovery still prefers the new store. Discovery checks both built-in layouts unless an override is set. Use `--repo <checkout>` when multiple ancestors have a configuration. With an absolute `LEXICON_STATE_DIR`, discovery stops at the working directory. Pass `--repo <checkout>` on every standalone command from a subdirectory to avoid replacing the full snapshot with a subtree. Hosts using `open_at` or `initialize_at` already supply a layout. The gateway separately approves consumer commands.

Run `arcana sync --register` from the checkout to generate the definition using the selected stores. Lexicon and Arcana choose their roots independently. For example, a new Lexicon store can register an existing `.arcana` graph. Use the actual absolute paths for both tools if supplying a definition by hand. For gateway-managed workspaces use [gateway registration](../../docs/reference/state-and-migration.md).

An example CLI consumer with placeholders for both absolute roots follows.

```json
{
  "version": 1,
  "command": "/absolute/path/to/arcana",
  "args": ["sync", "--lexicon", "<lexicon-store>", "--state", "<arcana-store>"],
  "timeout": "30s"
}
```

Commands execute directly without a shell, in lexical filename order, with the repository as their working directory. `timeout` is optional; definitions without it use Lexicon's owned 30-minute default. Lexicon provides `LEXICON_REPOSITORY`, `LEXICON_STATE_ROOT`, and `LEXICON_SNAPSHOT_ID`. Lexicon attempts every registered consumer, aggregates failures, and retries failed consumers on a later scan. After a successful invocation, its state file contains deterministic JSON such as `{"version":1,"snapshot_id":"sha256:..."}` and is replaced atomically; failed or timed-out invocations leave their previous state unchanged. The already-published Lexicon snapshot remains valid.

The `lexicon consumer` commands in `lexicon-cli` and the Rust `consumer` library module expose list, add, remove, and one-shot execution operations. Definition names are simple `.json` filenames; path traversal and other extensions are rejected. Listing is lexical, adding replaces an existing definition atomically, removal deletes both the definition and its consumer state, and one-shot execution validates the requested immutable snapshot before invoking the selected consumer.

## Commands

`lexicon --help` lists commands. Run `lexicon find --help` or `lexicon help consumer add` for flags, defaults, effects and an example. Help succeeds without opening a checkout or running a consumer.

`-v` or `--verbose` reports stages and elapsed time on stderr. `-vv` adds details such as adapter paths, selected snapshots and skipped file counts. `-q` or `--quiet` hides progress, routine watcher notices, successful doctor checks and unchanged scan notices. Results, failures and warnings remain visible. `--json` results stay on stdout. Set `WARLOCK_DIAGNOSTIC_FORMAT=json` to keep stderr free of verbose text.

```text
lexicon init [--repo PATH] [--adapters PATH] [--languages all|LIST]
lexicon scan [--repo PATH]
lexicon demon [--repo PATH] [--debounce 150ms] [--reconcile 30s]
lexicon rebuild [--repo PATH] [--languages LIST]
lexicon languages [list] [--repo PATH]
lexicon languages set [--repo PATH] --languages all|LIST
lexicon status [--repo PATH]
lexicon doctor [--repo PATH]
lexicon inspect --language LANG FILE... [--repo PATH] [--adapters PATH] [--json]
lexicon export [--repo PATH] --output PATH [--snapshot ID] [--languages LIST]
lexicon gc [--repo PATH] [--retain 20] [--dry-run]
lexicon consumer list [--repo PATH]
lexicon consumer add [--repo PATH] --name NAME --command PATH [--arg VALUE]... [--timeout DURATION]
lexicon consumer remove [--repo PATH] --name NAME
lexicon consumer run [--repo PATH] --name NAME [--snapshot ID]
lexicon version
```

Use `lexicon grep -F 'foo=bar' --in src` for literal text. The default pattern is a Rust regex. Use `--fixed` (`-F`), `--ignore-case` (`-i`) and a repository-relative file or directory prefix with `--in` (`--path`). Grep loads `CURRENT` or the selected snapshot without refreshing it. To include edits, run `lexicon scan` and search the newly published `CURRENT`. Selecting an older snapshot still skips files that differ from its digests. Only regular UTF-8 sources up to 64 MiB whose bytes match the manifest are searched, including indexed hidden directories. Unreadable, missing, redirected, oversized or changed files count toward `truncated.files`. Path checks presume a stable checkout during the read.

`SnapshotLookup::grep` requires a full lookup with relationships. It selects one hit per matching line, using the narrowest enclosing symbol span or a file-level group with `symbol: null`. It keeps the lines with the most incoming edges to their symbols, breaking ties by path then line. The default is 300 hits. The CLI accepts 1–1000 and the library clamps to that range. Each preview contains up to 160 characters of trimmed text. Terminal output escapes control and bidirectional formatting characters. JSON preserves the preview text for the caller to render safely. JSON reports the pattern, `files_searched` (verified files), `total_hits` (returned lines), `groups` with `in_degree` and hits, and `truncated.hits` (matching lines over budget) alongside skipped files.

Direct semantic lookup commands:

```text
lexicon find QUERY [--repo PATH] [--snapshot ID] [--limit N] [--kind KIND] [--lang LANG] [--path PATH] [--all] [--json] [--no-refresh]
lexicon show SELECTOR [--repo PATH] [--snapshot ID] [--json] [--no-refresh]
lexicon refs SELECTOR [--repo PATH] [--snapshot ID] [--limit N] [--json] [--no-refresh]
lexicon calls SELECTOR [--repo PATH] [--snapshot ID] [--limit N] [--json] [--no-refresh]
lexicon grep PATTERN [--repo PATH] [--snapshot ID] [--in PATH] [--fixed] [--ignore-case] [--limit N] [--json]
```

`lexicon init` scans the relevant working tree, records `.warlock/lexicon/source-state-v1`, performs complete analysis for the selected detected languages (reusing pre-hashed content IDs during object materialization), and publishes an immutable analysis snapshot without duplicating source files into `.lexicon/repo`. Omitting `--languages` or using `all` enables every supported language.

`lexicon scan` diffs the current relevant working tree directly against `.warlock/lexicon/source-state-v1` (skipping racy-stat-verified clean files and hashing changed candidates in parallel). When no file content changed but file stamps changed or entries graduated past the racy-stat window, no-op scans refresh `.warlock/lexicon/source-state-v1` without republishing the snapshot.

Targeted scans (`scan_paths`) validate every requested path, including during recovery from missing, corrupt or mismatched source state. If the fresh inventory differs from the published snapshot and no trusted baseline exists, Lexicon analyzes all enabled languages present in the tree. A child notification triggers rediscovery when a tracked file becomes a directory. Deleting a directory prunes only its descendants. Lexicon uses ordered path ranges for pruning, checks each parent directory for literal backslashes once per batch on Unix and builds a Windows case lookup only when a path has no exact match.

For ordinary source-file modifications, Lexicon expands changed paths through the previous snapshot's reverse dependency graph, runs scoped incremental analysis over that impacted file set, writes replacement per-file objects, reuses every unaffected manifest entry, updates `.warlock/lexicon/source-state-v1`, and publishes a new immutable snapshot. Source additions, deletions, and renames in all six scoped structural languages (`python`, `rust`, `blood`, `go`, `typescript`, `javascript`) also stay incremental: Go scopes expand to same-package sibling files, `go`/`typescript`/`javascript` stage transitive forward-dependency context, orphaned shared `directory` nodes are pruned when the last file in a directory is deleted, and importer-aware unresolved-candidate checks keep unrelated additions incremental. Manifest/configuration changes, unsafe prior topology, and adapter fingerprint changes use complete-language analysis as well.

`lexicon demon` watches the repository recursively and invokes the same scan transaction (targeting changed paths when possible) after a debounce. A periodic complete reconciliation repairs missed filesystem events.

`lexicon rebuild` forces complete analysis of all enabled detected languages or an explicit enabled subset. With `--languages`, Lexicon advances the saved file hashes and configuration only for the requested languages. The next `lexicon scan` still sees pending edits, additions, deletions and renames in the others. If the saved source state is missing or mismatched and the working tree has changed, Lexicon cannot safely retain an unselected language's baseline. It leaves the snapshot intact and asks you to run `lexicon scan` first.

`lexicon languages set` updates the configured selection, removes disabled language entries from the snapshot, scans immediately, and publishes the result.

`lexicon status` reports the repository, current snapshot, detected and enabled languages, and consumers. `lexicon doctor` verifies configuration, `.warlock/lexicon/source-state-v1` (or legacy `.lexicon/repo` when present), immutable objects, adapter paths, runtime requirements, and consumer commands.

`lexicon export` reconstructs verified standalone JSONL libraries. `lexicon gc` deletes only unreachable snapshots and objects while preserving retention and consumer pins. Consumer commands manage and invoke deterministic post-publication hooks.

`lexicon find` performs bounded deterministic matching over node names, qualified names, paths, and kinds using a snapshot-bound flat lookup index (`.warlock/lexicon/lookup-index/<snapshot>.bin`), ranking primary declarations first and filtering local variables/parameters by default unless `--all` or an explicit `--kind` is passed. `lexicon show` resolves an exact node ID, qualified name, name, or path and rejects ambiguous selectors. `lexicon refs` reports direct incoming/outgoing relationships plus unresolved outgoing evidence; `lexicon calls` restricts that one-hop view to `calls`, `possible-calls`, and `calls-endpoint` without merging their semantics. When targeting `CURRENT` on an initialized repository, all four lookup commands automatically perform a pre-query incremental refresh (notifying registered consumers only when a new snapshot is published) unless `--no-refresh` is passed. Multi-hop traversal, reachability, and impact analysis remain Arcana-owned.

In text mode, `calls` and `refs` append a warning when unresolved records from other sources in the same language have a matching candidate name. The match is case-sensitive and accepts an exact name or a final component after `.`, `::` or `#`. For example, `worker.run` can warn on `run`. The count covers the snapshot independently of the result limit. `calls` counts only call relationships. Matching names can refer to different symbols, so these candidates add no edges. The JSON array contains only the original lookup results.

## Private state layout

```text
.warlock/lexicon/
    config.json
    CURRENT
    LOCK
    PENDING              # transient crash-recovery record
    source-state-v1      # racy-stat-guarded working-tree hash/stamp index
    interstack-proofs/   # verified per-file contributions for incremental interstack refresh
    lookup-index/        # snapshot-bound flat symbol lookup cache
    consumers/
        arcana.json
    consumer-state/
        arcana.json
    objects/
        ab/cdef...
    snapshots/
        <snapshot-id>.json
```

`source-state-v1` stores per-file `(size, mtime_ns, sha256)` stamps, the `pyproject.toml` semantic configuration fingerprint, and a deterministic `state_digest` (`sha256:...`) recorded in each snapshot manifest's `state_commit` field. It answers one question without duplicating repository files or spawning Git: what relevant source content changed since Lexicon last successfully published a snapshot? Containment checks (lexical path cleaning, ancestor symlink/reparse checks, canonical root prefix checks, and open-handle metadata verification) provide best-effort repository-boundary enforcement for local non-adversarial working trees rather than kernel-enforced `openat2` isolation against concurrent local symlink races. The native Rust adapter also applies repository-root `.lexiconignore` rules during manifest and source discovery and filters `cargo metadata` workspace packages against accepted manifests (Cargo itself still reads workspace members declared in an active root `Cargo.toml`). If Cargo rejects a manifest in an incremental scope, Lexicon retries the full tree before recording a failure. A nested manifest that `cargo metadata` cannot load is skipped and recorded as a repository-level `compiler-analysis-failed` unresolved fact, and its `.rs` files stay as file facts without falling back into an enclosing loaded crate (independently loaded child manifests and explicit module paths are preserved); a repository-root manifest failure, or a repository where no manifest loads, still fails the Rust scan. Legacy repositories initialized before `source-state-v1` may still hold `.lexicon/repo/` and upgrade cleanly on their next scan.

Each snapshot manifest records the internal state commit, adapter and schema versions, configuration identity, source-content identity, and fact-object identity for every relevant file. Shared synthetic facts are stored in a separate language object. Objects and snapshot manifests are immutable; identical content reuses the existing object. New fact objects use Lexicon's deterministic binary v2 codec with compact SHA-256 identities, object-local node ordinals, a bounded external-reference table, and independently length-prefixed node, edge, and unresolved sections. Readers retain binary v1 and legacy JSON compatibility. JSONL is reconstructed only by `lexicon export`; snapshot consumers can skip unused binary sections and attributes.

`CURRENT` contains the complete snapshot ID and is replaced atomically only after the internal state commit and every referenced object are durable. Consumers should resolve `CURRENT`, load the corresponding manifest, and then open its objects. They never need to observe the mutable mirror or adapter JSONL transport files.

## Object garbage collection

`gc --dry-run` lists orphaned interstack proof IDs. Applying a plan checks that the deletion list still matches the proof directory before removing snapshots or objects. The CLI reports each removed proof and returns an error if proof cleanup was incomplete. The storage API keeps completed deletions and individual proof errors in the same result.

Objectstore garbage collection retains the snapshot named by `CURRENT` and the configured number of newest snapshot manifests. It also retains every snapshot named by a `snapshot_id` field in `.warlock/lexicon/consumer-state/*.json`; those pins protect consumer work that still refers to an older immutable snapshot. A pinned snapshot that is missing, or a pin file that is malformed or lacks a valid `snapshot_id`, is a hard error and aborts collection.

The planner follows every preserved manifest's file and shared-object references. Execution deletes only unreferenced snapshot manifests and fact objects. Planning and deletion are deterministic, and execution rejects a plan if `CURRENT` changed after planning. `Store.GarbageCollect(options, dryRun)` performs the bounded plan-and-execute transaction; `dryRun` returns the same deletion lists without removing any files. The explicit planning and execution methods remain available when callers need to inspect a plan before applying it.

## Snapshot export

The `lexicon export` command and objectstore export API write standalone language libraries without changing the current snapshot:

```text
lexicon export --output /tmp/lexicon-export --languages python,go
```

```go
err := (objectstore.Store{Root: "/repo/.warlock/lexicon"}).Export(
    "CURRENT", "/tmp/lexicon-export", []string{"python", "go"},
)
```

The snapshot argument may be `CURRENT`, an exact snapshot ID, or empty (which
also resolves `CURRENT`). An empty language list exports every language;
requested languages must exist in the manifest. Each selected language becomes
`<language>.jsonl` in the destination. Export reconstructs the full header from
manifest metadata, verifies every referenced object, combines shared and
per-file records, sorts records deterministically, and atomically replaces each
destination file.

## Transaction and recovery

Lexicon checks the selected store, configuration, lock, managed ignore file and storage write destinations for symlinks, Windows reparse points and non-directory parents before writing. On macOS the system aliases `/var` and `/tmp` are allowed as ancestors only when they resolve to `/private/var` and `/private/tmp` respectively. A missing directory followed by `..` is rejected. Lexicon checks `CURRENT` and the snapshots directory before acquiring the writer lock. It checks consumer definitions and snapshot pin paths before dispatch or removal. These checks reject Windows stream names even below missing directories. If publication is interrupted, preserve `PENDING` and correct the reported destination before retrying. Use ordinary directories, including for explicit external state. Keep the original data intact and inspect the reported component before retrying. Never remove an unfamiliar link target as part of recovery. State paths must remain stable during the operation. The checks cannot prevent another process from replacing a directory between inspection and use.

Only one process may update a repository at a time. Manual scans and demon updates acquire the same advisory lock; a competing writer receives an explicit busy error.

Before advancing the private state commit, Lexicon writes a durable `PENDING` record containing the complete candidate manifest and whether the source commit must advance. If a process stops before the commit, the next scan discards that candidate and recomputes it. If the commit succeeded but publication did not, the next scan attaches the committed state ID to the pending manifest and atomically publishes it without rerunning adapters. Publications that do not require a source commit, such as adapter-only rebuilds, are also recoverable from `PENDING`.

Existing installations that still contain committed `.lexicon/repo/library/*.jsonl` files are migrated once into snapshot objects when necessary, after which the materialized directory is removed from the private state commit. New scans never create it.

## Incremental boundary

A modified source file starts an impacted-file object update rather than a complete language rewrite. Lexicon reads the previous immutable snapshot, follows cross-file edges in reverse, and includes every transitive dependent. Files that previously contained unresolved relationships are also included conservatively because a newly introduced declaration may resolve them.

Lexicon builds a temporary scoped repository containing the impacted files, their transitive forward dependencies from the previous snapshot, and the language's configuration files. Both Rust manifest discovery and file copying follow the repository's ignore rules, including `.lexiconignore`, `.warlock/` and any checkout-local `LEXICON_STATE_DIR`. The walk skips its own output even when the staging directory has a different name. Bundles installed in `.warlock/tools/` can stay in place during incremental scans. If a file selected by the planner disappears or becomes ignored before staging, Lexicon stops the scan and keeps the previous snapshot. Check the named file and `.lexiconignore`, then rerun `lexicon scan`.

Go scopes expand to complete packages and Rust scopes expand to complete crates because those are their minimum sound semantic units. The adapter emits only records owned by the impacted files. Shared synthetic records from the scoped view are marked partial and are not allowed to replace the previous complete shared set.

A directly edited file that already owns cross-file or unresolved relationships uses complete-language analysis immediately, because a partial candidate universe could preserve the same edge identity while changing its true resolution. Leaf and local-only files use the scoped path. Before applying a scoped result, Lexicon compares emitted edge and unresolved topology with the previous file objects. A new relationship, a new unresolved reference, or a scoped adapter failure automatically retries the complete language repository. When the scoped result is accepted, unaffected file objects remain byte-identical and are reused.

Additions, deletions, and renames in the six scoped structural languages (`python`, `rust`, `blood`, `go`, `typescript`, `javascript`) stay incremental: Go scopes expand to same-package siblings, `go`/`typescript`/`javascript` stage transitive forward context and re-emit Go reference targets, and additions that match a recorded unresolved candidate (a Go package directory or stem, a TypeScript/JavaScript relative or alias specifier, or a module candidate for `python`/`rust`/`blood`) still fail closed to a complete rebuild. Deleting the last file in a directory prunes its orphaned shared `directory` node. Copies, language configuration changes, structural changes in other languages, missing prior dependency data, and invalid prior snapshot state trigger a complete rebuild of the affected language. This is a correctness boundary, not a protocol limitation.

## Watch behavior

The demon ignores Git metadata, Lexicon state, linked worktrees, dependency directories, and build outputs. An optional repository-root `.lexiconignore` adds gitignore-compatible patterns, including comments, globs, `**`, path hierarchy, and `!` negation, on top of those permanent exclusions. Ignored files are omitted from complete mirror scans, path syncs, and demon watch filtering. Permanent exclusions cannot be re-included by `.lexiconignore`; they include `.git/`, `.worktrees/`, `.workingtrees/`, the Warlock state directories, `node_modules/`, `vendor/`, `target/`, `dist/`, `build/`, `.devenv/`, `.venv/`, `venv/`, `__pycache__/`, and `.pytest_cache/`.

Lexicon also skips downloaded module versions under `pkg/mod/`, such as `go/pkg/mod/example.org/lib@v1.2.3/`. The directory `pkg/mod/` itself can still contain project packages. Under `testdata/`, Lexicon skips Go sources, `go.mod` and `go.sum` while retaining other languages. See [Go discovery](GO_ADAPTER.md#source-discovery) for custom caches and parse errors.

A change to `.lexiconignore` reloads the policy and triggers a full inventory. Direct scans keep the other paths in the same batch and rehash each explicitly reported source that remains eligible, even when its size and modification time match the previous scan. The legacy mirror still performs a complete sync. Watcher errors trigger immediate reconciliation. Periodic scans cover missed events.

Linked hosts can use the same scan and watch implementations while choosing which registered consumers to run. The host provides the scan callback for a managed watcher and checks its checkout grant before each invocation. [Lexicon watch](../src/watch/daemon.rs)

## Code map

| Application area | Primary implementation | Related tests |
| --- | --- | --- |
| Executable entry and command dispatch | `../lexicon-cli/src/` | `../lexicon-cli/tests/`, module tests |
| Repository and configuration selection | `src/repository/`, `src/config/`; CLI repository resolution in `../lexicon-cli/src/repository.rs` | config, repository-policy, private-state, and CLI tests |
| Initialization, scans, and rebuilds | `src/api/`, `src/scan/` | public API, scan-engine, scan-planning, scan-transaction, and rebuild tests |
| Transaction, recovery, and publication | `src/scan/`, `src/storage/`, `src/repository/` | publication, recovery, private-state, and storage tests |
| Watch mode | `src/watch/`, `src/repository/source_state.rs`, signal handling in `../lexicon-cli/src/` | `../tests/source_state_scan.rs`, `../tests/watch_daemon.rs`, CLI tests |
| Consumers | `src/consumer/`, `../lexicon-cli/src/commands_consumer.rs` | consumer-execution and CLI tests |
| Export and garbage collection | `src/storage/`, `../lexicon-cli/src/commands_storage.rs` | storage export/GC and CLI tests |
| Status and diagnostics | `src/api/`, `../lexicon-cli/src/commands_diagnostics.rs` | status-report, doctor-report, and CLI tests |
| Semantic lookup | `src/lookup/`, `../lexicon-cli/src/commands_lookup.rs` | lookup and CLI lookup tests |

Language parsing belongs to the owning adapter. The application coordinates adapters and immutable state but does not define language semantics.

## Related docs

- [Lexicon architecture](ARCHITECTURE.md)
- [Development and verification](DEVELOPMENT.md)
- [Current status](STATUS.md)
- [Root Lexicon reference](../../docs/reference/lexicon.md)

## Notes

Application commands coordinate adapters and state; they do not redefine the facts contracts under `spec/`.
