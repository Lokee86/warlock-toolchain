# Lexicon architecture

Parent index: [Lexicon documentation](README.md)

## Purpose

Describe language evidence and the interfaces downstream tools use.

## Overview

`languages` returns routing candidates and dialect evidence. The adapter host assembles a trusted frontend and checks version and schema. Native Rust adapters return structured facts. External C# and TypeScript helpers enter through facts-v1. The Go helper sends compiler observations to the Rust Go adapter, which resolves identities and emits facts. The fingerprint includes adapter and helper inputs used by Arcana to detect drift.

## Code map

| Responsibility | Implementation |
| --- | --- |
| Candidate routing, definitions and evidence | [`src/languages.rs`](../src/languages.rs), [`src/languages/`](../src/languages/) |
| Direct host calls and helper validation | [`src/adapters/`](../src/adapters/), [`adapters/`](../adapters/) |
| Fact schema, IDs and normalization | [`src/facts/`](../src/facts/), [`src/analysis.rs`](../src/analysis.rs), [`src/identity.rs`](../src/identity.rs) |
| Explicit source inspection | [`src/inspect.rs`](../src/inspect.rs) |
| Fact storage, incremental planning and interstack | [`arcana/index/`](../../arcana/index/) |
| Graph storage, construction and queries | [`arcana/graph/`](../../arcana/graph/) |

## Publication and recovery

Arcana's managed writer commits the index and graph from the same analysis. Arcana owns source capture, selective rebuild, watch, retention and the generation commit point. [Arcana architecture](../../arcana/docs/ARCHITECTURE.md)

## Tests

`lexicon/tests/` covers registered languages and adapter output. `arcana/index/tests/` covers index and dependency behavior. `arcana/tests/managed_*.rs` covers the managed transaction.

## Related docs

- [Adapter authoring guide](ADAPTER_AUTHORING.md)
- [Library reference](../../docs/reference/lexicon.md)
- [Compatibility contracts](../spec/README.md)

## Notes

Adapter-specific uncertainty is preserved in unresolved facts and explicit possible relationship kinds.
