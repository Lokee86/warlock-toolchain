# Component architecture

Parent index: [Architecture](INDEX.md)

## Purpose

Define the active ownership, dependency direction, state, independent-use rules, and release boundaries for the Warlock Toolchain components after Grimoire retirement.

## Overview

The toolchain is a family of complementary repository-intelligence products with separate executables, implementation domains, state, tests, documentation, and direct command surfaces. Lexicon and Arcana are the deterministic analysis core; Pitlord and Archivist (`scribe`) are independent policy and documentation tools; Warlock Operations/`warlock-mcp`, the unified `warlock` CLI, and optional `warlock-ui` are thin consumer surfaces over them.

The active dependency direction is intentionally simple:

```text
repository source
    -> Lexicon semantic snapshot
        -> Arcana repository graph
            -> Pitlord, Archivist, Warlock Operations, warlock CLI,
               warlock-ui, humans, agents, other consumers
```

Ordinary source search, direct file reads, IDEs, and Git remain parallel development tools. They are not a hidden third repository-analysis component.

See [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md).

## Lexicon

`lexicon/` owns:

- one semantic adapter per supported programming-language surface;
- normalized symbols, spans, calls, relationships, dataflow, dependencies, and unresolved evidence;
- immutable content-addressed analysis objects and snapshots;
- incremental repository analysis, deterministic merge, and crash-safe publication;
- direct `init`, `scan`, `status`, `doctor`, `export`, and consumer commands.

Lexicon does not depend on Arcana. A published Lexicon snapshot remains valid if an optional downstream consumer fails.

## Arcana

`arcana/` contains a reusable graph engine and a bundled repository-analysis layer.

The graph engine owns:

- domain-neutral `NodeId`, `EdgeKind`, `Edge`, and `GraphDataset` primitives;
- packed forward and reverse graph storage;
- immutable snapshots, overlays, and compaction;
- bounded deterministic traversal.

The repository layer owns:

- ingestion and verification of one immutable Lexicon snapshot;
- repository fact compilation and catalogue metadata;
- symbol/file resolution, neighbours, impact, paths, call chains, unresolved references, graph statistics, operational roles, and architecture summaries;
- optional semantic graph entry points backed by a generic external embedding endpoint;
- direct CLI and repository-oriented `arcana.query.v1` protocol behavior.

Arcana does not own language parsing or adapter semantics. The repository layer preserves Lexicon's durable identities while using snapshot-local compact graph IDs internally. Non-repository consumers may use the graph library directly with their own external identities and domain semantics.

## Pitlord

`pitlord/` owns repository architecture verification as an independent consumer:

- cyclomatic-complexity analysis and ratcheting (`pitlord-core`, `pitlord-scan`);
- `semantic-facts-v1` safety findings such as swallowed errors;
- declarative CI policies, baselines, and regression comparisons (`pitlord-policy`, `pitlord-report`, `pitlord-calibrate`, `pitlord-docguard`);
- live snapshot freshness verification against Arcana stores (`pitlord-arcana`);
- the `pitlord` CLI (`pitlord-cli`), which can scan a plain source tree without any Lexicon or Arcana snapshot.

Pitlord does not own fact extraction or graph storage; when a snapshot is present it verifies and consumes it read-only.

## Archivist (`scribe`)

`archivist/` owns Markdown documentation governance:

- `INDEX.md` reconciliation, frontmatter/section validation, and link/fragment repair (`archivist-core`, `archivist-policy`, `archivist-links`);
- graph-backed codemap verification against Arcana (`archivist-codemap`), BM25 documentation search (`archivist-search`), and watch mode (`archivist-watch`);
- hash-guarded undo and bounded file transactions;
- the `scribe` CLI (`archivist-cli`), which works on any Markdown tree without Lexicon or Arcana.

Archivist never mutates analysis state; codemap verification consumes the Arcana graph read-only.

## Warlock Operations and `warlock-mcp`

`warlock-operations/` defines the host-neutral typed tool catalog, approval reviews, workspace checkout grants, and native operations that delegate to the owning component crates. `warlock-mcp/` is the thin stdio MCP server exposing that catalog plus `warlock-mcp doctor`/`init` onboarding. Neither owns analysis, policy, mutation, or storage semantics.

## Unified `warlock` CLI

All seven executables use [CLI support](../../warlock-cli-support/src/lib.rs) for help routing, formatting, and per-invocation output settings. Each CLI owns its command descriptions, option values, and diagnostic events. The shared crate uses only the Rust standard library. In-process operations retain their existing output defaults.

`warlock-cli/` is the front-door executable. It composes component commands (`init`, `sync`, `status`, `doctor`, `review`, `watch`, `find`, `impact`, `query`, `ui`), forwards pass-through invocations to the owning tool, and emits `warlock.sync.v1`, `warlock.status.v1`, and `warlock.review.v1` JSON schemas. It holds no repository state of its own.

## Optional `warlock-ui` GUI

`warlock-ui/` is the optional native `iced` desktop application. It presents the Arcana 3D architecture map, source reader, decisions browser, territories, symbols, Pitlord findings, Archivist diagnostics, and status surfaces, and refreshes them via component CLIs and read-only snapshot access. It is a presentation consumer only: it does not own persistence, process management, or analysis semantics.

## Grimoire retirement boundary

Grimoire is no longer an active component owner. Its source/document retrieval, stable handles, sessions, MCP, provider routing, and unified discovery response are retirement targets rather than responsibilities to be absorbed into Lexicon or Arcana.

