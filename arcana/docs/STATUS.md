# Arcana current implementation status and limitations

Parent index: [Arcana Documentation](README.md)

## Purpose

This document records Arcana's current implementation status, supported capabilities, responsibility boundaries, explicit limitations, and non-implemented possibilities.

## Overview

Arcana combines the repository index and graph into one managed publication. The language adapters remain a reusable Rust library. The same executable also supports standalone artifacts and the graph workload harness.

## Status at a glance

| Capability | Implementation |
| --- | --- |
| Configuration and refresh | `init` includes the first scan. `scan`, `watch` and `rebuild` use one writer. |
| Direct lookup | Indexed symbols, references, calls, source queries and fact export. |
| Graph | Verified compact projection, deterministic queries, cumulative overlays and standalone artifact import. |
| Lifecycle | One live pointer, retained generation pins, crash recovery, strict warnings, optional consumers and reclamation. |
| Semantic entry points | Optional embedding service and explicit vector index per physical generation. |

See [application behavior](APPLICATION.md) and [architecture](ARCHITECTURE.md) for current contracts. Older evaluation reports describe the builds they measured.

## Implemented capabilities

### Packed storage

The packed graph format is implemented as immutable, versioned little-endian bytes with forward and reverse offset, endpoint, and edge-kind sections. The writer canonicalizes logical edges, writes through a synchronized temporary file, and refuses to replace an existing packed path. Opening reads the file into a shared byte buffer and validates the header, exact layout and length, payload and logical-dataset checksums, offset tables, endpoint bounds, and adjacency ordering before exposing forward and reverse iterators.

The packed file stores dense topology only. Durable external identities, paths, names, kinds, content identities, source spans, facts, and unresolved records are repository metadata bound separately by `repository.manifest`.

Evidence: [`storage/format.rs`](../graph/src/storage/format.rs), [`storage/writer.rs`](../graph/src/storage/writer.rs), [`storage/reader.rs`](../graph/src/storage/reader.rs), the oracle comparisons in [`storage/tests.rs`](../graph/src/storage/tests.rs), and corruption rejection in [`storage/corruption_tests.rs`](../graph/src/storage/corruption_tests.rs).

### Graph and repository snapshots

A graph snapshot composes one validated packed base with zero or one overlay under `graph.manifest`. A repository snapshot binds that graph manifest to canonical `repository.arcana` metadata under immutable manifest v2 in `repository.manifest`. Repository opening verifies the bound store checksum, the store's internal checksums, and graph/store consistency before exposing data; full publication writes the repository manifest last.

A scan installs an immutable, verified generation and commits it with one atomic replacement of `CURRENT`. Existing reader leases continue to serve the prior pair.

Library-level compaction is implemented: it materializes the visible graph into a new packed base, verifies edge-count and dataset-checksum equivalence, and publishes a new base-only graph manifest without modifying the source snapshot.

Evidence in [the publication tests](../src/publication/overlay_tests.rs) and [recovery tests](../src/publication/recovery_tests.rs).

### Overlays and incremental updates

Overlays store canonical edge additions and removed-edge tombstones bound to an exact packed base identity. Visible forward and reverse reads merge the base with overlay operations. Incremental generations keep the original dense node mapping and write one cumulative overlay relative to the original packed base.

`update-facts` replaces declared owners from complete standalone facts. A managed scan verifies the selected delta against the effective prior graph and falls back once for unsupported changes such as an owned node-set change.

Evidence in [the publication tests](../src/publication/overlay_tests.rs) and [recovery tests](../src/publication/recovery_tests.rs).

### Ingestion and repository compilation

The index invokes Lexicon adapters, computes invalidation and stores verified immutable objects. The facade feeds compact node and relationship passes from the prepared semantic manifest to the graph builder. Unknown relation labels produce persisted warnings. A strict warning gate can prevent publication. The [fact contract](LEXICON_CONTRACT.md) describes ownership, compatibility and identifiers.

### Exact protocol operations

`arcana protocol` opens one validated repository snapshot and serves repeated JSON Lines requests over stdin/stdout. Responses use `arcana.query.v1`, echo parseable request IDs, and return either a result or a structured error. Invalid requests do not terminate the already-open session.

The current request enum and router implement 16 operations:

```text
search_nodes, resolve_symbol, resolve_file, list_nodes, export_graph,
neighbors, paths, reachability, impact, shortest_call_chain, dead_symbols,
operational_role, architecture_summary, unresolved, stats, diff
```

These operations cover exact node lookup, bounded traversal and path analysis, impact and reachability, call chains, dead-symbol and role summaries, architecture communities, unresolved evidence, graph statistics, snapshot comparison, and export. They query the visible graph, including an overlay when present.

