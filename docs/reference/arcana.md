# Arcana reference

Parent index: [Reference](INDEX.md)

New checkouts use `.warlock/lexicon` and `.warlock/arcana`. Existing `.lexicon` and `.arcana` directories remain supported. See [state layout and migration](state-and-migration.md).

## Purpose

Define Arcana's current direct command surface, managed graph state, Lexicon synchronization, deterministic query protocol, optional semantic vectors, and implementation ownership.

## Overview

Arcana consumes a verified immutable Lexicon snapshot and publishes immutable graph state for deterministic structural queries. It is directly operable and does not require Grimoire.

For a task-oriented first-use guide, start with the [Arcana operator how-to](../../arcana/docs/HOWTO.md). Exact command/state semantics live in [Arcana application](../../arcana/docs/APPLICATION.md).

## Command access

Use the standalone executable:

```text
arcana <command> ...
```

The main command families are:

| Command | Purpose |
| --- | --- |
| `sync` | Synchronize managed `.warlock/arcana/` state from the current Lexicon snapshot. |
| `sync --register` | Synchronize and register Arcana as a Lexicon post-publication consumer. |
| `sync --fail-on-warnings` | Fail before publishing `CURRENT` if any `compatibility.warnings` are recorded (for example, skipped edges with missing endpoints). |
| `protocol --snapshot <path>` | Serve overlay-aware `arcana.query.v1` JSONL requests against one verified snapshot. |
| `query` | Inspect an explicitly supplied packed graph/catalogue directly; this does not apply overlays. |
| `vectorize` | Explicitly build the optional semantic entry-point index. |
| `semantic-query` | Query that optional semantic index for graph entry points. |
| `import-facts` | Build a standalone repository snapshot from canonical fact input. |
| `update-facts` | Produce a new standalone generation from declared changed-file facts when node identity permits an overlay. |
| `benchmark` | Exercise deterministic packed/overlay graph workloads. |

Linked Rust hosts call the same import, update, sync and vector handlers through the [Arcana operator module](../../arcana/src/operator.rs). Registering a Lexicon consumer in a linked host requires an explicit Arcana executable path.

## Normal operator path

Prepare Lexicon first:

```text
lexicon init --repo /path/to/repository
```

Synchronize and register Arcana:

```text
cd /path/to/repository
arcana sync --register
```

Later repository updates normally begin with:

```text
lexicon scan --repo /path/to/repository
```

When registered, Arcana can be synchronized automatically after successful Lexicon publication. Explicit `arcana sync [--repo <DIRECTORY>] [--register] [--fail-on-warnings]` remains valid, and `arcana status [--repo <DIRECTORY>] [--state <DIRECTORY>] [--json]` inspects the active snapshot, generation, Lexicon snapshot ID, and compatibility warning count.

When the Lexicon snapshot is unchanged, `arcana sync` checks the published graph and file-backed store with the query reader. Valid generations return `mode=existing` without loading all repository facts or rereading Lexicon objects. A manifest count mismatch triggers a rebuild from Lexicon. Keep the source snapshot available for repairs. Overlay generations compose each incremental edge delta onto the previous generation's overlay relative to the original packed base, so successive disjoint edits and reverts match a clean rebuild; an overlay generation without the `overlay.format` (`composed-v1`) marker is treated as unverified legacy state and automatically rebuilt with `reason=unverified-overlay-generation`. When a replacement delta cannot be rewritten into the managed store without changing the owned node set (for example, file scope nodes recorded without path ownership), sync treats the mismatch as recoverable and performs a clean rebuild with `reason=changed-node-set` instead of failing.

By default, `arcana sync` skips edges with missing endpoints and unresolved references with missing sources. It reports the relation and available location on stderr and in `compatibility.warnings`. Warlock returns the same messages in `warnings` and records them during watches. In CI, `--fail-on-warnings` leaves `CURRENT` and registration unchanged when warnings occur. The generation directory remains available for inspection. The flag applies only to that invocation.

## Managed state

For a new checkout with no override, Arcana creates this directory tree. In the examples below, `<arcana-store>` means the selected `--state` path, `ARCANA_STATE_DIR`, or the default directory. An existing `.arcana` is the default when `.warlock/arcana` is absent.

```text
.warlock/arcana/
  CURRENT
  LOCK
  snapshots/
    <lexicon-digest>/
      graph.arcana
      overlay.arcana              # optional
      overlay.format              # optional; marks composed overlays
      graph.manifest
      repository.arcana
      repository.manifest
      lexicon.snapshot
      compatibility.warnings      # optional
  vector-cache/                   # optional
  vectors/                        # optional
```

Keep generated state out of version control. Read `<arcana-store>/CURRENT` and remove the leading `sha256:` from its snapshot identity to obtain `<digest>`.

