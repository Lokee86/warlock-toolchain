# Arcana application and operations reference

Parent index: [Arcana Documentation](README.md)

## Purpose

Run repository analysis, direct lookup and graph queries through one executable.

## Overview

A successful initialization or scan publishes a complete index and graph together. The semantic fact snapshot `S` has a stable content address. The physical generation `G` identifies one verified publication. They may differ across rebuilds of the same facts. The optional vector index is independent and generation-specific.

Use `--repo DIRECTORY` to select a checkout. Without it Arcana can locate a configured ancestor, and rejects ambiguous repository roots. When supplying a state base explicitly, pass `--repo` from nested working directories. `--state BASE` overrides `ARCANA_STATE_DIR` and the checkout default. Relative paths resolve from the working directory. Arcana adds the `v2` directory. The default base is `.warlock/arcana`. An override must be outside the source tree unless it selects that default.

## Invocation, help, version, and exit behavior

Run Arcana through the built binary or Cargo:

```text
arcana <command> [options]
cargo run --manifest-path arcana/Cargo.toml -- <command> [options]
```

Implemented top-level behavior:

- `arcana` with no arguments prints the product name, description, and top-level usage, then succeeds.
- Bare `arcana -h` and `arcana --help` print the same help and succeed.
- Bare `arcana -V` and `arcana --version` print `Arcana <version>` and succeed. The build uses `ARCANA_RELEASE_VERSION` when set, otherwise the Cargo package version.
- Every command accepts `-h` and `--help`. For example, `arcana help scan` and `arcana scan --help` show the same options, effects and example without opening state.
- `-v` or `--verbose` reports stages and timing on stderr. `-vv` adds details such as paths, registration decisions and embedding batch sizes. `-q` or `--quiet` suppresses progress while keeping command results, warnings and errors. JSON and protocol output stay on stdout. Set `WARLOCK_DIAGNOSTIC_FORMAT=json` to suppress verbose text on stderr.
- CLI parse errors print `arcana: <error>`, followed by top-level usage, to stderr and return exit status 2.
- Benchmark parse errors print `arcana benchmark: <error>`, followed by benchmark usage, and also return exit status 2.
- Runtime command failures print `arcana <command>: <error>` to stderr and return a failure status.
- Successful command summaries and query results are written to stdout. `protocol` reserves stdout for JSONL responses.

Graph commands accept `--option value` and `--option=value`; duplicate single-value options are rejected. The [Rust operator module](../src/operator.rs) exposes native graph command handlers. The [repository handlers](../src/commands/mod.rs) accept arguments and output streams. For read-only access hold a [publication pin](../src/publication.rs) for the entire operation.

## Command summary

| Commands | Behavior |
| --- | --- |
| `init`, `scan`, `rebuild` | Configure and publish, incrementally refresh, or force a clean projection. |
| `watch` | Coalesce filesystem changes and invoke the same writer. |
| `status`, `doctor`, `languages` | Check freshness and publication identity, diagnose configuration or manage language selection. |
| `find`, `show`, `refs`, `calls`, `grep` | Query indexed symbols and source evidence. |
| `inspect`, `export` | Analyze a loose artifact or export selected facts. |
| `consumer`, `gc` | Manage post-publication delivery and retained history. |
| `query`, `impact`, `protocol` | Inspect the effective graph in a pinned generation or standalone directory. |
| `import-facts`, `update-facts` | Produce standalone repository artifacts. |
| `vectorize`, `semantic-query` | Build or search an optional generation-specific embedding index. |
| `benchmark` | Exercise deterministic graph workloads. |

## `import-facts`

```text
arcana import-facts \
  --facts <FILE> \
  --output <NEW-DIRECTORY> \
  [--adapter <NAME>] \
  [--adapter-version <VERSION>]
```

Required options are `--facts` and `--output`. Adapter metadata defaults to `manual` and version `1`.

The command:

1. Refuses to run if the output path already exists.
2. Reads the complete fact file as UTF-8 text and parses Arcana’s canonical TSV fact schema.
3. Compiles stable node keys into deterministic snapshot-local dense IDs and packed edges.
4. Creates the output directory.
5. Writes `graph.arcana`, `graph.manifest`, and the canonical binary `repository.arcana` metadata store.
6. Publishes manifest v2 as `repository.manifest` after the graph and repository store have been written and validated.

Success output reports node, edge, and unresolved counts plus packed, metadata, and total byte counts. The resulting directory is standalone; the command does not create or update the selected graph store’s `CURRENT`.

