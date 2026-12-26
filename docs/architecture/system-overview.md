# System overview

Parent index: [Architecture](INDEX.md)

## Purpose

Define the active Warlock Toolchain product architecture, data flow, state boundaries, failure behavior, and consumer model.

## Overview

The toolchain provides deterministic repository intelligence without an intermediate discovery product:

```text
repository
    -> Lexicon semantic analysis
       symbols, calls, dataflow, dependencies, unresolved evidence
       immutable .warlock/lexicon (or legacy .lexicon) snapshot
    -> Arcana graph compilation
       repository/call graph, traversal, impact, paths, architecture
       immutable .warlock/arcana (or legacy .arcana) snapshot
       -> Pitlord policy/complexity checks and Archivist codemap verification
          consume the published snapshots read-only
```

`warlock` composes the component CLIs, `warlock-ui` renders their results, and `warlock-mcp` exposes them to MCP hosts. Consumers combine those analysis products with ordinary source/Git access according to their own needs. Higher-level agent orchestration belongs in Warlock or another consumer, not inside the analysis components.

## Lexicon boundary

Lexicon owns language-specific semantic extraction and normalized repository facts. It publishes immutable, content-addressed snapshots and can be used independently.

Important properties:

- adapter-specific parsing behind a normalized fact contract;
- stable source and symbol identities;
- conservative unresolved evidence instead of guessed relationships;
- incremental analysis with complete-language fallback when needed;
- deterministic output and crash-safe publication.

## Arcana boundary

Arcana consumes one verified Lexicon snapshot and owns graph representation and query semantics.

Important properties:

- packed forward and reverse adjacency;
- immutable graph snapshots and overlays;
- exact graph traversal independent of embeddings;
- symbol/file resolution, neighbours, impact, paths, call chains, unresolved references, and architecture summaries;
- snapshot identity tied to the consumed Lexicon generation.

## Pitlord boundary

Pitlord owns architecture verification: cyclomatic complexity, `semantic-facts-v1` safety findings, declarative policies, baselines, and regression comparisons. It scans source trees standalone and verifies live snapshots read-only when present.

## Archivist boundary

Archivist (`scribe`) owns Markdown governance: index reconciliation, link/frontmatter validation, codemaps verified against the Arcana graph, BM25 search, and hash-guarded undo. It operates on any Markdown tree and consumes Arcana read-only for codemap verification.

## Warlock surface boundary

Warlock Operations (`warlock-operations/`) defines the typed tool catalog and checkout-granted operations; `warlock-mcp` exposes it over stdio. The unified `warlock` CLI composes component commands and schemas. `warlock-ui` is an optional read-mostly `iced` presentation layer. None of these own analysis semantics or component state — orchestration mutations go through explicit approvals and delegate to the owning crate.

## Consumer model

```text
Agent / human / Warlock / Pitlord
    |
    +-> source + Git directly
    +-> Lexicon facts/snapshot when semantic ownership is needed
    +-> Arcana protocol when graph structure is needed
    +-> Pitlord checks when policy/complexity evidence is needed
    +-> Archivist checks when documentation governance is needed
```

Consumers should use the cheapest authoritative surface for the question. A precise literal lookup does not need graph traversal. A call-path or dependency-impact question can use Arcana. A language-semantics question can use Lexicon facts. Material implementation conclusions should be verified against source.

## State directories

- `.warlock/lexicon/` (preferred) or legacy `.lexicon/` — Lexicon configuration, immutable fact objects, manifests, and current snapshot pointer.
- `.warlock/arcana/` (preferred) or legacy `.arcana/` — Arcana graph snapshots, overlays, catalogue/unresolved metadata, and optional graph-vector state.
- `.warlock/pitlord/` — Pitlord policy baselines and scan state.
- `.warlock/archivist/` (preferred) or legacy `.archivist/` — Archivist validation cache, search index, review ledger/queue, and daemon status.
- `.grimoire/` — retired generated discovery state; migration/history only.

Both-layout discovery, fallback, and migration rules are defined in [State layout and migration](../reference/state-and-migration.md). No active component mutates the other's state directly.

## Failure behavior

- A Lexicon publication is valid independently of Arcana consumer success.
- Arcana rejects corrupt, incompatible, or unverified Lexicon inputs.
- Arcana never silently treats a graph built from a different Lexicon snapshot as current for a newer generation.
- Missing optional graph vectors do not affect deterministic Arcana traversal.
- Consumers decide whether absence of Lexicon or Arcana evidence is fatal for their particular task; the components do not invent fallback source-retrieval semantics.

## Embeddings

Arcana's optional semantic graph index uses a generic external OpenAI-compatible embedding endpoint. Embeddings provide semantic entry points only; exact graph relationships remain authoritative.

The embedding runtime is not owned by Lexicon or Arcana. Warlock or another local service may provide it.

## Retired Grimoire responsibilities

The following are not part of the active system architecture:

- Grimoire source/document indexes;
- Grimoire BM25/exact discovery policy;
- heterogeneous evidence lanes and global response shaping;
- stable Grimoire handles and investigation sessions;
- Grimoire repository preparation/provider routing;
- Grimoire MCP and `grimoire.discovery.v1`.

Their active implementation has been removed. Historical documentation, ADRs, evaluation fixtures, and benchmark results retain the retired names where needed to explain prior experiments.

## Code map

| Product boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Lexicon CLI host | `lexicon-cli/src/` | Lexicon CLI tests |
| Lexicon lifecycle and immutable publication | `lexicon/src/api/`, `lexicon/src/scan/`, `lexicon/src/storage/`, `lexicon/src/repository/` | public API, scan, storage, publication, and recovery tests |
| Lexicon semantic analysis | native `lexicon/src/adapters/`; transitional/oracle `lexicon/adapters/` | adapter parity/oracle tests and semantic validation |
| Arcana repository compilation | `arcana/src/lexicon/`, `arcana/src/repository/` | ingestion/repository tests |
| Arcana graph storage and snapshots | `arcana/src/storage/`, `arcana/src/snapshot/` | storage/snapshot tests |
| Arcana query protocol | `arcana/src/protocol/` | protocol/traversal tests |
| Pitlord policy and scan engine | `pitlord/pitlord-core/`, `pitlord/pitlord-scan/`, `pitlord/pitlord-cli/` | `pitlord/pitlord-cli/tests/` |
| Archivist (`scribe`) governance engine | `archivist/` | `archivist/archivist-cli/tests/` |
| Warlock operations and MCP server | `warlock-operations/src/`, `warlock-mcp/src/` | `warlock-operations/tests/`, `warlock-mcp/tests/` |
| Unified `warlock` CLI and optional GUI | `warlock-cli/src/`, `warlock-ui/src/` | `warlock-cli/tests/`, `warlock-ui/tests/` |

## Tests

The active architecture is verified primarily by Lexicon application, adapter, object-store, incremental-analysis, and snapshot tests; Arcana ingestion, packed-storage, snapshot, overlay, traversal, and protocol tests; Pitlord, Archivist, Warlock Operations/MCP, `warlock`, and `warlock-ui` surface tests; and direct end-to-end Lexicon + Arcana benchmark/evaluation conditions.

Grimoire-only runtime tests were removed with the retired implementation and are not future compatibility requirements.

## Related docs

- [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md)
- [Component architecture](components.md)
- [Analysis stack](analysis-stack.md)
- [Lexicon documentation](../../lexicon/docs/README.md)
- [Arcana documentation](../../arcana/docs/README.md)

## Notes

No active component owns the retired Grimoire discovery/session/document-index responsibilities. Reintroducing any such capability requires a new explicit ownership decision.
