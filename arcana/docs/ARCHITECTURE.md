# Arcana implementation architecture

Parent index: [Arcana Documentation](README.md)

## Purpose

This document defines Arcana's ownership, dependency direction, ingestion, compilation, packed storage, immutable snapshots, protocol, vectors, concurrency, failure boundaries, and invariants.

## Overview

Arcana is one repository-analysis product with a facade and two lower libraries. The facade is the sole owner of selection and publication. The index engine and graph engine consume explicit inputs. Neither engine depends on its sibling.

## Scope and dependency direction

```text
arcana
  +-- arcana-index --> lexicon
  +-- arcana-graph
```

[Lexicon](../../lexicon/src/lib.rs) exposes adapters, source and language classification, fact validation and stable identities. [arcana-index](../index/src/lib.rs) owns discovery, plans, invalidation, captures, content-addressed objects, verified readers and direct lookup. [arcana-graph](../graph/src/lib.rs) owns compact projection and graph semantics. [arcana](../src/lib.rs) owns the joins between them, managed storage policy, commands and consumer delivery.

`NodeId`, `EdgeKind`, `Edge` and `GraphDataset` are defined under `graph/src/synthetic` and exported by the graph crate and facade. Packed traversal has no dependency on a checkout or adapter.

### Traversal API

The [traversal module](../graph/src/traversal.rs) accepts dense node IDs below `node_count`. Callers provide neighbors and choose which relationships to include. Traversal rejects invalid IDs and returns callback errors to the caller.

- `bfs_distances` measures minimum hop counts from any starting node, including repeated starts. The depth bound is inclusive. Unreached nodes have no distance.
- `shortest_path` returns one shortest path. `bounded_simple_paths` enumerates paths in depth-first neighbor order, preserving edge kinds and avoiding repeated nodes within each path. The start and target may coincide. A zero limit skips the search and sets `truncated`. Otherwise the flag indicates that the limit left candidates unexplored. Depth and result limits do not bound the number of dead ends explored.
- `connected_components` treats selected nodes and the edges between them as an undirected graph. Components are ordered by minimum node ID, members are sorted, and unselected nodes have no component index.

Architecture summaries use the same component walk on their filtered adjacency. Repository queries keep their own certainty-aware breadth-first search and relationship filters.

### Domain layering

The generic graph engine does not know what an application node or relation means. A domain adapter owns durable external identity and semantic typing, then compiles or maps that domain into Arcana's dense graph representation.

```text
domain model                    Arcana graph substrate
------------                    ----------------------
stable external identity   ->   snapshot-local NodeId
domain relation kind       ->   EdgeKind
domain relationships       ->   GraphDataset
                                packed storage
                                snapshots / overlays
                                traversal
```

The built-in repository layer provides one such adapter through `RepositoryFacts`, `NodeKey`, `NodeKind`, `RelationKind`, catalogue metadata, and repository snapshots. It is a first-party application of Arcana's graph engine, not the definition of the engine itself.

Reliquary demonstrates the independent-consumer boundary in production code: it depends on the Arcana crate for `NodeId`, `EdgeKind`, `Edge`, `GraphDataset`, `storage::InMemoryGraph`, and generic traversal while retaining its own memory/entity/observation identities and relation semantics.

Evidence: [`lib.rs`](../src/lib.rs), [`repository/mod.rs`](../graph/src/repository/mod.rs), [`storage/mod.rs`](../graph/src/storage/mod.rs), [`snapshot/mod.rs`](../graph/src/snapshot/mod.rs), [`protocol/mod.rs`](../graph/src/protocol/mod.rs), [`vector/mod.rs`](../graph/src/vector/mod.rs), and [`synthetic/mod.rs`](../graph/src/synthetic/mod.rs).

## Implemented ownership boundaries

### Verified fact input

The [index reader](../index/src/reader/mod.rs) opens a named content-addressed manifest. Loading metadata alone does not traverse fact objects. A record visit authenticates each object and checks owner, source, adapter, schema and analysis configuration. The [facade bridge](../src/projection/input.rs) feeds records to the [graph builder](../graph/src/projection/mod.rs). The node pass establishes keys and identities. The second pass handles relationships and unresolved references. The same binary decoder serves lookup and graph projection.

Source languages are collected during projection. File facts can refine adapter-family labels. A supported delta carries forward unchanged labels. Each generation records the complete map and binds it with a checksum. Graph export leaves unknown or ambiguous paths unlabeled.

### Repository facts and compilation

`repository` owns language-neutral nodes, relationships, unresolved references, source spans, repository-relative paths, and their canonical persisted text forms. Compilation validates conflicting nodes and missing endpoints, orders nodes by `NodeKey`, assigns dense snapshot-local `NodeId` values, maps relations to stable nonzero edge codes, canonicalizes repeated relationship occurrences into one reachability edge, and builds the dense-ID catalogue.