Existing `.grimoire/` state and historical benchmark artifacts may remain during migration or for reproducibility, but they do not define current product behavior.

## State ownership

| State | Owner |
| --- | --- |
| `.warlock/lexicon/` (preferred) or legacy `.lexicon/` immutable semantic-analysis snapshots | Lexicon |
| `.warlock/arcana/` (preferred) or legacy `.arcana/` graph snapshots and optional graph-vector state | Arcana |
| `.warlock/pitlord/` policy baselines and scan state | Pitlord |
| `.warlock/archivist/` (preferred) or legacy `.archivist/` validation cache, search index, review ledger/queue, and daemon status | Archivist (`scribe`) |
| `.grimoire/` legacy discovery/index/session state | Retired; migration/history only |

Discovery and migration rules for both layouts are defined in [State layout and migration](../reference/state-and-migration.md). No component mutates another component's private state directly. Integration uses immutable snapshots, manifests, exports, and explicit protocols.

## Independent use

- Lexicon can analyze and export repository facts without Arcana.
- Arcana's graph library can be consumed without Lexicon; its bundled repository application can synchronize from Lexicon and answer repository graph queries without Grimoire.
- Pitlord can scan a source tree directly; it consumes snapshots only for live verification.
- Archivist (`scribe`) governs Markdown trees standalone; Arcana codemap verification is optional.
- `warlock`, `warlock-ui`, and `warlock-mcp` degrade cleanly per missing component and never replace the component CLIs.
- Consumers may read source or Git directly without routing through any product.
- Arcana synchronization may be registered as a deterministic Lexicon post-publication consumer, but Lexicon publication does not depend on Arcana success.

## Build and release boundary

The [combined bundle](../reference/installation.md) ships `lexicon` and its adapters, `arcana`, `pitlord`, Archivist (`scribe`), `warlock-mcp`, `warlock`, and the Lexicon + Arcana agent skill — six executables that run independently. `warlock-ui` is an optional separately built component. Warlock MCP exposes checkout-scoped operations over stdio.

## Consumer boundary

Higher-level products consume the owned component surfaces directly:

```text
Warlock / agent framework
    -> Lexicon snapshots/exports for semantic evidence
    -> Arcana protocol for bounded graph questions
    -> ordinary source/Git tools for exact implementation evidence
```

Warlock owns probabilistic task/context orchestration. Lexicon and Arcana remain deterministic analysis providers.

Warlock's linked operations bind a checkout grant and delegate analysis, graph publication and policy to their owning crates. Hosts register the typed tool catalog and present approvals. The manual and six skills ship with the operation library. [Warlock manual](../../warlock-operations/MANUAL.md)

## Code map

| Boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Lexicon executable host | `lexicon-cli/src/` | Lexicon CLI tests |
| Lexicon library, scan, and publication | `lexicon/src/api/`, `lexicon/src/scan/`, `lexicon/src/storage/`, `lexicon/src/repository/` | Rust public API, scan, publication, recovery, and storage tests |
| Lexicon semantic adapters | native `lexicon/src/adapters/`; transitional/oracle `lexicon/adapters/` | adapter-owned Rust parity and legacy oracle suites |
| Arcana executable | `arcana/src/main.rs`, `arcana/src/cli.rs`, `arcana/src/cli_query.rs`, `arcana/src/cli_sync.rs` | `arcana/src/cli_tests.rs`, `arcana/src/cli_sync_tests.rs` |
| Arcana graph and snapshots | `arcana/src/repository/`, `arcana/src/storage/`, `arcana/src/snapshot/` | module-local Rust tests |
| Arcana query protocol | `arcana/src/protocol/` | protocol module tests |
| Pitlord executable and policy engine | `pitlord/pitlord-cli/src/`, `pitlord/pitlord-core/src/`, `pitlord/pitlord-scan/src/`, `pitlord/pitlord-policy/src/` | `pitlord/pitlord-cli/tests/` |
| Archivist documentation engine (`scribe`) | `archivist/archivist-cli/src/`, `archivist/archivist-codemap/src/` | `archivist/archivist-cli/tests/`, `archivist/archivist-codemap/tests/` |
| Warlock operations library and MCP server | `warlock-operations/src/`, `warlock-mcp/src/` | `warlock-operations/tests/`, `warlock-mcp/tests/` |
| Unified `warlock` CLI | `warlock-cli/src/` | `warlock-cli/tests/` |
| Shared help and output controls | `warlock-cli-support/src/` | Shared parser tests and component CLI integration tests |
| Optional native GUI | `warlock-ui/src/` | `warlock-ui/tests/` |
| Root toolchain release composition | `scripts/workflow.py`, [.github/workflows/release.yml](../../.github/workflows/release.yml) | `scripts/test_workflow.py` |

## Tests

Lexicon application/publication tests and Arcana ingestion/storage/snapshot/protocol tests are the active analysis-boundary verification. Pitlord CLI/policy, Archivist, Warlock Operations/MCP, `warlock`, and `warlock-ui` test suites verify their respective consumer surfaces. Root Grimoire-specific runtime tests were removed with the retired implementation.

## Related docs

- [Analysis stack](analysis-stack.md)
- [System overview](system-overview.md)
- [Architecture decisions](../decisions/INDEX.md)
- [Lexicon maintainer map](../../lexicon/docs/MAINTAINER_MAP.md)
- [Arcana maintainer map](../../arcana/docs/MAINTAINER_MAP.md)

## Notes

The combined toolchain distribution is packaging convenience, not an umbrella runtime or ownership layer.
