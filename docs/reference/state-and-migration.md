# State layout and migration

Parent index: [Reference](INDEX.md)

## Purpose

Locate the Lexicon index and Arcana graph, and keep existing consumers working when their paths change.

## Overview

For a CLI-managed workspace, run these commands from the target checkout. Use `lexicon init` only for a new index or an intentional rebuild.

```bash
cd /path/to/repository
lexicon init --repo .
arcana sync --register
lexicon doctor
```

Each CLI honors its explicit state or snapshot path first, then any nonempty environment setting listed below. Otherwise a new checkout uses the following directories. Each tool falls back independently to its legacy directory when the corresponding new directory is absent. When both exist, read-only discovery prefers the new store. An empty or damaged new directory can therefore hide a working legacy store.

**Two Lexicon stores require a choice before writes.** A scan can launch registered consumer commands with your permissions. Inspect the configuration, adapters and consumer definitions before trusting a checkout. If both `.lexicon` and `.warlock/lexicon` exist, set `LEXICON_STATE_DIR` to the trusted store before initializing, scanning, rebuilding, watching, refreshing a query, changing languages, collecting garbage or modifying or running consumers. Inspect each store with its own override. Use `--no-refresh` on direct semantic queries for a snapshot-only read. This check prevents a silent change of execution roots during migration. A single store still requires a trusted checkout.

If discovery finds configurations at more than one ancestor, pass `--repo` to identify the intended checkout. Use it with an absolute state override when starting in a subdirectory. For `arcana sync`, including `--register`, point `--lexicon` or `LEXICON_STATE_DIR` at the specific trusted input store when both Lexicon layouts exist. A repository root alone cannot disambiguate them. The graph output is selected independently. Verify the output path or pin it with `--state`.

| Operation | Explicit selection | Environment | New default | Legacy |
| --- | --- | --- | --- | --- |
| Lexicon index | `--repo` selects the checkout | `LEXICON_STATE_DIR` | `.warlock/lexicon` | `.lexicon` |
| Arcana sync input | `--lexicon` | `LEXICON_STATE_DIR` | `.warlock/lexicon` | `.lexicon` |
| Arcana graph and vectors | `--state` | `ARCANA_STATE_DIR` | `.warlock/arcana` | `.arcana` |
| Pitlord graph input | `--snapshot` selects a specific snapshot | None | `.warlock/arcana` | `.arcana` |

Lexicon resolves a relative state override against its repository. Arcana resolves relative paths from the working directory. Pitlord searches under the selected repository and ignores `ARCANA_STATE_DIR`. Pass `--snapshot` to check a graph in a custom store. Use absolute paths for jobs that run elsewhere. A graph state root contains `CURRENT`. A Pitlord `--snapshot` path points to one graph directory such as `.warlock/arcana/snapshots/<digest>` containing `repository.manifest`.

When Pitlord resolves the default graph, it checks `lexicon.snapshot` if present and compares Arcana and Lexicon `CURRENT` when both are available. `LEXICON_STATE_DIR` selects the Lexicon store relative to `--repo` or by absolute path. Set it explicitly if both Lexicon layouts exist. With a matching Lexicon manifest, Pitlord verifies its identity and the content of each indexed source. Changed or missing files, inaccessible metadata and mismatched identities fail the check.

Pitlord can still open a standalone graph without Lexicon metadata. Without Lexicon `CURRENT` or its manifest, it cannot verify indexed sources. A manifest cannot detect newly added files. Run `lexicon scan` and `arcana sync` before a policy gate. Stop if either fails. An explicit `--snapshot` selects a historical directory and bypasses the default freshness checks.

The Warlock gateway accepts only the two checkout-local layouts. It selects Arcana state under the checkout independently of the Arcana CLI setting `ARCANA_STATE_DIR`. Unset `LEXICON_STATE_DIR` before starting a multi-checkout gateway. The gateway rejects a Lexicon override outside the two local layouts. It also rejects a checkout with both Lexicon stores unless the host explicitly selects one with `LEXICON_STATE_DIR`. For a multi-checkout gateway, keep only the trusted store in each checkout. Stop watchers and writers before changing any path. If the layout changes unexpectedly, use `warlock_lexicon_watch_stop` on the original workspace and wait for the worker to exit. If a concurrent request returns `watch_stopping`, wait for the first stop to complete before switching writers. Reopen the workspace after changing layouts. Run `warlock_lexicon_gc_preview` again before applying garbage collection. The token is bound to the selected store path, retention count and deletion plan. Keep generated state out of version control. Lexicon and Arcana prepare ignore entries and mark hidden state on Windows in Git checkouts. Dot-prefixed directories are normally hidden on macOS and Linux. For custom state, prefer a path outside the source tree or under `.warlock`.

## Adapters

For a new index, `lexicon init --adapters /absolute/path` takes precedence over `LEXICON_ADAPTERS`. A missing or unrecognized explicit path is an error. Without either selection, Lexicon checks the installed executable's adjacent `adapters` directory and the bundle's sibling directory. A copy found only in the working tree does not authorize an external program. Built-in languages can initialize without a payload. Go, C# and TypeScript require their runtime helpers. See [installation](installation.md).

