---
name: warlock
description: Investigate repositories, verify edits, and review code or documentation changes.
---

# Warlock

Call `warlock_status` first. Use the workflows below with toolset `0.3.0` or a live catalog containing the named tools. For other versions, follow `warlock_help` with topic `tools` and the connected server's schemas.

Start with `warlock_status`. Use `warlock_help` with topic `tools` for the connected catalog and `manual` for setup. For toolset 0.3.0, request `warlock_arcana_init` if the checkout has no analysis or `warlock_arcana_scan` when it is stale. Both publish the index and graph in one operation.

Record `analysis.generation` before a change. Use Arcana to locate the owning declaration and trace impact. Use Pitlord to inspect architecture and policies, and Archivist to search and verify documentation. Check material conclusions against source.

After editing, scan again. Compare retained generations with `warlock_arcana_diff` and `warlock_pitlord_diff`.

Hermes prefixes tool names with `mcp__warlock__`.
