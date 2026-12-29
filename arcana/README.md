# Arcana

One Arcana scan publishes symbol lookup and graph queries for the same checkout. Lexicon supplies the language adapters. Arcana owns the repository index, graph and refresh lifecycle in [Warlock Toolchain](https://github.com/Lokee86/warlock-toolchain).

```sh
arcana init --repo .
arcana find --repo . --no-refresh main
arcana impact --repo . --name main --max-depth 3 --limit 20 --json
# After editing sources
arcana scan --repo . --json
arcana status --repo . --json
```

Initialization includes the first scan. A subsequent scan can reuse a complete publication, overlay supported changes or rebuild from the prepared facts. A successful scan needs no graph registration or follow-up command. See the [operator guide](docs/HOWTO.md).

## Ownership boundaries

- [Lexicon](../lexicon/README.md) owns language detection, adapters, normalized facts and their identities.
- [arcana-index](index/src/lib.rs) owns source inventory, incremental planning, immutable manifests and objects, verified fact decoding and direct lookup.
- [arcana-graph](graph/src/lib.rs) owns projection, repository storage, packed graphs, overlays, traversal, protocol and vector indexing. Its graph primitives work independently of repository analysis.
- [arcana](src/lib.rs) joins the two libraries. It owns repository selection, writer coordination, publication, reader leases, watch and user-facing commands.
- Warlock and other consumers own their workflows and policy. They can link the Rust library or invoke the Arcana executable.

## Graph workload foundation

Arcana includes deterministic synthetic graph generation for exercising
its packed storage, snapshot, overlay, and compaction systems across more than a
single toy topology.

The workload foundation currently includes five topology families:

- **Modular** — cohesive clusters with a configurable cross-cluster edge share.
- **Entangled** — hubs, cross-cluster relationships, cycles, and local edges.
- **Hub-heavy** — a small set of nodes owns most incoming and outgoing edges.
- **Layered** — deep, mostly forward relationships with a smaller irregular
  edge set.
- **Dense subsystem** — a tightly connected subsystem inside a larger sparse
  graph.

Standard scale tiers range from 10,000 nodes and 100,000 edges to 5,000,000
nodes and 50,000,000 edges. Generation scales with requested edges rather than
enumerating every possible node pair.

Mutation plans cover single-node, local-range, scattered, hub-focused, and
percentage updates. A plan contains exact removed and replacement edges so the
overlay and rebuilt packed snapshot receive the same logical update.

## Determinism and invariants

Synthetic datasets and mutations are controlled by explicit seeds. Generated
and mutated graphs guarantee:

- exact requested edge counts;
- unique directed non-self edges;
- canonical source/target/kind ordering;
- topology-specific edge distributions;
- stable output for the same specification and seed; and
- preserved edge-kind counts across mutations.

The generator uses a small internal permutation sampler and has no third-party
dependencies. Dataset construction is outside the measured update and query
windows and is reused by both benchmark paths.

## Packed adjacency format

The immutable packed format uses a fixed, versioned, little-endian header
followed by aligned forward offsets, forward targets, forward edge kinds,
reverse offsets, reverse sources, and reverse edge kinds. The writer
canonicalizes logical edges, streams deterministic bytes through a temporary
file, syncs them, and atomically commits a new snapshot path.

Opening a packed graph validates the header, exact section layout, file length,
payload checksum, logical dataset checksum, offset tables, node bounds, and
adjacency ordering. Queries read directly from the packed byte buffer without
rebuilding an in-memory graph. A separate in-memory implementation provides the
correctness oracle used by round-trip tests.

## Snapshots and overlays

Arcana snapshots are immutable compositions rather than mutable graph
files. A snapshot manifest identifies one validated packed base plus an optional
immutable overlay. The manifest is published last, so readers never observe a
partially assembled snapshot.

Overlay v1 stores canonical added edges and removed-edge tombstones bound to the
exact node count, edge count, and dataset checksum of its packed base. Opening a
snapshot validates the base, overlay, manifest identities, visible edge count,
and visible dataset checksum before queries are allowed. Forward and reverse
queries merge the base adjacency with small in-memory overlay indexes without
rewriting the packed base.

Snapshot and overlay files are content-identifiable and refuse in-place
replacement. `compact_snapshot` materializes the visible graph into a new packed
base, verifies its edge count and checksum, and publishes a new base-only
manifest last. The source snapshot remains untouched.

## Repository ingestion

The default store is `.warlock/arcana/v2`. A single `CURRENT` selects an immutable physical generation `G`. Its authenticated manifest identifies the semantic snapshot `S`, the graph built from that exact input and the selected languages. A rebuild can produce a new `G` for the same `S`. Use SHA-256 fact identities across generations and resolve dense graph IDs afresh in each one.

A file edit replaces all graph contributions owned by that path. Some come from shared index objects. For example, the index can store a repository-to-file containment edge with the repository while the graph assigns it to the file. Arcana includes those contributions in the update. If shared objects change or node identities differ, Arcana rebuilds the graph from verified facts.

```sh
arcana query --repo . --name main --reverse
arcana protocol --repo .
```

`protocol` reads JSON Lines on standard input and serves the pinned graph until EOF. Try `{"op":"stats"}` or `{"op":"search_nodes","query":"main","limit":10}`. For historical work, pass `--generation G` from an earlier report while retained. Use `import-facts` or `update-facts` to create standalone artifacts, then `--snapshot DIRECTORY` to inspect one explicitly.

Fresh installations start with `arcana init`. This pre-1.0 cutover leaves former stores untouched. Regenerate state from the checkout. Keep generated state out of version control.

## Optional semantic graph index

With an OpenAI-compatible embedding service available, run `arcana vectorize --repo .` followed by `arcana semantic-query --repo . --query "request routing"`. Vector data belongs to one physical generation and embedding identity. A query fails if the required index is absent or stale. Deterministic graph operations need no embedding service. See the [vector contract](docs/vector-index.md).

## Benchmarks

The benchmark harness compares immutable overlays against rebuilding a complete
packed replacement while treating the existing packed base as shared storage:

```text
cargo run --release -- benchmark \
  --tier small \
  --topology modular \
  --queries 10000 \
  --samples 3 \
  --csv target/benchmarks/small-modular-mutations.csv
```

Supported tiers are `small`, `medium`, `large`, and `stress`. Supported
synthetic topologies are `modular`, `entangled`, `hub-heavy`, `layered`, and
`dense-subsystem`.

The five mutation workloads cover one hot node, a local range, scattered
changes, hub-focused changes, and one percent of all edges. Each run measures
creation, fully validated reopen, warm forward/reverse queries, and incremental
file size. Overlay and rebuilt-packed results must produce identical visible
graph checksums and query fingerprints.

## Documentation

- [Documentation index](docs/README.md)
- [Application and operations](docs/APPLICATION.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Maintainer map](docs/MAINTAINER_MAP.md)
- [Development and verification](docs/DEVELOPMENT.md)
- [Current status and limitations](docs/STATUS.md)
- [Lexicon fact contract](docs/LEXICON_CONTRACT.md)
- [Repository snapshot contract](docs/repository-snapshots.md)
- [Optional semantic vector index](docs/vector-index.md)

## Development

From the workspace root with the repository Rust toolchain installed, run the following checks.

```sh
cargo fmt -p arcana -p arcana-index -p arcana-graph -- --check
cargo test --locked -p arcana -p arcana-index -p arcana-graph
cargo run --locked -p arcana -- --help
```

## License

Arcana is licensed under the [Apache License, Version 2.0](LICENSE.md). See the repository root [LICENSING.md](../LICENSING.md).
