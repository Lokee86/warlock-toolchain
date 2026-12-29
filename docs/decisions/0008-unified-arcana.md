# ADR 0008: Publish one Arcana analysis per repository

Parent index: [Architecture decisions](INDEX.md)

## Purpose

Make one repository update sufficient for symbol lookups, graph queries and downstream checks. Keep the language adapters reusable outside a repository analysis session.

## Overview

Arcana owns the analysis lifecycle. Lexicon provides language evidence to callers.

## Status

Accepted for the pre-1.0 source cutover. This decision supersedes the separate Lexicon and Arcana product and process boundaries in [ADR 0001](0001-monorepo-independent-components.md), [ADR 0004](0004-process-protocol-boundaries.md) and [ADR 0006](0006-retire-grimoire-lead-with-lexicon-arcana.md). Grimoire remains retired. [Immutable state](0003-immutable-generated-state.md) and [frontend observations](0007-authoritative-frontends-emit-observations.md) still apply.

## Context

Separate heads allowed a newly indexed symbol and its previous graph to appear in the same answer. A post-scan hook, a client or both could run the graph update. Readers had to compare two stores and users had to repair synchronization. See the [boundary audit](../planning/lexicon-arcana-audit.md).

## Decision

- `lexicon` owns the language registry, adapters, identities and normalized fact contracts. It accepts explicit inputs.
- `arcana-index` prepares and reads source objects, manifests and lookup data. `arcana-graph` projects facts into a queryable graph and owns graph operations.
- `arcana` owns configuration, writer exclusion, recovery, publication, retention, watch and delivery. It exposes the public Rust API and one analysis command. `arcana init` creates the first generation and `arcana scan` updates it.
- A managed writer prepares and verifies both representations before changing `CURRENT`. A semantic snapshot ID names the facts. A generation ID names a particular publication, including its graph. A reader pins that generation until its work finishes.
- Consumers receive an already committed generation. Failed delivery can be retried against that generation. It cannot undo the publication. Unchanged scans skip delivery.
- Standalone imports and optional vectors stay separate from the managed writer. Graph-backed clients pass one pinned choice across related operations.
- The optional, separately built `warlock sync` calls one Arcana scan. MCP uses the shared operations catalog. The optional UI, Pitlord and Archivist read the same publication.

The 0.8 bundle contains `arcana`, `pitlord`, `scribe` and `warlock-mcp`. The unified CLI and GUI remain available as separate source builds.

## Consequences

A cold initialization and a coordinated client update replace compatibility aliases, converters and dual writes. Old state stays untouched. New scans pay the cost of maintaining the graph even for lookup-only users. The cost is measurable with the [acceptance harness](../../scripts/arcana_acceptance_benchmark.md). A graph failure before publication leaves prior results available.

## Related docs

- [Analysis stack](../architecture/analysis-stack.md)
- [Layout and migration](../reference/state-and-migration.md)
- [Cutover gates](../planning/arcana-migration.md)

## Notes

This decision sets ownership and publication semantics. It does not authorize automatic test selection or code generation.
