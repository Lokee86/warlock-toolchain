---
name: arcana
description: Index source, find declarations and references, and trace impact across retained generations.
---

# Arcana

Call `warlock_status` first. Use the workflows below with toolset `0.3.0` or a live catalog containing the named tools. For other versions, follow `warlock_help` with topic `tools` and the connected server's schemas.

Run `warlock_arcana_find` with a narrow query and optional language, kind, or path. Carry the returned `generation` as `snapshot` with a qualified selector into `warlock_arcana_show`, `warlock_arcana_refs`, or `warlock_arcana_calls`. Check source spans and report unresolved evidence.

Resolve the graph symbol or file on the same generation before traversing. Keep each numeric node ID with its returned `snapshot`. Use incoming neighbors for callers, outgoing neighbors for targets, bounded paths for chains, and impact for transitive dependents. Specify entry points and whether possible calls count when evaluating reachability or dead symbols.

Use `warlock_arcana_scan` to refresh both lookup and graph data. Compare retained generations with `warlock_arcana_diff`. Use the returned offset for pagination and `warlock_arcana_doctor` for adapter problems. Embeddings require an operator-configured endpoint and approval.
