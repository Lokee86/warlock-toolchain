# Lexicon–Arcana analysis stack

Parent index: [Architecture](INDEX.md)

## Purpose

Define the deterministic lifecycle from repository source through language analysis to graph queries.

## Overview

Lexicon supplies reusable language analysis. Arcana coordinates repository analysis and publishes the index and graph together. Consumers can also read source and Git directly.

## Publication pipeline

```text
repository files
  -> Arcana source inventory and language selection
  -> Lexicon adapters emit normalized facts
  -> Arcana materializes index and repository graph
  -> atomic generation publication in .warlock/arcana/v2/
  -> pinned readers: CLI, MCP, UI, Pitlord, Archivist
```

## Lexicon stage

Lexicon owns language-specific parsing, symbol and relationship evidence, and normalized facts. Adapters expose language semantics without owning repository state. Unknown relationships remain unresolved.

## Arcana stage

Arcana owns incremental planning, source and configuration checks, storage, graph compilation, recovery, and publication. A generation selects a semantic snapshot and its matching graph. Readers pin generations while using them. Historical generations remain readable until reclaimed.

Pitlord gets indexed paths and content IDs from `Pin::source_digests()`. The pin binds these checks to the generation Pitlord is reading. A managed graph query can reuse its pin’s validated graph for one session. Each new pin validates the graph again.

For MCP `find`, `show`, `refs` and `calls`, Warlock Operations passes the validated generation to Arcana. Arcana reads the exact snapshot named by that pin, verifies its fact objects and uses the CLI's filters and output format. The lookup never reopens `CURRENT`. The request releases its pin when it finishes.

For cleanup, `Store::plan_gc(keep_snapshots)` combines the requested retention count with the snapshots and generations protected by consumers. Arcana rechecks the plan before deleting data. Active readers block reclamation.

The graph includes packed forward/reverse adjacency and repository metadata. Overlays can represent eligible edge changes. Compaction creates a new immutable base.

## Normal operational path

```text
arcana init --repo /path/to/repository
arcana scan --repo /path/to/repository
arcana status --repo /path/to/repository --json
```

Initialization publishes the first generation. Subsequent scans update both products. Custom consumers can run after publication; their failures do not roll back the generation.

## Query path

Arcana provides bounded symbol lookup, neighbors, impact, paths, call chains, unresolved references, statistics, and architecture summaries. The `arcana.query.v1` protocol supports requests such as

```json
{"id":1,"op":"search_nodes","query":"session creation","limit":12}
{"id":2,"op":"resolve_symbol","name":"CreateSession","limit":12}
{"id":3,"op":"neighbors","node_id":123,"direction":"incoming","limit":20}
{"id":4,"op":"impact","node_id":123,"max_depth":3,"limit":40}
```

Verify material implementation conclusions against source.

## Snapshot alignment

- A committed generation binds the index and graph.
- Pin a generation across related reads. Node IDs are local to that graph.
- Current-source checks detect changed inventories and analysis settings. Explicit historical reads retain their selected generation.
- Corrupt or unrelated state fails explicitly.

## Optional semantic graph index

Arcana may build semantic entry points using an OpenAI-compatible embedding endpoint. Embeddings do not replace deterministic graph relationships.

## Change ownership

| Change | Owner |
| --- | --- |
| Parsing, declarations, calls, dataflow, dependencies | Lexicon adapter |
| Normalized node/edge/unresolved contracts | Lexicon |
| Source inventory, index publication, recovery | Arcana |
| Graph packing, overlays, compaction, traversal | Arcana |
| Agent/context/task orchestration | Warlock or another consumer |
| Literal search, file reads, Git/history | Ordinary development tools |

## Historical Grimoire layer

The former Grimoire discovery, sessions, document indexes, MCP, and provider routing are retired. Historical benchmark results retain their original condition names.

## Code map

| Boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Lexicon adapters | `lexicon/src/adapters/`, `lexicon/src/facts/` | `lexicon/tests/` |
| Arcana index and scan | `arcana/index/src/` | `arcana/tests/managed_scan_engine.rs` |
| Arcana publication | `arcana/src/managed/`, `arcana/src/publication.rs` | `arcana/tests/managed_publication.rs`, `arcana/tests/managed_recovery.rs` |
| Graph and protocol | `arcana/graph/src/` | graph module tests |
| Optional vectors | `arcana/src/vector.rs` | Arcana vector tests |

## Tests

Adapter, incremental scan, publication, recovery, traversal, and consumer tests protect the active stack. Historical benchmark conditions remain evidence for their original implementations.

## Related docs

- [Component architecture](components.md)
- [System overview](system-overview.md)
- [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md)
- [Arcana architecture](../../arcana/docs/ARCHITECTURE.md)

## Notes

Task decomposition and context orchestration belong to downstream consumers.