Evidence: [`protocol/request.rs`](../graph/src/protocol/request.rs), [`protocol/session.rs`](../graph/src/protocol/session.rs), the narrow query modules under [`protocol/`](../graph/src/protocol/), and [`protocol/tests.rs`](../graph/src/protocol/tests.rs).

### Graph export

`export_graph` is a bounded protocol operation, not a packed-storage dump. It optionally normalizes a path prefix, pages matching catalogue nodes, appends validated pinned nodes without advancing the page, and emits only visible edges whose endpoints are both in the returned node set. Node and edge output is deterministic. The default page limit is 1,000 and the implementation caps a requested page at 100,000 nodes.

Evidence: [`protocol/graph_export.rs`](../graph/src/protocol/graph_export.rs) and the paging, pinning, path-normalization, determinism, and visible-overlay cases in [`protocol/tests.rs`](../graph/src/protocol/tests.rs).

### Optional semantic vectors

`vectorize` and the reusable `vector` module implement deterministic graph-document rendering, content-addressed cache reuse, resumable bounded-concurrency embedding, index publication, validation, and rollback. `semantic-query` validates the current or expected snapshot and embedding identity, embeds the query, exact-scans normalized `f32` records, and sorts by descending score with stable node key as the tie-breaker.

The current source uses vector-index format version 3 and semantic-eligibility policy version 6. Policy v6 indexes selected declaration, file, structural, interstack, process, CLI, protocol, and state-path entry points; it excludes high-volume detail such as variables, parameters, fields, imports, exports, constants, tests, directories, repository roots, synthetic `@...` paths, and anonymous closures/lambdas. Documents include bounded immediate graph evidence: at most 12 outgoing relationships, 12 incoming relationships, 8 unresolved records, and 6,000 UTF-8 bytes.

Vector state is optional and explicitly built. Ordinary scan, snapshot opening, packed traversal, and exact protocol operations do not require embeddings. Semantic hits are candidate entry points; exact graph operations remain authoritative for identities, relationships, paths, impact, and call chains.

Evidence: [`vector/documents.rs`](../graph/src/vector/documents.rs), [`vector/cache.rs`](../graph/src/vector/cache.rs), [`vector/build.rs`](../graph/src/vector/build.rs), [`vector/index.rs`](../graph/src/vector/index.rs), [`vector/search.rs`](../graph/src/vector/search.rs), [`vector/documents_tests.rs`](../graph/src/vector/documents_tests.rs), [`vector/index_tests.rs`](../graph/src/vector/index_tests.rs), and [vector-index.md](vector-index.md).

### Synthetic workloads

Arcana implements deterministic modular, entangled, hub-heavy, layered, and dense-subsystem generators. Standard tiers range from 10,000 nodes/100,000 edges to 5,000,000 nodes/50,000,000 edges. Generation validates requested capacity and topology parameters and produces canonical, unique, directed non-self edges for a given specification and seed.

Mutation planning implements single-node, local-range, scattered, hub-focused, and one-percent edge-replacement scenarios. Mutations preserve node and edge totals and edge-kind counts while supplying the same logical visible dataset to overlay and rebuilt-packed paths.

These workloads are storage/snapshot test and benchmark inputs. They are not Lexicon ingestion, production repository samples, or evidence that every real repository has one of these topologies.

Evidence: [`synthetic/spec.rs`](../graph/src/synthetic/spec.rs), [`synthetic/generator.rs`](../graph/src/synthetic/generator.rs), [`synthetic/mutation/`](../graph/src/synthetic/mutation/), their focused tests, and [`benchmark/mutation_plan.rs`](../graph/src/benchmark/mutation_plan.rs).

### Benchmarks and evaluation evidence

`arcana benchmark` is an implemented release-mode CLI harness, not a Cargo `#[bench]` target. It generates one synthetic base, applies the five standard mutation plans, alternates overlay/rebuild measurement order, verifies visible checksum equivalence, measures validated reopen, and compares warm random, sequential, and hot-node forward/reverse query workloads using shared operations and fingerprints. Human output reports medians, speedups, throughput, and file sizes; optional CSV contains raw samples.

The harness benchmarks synthetic overlay and rebuilt-packed representations, not `.warlock/arcana/v2/CURRENT`, repository compilation, Lexicon analysis, Grimoire discovery, or production end-to-end latency. Its focused tests prove option coverage, cleanup, and logical equivalence; test duration is not benchmark evidence. No numeric storage result is a permanent product claim: a result applies only to its exact tier, topology, seed, query/sample counts, revision, release build, toolchain, operating system, hardware, and ambient load.

The repository also retains semantic retrieval evaluations under [`evaluation/results/`](../../evaluation/results/). The paired July 2026 reports measured policy v5 on specific Grimoire and Space Rocks corpora; current source uses policy v6. Those reports are historical calibration evidence for their recorded snapshots and conditions, not a current quality guarantee or evidence of general recall.

