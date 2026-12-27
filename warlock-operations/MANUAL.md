# Warlock 0.7.0 Operator Manual

Warlock combines five repository tools behind one approval-gated MCP interface (`warlock-mcp` / `warlock-operations`):

- **Lexicon** parses source files and publishes immutable semantic snapshots (declarations, spans, calls, imports, type relationships, and unresolved evidence).
- **Arcana** compiles a verified Lexicon snapshot into a packed forward/reverse repository graph for fast traversal, impact analysis, call chains, diffs, and architecture summaries.
- **Cerberus** applies agent-written changes and runs the requested verification in one call.
- **Pitlord** evaluates architecture policies, detects structural/semantic issues (dependency cycles, boundary bypasses, hubs, swallowed errors, cyclomatic complexity with legacy ratchets), and compares snapshots.
- **Archivist (`scribe`)** governs Markdown documentation: marker-preserving `INDEX.md` reconciliation, frontmatter/section validation, link/fragment repair, link-aware moves, hash-guarded undo, in-process Arcana codemap verification, and pure-Rust Okapi BM25 documentation search.

For the complete CLI + configuration guide, see `docs/reference/warlock-manual.md`.

## Setup and checkout grants

Open a repository root or authorized linked worktree. Opening a workspace binds a checkout grant and never writes state by itself.

1. Call `warlock_status` to inspect component versions (`lexicon`, `arcana`, `pitlord`, `archivist`), adapter bundle discovery, published snapshots, and the recommended next setup step.
2. Call `warlock_lexicon_doctor` to verify language adapters and registered consumers. If `warlock_status` reports a Lexicon read or decode error, inspect the existing configuration and snapshot before re-initializing.
3. Call `warlock_lexicon_init` on a fresh checkout to publish the initial Lexicon snapshot and Arcana graph. Review the checkout path and declared effects before approving.
4. Use `warlock_lexicon_languages` and `warlock_lexicon_set_languages` to inspect or change enabled language adapters.

## Tool catalog, skills, and approval model

Warlock exposes **68 typed tools** and **6 workflow skills**:

- Call `warlock_help` with `{"topic": "tools"}` for the full tool list.
- Call `warlock_help` with an exact tool name for its description, strict JSON input schema, and declared side effects.
- Call `warlock_help` with a skill name (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, or `archivist`) for focused workflow instructions.

Read-only tools run immediately. Effectful tools — indexing/scanning (`warlock_lexicon_init`, `warlock_lexicon_scan`, `warlock_arcana_sync`), saving policy/baseline files (`warlock_pitlord_save`), running Clippy (`warlock_pitlord_scan` with Clippy enabled), and modifying documentation (`warlock_archivist_sync`, `warlock_archivist_mv`, `warlock_archivist_undo`, `warlock_archivist_review` with `action: "clear"`) — present an explicit approval review and leave the checkout untouched if declined.

`warlock_cerberus_apply` is disabled by default. Hosts may set `Configuration::cerberus_inherit_sandbox` or start the server with `--cerberus-inherit-sandbox` only when they enforce the caller’s restrictions on the server and every child. The option creates no sandbox. Review every target, command and working directory. Commands can execute arbitrary code. Supply `edits` and either `checks` or `verify_write: true`. A failed check retains the edits. Read `write` and `verification` before retrying.

MCP and native hosts using `bounded_result` expose a list under the `result` field. For example, read Archivist search hits from `result`. Direct Rust calls through `PreparedCall::execute` still return the original operation value.

## Investigating code and reviewing refactors

1. Record the current Lexicon and Arcana snapshot IDs from `warlock_status`.
2. Locate declarations with `warlock_lexicon_find` (for example `{"query": "dispatch", "limit": 10}`), inspect exact definitions with `warlock_lexicon_show`, and trace direct callers/callees with `warlock_lexicon_calls` or `warlock_lexicon_refs`.
3. Resolve the target symbol with `warlock_arcana_resolve_symbol`, then pass the returned `snapshot` ID and `node_id` to `warlock_arcana_impact`, `warlock_arcana_neighbors`, `warlock_arcana_paths`, or `warlock_arcana_shortest_call_chain`. Check `warlock_arcana_unresolved` to see where static analysis has incomplete edges.
4. After making edits, approve `warlock_lexicon_scan` and record the new snapshot IDs. If Lexicon published but Arcana did not sync, run `warlock_arcana_sync` before querying the current graph.
5. Compare before and after states with `warlock_arcana_diff` (`other_snapshot`) and `warlock_pitlord_diff` (both snapshot IDs plus the policy path).

Important snapshot rules: omitting `snapshot` selects the current publication; passing a retained ID reproduces earlier evidence without refreshing. Arcana `node_id` values are local to the graph generation that produced them — always pass the matching `snapshot` ID.

A running scan can stop after discovery or analysis. Once Lexicon begins finalizing the new snapshot it completes publication even if the request is cancelled. A cancellation message identifies any snapshot recovered at startup. Warlock checks again before dispatching consumers and before starting graph sync. Check `warlock_status` after an interruption. When the graph trails the published facts, approve `warlock_arcana_sync` to recover without rescanning the checkout.

If `warlock_lexicon_set_languages` reports that the selection was saved before cancellation, run `warlock_lexicon_scan` to apply it. Even matching snapshot IDs can still reflect the previous selection.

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
- Preview snapshot pruning with `warlock_lexicon_gc_preview` before approving `warlock_lexicon_gc_apply` with the matching `retain` count and preview token.
- Start `warlock_lexicon_watch_start` only when a session needs continuous background scanning; prefer explicit `warlock_lexicon_scan` calls when gathering evidence for a specific edit.
