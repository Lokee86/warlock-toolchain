# State layout and migration

Parent index: [Reference](INDEX.md)

## Purpose

Keep each checkout’s analysis, policy reports and documentation index separate from source. Upgrade from 0.7 without handing an old store or saved commands to the new writer.

## Overview

| Location | Owner and contents |
| --- | --- |
| `.warlock/arcana/v2/` | Arcana configuration, source objects, saved manifests, graph generations, publication history and consumer delivery state |
| `.warlock/pitlord/` | Pitlord reports and saved checks |
| `.warlock/archivist/` | Scribe documentation index and local state |

Arcana selects a base from `--state`, then `ARCANA_STATE_DIR`, then `<repo>/.warlock/arcana`. It appends `v2`. Supply the base without that suffix. Use the default or a dedicated directory outside the checkout. Choose a separate base for each checkout. Ancestors of the checkout, arbitrary directories inside it and redirected state paths are rejected. Use the same selection for every reader and writer. A gateway uses its approved repository and bundle.

A single `CURRENT` selects a complete index and graph. A generation identifies that physical publication. A snapshot ID identifies semantic content. Rebuilding identical inputs can produce a new generation with the same snapshot ID. A failed build before publication leaves the last complete generation selected. A failed consumer can leave a new publication selected. Inspect the reported generation and delivery result before retrying.

Run `arcana status --repo . --json` for the selected analysis and `arcana doctor --repo .` for diagnostics. Preview cleanup with `arcana gc --repo . --dry-run`. Review the deletion plan, then omit `--dry-run` to apply it. Avoid manual edits to generated manifests or pointers. If cleanup stops while deleting a generation, the next approved cleanup can finish removing its retired files. A final interruption can leave an empty retirement directory.

If a scan stops before publication, retry with `arcana scan --repo .`. The next writer checks `PENDING` against `CURRENT` and the generation’s ownership records before discarding uncommitted files. Recovery can resume after an interruption during rollback. A final interruption can leave a `.txn-` directory containing only bookkeeping files. If ownership checks fail, preserve the state for inspection.

Before publishing a generation, Arcana records pending delivery intents for its registered consumers. Automatic delivery requires the matching intent and the same installed definition when the consumer lock is acquired. If a newer generation is already current, automatic delivery reports the superseded generation and leaves its intent pending. Explicit replay can still deliver that older generation. A consumer registered later waits for the next publication unless you run it explicitly. Pending intents retain the exact generation through cleanup if delivery fails, is cancelled, or the process exits after publication. Retry with `arcana consumer run --name <name> --generation <generation-id> --repo .`. Retry requires the original consumer definition. Review and restore it if registration changed. A successful retry clears its receipt, and removing a consumer clears its pending receipts. Recovery and no-op scans never execute pending deliveries automatically. Uncommitted publication intents are discarded during recovery.

For an older analysis, use `arcana find <term> --snapshot <snapshot-id> --no-refresh --repo .`. This checks the selected publication and can read an intact retained snapshot even when the current graph is damaged. Damage to the current publication manifest itself still blocks semantic selection.

## Adapters

`arcana init --adapters /absolute/path` takes precedence over `LEXICON_ADAPTERS`. Without either, Arcana checks installed adapters adjacent to the command or in the bundle. A directory in the current working tree alone cannot authorize code execution. Use trusted helpers for Go, C# and TypeScript. Scans use the saved adapter path. See [installation](installation.md).

## Moving an existing repository

The 0.8 cutover requires a cold initialization. Stop old watchers, preserve the previous installation and review any custom settings. Old `.lexicon/`, `.arcana/`, `.warlock/lexicon/` and unversioned Arcana stores are left in place. No hooks, credentials, adapters, snapshots or configuration are imported from them. Remove obsolete state overrides from new launchers.

```bash
arcana init --repo .
arcana status --repo . --json
# Edit source, then update both the source index and graph.
arcana scan --repo .
```

Set languages and adapter paths as needed during initialization. If initialization stops after saving configuration, inspect it before retrying. Register only approved external consumers. The graph is part of publication and needs no hook.

Change scripts that call `lexicon` to use `arcana`. Replace separate indexing and graph update steps with one `arcana scan`. The optional, separately built `warlock sync` forwards to that scan. Refresh cached MCP catalogs and approvals, replace `warlock_lexicon_*` with `warlock_arcana_*` and remove `warlock_arcana_sync`. Update parsers to read a single analysis result and distinguish generation from semantic identity.

For rollback, stop new writers, restore the earlier binaries and their original state selection, and rescan the working tree with that version. Keep both stores until the transition is verified.

## Related docs

- [Installation](installation.md) and [Arcana commands](arcana.md)
- [Agent setup and approval](warlock-mcp.md)
- [Publication and pinning](../architecture/analysis-stack.md)

## Notes

Keep generated stores out of version control.
