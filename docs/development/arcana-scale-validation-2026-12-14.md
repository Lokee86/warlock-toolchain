# Arcana Full-Hermes Scale Validation & No-op Sync Fix (2026-12-14)

Parent index: [Development Documentation](INDEX.md)

## Purpose

Validate Arcana `sync` ingestion, snapshot storage, no-op sync, and `arcana.query.v1` protocol queries against a full multi-million-fact Hermes Lexicon snapshot, and record the no-op sync memory/latency fix uncovered during testing.

## Overview

The original run measured a Windows release build on one Hermes checkout. Reusing the current graph spent most of its memory loading facts that no-op sync immediately discarded. The prototype switched to a file-backed store. The measurements below describe that prototype.

## Corpus & environment

- Binary: `target/release/arcana.exe` (Rust release build, Windows 11, 16 CPUs)
- Input Lexicon snapshot: `hermes-agent/.lexicon` (`sha256:98c6d78f996c5eb0a538046a8f10e1c337a14c3e899512e65af3b5e8b94b60fc`, **13,588 Python files**)
- Published Arcana graph: **1,504,388 nodes**, **3,330,858 edges**, **841,094 unresolved** (**5,676,340 total facts**)
- Published snapshot footprint: `graph.arcana` 61.1 MiB + `repository.arcana` 649.9 MiB = **711.0 MiB** total (`compatibility_warnings=0`)

## Measurements

| Operation | Wall time | Peak RSS | Notes |
| --- | ---: | ---: | --- |
| Cold `arcana sync` (`mode=rebuild`) | 287.79 s | 923.0 MiB | Full 5.68M-fact ingestion from 13,588 Lexicon objects |
| No-op `arcana sync` (`mode=existing`, **before**) | 30.51 s | 3,398.3 MiB | `plan_existing_output` called `RepositorySnapshot::open`, deserializing all 5.68M facts only to drop them |
| No-op `arcana sync` (`mode=existing`, **after**) | **3.38 s** | **131.6 MiB** | **9.0× faster**, **25.8× lower RSS** (-3.27 GiB) via `RepositoryUpdateBase::open` + `open_incremental_store()` |
| `arcana protocol` startup + `capabilities` | 3.34 s | 126.5 MiB | Streaming/indexed open on 711 MiB snapshot |
| `arcana protocol` `stats` | 1.13 s | 126.5 MiB | Full graph statistics over 1.50M nodes / 3.33M edges |
| `arcana protocol` `search_nodes` (`"main"`, limit 5) | 1.98 s | 126.5 MiB | Substring symbol search across 1.50M nodes |

## Prototype

In `arcana/src/cli_sync_build.rs::plan_existing_output`, replaced `RepositorySnapshot::open(output.join("repository.manifest"))` with `RepositoryUpdateBase::open(...).and_then(|base| base.open_incremental_store().map(|_| ()))`. This version checked artifact checksums but could reuse a graph whose manifest reported the wrong unresolved count.

## Original verification

- `cargo test -p arcana --lib cli_sync`: 13/13 passed.
- Re-measured no-op `arcana sync` and `arcana protocol` on the live 5.68M-fact Hermes snapshot.

## Related docs

See the [Arcana reference](../reference/arcana.md) for current sync behavior and the [behavioral contract matrix](behavioral-contract-matrix.md) for regression tests.

## Notes

The reviewed implementation uses `RepositoryQuerySnapshot::open` so reuse checks match those of the query reader, including unresolved counts and repository identity. The sync tests verify that a damaged count triggers a rebuild and that successful reuse avoids full fact materialization. The full Hermes timing and memory measurements have not been repeated with these additional checks.
