# Reference

Reference pages are split into current Warlock Toolchain contracts and historical Grimoire material retained for prior benchmark/design interpretation.

## Current reference

- [Warlock Toolchain Usage Manual](warlock-manual.md) — end-to-end prose manual covering Lexicon, Arcana, Pitlord, Archivist (`scribe`), Warlock MCP, `.warlock/` state layout, and common workflows.
- [Desktop controls and shortcuts](desktop-controls.md) — navigate each screen, model a change, read source and recover from missing data.
- [What do the numbers in Warlock mean?](gui-counts.md) — illustrated guide to map labels, filters, possible effects and existing findings.
- [Cerberus](cerberus.md) — submit edits and verification commands in one call.
- [Warlock MCP](warlock-mcp.md) — local stdio configuration and approvals for the shared Warlock operations.
- [Installation](installation.md) — active toolchain bundle installation, source builds, verification, and troubleshooting.
- [State Layout and Migration Policy](state-and-migration.md) — default `.warlock/` hidden state layout, per-tool overrides, adapter discovery order, and upgrade/migration rules.
- [Diagnostics and Exit Classes](diagnostics.md) — shared `warlock.diagnostic.v1` JSON error envelope and standardized CLI exit classes across `lexicon`, `arcana`, and `pitlord`.
- [Lexicon](lexicon.md) — language-analysis commands, state, scan lifecycle, adapters, contracts, consumers, and diagnostics.
- [Arcana](arcana.md) — graph synchronization, snapshots, protocol operations, semantic vectors, diagnostics, and focused code map.

Component-local documentation remains authoritative for detailed current behavior:

- [Lexicon documentation](../../lexicon/docs/README.md)
- [Arcana documentation](../../arcana/docs/README.md)

## Historical Grimoire reference

The following pages describe retired Grimoire behavior and are preserved only as historical context for ADRs, evaluation fixtures, and benchmark reports:

- [Historical Grimoire CLI](cli.md)
- [Historical unified discovery contract](agent-query.md)
- [Historical Grimoire MCP/agent guide](agent-mcp.md)
- [Historical embedding-model integration](embedding-model.md)
- [Historical prepared indexing](indexing.md)
- [Historical document retrieval](knowledge.md)
- [Historical vector store](vector-store.md)

These pages are not active product contracts after [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md). No surviving component inherits their responsibilities automatically.

Architecture rationale belongs under [Architecture](../architecture/INDEX.md). Evaluation procedure belongs under [Development](../development/INDEX.md).
