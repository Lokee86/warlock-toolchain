# Lexicon fact contract


Parent index: [Arcana Documentation](README.md)

## Purpose

Describe how Arcana preserves normalized language evidence from Lexicon while building a queryable repository graph.

## Overview

The Lexicon Rust library accepts explicit sources and analysis requests. Arcana's index planner invokes adapters and stores normalized facts. It prepares a content-addressed manifest without selecting a repository head. Arcana's facade passes that exact identity to graph projection, then publishes the verified pair.

The metadata reader can compare two authenticated manifests without opening fact objects. It detects changed paths, additions, removals and changes to shared language objects. Projection consumes two bounded passes over the selected objects. It verifies content addresses, ownership, schema and configuration before accepting records. Nodes come first, then edges and unresolved references. Direct lookup and graph projection share the binary decoder.

Binary v2 is the normal object encoding. The existing v1 binary and JSON object codecs still handle explicitly supplied objects in the fact contract. These codecs do not open old state layouts or import former repository heads. The standalone graph importer accepts canonical TSV separately.

## Identity boundary

Lexicon owns SHA-256 fact identities. Arcana stores the full node identity, compacts it to a 64-bit `NodeKey` and rejects collisions. Dense `NodeId` values belong to one graph generation. The semantic snapshot hash retains the `lexicon:snapshot:v1` domain and its terminating zero byte. Physical generation identity uses a separate domain and covers the publication manifest.

The index records which adapter emitted each file. Where a file fact gives a concrete language, projection records it for that source path. Graph export includes `language` on nodes with an unambiguous source label. For example, a C-family file may report `c` or `cpp` even for a header. Consumers can mark unlabeled nodes as unknown or explicitly inferred. A node identity emitted by multiple adapters must carry an identical `NodeRecord`; projection coalesces it, and lookup exposes all emitting adapter labels and matches language filters against any label. Conflicting records for one identity fail projection.

## Preserved semantics

Arcana accepts the common Lexicon node and relation vocabulary, including:

- interfaces, traits, constructors, and parameters;
- definite `calls` and conservative `possible-calls` as separate relations;
- conversions, implementations, inheritance, trait use, overrides, reads, writes, and annotations;
- interstack `http-endpoint`, `message-channel`, and `config-key` nodes;
- `calls-endpoint`, `handled-by`, `publishes`, `consumes`, and `reads-config` relationships;
- unresolved references with source spans and candidate metadata.

Source spans and unresolved-reference evidence are preserved in `repository.arcana`. Explicit file ownership drives Arcana's file-scoped replacement model. Binary record attributes are length-prefixed, so Arcana can skip arbitrary Lexicon `attributes` without parsing or persisting them; adding a provenance sidecar later will not require changing graph identity.

## Forward compatibility and warnings

Arcana does not reject an otherwise valid Lexicon snapshot solely because a newer adapter emits an unrecognized semantic label:

- Lexicon's `unresolved-symbol` and `incomplete-analysis` are typed reasons in both regular and compact ingestion. They retain the unresolved reference without a compatibility warning. The packed store keeps the v0.5.4 text encoding for both labels, preserving queries on existing graphs and rollback to the earlier reader. Numeric codes 1–15 keep their existing meanings. When other sort fields match, both build paths order numeric reasons first, then text reasons by label. A new, unknown reason still preserves its original text and produces a warning.
- known unresolved-reason labels remain typed, including the C-family macro reasons `unsupported-macro-expansion`, `macro-argument-mismatch`, `macro-expansion-cycle`, and `macro-expansion-depth`, plus Java compiler signals `compiler-analysis-failed` and `compiler-identity-mismatch` (the Rust adapter also emits `compiler-analysis-failed` for Cargo manifests that `cargo metadata` cannot load);
- unknown unresolved-reason labels are preserved verbatim and remain queryable and visible in statistics;
- unknown node kinds are conservatively represented as `symbol` so their identities and recognized relationships remain available;
- edge and unresolved-reference records with unknown relation labels are skipped because Arcana cannot safely invent graph semantics for them.

A dangling edge or unresolved source generates a compatibility diagnostic. Arcana checks both compact keys and full identities. An unsupported delta is projected once from the full prepared facts. A prior generation with warnings also gets a fresh projection when inputs change.

Warnings are deduplicated and bound to the immutable generation manifest. `--fail-on-warnings` rejects the candidate before pointer replacement and also rejects an unchanged pair with warnings. Structural errors, invalid identities and storage corruption remain fatal.

## Publication and reuse

One writer coordinates indexing and projection. It validates dependency proofs, checks fresh inputs and publishes by atomically replacing `CURRENT`. A no-op requires both halves to authenticate. A supported delta selects only changed owners for decoding and verifies that untouched objects still match their content addresses. The graph includes the effective previous overlay. Consumers are optional and run after commit. See [the architecture](ARCHITECTURE.md) for recovery and leases.

## Code map

- [Language evidence](../../lexicon/src/lib.rs)
- [Snapshot metadata](../index/src/reader/mod.rs), [verified passes](../index/src/reader/visit.rs) and [shared decoder](../index/src/storage/binary/mod.rs)
- [Projection bridge](../src/projection/input.rs), [graph builder](../graph/src/projection/mod.rs) and [wire fixtures](../src/projection/tests/wire.rs)

## Related docs

- [Arcana architecture](ARCHITECTURE.md)
- [Repository snapshots](repository-snapshots.md)
- [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md)
- [Root analysis stack](../../docs/architecture/analysis-stack.md)

## Notes

A semantic ID can appear in more than one generation. Pin a generation when correlating graph output, lookup results and consumer delivery.