## Query protocol

The stable machine boundary is `arcana.query.v1`. Start a session with:

```text
arcana protocol --snapshot <arcana-store>/snapshots/<digest>
```

Then send one JSON object per line. Begin with capabilities:

```json
{"id":"cap","op":"capabilities"}
```

Common operations include `search_nodes`, `resolve_symbol`, `resolve_file`, `neighbors`, `paths`, `reachability`, `impact`, `shortest_call_chain`, `dead_symbols`, `operational_role`, `architecture_summary`, `unresolved`, `stats`, and `diff`.

The protocol validates the complete repository snapshot and is overlay-aware. Consumers should use it instead of reading packed bytes directly when they need authoritative managed-state graph results.

Read `inferred` on each reachability or impact result to see whether every shortest permitted path includes a possible call. File impact starts from all nodes at the file path. The result reports `seed_count` and omits the seeds from dependents. See [query certainty](../../arcana/docs/APPLICATION.md#reachability-and-impact-certainty).

## Direct query

`arcana query` is intentionally narrower:

```text
arcana query \
  --graph <snapshot>/graph.arcana \
  --catalogue <debug-catalogue.tsv> \
  --name ExactSymbolName
```

It reads the packed base plus an explicitly supplied debug/export TSV catalogue and does not merge `overlay.arcana`. Published snapshots use `repository.arcana`; use `protocol` for normal managed snapshots.

## Lexicon boundary

Lexicon owns language parsing, normalized semantic facts, durable identities, source spans, and immutable semantic snapshots. Arcana owns graph ingestion, packed graph storage, overlays, traversal, graph algorithms, and graph-local query semantics.

Arcana records the exact Lexicon snapshot it consumed and rejects corrupt or incompatible input rather than silently substituting stale graph state.

See [Lexicon ingestion contract](../../arcana/docs/LEXICON_CONTRACT.md).

## Optional semantic vectors

Arcana can build an optional index through a compatible OpenAI-style embedding endpoint. Run both commands with the same environment used for sync. If sync used an explicit `--state`, pass that same option to both commands.

```text
cd /path/to/repository
arcana vectorize
arcana semantic-query --query "profile persistence"
```

Semantic matches are entry points. Exact relationships, paths, reachability, and impact remain deterministic graph operations.

## Common diagnostics

If no graph snapshot exists, verify Lexicon with `lexicon status` and `lexicon doctor`, then run explicit `arcana sync`.

If a snapshot is rejected, rebuild/synchronize from verified Lexicon state rather than editing `.warlock/arcana/` files manually.

If automatic synchronization does not occur, inspect the Lexicon consumer registration and rerun `arcana sync --register`.

If direct `query` disagrees with a managed snapshot containing an overlay, use `protocol`; direct query intentionally sees only the packed base.

## Code map

| Concern | Current implementation | Verification |
| --- | --- | --- |
| CLI parsing/dispatch | `arcana/src/main.rs`, `arcana/src/progress.rs`, `arcana/src/cli.rs`, `arcana/src/cli_query.rs`, `arcana/src/cli_sync.rs` | Arcana CLI and progress tests |
| Lexicon synchronization | `arcana/src/cli_sync.rs`, `arcana/src/cli_sync_state.rs`, `arcana/src/lexicon/` | sync/Lexicon tests |
| Repository fact collection | `arcana/src/repository/facts.rs` | repository parsing and encoding tests |
| Repository compilation/catalogue | `arcana/src/repository/` | repository tests |
| Packed graph/snapshots | `arcana/src/storage/`, `arcana/src/snapshot/` | storage/snapshot tests |
| Query protocol | `arcana/src/protocol/` | protocol tests |
| Optional vectors | `arcana/src/vector/`, `arcana/src/cli_vectors.rs` | vector tests |
| Deterministic synthetic benchmarks | `arcana/src/benchmark/`, `arcana/src/synthetic/` | benchmark/synthetic tests |

## Related docs

- [Arcana operator how-to](../../arcana/docs/HOWTO.md)
- [Arcana application](../../arcana/docs/APPLICATION.md)
- [Arcana architecture](../../arcana/docs/ARCHITECTURE.md)
- [Lexicon ingestion contract](../../arcana/docs/LEXICON_CONTRACT.md)
- [Repository snapshots](../../arcana/docs/repository-snapshots.md)
- [Installation](installation.md)

## Notes

See [CLI diagnostics and exit classes](diagnostics.md) for stderr format selection and process exit codes. Interactive non-JSON commands (excluding `protocol`) show a stderr spinner with elapsed time unless `WARLOCK_NO_PROGRESS=1` is set.

Arcana is a deterministic graph provider. Higher-level task interpretation, ranking, and agent orchestration belong to consumers such as Warlock or Pitlord.