Evidence: [`benchmark/mutation_runner.rs`](../graph/src/benchmark/mutation_runner.rs), [`benchmark/mutation_query.rs`](../graph/src/benchmark/mutation_query.rs), [`benchmark/report.rs`](../graph/src/benchmark/report.rs), benchmark tests, [DEVELOPMENT.md](DEVELOPMENT.md#correctness-tests-versus-performance-evidence), and the [semantic calibration summary](../../evaluation/results/arcana-semantic-vector-calibration-2026-07-26.md).

## Standalone Arcana and consumer responsibilities

Arcana owns adapter orchestration, indexing, projection, graph queries, storage, lifecycle and optional consumer delivery. Lexicon implements the language frontends. Policy and agent workflow remain with consumers. A linked reader holds one pin while using either half of a publication. A command-line caller can request an explicit generation to avoid mixing graph-local IDs across requests.

## Current limitations and non-claims

- Language parsing depends on the selected Lexicon adapters and their required helpers.
- **Dense IDs are not durable identities.** `NodeId` values are snapshot-local. Lexicon SHA-256 identity and Arcana `NodeKey` are the cross-snapshot seams.
- Each graph has at most one cumulative overlay. A change to the dense node mapping requires a clean graph.
- **Changed-file input is not yet a partial fact batch.** `update-facts` selects changed ownership partitions from a complete replacement fact file.
- Managed `query --name` opens the effective graph. Raw `query --graph --catalogue` opens the supplied packed base only.
- **Protocol sessions are fixed-snapshot stdio sessions.** The implementation is JSONL over stdin/stdout, not HTTP, a resident network service, or an automatically refreshing session. Restart against another generation to observe a newly published snapshot.
- **Traversal and export are bounded.** Protocol limits can truncate results. Graph export returns an induced subgraph over one page plus pins, not a complete unbounded graph dump; edges to nodes outside that returned set are omitted.
- **Unresolved evidence is retained, not resolved.** Arcana stores and queries unresolved records but has no implemented resolver pass that rewrites them into edges.
- **Compaction has no CLI command.** `compact_snapshot` is a tested library operation; `arcana compact` is not part of the current command parser.
- **Compatibility degradation can reduce graph completeness.** Unknown relationship labels are skipped with persistent warnings rather than assigned invented semantics.
- **Packed reads are not memory-mapped.** The current safe reader loads packed bytes into memory. Arcana makes no claim of lazy sharding or a resident graph service for arbitrarily large repositories.
- **Historical Hermes measurements.** The 2026-09-27 field run measured ~1.59 GB peak RSS for rebuild and ~2.0–2.22 GB for overlay. The old previous-generation fact/TSV materialization is removed, but overlay still retains the complete compact `repository.arcana` byte backing while current Lexicon facts are materialized. See the [Hermes storage/sync report](../evaluation/results/hermes-arcana-storage-performance-2026-09-27/report.md).
- **Semantic search is optional, selective, and exact-scan.** It indexes only policy-eligible entry points, depends on an external plain-HTTP embedding endpoint, scans stored `f32` vectors rather than using an ANN index, and does not establish relationship truth.
- **Vector absence is not graph staleness.** Missing, stale, corrupt, or unavailable vector state blocks or degrades semantic retrieval only; it does not invalidate deterministic synchronization or exact protocol queries.
- **Synthetic scale is not production scalability proof.** Supported generator tiers and passing correctness tests do not establish latency, memory, or throughput guarantees for real repositories.
- **Benchmarks are conditional evidence.** The storage harness compares two representations under synthetic workloads. Historical semantic evaluations are corpus- and policy-specific. Neither is an SLA, a universal ranking claim, or proof that Arcana improves every repository investigation.

## Future possibilities that are not implemented behavior

Focused documents mention or leave room for direct adapter-produced file-scoped fact batches, a provenance sidecar, and later unresolved-reference resolver passes. The source does not currently implement those boundaries. A compaction CLI, automatic vector construction during scan, automatic semantic-vector use by higher-level consumers, approximate-nearest-neighbour indexing, and a network protocol service are likewise not current capabilities or commitments.

Treat any such change as future work until it has an owning source path, focused tests, and updated contracts. Current source constants and request enums remain authoritative when older focused documents or evaluation reports describe an earlier policy or integration state.

## Related docs

- [Application and operations](APPLICATION.md)
- [Arcana architecture](ARCHITECTURE.md)
- [Repository snapshots](repository-snapshots.md)
- [Vector index](vector-index.md)

## Notes

Update this page when an implemented capability, limit, format policy, or responsibility boundary changes.
