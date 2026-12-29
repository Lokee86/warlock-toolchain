# Warlock 0.8.0 Operator Manual

Warlock exposes three repository tools through the native Operations library and the stdio MCP server.

The experimental `cerberus` Cargo feature adds a separate write-and-verify operation. Only grant `Configuration::cerberus_inherit_sandbox` inside a host-enforced sandbox, and require confirmation for each request.

- **Arcana** indexes source with Lexicon language adapters and publishes a semantic index and traversal graph together. Use one generation for definitions, relationships, impact and diffs.
- **Pitlord** evaluates architecture policies, detects structural/semantic issues (dependency cycles, boundary bypasses, hubs, swallowed errors, cyclomatic complexity with legacy ratchets), and compares snapshots.
- **Archivist (`scribe`)** governs Markdown documentation: marker-preserving `INDEX.md` reconciliation, frontmatter/section validation, link/fragment repair, link-aware moves, hash-guarded undo, in-process Arcana codemap verification, and pure-Rust Okapi BM25 documentation search.

For the complete CLI + configuration guide, see `docs/reference/warlock-manual.md`.

## Setup and checkout grants

Open a repository root or authorized linked worktree. Opening a workspace binds a checkout grant and never writes state by itself.

1. Call `warlock_status`. Inspect `analysis.freshness`, the configured adapters and `analysis.generation`. An empty checkout reports `uninitialized`.
2. Approve `warlock_arcana_init` once to publish the first complete analysis. Use `warlock_arcana_doctor` to diagnose adapters or state. The host restricts state to `.warlock/arcana/v2/` in the selected checkout.
3. Use `warlock_arcana_languages` and `warlock_arcana_set_languages` for language selection. A selection change triggers a publication. Rebuild explicitly with `warlock_arcana_rebuild` when needed.
4. Read `analysis.snapshot_id` for the identity of the facts. Node IDs belong to the physical `generation`. New generations may have the same facts.

## Tool catalog, skills, and approval model

Warlock exposes **66 typed tools** and **5 workflow skills**. Use `warlock_help` for discovery.

- Call `warlock_help` with `{"topic": "tools"}` for the full tool list.
- Call `warlock_help` with an exact tool name for its description, strict JSON input schema, and declared side effects.
- Supply a skill name to read workflow guidance for repository analysis, architecture, policy or documentation.

Read-only calls need no additional prompt. Approve writes, analysis, command execution, consumer registrations, external requests and cleanup against the displayed checkout, arguments and effects. Failed approval or a changed grant prevents execution.

MCP and native hosts using `bounded_result` expose a list under the `result` field. For example, read Archivist search hits from `result`. Direct Rust calls through `PreparedCall::execute` still return the original operation value.

## Investigating code and reviewing refactors

1. Read `analysis.generation` and `analysis.snapshot_id` from `warlock_status`.
2. Locate declarations with `warlock_arcana_find` (for example `{"query": "dispatch", "limit": 10}`), inspect exact definitions with `warlock_arcana_show`, and trace direct callers/callees with `warlock_arcana_calls` or `warlock_arcana_refs`.
3. Resolve the target symbol with `warlock_arcana_resolve_symbol`, then pass the returned `snapshot` ID and `node_id` to `warlock_arcana_impact`, `warlock_arcana_neighbors`, `warlock_arcana_paths`, or `warlock_arcana_shortest_call_chain`. Check `warlock_arcana_unresolved` to see where static analysis has incomplete edges.
4. After editing, approve `warlock_arcana_scan`. Check `analysis.outcome`, `mode`, `warnings` and any delivery error. Re-resolve graph node IDs on a changed generation.
5. Compare before and after states with `warlock_arcana_diff` (`other_snapshot`) and `warlock_pitlord_diff` (both snapshot IDs plus the policy path).

The `snapshot` argument on MCP queries selects a physical generation. Graph calls also accept a returned standalone graph artifact ID where documented. Omit it for the current generation unless the tool requires a handle for graph-local IDs. A lookup never triggers a writer.

Before publication, cancellation preserves the prior generation. After publication, a consumer or cleanup failure leaves the committed pair visible. Check status and retry a failed delivery with `warlock_arcana_consumer_run` and its generation. A no-op scan skips duplicate delivery.

If `warlock_arcana_set_languages` reports that the selection was saved before cancellation, run `warlock_arcana_scan` to apply it. Even matching snapshot IDs can still reflect the previous selection.

## Architecture policies, complexity, and baselines

- Inspect schemas and validate drafts with `warlock_pitlord_schema` and `warlock_pitlord_validate`.
- Evaluate rules with `warlock_pitlord_check` (supports `forbid_dependency`, `require_ownership`, `forbid_area_cycles`, content/path rules, and `max_cyclomatic_complexity` with file/function ignores and auto-tightening ratchet files). A completed gate can return `passed: false` alongside its full diagnostic report.
- Inspect area coupling with `warlock_pitlord_analyze` and run structural/semantic detectors with `warlock_pitlord_scan`.
- Preview baseline JSON with `warlock_pitlord_baseline`, then persist reviewed changes with `warlock_pitlord_save` (supplying the current file's SHA-256 when updating an existing file).

## Documentation governance and BM25 search (Archivist)

- Inspect documentation state with `warlock_archivist_status`.
- Search docs with `warlock_archivist_search` (`{"query": "...", "limit": 10}`) and inspect exact line ranges with `warlock_archivist_get` (`{"path": "...", "from": 1, "lines": 40}`).
- Validate frontmatter, section policies, local links, heading fragments, and Arcana codemaps with `warlock_archivist_check` and `warlock_archivist_codemap` (`action: "verify" | "recommend" | "reverse-index"`).
- Preview documentation updates with `warlock_archivist_sync` (`{"dry_run": true}`), then approve `warlock_archivist_sync` (optionally with `fix_frontmatter: true`) to reconcile marker-bounded `INDEX.md` files, repair uniquely relocated links, and refresh the BM25 index.
- Relocate documents cleanly with `warlock_archivist_mv`, inspect ambiguous broken links with `warlock_archivist_review`, and roll back unmodified transactions with `warlock_archivist_undo`.

## Artifacts, garbage collection, and watchers

- Generated exports and saved Pitlord reports live in the host profile's Warlock artifacts directory; reference them via `artifact:<id>/<file>` or a returned standalone graph artifact ID.
- Narrow large queries with filters and pagination, or set `save_report: true` for full Pitlord reports.
- Preview snapshot pruning with `warlock_arcana_gc_preview` before approving `warlock_arcana_gc_apply` with the matching `retain` count and preview token.
- Start `warlock_arcana_watch_start` only when a session needs continuous background scanning; prefer explicit `warlock_arcana_scan` calls when gathering evidence for a specific edit.
