# Archivist Documentation

Parent index: [Component Architecture](../../docs/architecture/components.md)

## Purpose

Archivist is the Rust documentation governance, link reconciliation, codemap verification, and BM25 search engine shipped via the `scribe` CLI.

## Architecture

Archivist is structured as seven workspace crates with strict acyclic dependency boundaries enforced by `tools/pitlord/imports.json`:

- `archivist-core`: config (`archivist.toml` / `demon-docs.toml`, including `[io]` write concurrency/mode/retry controls, `[coverage]` workspace gating, `[drift]` retired-pattern guards, and `[reverse_index]` rendering roots), `.docignore`, Markdown AST/slugs/link extraction, section chunking, `.warlock/archivist/` state-root safety, `StateLock`, and bounded concurrent writes with a recovery log (`txn/pending.json`).
- `archivist-policy`: frontmatter validation & normalization, declarative section/size rules, `schema_dir` loading, `DRIFT_RETIRED_PATTERN` prose guards, scoped subsystem evaluation, and content-hash validation cache.
- `archivist-links`: marker-preserving recursive `INDEX.md` reconciliation, link/fragment validation, deterministic repair, link-aware moves, `ReviewLedger` hash-guarded undo, `ReviewQueue` for ambiguous targets, and persisted `DeclinedDecisions` for manually rejected candidates.
- `archivist-codemap`: authored codemap extraction (skipping historical docs and `## Historical` sections), on-disk path verification (`CODEMAP_MISSING_PATH`), workspace reverse coverage (`COV_UNMAPPED_BOUNDARY`), in-process Arcana snapshot verification & candidate recommendation, managed codemap block rewriting, and deterministic Markdown reverse-index rendering.
- `archivist-search`: pure-Rust Okapi BM25 section-level documentation search and bounded line retrieval (`get`).
- `archivist-watch`: debounced reconciliation loop (full or selector-scoped), `StateLock` serialization, and `DaemonStatus` tracking.
- `archivist-cli`: thin `scribe` binary (`init`, `new`, `config`, `schema`, `check`, `sync`, `mv`, `search`, `get`, `codemap`, `review`, `demon`, `undo`, `watch`, `status`, `version`) with `warlock.diagnostic.v1` JSON errors.

## Running scribe

Run `scribe check --help` or `scribe help codemap fix` to see a command's options and an example without touching the checkout. `-v` or `--verbose` reports stages and elapsed time on stderr. `-vv` adds details such as active selectors and cache writes. `-q` or `--quiet` suppresses progress and routine notices while retaining findings, errors and JSON results.

Build with `cargo build --locked -p archivist-cli`. From a checkout with a `docs/` tree, preview edits before writing.

```sh
scribe init --repo .                       # write archivist.toml + state dir (once)
scribe schema init --repo .                # starter document schemas
scribe new guide guides/howto.md --repo .  # author a doc with frontmatter + sections
scribe config paths --repo .               # resolved repo/docs/state paths
scribe check --repo . --json
scribe check --repo . --links              # selector: link checks only
scribe check --repo . --coverage           # workspace code-map coverage gate
scribe check --repo . --changed-from HEAD~1 # staleness advisory for owning docs
scribe sync --repo . --fix-frontmatter --dry-run
scribe sync --repo . --fix-frontmatter
scribe sync --repo . --reverse             # render [reverse_index].roots files
scribe codemap inspect --repo . --json
scribe codemap check --repo .              # check paths on disk
scribe codemap check --repo . --arcana <graph-directory>  # also verify targets
scribe codemap fix --repo . --dry-run      # preview managed-block rewrite
scribe review declined --repo .
scribe review decline --repo . --source docs/a.md --link missing.md --reason "kept"
scribe review select --repo . --source docs/a.md --link missing.md --target b.md
scribe watch --repo . --once
```

`warlock init` runs `scribe init` automatically when the repository has a `docs/` tree and no `archivist.toml`/`demon-docs.toml` yet; a missing `scribe` binary skips the step gracefully.

`scribe check` and `scribe sync` accept subsystem selectors (`--all`, `--docs`, `--frontmatter`, `--format`, `--links`, `--indexes`, `--reverse`). With no selector both commands keep their default behavior. `[coverage]` (`enabled`, `manifest`, `ignore_members`) gates workspace members against authored code maps, honoring `[workspace].exclude` when expanding the supported `dir/*` member glob while keeping configured `ignore_members` additive; `[drift]` (`retired_patterns`, `ignore_paths`) flags retired names in active docs, skipping `docs/decisions/` and historical-titled documents.

