# System overview

Parent index: [Architecture](INDEX.md)

## Purpose

Define the active Warlock Toolchain architecture, data flow, state boundaries, failure behavior, and consumer model.

## Overview

```text
repository source
    -> Arcana language discovery and Lexicon adapters
       normalized symbols, calls, dataflow, dependencies, unresolved evidence
    -> Arcana index and graph publication
       one committed generation
       -> Pitlord checks, Archivist codemaps, Warlock and other readers
```

`warlock` composes component CLIs, `warlock-ui` renders results, and `warlock-mcp` exposes typed operations. Source reads and Git remain independent evidence surfaces.

## Lexicon boundary

Lexicon owns language detection, adapters, frontend protocols, normalized facts, and language-specific evidence. It has no repository publication lifecycle. Consumers can use its library independently.

## Arcana boundary

Arcana owns repository state, incremental analysis coordination, immutable index and graph publication, and bounded graph queries. A generation selects the matching index and graph. Packed adjacency, overlays, traversal, impact, and optional semantic entry points remain Arcana responsibilities.

## Pitlord boundary

Pitlord owns architecture verification, complexity, semantic findings, policy, baselines, and regression comparisons. Graph-backed checks pin a publication and verify current source and configuration when required. Explicit historical snapshots remain available for comparisons.

## Archivist boundary

Archivist (`scribe`) owns Markdown governance, link and frontmatter validation, codemap verification, search, and hash-guarded undo. It consumes Arcana read-only for graph-backed codemaps.

## Warlock surface boundary

Warlock Operations defines typed checkout-granted operations. `warlock-mcp` exposes them over stdio. The CLI and optional native UI delegate analysis to its owners. Mutations use explicit host approvals where required.

## Consumer model

Use source and Git for exact implementation evidence, Arcana for indexed symbols and graph queries, Pitlord for policy checks, and Archivist for documentation governance. Pin a generation across related graph reads.

## State directories

- `.warlock/arcana/v2/` — default Arcana configuration, index, graph, and optional vectors. `ARCANA_STATE_DIR` selects a base directory.
- `.warlock/pitlord/` — Pitlord policy baselines and scan state.
- `.warlock/archivist/` (preferred) or legacy `.archivist/` — Archivist state.
- Older Lexicon and Arcana stores are left untouched. `.grimoire/` is retired discovery state.

See [State layout and migration](../reference/state-and-migration.md).

## Failure behavior

A failed publication leaves the previous generation available. Readers reject corrupt or unrelated state. Source changes can make a publication stale. Optional vectors do not affect deterministic traversal. Consumer failures do not invalidate the committed generation.

## Embeddings

Arcana can use an external OpenAI-compatible embedding endpoint for optional semantic graph entry points. Exact graph relationships remain authoritative.

## Retired Grimoire responsibilities

Grimoire discovery, stable handles, sessions, document indexes, and provider routing remain retired. Historical documentation and benchmark artifacts retain their original names.

## Code map

| Product boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Lexicon adapters and facts | `lexicon/src/` | `lexicon/tests/` |
| Arcana lifecycle and publication | `arcana/src/managed/`, `arcana/src/publication.rs`, `arcana/index/src/` | `arcana/tests/` |
| Arcana graph and protocol | `arcana/graph/src/` | graph module tests |
| Pitlord | `pitlord/` | `pitlord/pitlord-cli/tests/` |
| Archivist | `archivist/` | `archivist/archivist-cli/tests/` |
| Warlock operations and MCP | `warlock-operations/src/`, `warlock-mcp/src/` | `warlock-operations/tests/`, `warlock-mcp/tests/` |
| CLI and GUI | `warlock-cli/src/`, `warlock-ui/src/` | respective `tests/` directories |

## Tests

Lexicon adapter tests cover language evidence. Arcana tests cover publication, recovery, incremental scans, and graph queries. Consumer suites cover policy, documentation, CLI, MCP, and desktop behavior.

## Related docs

- [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md)
- [Component architecture](components.md)
- [Analysis stack](analysis-stack.md)
- [Lexicon documentation](../../lexicon/docs/README.md)
- [Arcana documentation](../../arcana/docs/README.md)

## Notes

No active component owns the retired Grimoire discovery and session responsibilities.