Scans use the saved adapter path. Use a trusted directory and record the previous configuration before changing it. Initialization can save configuration before the first scan completes.

## Moving an existing repository

Keeping the existing directories requires no migration. Lexicon replaces a writable regular `config.json` atomically and refuses to overwrite a symlink or a read-only file. Initialization can save a new configuration before analysis succeeds, so retain a backup until verification is complete. For a deliberate move, stop writers and back up both complete stores, including Lexicon's `config.json`, enabled languages, consumer definitions, consumer state and pinned snapshots. Retain Arcana's vector data and the embedding settings used to build it. Record custom paths, adapter locations and tool versions.

Use ordinary directories for the destination and its parents under the checkout. Stop if any component is a symlink or Windows junction. Copy each complete store into its corresponding absent destination while writers are stopped. Avoid combining two stores.

Resolve the physical path of each copy. Identify every Git worktree that contains it, including nested repositories. Run both Git checks below from each worktree root that can index the store files, using the physical store path relative to that root. For example, if an existing `.warlock` link points to `cache`, check `cache/lexicon/` in the outer worktree. If `cache` is also a repository, check `lexicon/` from inside it too. An outer ignore does not apply in the inner repository. Check any link separately and migrate to ordinary directories before resuming writes.

For a tracked submodule, check the store inside the submodule worktree. Its parent tracks the submodule commit. From the parent, use `git ls-files --stage -- "path/to/submodule"` to confirm the entry has mode `160000`. Do not pass paths inside that submodule to Git in the parent. Apply this rule at each submodule boundary.

In each worktree that can index the files, add or verify Git ignore rules for every local copy. Run `git check-ignore -v -- "path/to/store/"` separately for each local copy, replacing the example path. Confirm each command reports the intended matching rule. After copying and again after the verification scan, run `git ls-files --cached --others --exclude-standard -- "path/to/store/"` for each local store. Require a successful command with no output. Any listed files are tracked or unignored, including exceptions to a broader rule. Resolve those entries before committing. Review custom consumer commands and arguments individually. Registration refreshes absolute paths.

For CLI-managed repositories, set `LEXICON_STATE_DIR` and `ARCANA_STATE_DIR` to the absolute paths of the respective copies. Keep the Lexicon override while both layouts exist. Clear an override only when default discovery selects the verified copy without ambiguity. Check each path independently, especially if a preferred directory still exists alongside a legacy copy. Run `lexicon status --repo .`, `lexicon doctor --repo .` and `arcana sync --register` from the repository root. Verify a subsequent `lexicon scan --repo .` updates Arcana after a source change. Check the scan output and confirm that each custom consumer processed the new snapshot.

For gateway-managed repositories, use the checkout's built-in layouts and unset both CLI overrides. Confirm the preferred or fallback path for each tool reaches the intended copy. While writers are stopped, move the unused Lexicon store to a backup location outside the checkout. If returning to legacy Arcana, move its preferred store out as well. Reopen the gateway against the same approved bundle when moving only the stores. If the bundle changed, first run `warlock_lexicon_init` through the gateway with the [new approved bundle](installation.md#gateway-managed-repositories) to update the saved adapter path. Use `warlock_arcana_sync` with `{"register_consumer": true}` so registration records the gateway executable and state paths. A separate CLI can register a different executable that the gateway will reject. After a source change, run `warlock_lexicon_scan` through the gateway and verify that both `CURRENT` files advance to the same identity. Inspect the response for `warnings` and `sync_error`. Confirm each approved custom consumer processed the new snapshot before resuming watchers. A matching graph alone cannot confirm this. Rebuild missing vectors with `arcana vectorize` using the original embedding settings.

After upgrading, run one full scan before restarting watchers. Use `warlock_lexicon_scan` through the gateway for gateway-managed checkouts and `lexicon scan --repo .` for CLI-managed checkouts. This validates Cargo manifest names in older inventories, including paths outside the first watcher event. If two manifest paths collapse to the same key, rename or exclude one before retrying.

A fresh rebuild can reproduce current facts and graphs. It cannot restore snapshot history, pinned consumers, custom settings or previously computed vectors. Preserve backups until verification succeeds. To roll back, stop writers and restore the original stores, configuration, executables and adapters. For CLI-managed repositories, select the original roots explicitly. For the gateway, restore the original layout and bundle profile, move any superseding preferred stores aside and reopen the workspace. Repeat the registration and verification steps for that workflow before restarting watchers. If a schema is unsupported, keep the stores intact and use compatible binaries. Older CLI releases can return different exit codes.

## Related docs

See the [Lexicon lifecycle](lexicon.md), [Arcana synchronization](arcana.md) and [Warlock MCP guide](warlock-mcp.md).

## Notes

The change affects default paths only. It does not move or delete existing stores. A repository can use a legacy Lexicon index with a new Arcana graph, or the reverse.
