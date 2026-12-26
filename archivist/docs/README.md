# Archivist Documentation

Parent index: [Component Architecture](../../docs/architecture/components.md)

## Purpose

Archivist is the Rust documentation governance, link reconciliation, codemap verification, and BM25 search engine shipped via the `scribe` CLI.

## Architecture

Archivist is structured as seven workspace crates with strict acyclic dependency boundaries enforced by `tools/pitlord/imports.json`:

- `archivist-core`: config (`archivist.toml` / `demon-docs.toml`, including `[io]` write concurrency/mode/retry controls), `.docignore`, Markdown AST/slugs/link extraction, section chunking, `.warlock/archivist/` state-root safety, `StateLock`, and bounded concurrent writes with a recovery log (`txn/pending.json`).
- `archivist-policy`: frontmatter validation & normalization, declarative section/size rules, `schema_dir` loading, and content-hash validation cache.
- `archivist-links`: marker-preserving recursive `INDEX.md` reconciliation, link/fragment validation, deterministic repair, link-aware moves, `ReviewLedger` hash-guarded undo, and `ReviewQueue` for ambiguous targets.
- `archivist-codemap`: authored codemap extraction, in-process Arcana snapshot verification & candidate recommendation, managed codemap block rewriting, and deterministic Markdown reverse-index rendering.
- `archivist-search`: pure-Rust Okapi BM25 section-level documentation search and bounded line retrieval (`get`).
- `archivist-watch`: debounced reconciliation loop, `StateLock` serialization, and `DaemonStatus` tracking.
- `archivist-cli`: thin `scribe` binary (`check`, `sync`, `mv`, `search`, `get`, `codemap`, `review`, `demon`, `undo`, `watch`, `status`, `version`) with `warlock.diagnostic.v1` JSON errors.

## Running scribe

Build with `cargo build --locked -p archivist-cli`. From a checkout with a `docs/` tree, preview edits before writing.

```sh
scribe check --repo . --json
scribe sync --repo . --fix-frontmatter --dry-run
scribe sync --repo . --fix-frontmatter
scribe watch --repo . --once
```

Use `scribe check --no-write-cache` on a read-only checkout. It can read an existing validation cache and reports the same diagnostics without saving the cache. Plain `scribe check` still updates the cache.

Only `sync` accepts `--dry-run`. The preview calculates proposed changes without creating state. With frontmatter enabled in `archivist.toml`, generated dates use UTC. A changed header can be reformatted. Markdown body bytes are preserved. Keep schema files inside the repository.

An existing handwritten index needs managed markers before Archivist can edit its lists. Moves require a scanned source and an unused destination under the documentation root. Run `scribe undo` to revert the last recorded batch. Undoing a move restores the original document and inbound links. Later edits can block undo. A single sync can record separate frontmatter, index and link batches.

Run `scribe watch` to keep reconciling after edits. From another terminal, use `scribe demon status` to inspect it or `scribe demon stop` to request a stop at the next poll.

## State ownership

Default state lives under hidden `<repo>/.warlock/archivist/` (overridable via `ARCHIVIST_STATE_DIR`, with standalone fallback to `<repo>/.archivist/`). In-repository state directories are added to `<repo>/.gitignore` automatically (`/.warlock/`, `/.archivist/`, or the custom override path).

## Write modes and recovery

In `[io]`, `write_mode = "auto"` uses in-place updates to existing single-link files on Windows with a recovery log. Other platforms default to atomic replacement. Use `"atomic"` to force replacement or `"inplace"` to request direct writes. New files, hard links, operations without a log, moves and undo always use atomic replacement. The writer caps `max_concurrent_writes` at 32, `retry_attempts` at 32 and `batch_yield_ms` at 60,000.

For `scribe mv` and `scribe undo`, the log covers new files, link edits and deletions. It includes hashes of the old and new `review/ledger.json`. Archivist publishes the new ledger last. A failed save triggers rollback. After an interruption, the next document writer restores the previous files if the old ledger is still present (or still absent on the first move). If the new ledger was published, the writer only clears the leftover log. Unexpected ledger contents stop recovery. Check the working tree before retrying an interrupted undo to avoid undoing an earlier batch.

Before a document batch, Archivist saves original content and intended output hashes in `txn/pending.json` under the state directory. Before rollback, Archivist checks every entry under the documentation root. It restores matching outputs and skips unchanged originals. Unexpected edits or partial writes stop recovery and preserve the log. Back up both files and log, reconcile the conflicting contents manually, then retry. Keep the log private because it contains document text.

## Code map

| Boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Core config, parser, scanner, and file transactions | `archivist/archivist-core/src/` | `archivist/archivist-core/tests/core_parity.rs` |
| Frontmatter and document policy | `archivist/archivist-policy/src/` | `archivist/archivist-policy/tests/policy_tests.rs` |
| Indexes, links, moves, and review ledger/queue | `archivist/archivist-links/src/` | `archivist/archivist-links/tests/links_tests.rs` |
| Codemap verification and reverse index | `archivist/archivist-codemap/src/` | `archivist/archivist-codemap/tests/codemap_tests.rs` |
| BM25 documentation search | `archivist/archivist-search/src/` | `archivist/archivist-search/tests/search_tests.rs` |
| Watch daemon and CLI host (`scribe`) | `archivist/archivist-watch/src/`, `archivist/archivist-cli/src/` | `archivist/archivist-cli/tests/cli_tests.rs`, `archivist/archivist-cli/tests/scribe_cli.rs` |

## Tests

```bash
cargo test --locked --all-targets -p "archivist-*"
```