The output-directory rule is strict and tested: rerunning against the same path fails instead of replacing it. Compilation occurs before directory creation, but failures after creation do not use the cleanup path implemented by `update-facts`; operators should treat any failed import output as incomplete and remove or inspect it before retrying with the same path.

See [repository-snapshots.md](repository-snapshots.md) for the artifact contract rather than treating this command summary as the format specification.

## `update-facts`

```text
arcana update-facts \
  --base <repository.manifest> \
  --facts <COMPLETE-REPLACEMENT-FILE> \
  --changed <REPOSITORY-PATH> \
  [--changed <REPOSITORY-PATH> ...] \
  --output <NEW-DIRECTORY>
```

All four option classes are required, and at least one `--changed` path must be supplied. `--base` names the manifest file, not merely its containing directory.

The command opens and fully validates the base repository snapshot, parses the replacement fact file, partitions current and replacement facts by owner, replaces only the declared file partitions, and recompiles the visible repository. The replacement file is currently complete input; it is not a partial fact batch.

An incremental update succeeds only when the stable node-key-to-dense-ID mapping is unchanged. Edge additions and removals are computed relative to the original packed base, which makes the new `overlay.arcana` cumulative even when the input snapshot already had an overlay. Node additions, removals, or renames return an explicit rebuild-required error.

The output directory must not exist. A successful update contains the same repository metadata as a full import, copies the packed base to `graph.arcana`, and includes `overlay.arcana` only when there are edge changes. It preserves the base snapshot’s adapter name and adapter version. Success output reports changed-file, added-edge, removed-edge, and overlay-present values.

If writing the new generation fails after its directory is created, `update-facts` attempts to remove the entire output directory. It never mutates the base snapshot.

See [repository-snapshots.md](repository-snapshots.md) for ownership, cumulative-overlay, and rebuild boundaries.

## Repository lifecycle

```sh
arcana init --repo . --languages rust,python --json
arcana scan --repo . --json
arcana status --repo . --json
arcana watch --repo . --debounce 250ms
arcana rebuild --repo . --json
```

`init` accepts `--adapters DIRECTORY` for an explicit helper root. `init` and `rebuild` accept `--languages`. `scan` consumes the configured selection. `watch` also accepts a reconciliation interval with `--reconcile`. Stop the watcher before running an independent refresh. `--fail-on-warnings` applies to all four write paths.

An invalid `.lexiconignore` at startup prevents watch from starting. If a later edit leaves the file unreadable, watch reports the error and keeps the last publication. Repair the file to resume scanning without restarting the watcher.

A successful publication reports identifiers, mode, warnings and any fallback. `existing` rechecks the immutable pair. `overlay` applies a supported delta against the effective prior graph. `rebuild` projects the prepared facts from scratch. User-defined consumers run after publication. Their failure can be reported separately from the committed result.

Arcana includes the selected external language helpers in its freshness check. In Rust, `Arcana::status()` uses the adapters registered on that handle. A standalone status request uses the saved adapter root and the current environment. Replacing a helper can trigger analysis even when the source files have not changed. Cancelling a scan stops its external frontend processes and leaves the last committed generation available.

Consumer definitions must be regular JSON files no larger than 1 MiB. Arcana records pending deliveries before it changes `CURRENT` and runs registered consumers against the pinned generation after publication. A stopped watcher cancels a running consumer and its child processes. Arcana drains combined stdout and stderr, retains the first 64 KiB and marks truncated output. A failed or interrupted delivery keeps its generation available for [explicit retry](../../docs/reference/state-and-migration.md).

```sh
arcana find --repo . --no-refresh --json main
arcana show --repo . --no-refresh main
arcana refs --repo . --no-refresh main
arcana calls --repo . --no-refresh main
arcana export --repo . --snapshot CURRENT --output facts.jsonl
arcana gc --repo . --dry-run
```

A scan rechecks Python imports when a module or package can change their target. Changes to `package.blood` or `workspace.blood` refresh the Blood catalog. Maven and Gradle changes refresh every enabled Java or Kotlin reader.

History lookup can use another readable generation of the same semantic snapshot. Garbage collection verifies the retained index and graph together before discarding alternatives. If no copy validates, it stops and reports the snapshot ID.

`--no-refresh` keeps direct lookups on published facts. A named semantic `--snapshot S` selects retained index history where supported. Graph commands instead use `--generation G` for physical history and `--snapshot DIRECTORY` for explicit artifact paths. Status is read-only. Its `arcana.status.v2` JSON includes `initialized`, `stale`, `generation`, `snapshot_id`, the graph directory in `snapshot`, warnings, language selection and registered consumers.