File-scoped update planning partitions facts by owner, replaces only declared file partitions, recompiles the visible fact set, and compares the complete stable-key-to-dense-ID map. It produces edge additions and removals relative to the original packed base only when that map and the packed node count remain unchanged.

Evidence: [`repository/model.rs`](../graph/src/repository/model.rs), [`repository/compiler.rs`](../graph/src/repository/compiler.rs), [`repository/ownership.rs`](../graph/src/repository/ownership.rs), [`repository/incremental.rs`](../graph/src/repository/incremental.rs), and their focused `compiler_catalogue_tests.rs`, `ownership_tests.rs`, and `incremental_tests.rs` files under [`repository/`](../graph/src/repository/).

### Packed storage

`storage` owns the immutable packed graph format. The writer canonicalizes the dataset, emits forward and reverse adjacency sections with counts and checksums, synchronizes a temporary file, and refuses to replace an existing packed path. The reader loads one immutable shared byte buffer, validates the header, layout, file and payload lengths, checksums, offset tables, endpoint bounds, and adjacency ordering, then exposes forward and reverse iterators.

Packed storage contains dense graph topology, not durable external identities or source metadata. Those remain in repository artifacts bound by `repository.manifest`.

Evidence: [`storage/writer.rs`](../graph/src/storage/writer.rs), [`storage/reader.rs`](../graph/src/storage/reader.rs), [`storage/tests.rs`](../graph/src/storage/tests.rs), and [`storage/corruption_tests.rs`](../graph/src/storage/corruption_tests.rs).

### Immutable graph snapshots and overlays

`snapshot` composes a packed base with zero or one overlay under `graph.manifest`. An overlay contains canonical added-edge and removed-edge operations and is bound to the base node count, edge count, and dataset checksum. Opening a graph snapshot validates the base, overlay, visible edge count, visible dataset checksum, and derived snapshot identity before serving reads.

Without an overlay, visible-neighbor iterators borrow packed adjacency directly. With an overlay, reads merge base neighbors, removals, and additions in either direction. Overlays change edges only; they cannot change the dense node set. Incremental generations therefore keep the original packed base and write one cumulative overlay relative to it.

Evidence: [`snapshot/graph.rs`](../graph/src/snapshot/graph.rs), [`snapshot/overlay.rs`](../graph/src/snapshot/overlay.rs), [`snapshot/overlay_validation.rs`](../graph/src/snapshot/overlay_validation.rs), [`snapshot/graph_tests.rs`](../graph/src/snapshot/graph_tests.rs), [`snapshot/overlay_tests.rs`](../graph/src/snapshot/overlay_tests.rs), and [`cli_update_tests.rs`](../src/cli_update_tests.rs).

### Repository snapshots

A repository snapshot binds `graph.manifest` and the canonical binary `repository.arcana` metadata store under manifest v2 in `repository.manifest`. Publication validates graph/store consistency and writes the repository manifest last. Opening rechecks the manifest-bound store checksum, the store's internal section/payload checksums, and graph/store invariants before exposing repository data.

Full compilation writes a new packed base and base-only graph manifest. Changed-file updates copy the original packed base, optionally write a cumulative overlay, and publish new metadata describing the visible generation. Neither path mutates its source generation.

Evidence: [`repository/repository_snapshot.rs`](../graph/src/repository/repository_snapshot.rs), [`repository/repository_snapshot_validation.rs`](../graph/src/repository/repository_snapshot_validation.rs), [`repository/repository_snapshot_tests.rs`](../graph/src/repository/repository_snapshot_tests.rs), [`cli_commands.rs`](../src/cli_commands.rs), and [`cli_update.rs`](../src/cli_update.rs). Artifact details are in [repository-snapshots.md](repository-snapshots.md).

### Compaction

Compaction is a library operation owned by `snapshot::compaction`. It opens a source graph snapshot, materializes its visible forward edges, writes a new immutable packed base, verifies visible edge-count and dataset-checksum equivalence, and publishes a new base-only manifest. It removes incomplete output on verification/publication failure and never modifies the source snapshot. There is no compaction CLI command in the current command surface.

Evidence: [`snapshot/compaction.rs`](../graph/src/snapshot/compaction.rs) and [`snapshot/compaction_tests.rs`](../graph/src/snapshot/compaction_tests.rs).

### Query protocol

`protocol` opens one validated `RepositoryQuerySnapshot` at startup and serves repeated JSON Lines requests through its visible graph and file-backed query interface. Every response uses `arcana.query.v1`, echoes the parseable request ID, and is either a result or a structured error. A request error does not terminate the stdin/stdout loop.