For graph-backed checks, take the `snapshot` directory from `arcana status --repo . --json` and pass it with `--arcana`. Archivist pins that committed generation for the duration of the query. An expired managed generation fails explicitly. Standalone imported graphs remain readable by directory. Archivist never scans or publishes the repository.

Use `scribe check --no-write-cache` on a read-only checkout. It can read an existing validation cache and reports the same diagnostics without saving the cache. Plain `scribe check` still updates the cache. Changes to `drift.retired_patterns` or `drift.ignore_paths` invalidate cached decisions in either mode.

Only `sync` accepts `--dry-run`. The preview calculates proposed changes without creating state. With frontmatter enabled in `archivist.toml`, generated dates use UTC. A changed header can be reformatted. Markdown body bytes are preserved. Keep schema files inside the repository.

An existing handwritten index needs managed markers before Archivist can edit its lists. Moves require a scanned source and an unused destination under the documentation root. Run `scribe undo` to revert the last recorded batch. Undoing a move restores the original document and inbound links. Later edits can block undo. A single sync can record separate frontmatter, index and link batches. Outside the documentation root, undo and recovery accept only the exact `reverse-index.md` destinations configured in `reverse_index.roots`.

Run `scribe watch` to keep reconciling after edits. From another terminal, use `scribe demon status` to inspect it or `scribe demon stop` to request a stop at the next poll.

## State ownership

Default state lives under hidden `<repo>/.warlock/archivist/` (overridable via `ARCHIVIST_STATE_DIR`, with standalone fallback to `<repo>/.archivist/`). In-repository state directories are added to `<repo>/.gitignore` automatically (`/.warlock/`, `/.archivist/`, or the custom override path).

## Write modes and recovery

In `[io]`, `write_mode = "auto"` uses in-place updates to existing single-link files on Windows with a recovery log. Other platforms default to atomic replacement. Use `"atomic"` to force replacement or `"inplace"` to request direct writes. New files, hard links, operations without a log and batches recorded for undo always use atomic replacement. The writer caps `max_concurrent_writes` at 32, `retry_attempts` at 32 and `batch_yield_ms` at 60,000.

Every undoable batch logs document changes and deletions, including generated indexes, link repairs, codemap updates and watch reconciliation. It includes hashes of the old and new `review/ledger.json`. Archivist publishes the new ledger last. A failed save triggers rollback. After an interruption, the next document writer restores the previous files if the old ledger is still present (or still absent on the first batch). If the new ledger was published, the writer only clears the leftover log. Unexpected ledger contents stop recovery. Check the working tree before retrying an interrupted undo to avoid undoing an earlier batch.

Before a document batch, Archivist saves original content and intended output hashes in `txn/pending.json` under the state directory. Before rollback, Archivist checks every entry under the documentation root. It restores matching outputs and skips unchanged originals. Unexpected edits or partial writes stop recovery and preserve the log. Back up both files and log, reconcile the conflicting contents manually, then retry. Keep the log private because it contains document text.

## Code map

| Boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Core config, parser, scanner, and file transactions | `archivist/archivist-core/src/` | `archivist/archivist-core/tests/core_parity.rs` |
| Frontmatter and document policy | `archivist/archivist-policy/src/` | `archivist/archivist-policy/tests/policy_tests.rs` |
| Indexes, links, moves, and review ledger/queue | `archivist/archivist-links/src/` | `archivist/archivist-links/tests/links_tests.rs` |
| Codemap path/drift gates and reverse index | `archivist/archivist-codemap/src/` | `archivist/archivist-codemap/tests/codemap_tests.rs` |
| BM25 documentation search | `archivist/archivist-search/src/` | `archivist/archivist-search/tests/search_tests.rs` |
| Watch daemon and CLI host (`scribe`) | `archivist/archivist-watch/src/`, `archivist/archivist-cli/src/` | `archivist/archivist-cli/tests/cli_tests.rs`, `archivist/archivist-cli/tests/scribe_cli.rs`, `archivist/archivist-cli/tests/setup_codemap_review.rs` |

## Tests

```bash
cargo test --locked --all-targets -p "archivist-*"
```