Managed `find` and `show` read packed symbols from the selected generation and verify the original fact objects for the returned nodes. A shared node emitted by multiple adapters exposes sorted `languages`; `language` remains the first sorted label, and `--language` matches any label. Use `arcana doctor` to verify all referenced fact objects in the current generation. If an earlier 0.8 build published the generation, run `arcana rebuild --repo .` to publish the lookup artifact. See [managed symbol lookups](repository-snapshots.md#managed-symbol-lookups).

## `query`

```sh
arcana query --repo . --name main --reverse --relation calls
arcana query --snapshot artifact --name main
arcana query --graph graph.arcana --catalogue debug.tsv --name main
```

Managed and standalone repository queries read the verified graph, including its overlay and binary metadata store. They return every exact name match and the requested adjacency. `--reverse` follows incoming edges. `--relation` filters the displayed neighbors. Explicit `--graph` and `--catalogue` form a separate packed-base inspection mode. Both paths are required and cannot be combined with managed selectors.

## `impact`

```text
arcana impact --repo . --name main [--kind function] [--path src/main.rs]
arcana impact --repo . --generation G --node ID
arcana impact --snapshot DIRECTORY --node ID
```

Use `--relation LABEL` repeatedly to restrict traversal. `--max-depth N` and `--limit N` bound results. `--json` returns the protocol impact result with the selected identities for a managed graph. A name resolves inside the same opened graph. Disambiguate matches with kind and path. A numeric ID requires an explicit generation or artifact directory.

## `protocol`

```text
arcana protocol --repo <CHECKOUT> [--generation G]
arcana protocol --snapshot <REPOSITORY-SNAPSHOT-DIRECTORY>
```

A managed session pins one generation until EOF. The artifact form names the directory containing `repository.manifest`. Arcana validates the complete repository snapshot at startup, including the graph manifest, packed base, optional overlay, catalogue, facts, and unresolved store. Startup failure terminates the command with an `arcana protocol:` error.

After startup, the command reads JSON Lines from stdin until EOF and writes and flushes one JSON response per input line. Every response carries protocol ID `arcana.query.v1`, echoes the request `id` when parseable, and has either `ok: true` with `result` or `ok: false` with a structured error code/message. Invalid JSON receives an `invalid_json` response with a null ID. Per-request errors do not stop the server; this continuation behavior is covered by the protocol tests.

Implemented operations are:

```text
capabilities, search_nodes, resolve_symbol, resolve_file, list_nodes,
export_graph, neighbors, paths, reachability, impact, shortest_call_chain,
dead_symbols, operational_role, architecture_summary, unresolved, stats, diff
```

`capabilities` reports protocol identity, protocol version, implementation version, and the supported operation set. Integration consumers use it to reject incompatible Arcana binaries before treating a graph snapshot as queryable.

The request shapes, owning query modules, limits, and graph-export behavior are mapped in this document's code map and the protocol implementation. The protocol is overlay-aware and deterministic; it is the machine boundary for repeated exact graph work, not an HTTP service or semantic-vector endpoint.

### Reachability and impact certainty

Each `reachability` result in `reachable` and each `impact` result in `dependents` carries `depth` and `inferred`. Depth is the shortest permitted distance from any seed. A result is inferred when every shortest path to it uses a `possible-calls` edge. A definite path at the same depth clears the flag, including for subsequent hops. A longer definite path does not change it. Reachability starts at the requested entry nodes and follows outgoing calls. Set `include_possible` to include possible calls.

Impact traverses incoming relationships. A file with a nonempty path seeds the file and every indexed node with that path. Other targets seed one node. The response reports the number of distinct seeds as `seed_count` and excludes those nodes from the dependent count and returned list. The result limit applies after traversal and seed exclusion.

## `vectorize`

```sh
arcana vectorize --repo . --endpoint http://127.0.0.1:9876/v1 --batch-size 32 --batch-concurrency 1
```

Build or reuse the optional vector index for one pinned generation. The directory is derived from its physical identity and the validated model identity. Reuse of cached document embeddings across generations is separate from reuse of a complete vector index.

## `semantic-query`

```sh
arcana semantic-query --repo . --query "request authorization" --limit 10 --json
```

Pass `--expected-generation G` to require the current physical generation to match the graph that supplied the query context. If the index is absent, stale or corrupt the query reports an error. No automatic embedding or repository refresh takes place. See [vector indexing](vector-index.md).

## `benchmark`

```text
arcana benchmark \
  [--tier <small|medium|large|stress>] \
  [--topology <modular|entangled|hub-heavy|layered|dense-subsystem>] \
  [--queries <COUNT>] \
  [--samples <COUNT>] \
  [--seed <NUMBER>] \
  [--csv <PATH>] \
  [--work-dir <PATH>] \
  [--keep-files]
```

`arcana benchmark --help` prints this command’s focused usage. Defaults are tier `small`, topology `modular`, 1,000 queries, 3 samples, seed 0, work directory `target/arcana-benchmark`, no CSV, and temporary-file cleanup enabled. Zero query or sample counts parse as numbers but fail runtime configuration validation.

The benchmark generates one deterministic synthetic base, creates the standard mutation plans, and compares an overlay path with a rebuilt packed graph. It alternates measurement order by sample, validates visible dataset checksums, performs validated reopen measurements, and runs shared random, sequential, and hot-node forward/reverse query workloads. It does not read `.warlock/arcana/v2/CURRENT` or benchmark a live repository.

Generated packed, overlay, and manifest files are removed when the run object is dropped unless `--keep-files` is set; the work directory itself remains. Human output reports medians, speedups, throughput, and file sizes. `--csv` creates parent directories as needed, writes raw samples including fingerprints with replacement semantics, and prints `raw samples: <path>` after success.

The benchmark tests cover option parsing and all tier/topology presets, plus checksum/query equivalence and default cleanup across every standard mutation pattern. See [../README.md](../README.md#benchmarks) for the benchmark’s purpose and workload overview.

## Managed repository state layout

```text
<base>/v2/
  config.json
  CURRENT
  PENDING                    # outstanding transaction only
  READERS                    # cross-process reader and reclamation coordination
  snapshots/<S>.json         # content-addressed immutable fact manifest
  objects/                   # immutable language facts
  generations/<G>/
    manifest.json            # semantic ID, graph and language digests, epoch, warnings
    index/languages.json     # recorded file language labels
    index/lookup.bin         # packed node rows, source fact objects and shared adapter labels
    graph/
      lexicon.snapshot       # exact S consumed by this graph
      repository.manifest
      repository.arcana
      graph.manifest
      graph.arcana
      overlay.arcana         # only when needed
  history/                   # committed generations eligible for historical reads
  vectors/                   # optional generation-specific indexes
  vector-cache/              # optional shared embedding objects
```

Directory names use the hexadecimal body of each SHA-256 ID. `CURRENT` is the only live pointer. Standalone outputs and previous state layouts do not participate in selection.

## Locking and concurrency

One repository writer coordinates source capture, candidate construction, installation, pointer replacement and recovery. It pins the generation for post-publication work before releasing the writer lock. A shared reader lease protects all artifacts in use. Reclamation requires an exclusive lease and revalidates the preview before deleting files. It refuses to run while readers, consumers or a pending publication hold state.

## Failure behavior and operational diagnostics

Before `CURRENT` changes, a failed build, strict warning, input race or cancellation leaves the prior pair selected. After replacement, a cleanup failure leaves a committed pair with outstanding bookkeeping. Recovery verifies the journal against the pointer and candidate identity. Ambiguity stops recovery. Preserve damaged state for diagnosis. A forced rebuild can repair a broken graph if the head and fact manifest still authenticate.

Structured diagnostics use `warlock.diagnostic.v1`. Keep stdout reserved for results, especially when serving JSON Lines. `ARCANA_GRAPH_PROFILE` enables graph-build timing on stderr. Historical reads never substitute another generation when the requested one has expired.

## Test evidence

The publication suite exercises cancellation, crash recovery, strict warnings, digest corruption, pinned history, reclamation, successive disjoint overlays and clean-rebuild equivalence. CLI and managed tests exercise command selection, state paths, source changes, watch and consumer delivery.

## Code map

- [Dispatch and selectors](../src/cli.rs), [main](../src/main.rs) and [repository handlers](../src/commands/mod.rs)
- [Managed repository coordinator](../src/managed/scan.rs) and [publication](../src/publication.rs)
- [Graph projection](../src/projection/mod.rs), [queries](../src/cli_query.rs) and [protocol](../graph/src/protocol/mod.rs)
- [Recovery tests](../src/publication/recovery_tests.rs) and [overlay tests](../src/publication/overlay_tests.rs)

## Related docs

- [Arcana architecture](ARCHITECTURE.md)
- [Lexicon fact contract](LEXICON_CONTRACT.md)
- [Repository snapshots](repository-snapshots.md)
- [Vector index](vector-index.md)

## Notes

Ordinary scans may reuse source digests for files whose size and modification time match the prior inventory. Use `arcana rebuild --repo .` after a tool changes content while preserving both values. A rebuild rehashes source contents during capture and again before publication. A language-specific rebuild keeps edits to skipped languages pending for a later scan.
