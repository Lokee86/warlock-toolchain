# Warlock Toolchain documentation

This tree contains shared architecture, decisions, current release/verification guidance, research evidence, historical Grimoire material, and transition planning. Component-specific current behavior lives under the Lexicon, Arcana, and Archivist source roots and in the Warlock operations manual.

## Current architecture and product guidance

- [Explaining Warlock to a user](AGENT.md) — guidance for coding agents evaluating whether Warlock fits a project.
- [Architecture](architecture/INDEX.md) — active toolchain ownership, data flow, state, and consumer boundaries.
- [Architecture decisions](decisions/INDEX.md) — accepted and superseded decisions, including [ADR 0006](decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md).
- [Reference](reference/INDEX.md) — current installation/Lexicon/Arcana reference plus clearly marked historical Grimoire pages.
- [Stability and Compatibility Policy](../STABILITY.md) — SemVer tiers and fail-closed guarantees for v1 contracts.
- [Warlock Toolchain Usage Manual](reference/warlock-manual.md) — how to use the desktop app, CLI tools and MCP server. [Desktop controls and shortcuts](reference/desktop-controls.md) · [Read the numbers in the GUI](reference/gui-counts.md).
- [Warlock in action](assets/INDEX.md) — watch the map walkthrough, compare change estimates and explore the terminal demo.
- [Warlock operator manual](../warlock-operations/MANUAL.md) — linked host tools, approvals, snapshots, and refactor review.
- [Lexicon operator how-to](../lexicon/docs/HOWTO.md) — practical setup, semantic querying, refresh, Arcana registration, state ownership, and troubleshooting.
- [Arcana operator how-to](../arcana/docs/HOWTO.md) — practical synchronization, graph querying, refresh, state ownership, and troubleshooting.
- [Lexicon documentation](../lexicon/docs/README.md) — semantic analysis, adapters, snapshots, contracts, operations, and verification.
- [Arcana documentation](../arcana/docs/README.md) — graph ingestion, packed storage, snapshots, protocol operations, vectors, and verification.
- [Archivist documentation](../archivist/docs/README.md) — Markdown link/frontmatter governance, codemaps, BM25 search, and `scribe` CLI.

## Evidence and development

- [Development](development/INDEX.md) — active verification/release practice plus retained benchmark/research evidence.
- [Agent benchmark findings](development/agent-benchmark-findings.md) — historical Grimoire and current Lexicon + Arcana experiment results.
- [Limits](limits/INDEX.md) — current toolchain and transition limitations.
- [Planning](planning/INDEX.md) — [Cerberus](planning/cerberus.md), [Lexicon and Arcana refactor](planning/lexicon-arcana-refactor.md), cutover gates and product roadmaps.
- [Documentation policy](documentation-policy.md) — current ownership and historical-material rules.
- [Documentation procedure](documentation-procedure.md) — required documentation/update verification workflow.

## Historical Grimoire material

Historical Grimoire ADRs, benchmark results, reports, evaluation fixtures, and selected reference/architecture pages remain in the repository so prior experiments remain interpretable. They do not imply an active Grimoire runtime or product contract.

Current ownership is:

| Product/surface | Owns |
| --- | --- |
| Lexicon | Language semantics, normalized facts, immutable semantic snapshots |
| Arcana | Verified Lexicon ingestion, repository/call graph storage and graph queries |
| Pitlord | Architecture checks, complexity, semantic findings, regression comparisons |
| Archivist (`scribe`) | Markdown governance and graph-backed code maps |
| [Cerberus](reference/cerberus.md) | Apply edits and run caller-selected verification |
| Warlock Operations / `warlock-mcp` | Host-facing tool catalog, approvals, stdio MCP server |
| `warlock` CLI | Unified front-door command composition and pass-throughs |
| `warlock-ui` | Optional native GUI presentation of component results |
| Shared root tooling | Toolchain build, install, release, documentation, policy, and benchmark composition |
| Warlock/consumers | Agent/task/context orchestration and higher-level workflow |
| Ordinary developer tools | Literal search, direct source inspection, Git/history |
| Grimoire | Retired; historical evidence only |

## Documentation rules

1. Current architecture/reference pages describe the active Warlock Toolchain components, not the retired Grimoire runtime.
2. Historical benchmark, ADR, and report material retains original names/results where needed for evidence.
3. Component-specific behavior belongs with the owning component.
4. Planned work must not be described as implemented.
5. Exact commands, state formats, and protocol fields must match current component code.
6. Retiring a capability does not silently transfer its ownership to a surviving component.

When behavior changes, update the owning component documentation and any shared architecture/decision page affected by the change.
