# Warlock Toolchain Maintainer Map

Parent index: [Architecture Documentation](INDEX.md)

## Purpose

This document routes maintainers to the canonical document, implementation boundary, and verification surface for common Warlock Toolchain changes. It is not a repository inventory and does not replace the focused code maps inside implementation-facing documents.

## Overview

Use this page only when the owning document is unclear. Once routed, use that document's focused code map for exact implementation and verification paths. Each component is independently usable; the shared root tooling composes them for build, install, release, and documentation governance without owning their analysis semantics.

## Component routing

| Change area | Canonical documentation | Primary implementation boundary | Verification surface |
| --- | --- | --- | --- |
| Unified `warlock` front-door CLI (`init`, `sync`, `status`, `doctor`, `review`, `watch`, `find`, `impact`, `query`, `ui`, pass-throughs) and `warlock.sync.v1`/`warlock.status.v1`/`warlock.review.v1` | [Warlock manual](../reference/warlock-manual.md#warlock-unified-cli-warlock), [Diagnostics and exit classes](../reference/diagnostics.md) | `warlock-cli/` | `warlock-cli/tests/` |
| Optional native `iced` GUI (3D map, source reader, decisions, territories, symbols, diagnostics, status) | [Warlock manual](../reference/warlock-manual.md#optional-native-gui-warlock-ui), [Map walkthrough](../assets/INDEX.md) | `warlock-ui/` | `warlock-ui/tests/` |
| Lexicon semantic analysis, language adapters, normalized facts, immutable snapshots, publication, lookup, watch | [Lexicon documentation](../../lexicon/docs/README.md), [Lexicon reference](../reference/lexicon.md), [Lexicon contracts](../../lexicon/spec/README.md) | `lexicon/`, `lexicon-cli/` | `lexicon/tests/`, `lexicon-cli/tests/` |
| Arcana graph compilation, ingestion, traversal, `arcana.query.v1`, optional vectors | [Arcana documentation](../../arcana/docs/README.md), [Arcana reference](../reference/arcana.md) | `arcana/` | `arcana/src/cli_tests.rs`, `arcana` module tests |
| Pitlord architecture checks, cyclomatic complexity, semantic safety, policies and ratchets | [Warlock manual](../reference/warlock-manual.md), [Architecture verification](../development/architecture-verification.md) | `pitlord/` | `pitlord/pitlord-cli/tests/` |
| Archivist (`scribe`) Markdown governance, link/frontmatter checks, codemaps, search | [Archivist documentation](../../archivist/docs/README.md), [Warlock manual](../reference/warlock-manual.md) | `archivist/` | `archivist/archivist-cli/tests/` |
| Warlock Operations linked host tools and the `warlock-mcp` stdio MCP server | [Warlock operator manual](../../warlock-operations/MANUAL.md), [Warlock MCP reference](../reference/warlock-mcp.md) | `warlock-operations/`, `warlock-mcp/` | `warlock-operations/tests/`, `warlock-mcp/tests/` |
| Shared diagnostics, `warlock.diagnostic.v1`, and exit classes | [Diagnostics and exit classes](../reference/diagnostics.md) | `lexicon-cli/src/diagnostics.rs`, `arcana/src/cli_diagnostics.rs`, `pitlord/pitlord-cli/src/diagnostics.rs` | component CLI tests |
| Repository state layout, `.warlock` discovery, and store migration | [State layout and migration](../reference/state-and-migration.md) | `lexicon/src/config/`, `arcana/src/cli.rs`, `pitlord/pitlord-arcana/src/snapshot.rs`, `warlock-operations/src/workspace.rs` | component state/migration tests |
| Packaging, one-command installers, Hermes plugin, and release workflows | [Release workflow](../development/release-workflow.md), [Installation](../reference/installation.md), [Hermes plugin](../development/hermes-plugin.md) | `scripts/`, `packaging/`, `integrations/hermes/`, [.github/workflows](../../.github/workflows), `install.sh`, `install.ps1` | `scripts/test_workflow.py`, `scripts/test_distribution.py`, `tests/test_hermes_warlock.py` |
| Documentation and architecture governance | [Documentation policy](../documentation-policy.md), [Documentation procedure](../documentation-procedure.md), [Architecture verification](../development/architecture-verification.md) | `.standards/`, [tools/pitlord](../../tools/pitlord), `docs-standard*.json`, `scripts/check_docs.py`, `scripts/check_architecture.py` | `python .standards/docs_policy/check.py`, `scripts/test_architecture.py` |
| Benchmark and evaluation evidence | [Testing and benchmarks](../development/testing-and-benchmarks.md), [Agent benchmark findings](../development/agent-benchmark-findings.md) | `evaluation/` | `scripts/test_benchmark_scale.py`, `scripts/test_advisories.py` |
| Repository self-review and change impact reports | [Warlock self-review](../development/warlock-self-review.md) | `scripts/self_review.py` | `scripts/test_self_review.py` |

## Component maintainer maps

- [Lexicon maintainer map](../../lexicon/docs/MAINTAINER_MAP.md)
- [Arcana maintainer map](../../arcana/docs/MAINTAINER_MAP.md)

## Boundaries

- Lexicon owns language adapters, normalized semantic facts, immutable analysis objects, snapshots, and publication lifecycle.
- Arcana owns verified Lexicon ingestion, repository/call graph storage, traversal, impact, paths, overlays, compaction, and `arcana.query.v1`.
- Pitlord owns architecture checks, complexity, semantic findings, and regression comparisons.
- Archivist (`scribe`) owns Markdown governance and graph-backed code maps.
- Warlock Operations and `warlock-mcp` expose the component tools to MCP hosts; orchestration stays outside individual analyzers.
- `warlock` composes component commands; `warlock-ui` renders their results. Neither owns analysis semantics or component state.
- Shared root tooling owns the combined build, install, release, and documentation/policy composition. It is not an umbrella runtime.
- Grimoire is retired; its former discovery, MCP, session, and repository-state responsibilities have no active owner. See [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md).
- Focused implementation paths and tests belong in each subject document's `## Code map` section.

## Related docs

- [Component architecture](components.md)
- [Analysis stack](analysis-stack.md)
- [System overview](system-overview.md)
- [Documentation coverage](../development/documentation-coverage.md)

## Notes

Use this map to choose the owning document first. Use that document's code map to locate implementation and tests.
