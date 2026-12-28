# Arcana Maintainer Map

Parent index: [Arcana Documentation](README.md)

## Purpose

This document routes common Arcana changes to their canonical documentation and implementation boundary. It is a navigation aid, not a file-by-file source inventory.

## Overview

Use this page to select the owning Arcana document. Continue in that document's focused code map for exact implementation and verification paths.

## Change routing

| Change area | Canonical documentation | Primary implementation boundary |
| --- | --- | --- |
| Commands, flags, diagnostics, and exit behavior | [Application](APPLICATION.md) | `src/cli.rs`, `src/cli_*.rs`, `src/main.rs` |
| Lexicon adapters and verified fact input | [Lexicon contract](LEXICON_CONTRACT.md) | `../lexicon/src/`, `index/src/reader/`, `src/projection/` |
| Repository lifecycle, watch and publication | [Architecture](ARCHITECTURE.md) | `src/managed/`, `src/publication/` |
| Source discovery, storage and lookup | [Application](APPLICATION.md) | `index/src/`, `src/commands/` |
| Repository facts, identities, and dense compilation | [Architecture](ARCHITECTURE.md) | `graph/src/repository/` |
| Packed graph format and validation | [Architecture](ARCHITECTURE.md) | `graph/src/storage/` |
| Graph and repository snapshots, overlays, and compaction | [Repository snapshots](repository-snapshots.md) | `graph/src/snapshot/`, repository snapshot modules |
| Deterministic graph protocol and traversal | [Application](APPLICATION.md), [Architecture](ARCHITECTURE.md) | `graph/src/protocol/` |
| Optional semantic graph vectors | [Vector index](vector-index.md) | `graph/src/vector/`, `src/cli_vectors.rs` |
| Synthetic graphs and performance evidence | [Development](DEVELOPMENT.md) | `graph/src/synthetic/`, `graph/src/benchmark/` |
| Build and verification | [Development](DEVELOPMENT.md) | `Cargo.toml`, module tests, integration fixtures |

## Boundaries

The facade coordinates repository state. The index and graph libraries receive explicit inputs and never choose a repository head independently. Lexicon owns parsing and language evidence. Vectors help select entry points. Graph traversal supplies deterministic relationships.

## Related docs

- [Architecture](ARCHITECTURE.md)
- [Application](APPLICATION.md)
- [Development](DEVELOPMENT.md)
- [Status](STATUS.md)

## Notes

Use this map to select the owning document, then use that document's code map for exact implementation paths.
