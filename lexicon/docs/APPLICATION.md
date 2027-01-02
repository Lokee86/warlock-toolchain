# Lexicon library use

Parent index: [Lexicon documentation](README.md)

## Purpose

Describe how applications request language analysis and inspect supplied source.

## Overview

The adapter host takes an explicit helper directory. Build an `AdapterRequest` with a repository, candidate language and analysis mode. The default request mode is full. An incremental request supplies relative changed and removed paths. The caller selects a scope consistent with the adapter's capabilities.

`AdapterHost::analyze` validates the emitted language, version, ownership and record shape, then returns a normalized `Analysis`. Frontend errors stay visible to the caller. Artifact inspection uses `ArtifactInspectRequest` with an explicit path and content. The result carries observed or inferred language evidence and supported capability metadata.

## Commands

Use [Arcana](../../arcana/docs/APPLICATION.md) for repository setup, scan, lookup, export and lifecycle commands.


## Transaction and recovery

[Arcana architecture](../../arcana/docs/ARCHITECTURE.md) describes how the repository coordinator validates and publishes one fact and graph generation.

## Watch behavior

Arcana watch follows selected repository paths and applies `.lexiconignore`, language scope rules and default exclusions. Adapters apply exclusions during discovery so an ignored file cannot resolve a visible call or contribute a finding. The C# bridge passes permitted paths to its compiler helper. Editing an ignored file leaves the snapshot unchanged. After changing `.lexiconignore`, run `arcana scan` to refresh the inventory. See [Go adapter inventory](GO_ADAPTER.md#source-discovery) for Go-specific exclusions.

## Code map

`lexicon/src/adapters/host.rs` selects, invokes and validates an adapter. `lexicon/src/inspect.rs` owns direct artifact inspection. `arcana/src/managed/` owns repository operations.

## Related docs

- [Lexicon library reference](../../docs/reference/lexicon.md)
- [Adapter authoring guide](ADAPTER_AUTHORING.md)
- [Facts-v1 contract](../spec/README.md)

## Notes

Helper requirements vary by language. The [adapter index](../adapters/README.md) records those requirements.