Operations are routed to narrow owners for node lookup, neighbors, unresolved records, bounded traversal/path/analysis, architecture summaries, statistics, snapshot diff, and graph export. They query `GraphSnapshot`, so they see visible overlay state rather than only the packed base.

Evidence: [`protocol/session.rs`](../graph/src/protocol/session.rs), [`protocol/server.rs`](../graph/src/protocol/server.rs), [`protocol/response.rs`](../graph/src/protocol/response.rs), the narrow query modules under [`protocol/`](../graph/src/protocol/), and [`protocol/tests.rs`](../graph/src/protocol/tests.rs).

### Graph export

`protocol::graph_export` owns graph export rather than the storage layer. It normalizes an optional path prefix, selects a bounded catalogue page, adds validated pinned nodes without advancing that page, and emits only visible edges whose endpoints are both in the returned node set. Nodes follow catalogue/page order; edges are sorted deterministically. Export uses overlay-aware forward adjacency and caps a page at 100,000 nodes.

Evidence: [`protocol/graph_export.rs`](../graph/src/protocol/graph_export.rs) and the paged, pinned-node, and visible-overlay export cases in [`protocol/tests.rs`](../graph/src/protocol/tests.rs).

### Optional vectors

[Vector jobs](../src/vector.rs) retain a reader lease and pass an explicit graph directory, state root and physical ID to [the graph vector library](../graph/src/vector/mod.rs). Model identity and the graph manifest bind each index. Concurrent publication can advance the repository while a job completes against its original generation. The next generation cannot silently reuse that index. Content-keyed embeddings remain reusable.

## Concurrency and publication

The repository lock serializes writers, including watch and reclamation. Under that lock, the coordinator checks `PENDING` and resolves the prior head. The index planner captures source and configuration inputs, preserving the semantic snapshot hash domain. It writes immutable content-addressed data without moving a pointer.

A unique transaction marker owns a staged directory. The journal records that marker, the previous head, candidate semantic ID and eventually the physical ID. The writer validates the graph and its input binding, synchronizes the files and installs the generation directory. It rechecks cancellation, source and configuration before atomically replacing `CURRENT`. That replacement commits the pair. The history marker and journal retirement follow. A post-commit bookkeeping failure remains a committed publication.

Recovery never sorts directories by time to choose a head. It checks the journal, marker, generation digest and current pointer. It discards provably uncommitted staging, completes bookkeeping for a matching committed generation, or reports an ambiguous transaction without choosing either candidate.

A reader takes a shared reclamation lease before selecting a generation. A concurrent scan can publish without invalidating that lease. Consumers receive a pinned pair after the writer unlocks. Collection takes the writer lock and an exclusive reclamation lease. It refuses a stale preview, a live reader or an interrupted publication. A generation contains its own packed base and cumulative overlay, so no base in another generation is needed.

## Degradation and failure boundaries

The [fact contract](LEXICON_CONTRACT.md) specifies compatibility warnings and strict behavior. Unknown labels can degrade with recorded evidence. Storage corruption, identity conflicts, unsafe paths, cancellation and I/O errors stop the attempt. A changed owner set or another classified unsupported delta can select one clean projection from the already prepared facts. The standalone `update-facts` command reports a rebuild requirement when it cannot preserve the mapping.

## End-to-end data flows

### Managed full build

1. The [managed coordinator](../src/managed/scan.rs) prepares one semantic manifest and selects its exact ID.
2. The facade streams verified records through the compact graph builder. It writes the canonical repository store and packed adjacency, then validates before publication.
3. The [publication writer](../src/publication/writer.rs) commits and returns a leased pair. An eligible consumer operates on that pair independently of any later refresh.

### Managed delta

For a scoped Python edit, the [dependency reader](../index/src/storage/dependency_index_read.rs) follows callers transitively because their arguments can affect types in the edited file. Only the changed files and their direct dependents are selected for new file records. The [scope builder](../index/src/scope.rs) preserves directory names even for data-only folders and asks Lexicon which local Python sources to stage. A connected project can require substantially more context than the files being rewritten.

Compare the prior and candidate manifests. Shared input changes require a clean graph. For a supported delta, authenticate the unchanged objects and decode only changed owners. Resolve untouched targets against the verified base store. Check stable ownership, rewrite affected metadata and compose changes with the previous effective overlay. Removing a prior change can eliminate the overlay completely. Verify the resulting store, graph identity and reverse adjacency through the same publication path.

### Lookups and graph export

