---
name: archivist
description: Search repository documentation with BM25, validate links and policies, verify codemaps against Arcana, and safely reconcile docs with Archivist (scribe).
---

# Archivist (`scribe`) Workflow Skill

Call `warlock_status` first. Use the workflows below with toolset `0.3.0` or a live catalog containing the named tools. For other versions, follow `warlock_help` with topic `tools` and the connected server's schemas.

Use Archivist to search repository documentation, enforce frontmatter and structural policies, reconcile `INDEX.md` files without overwriting hand-written prose, verify authored code maps against Arcana snapshots, and move documents while rewriting links.

## Read-only discovery

1. Inspect state with `warlock_archivist_status`.
2. Search docs by concept or symbol with `warlock_archivist_search` (`{"query": "...", "limit": 10}`), then read exact line slices with `warlock_archivist_get` (`{"path": "...", "from": 1, "lines": 40}`).
3. Run `warlock_archivist_check` to validate frontmatter, required/forbidden sections, local links, heading fragments, and (when an Arcana snapshot is present) authored codemap entries.
4. Use `warlock_archivist_codemap` with `action: "verify"`, `"recommend"`, or `"reverse-index"`, and `warlock_archivist_review` with `action: "list"` to inspect ambiguous broken links that require manual disambiguation.

## Approval-gated edits

- Preview changes first with `warlock_archivist_sync` (`{"dry_run": true}`), then run without `dry_run` (optionally with `fix_frontmatter: true`) to update marker-bounded `INDEX.md` blocks, repair uniquely relocated links, and refresh the BM25 index.
- Use `warlock_archivist_mv` (`{"from": "...", "to": "..."}`) instead of raw file renames so inbound and outbound relative Markdown links stay intact.
- Use `warlock_archivist_undo` to roll back the latest recorded change. It refuses if file hashes have changed.
- After an interrupted move or undo, inspect both paths, links and the working diff before retrying. The next document writer checks the ledger and rolls back unfinished changes. If external edits block recovery, preserve the log and report the conflict.
