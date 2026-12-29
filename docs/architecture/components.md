# Component architecture

Parent index: [Architecture](INDEX.md)

## Purpose

Define the active ownership, dependency direction, state, independent-use rules, and release boundaries for the Warlock Toolchain components after Grimoire retirement.

## Overview

Lexicon provides reusable language analysis. Arcana coordinates repository indexing and graph publication. Pitlord and Archivist (`scribe`) consume the resulting evidence. Warlock Operations, MCP, CLI, and optional GUI expose these capabilities.

```text
repository source
    -> Arcana source inventory + Lexicon adapters
    -> Arcana index and graph publication
        -> pinned consumer reads
```

Source search, file reads, IDEs, and Git remain independent development tools. See [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md).

## Lexicon

`lexicon/` owns language detection, adapters, frontend protocols, normalized facts, and language-specific evidence. It is a reusable library. Arcana owns repository state and publication.

## Arcana

`arcana/` contains the repository-analysis facade, index, and graph library.

- `arcana/index/` owns source inventory, incremental planning, and index storage.
- `arcana/graph/` owns graph primitives, packed adjacency, traversal, protocol, and graph storage.
- `arcana/src/managed/` and `arcana/src/publication.rs` coordinate configuration, scans, recovery, publication, and pinned reads.
- Arcana provides bounded repository queries and optional semantic graph entry points.

The graph library can be consumed independently. Arcana publishes the index and matching graph as one generation. Registered custom consumer failures do not invalidate publication.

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

All six executables use [CLI support](../../warlock-cli-support/src/lib.rs) for help routing, formatting, and per-invocation output settings. Each CLI owns its command descriptions, option values, and diagnostic events. The shared crate uses only the Rust standard library. In-process operations retain their existing output defaults.

`warlock-cli/` is an optional, separately built executable. It composes component commands (`init`, `sync`, `status`, `doctor`, `review`, `watch`, `find`, `impact`, `query`, `ui`), forwards pass-through invocations to the owning tool, and emits `warlock.sync.v2`, `warlock.status.v2`, and `warlock.review.v2` JSON schemas. It holds no repository state of its own.

## Cerberus

[Cerberus](../reference/cerberus.md) applies caller-supplied edits and verifies the result. It has no repository analysis dependency. Only Warlock Operations links it, through an optional Cargo feature. The MCP server forwards that feature. The standalone CLI consumes the same request directly.

## Optional `warlock-ui` GUI

`warlock-ui/` is the optional native `iced` desktop application. It presents the Arcana 3D architecture map, source reader, decisions browser, territories, symbols, Pitlord findings, Archivist diagnostics, and status surfaces, and refreshes them via component CLIs and read-only snapshot access. It is a presentation consumer only: it does not own persistence, process management, or analysis semantics.

## Grimoire retirement boundary

Grimoire is no longer an active component owner. Its source/document retrieval, stable handles, sessions, MCP, provider routing, and unified discovery response are retirement targets rather than responsibilities to be absorbed into Lexicon or Arcana.

Existing `.grimoire/` state and historical benchmark artifacts may remain during migration or for reproducibility, but they do not define current product behavior.

## State ownership

| State | Owner |
| --- | --- |
| `.warlock/arcana/v2/` index, graph, configuration and optional vectors | Arcana |
| `.warlock/pitlord/` policy baselines and scan state | Pitlord |
| `.warlock/archivist/` or legacy `.archivist/` documentation state | Archivist (`scribe`) |
| Older Lexicon and Arcana stores | Historical; left untouched by the new lifecycle |
| `.grimoire/` discovery/index/session state | Retired |

See [State layout and migration](../reference/state-and-migration.md). Integration uses pinned publications and explicit protocols.

## Independent use

- Lexicon adapters and fact contracts can be used as a library.
- Arcana's graph library can be used independently of repository analysis.
- Pitlord can scan source directly and verify live graph snapshots when needed.
- Archivist governs Markdown trees standalone; Arcana codemap verification is optional.
- Warlock surfaces delegate to component implementations. Consumers may also read source and Git directly.

## Build and release boundary

The experimental [0.8 combined bundle](../reference/installation.md) ships Arcana and its adapters, Pitlord, Archivist (`scribe`) and Warlock MCP. Cerberus, the unified CLI and `warlock-ui` are separate source builds. Packaging does not create an additional analysis owner.

## Consumer boundary

Warlock Operations binds checkout grants and delegates analysis and publication to owning crates. Hosts register the typed tool catalog and present approvals. [Warlock manual](../../warlock-operations/MANUAL.md)

```text
consumer
    -> Arcana pinned index and graph for bounded queries
    -> source/Git for exact implementation evidence
```

## Code map

| Boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Lexicon adapters and facts | `lexicon/src/adapters/`, `lexicon/src/facts/` | `lexicon/tests/` |
| Arcana CLI and lifecycle | `arcana/src/commands/`, `arcana/src/managed/`, `arcana/src/publication.rs` | `arcana/tests/` |
| Arcana index | `arcana/index/src/` | `arcana/tests/managed_scan_engine.rs` |
| Arcana graph and protocol | `arcana/graph/src/` | graph module tests |
| Pitlord | `pitlord/` | `pitlord/pitlord-cli/tests/` |
| Archivist | `archivist/` | `archivist/archivist-codemap/tests/` |
| Warlock operations and MCP | `warlock-operations/src/`, `warlock-mcp/src/` | respective `tests/` directories |
| CLI and GUI | `warlock-cli/src/`, `warlock-ui/src/` | respective `tests/` directories |
| Shared help and output controls | `warlock-cli-support/src/` | Shared parser tests and component CLI integration tests |
| Release composition | `scripts/workflow.py`, [release workflow](../../.github/workflows/release.yml) | `scripts/test_workflow.py` |

## Tests

Lexicon adapter tests cover language evidence. Arcana tests cover scans, publication, recovery, and graph queries. Consumer suites verify their respective interfaces. Grimoire runtime tests were removed with the retired implementation.

## Related docs

- [Analysis stack](analysis-stack.md)
- [System overview](system-overview.md)
- [Architecture decisions](../decisions/INDEX.md)
- [Lexicon maintainer map](../../lexicon/docs/MAINTAINER_MAP.md)
- [Arcana maintainer map](../../arcana/docs/MAINTAINER_MAP.md)

## Notes

The combined toolchain distribution is packaging convenience, not an umbrella runtime or ownership layer.