CLI and MCP `find` and `show` share the packed reader exposed by `Store::find_filtered` and `Store::resolve`. These operations hold the selected generation's lease and validate the generation identity and its index manifest binding. They verify the packed repository header and the complete `Strings` and `Nodes` sections. A generation-bound `index/lookup.bin` maps packed node rows to the ordinal of each original shared or file fact object, with overrides where source kind or path differs from the packed graph. It also records the sorted adapter labels of a shared node emitted by more than one adapter. Lookup ranks or resolves on the compact rows, then verifies the winning objects and locates their original records by full source ID. Language filters match any label on a shared node. This reuses the packed symbol data without a separate symbol catalogue. See [the integrity boundary](repository-snapshots.md#managed-symbol-lookups).

Strict fact lookups through `SnapshotLookup::load_nodes` share one [immutable sorted table](../index/src/lookup/cache.rs) within the process, keyed by the store root and verified semantic snapshot ID. The retention budget is 96 MiB, including nested attributes. Larger lookups still execute. The table holds no generation lease. Each strict load rechecks the manifest and every referenced object, including on a hit. Identical `NodeRecord` values from different adapter entries coalesce into one `LookupNode` with sorted `languages`; a same-ID record with different node fields fails the lookup. `refs`, `calls`, and `grep` retain their relationship-backed lookup path. CLI processes cannot share this memory.

The index reader selects `S` from a pinned generation. Graph operations use its immutable graph directory. A JSON Lines session holds the pair for its entire lifetime. `export_graph` emits stable page ordering, optional explicit pins, selected language labels and edges between returned nodes. Vector jobs share the same generation binding.

## Invariants

1. **Cross-snapshot identity is not dense identity.** Lexicon SHA-256 identity and Arcana `NodeKey` cross boundaries; `NodeId` is deterministic but snapshot-local.
2. **A packed base is immutable.** New generations create or copy artifacts; writers do not modify published packed bytes in place.
3. **An overlay is edge-only and base-bound.** Its operations apply to one exact packed base and cannot alter the dense node set.
4. **Visible graph identity is verified.** Counts, checksums, and derived IDs cover the base-plus-overlay view; compaction must preserve visible count and checksum.
5. **Repository metadata and topology form one generation.** `repository.manifest` binds and validates graph, catalogue, facts, and unresolved records.
6. **Readers observe one published generation.** Managed graph publication replaces `CURRENT` only after generation assembly; protocol pins one opened snapshot; vector work checks `CURRENT` for races.
7. **Exact graph behavior is embedding-independent.** Vectors can supply entry points but do not create, replace, or reinterpret graph relationships.
8. **Degradation is explicit.** Accepted Lexicon vocabulary loss produces persisted warnings; structural corruption and unsafe semantic guesses fail or are skipped according to the documented boundary.

## Query ownership

Interactive protocol sessions and in-process Rust consumers (such as `pitlord-arcana`) consume `repository::RepositoryQuerySnapshot` (including typed `architecture_summary` in `graph/src/repository/architecture.rs`) along with public `NodeKind`/`RelationKind` `as_str`/`parse` helpers in `graph/src/repository/model.rs`. This owner binds one validated immutable generation to its visible graph, file-backed metadata, persisted lookup indexes, bounded sequential scans, and source-range unresolved reads. Protocol handlers render individual owned response entries; they do not own a reconstructed `RepositoryCatalogue` or repository-wide unresolved index. Rich `RepositorySnapshot` restoration and semantic compilation remain explicit audit/build responsibilities. See [Repository snapshots](repository-snapshots.md) for integrity, memory, duplicate-record, and query contracts.

## Code map

- [Configuration and state paths](../src/managed/config/mod.rs), [repository operations](../src/managed/api/mod.rs)
- [Snapshot comparison and verified streams](../index/src/reader/mod.rs), [projection policy](../src/projection/mod.rs)
- [Generation manifests](../src/publication/manifest.rs), [transaction recovery](../src/publication/journal.rs), [leases](../src/publication.rs)
- [Repository graph](../graph/src/repository/mod.rs), [binary store](../graph/src/repository_store/mod.rs), [protocol](../graph/src/protocol/mod.rs)

## Tests

[Overlay regressions](../src/publication/overlay_tests.rs) compare incremental results with clean builds. [Recovery tests](../src/publication/recovery_tests.rs) exercise both sides of the commit point, retained readers, corruption and repair. [Wire tests](../src/projection/tests/wire.rs) compare direct decoding and streaming input.

## Related docs

- [Application and operations](APPLICATION.md)
- [Lexicon fact contract](LEXICON_CONTRACT.md)
- [Repository snapshots](repository-snapshots.md)
- [Maintainer map](MAINTAINER_MAP.md)

## Notes

Exact graph behavior remains embedding-independent; optional vectors supply entry points rather than graph truth.
