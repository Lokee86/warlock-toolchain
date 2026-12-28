# Warlock for Hermes

Warlock gives Hermes local repository indexing, semantic lookup, graph analysis, architecture policy, and documentation governance through the pinned Warlock server. It works with one operator-selected checkout per Hermes profile. Hermes loads five workflow skills and discovers tools through one local stdio MCP server.

## Setup

Use Hermes 1.0.0 or newer with MCP enabled and make uv and Python available on the Hermes backend. Install the official [Warlock v0.7.3 bundle](https://github.com/Lokee86/warlock-toolchain/releases/tag/v0.7.3) for your OS and CPU. Verify the ZIP against the published SHA-256 manifest and extract it. Keep `bin/` and `adapters/` together.

Choose the installation method that matches your setup.

- **Catalogue** — When the catalogue lists plugin 0.2.4, run `hermes plugins install warlock --no-enable` for a new install or `hermes plugins update warlock` for an existing catalogue install.
- **Direct pin** — Install with `hermes plugins install Lokee86/warlock-toolchain/integrations/hermes --ref <full-commit-sha> --no-enable`. To replace an existing direct pin, run `hermes plugins install Lokee86/warlock-toolchain/integrations/hermes --force --ref <new-full-commit-sha>`.
- **Local development** — Place the package directory at `<active Hermes profile>/plugins/warlock/`.

The checked-in launcher pins the published bundle listed above. Warlock 0.7.3 exposes toolset `0.1.0`. The unified workflows below require toolset `0.3.0` or matching live schemas. For source testing, use a bundle built from this checkout and a copy of the plugin with the launcher rendered by `scripts/sync_distribution.py`'s `hermes_plan` for the source version. The release sync advances the pin when the matching bundle is published.

Check `plugins/warlock/plugin.json` in the active profile after installation. If the catalogue still serves an older plugin, keep its matching bundle or install the reviewed commit directly. The required bundle version is `WARLOCK_VERSION` in the installed `launch.py`. For this plugin, point `WARLOCK_HOME` at v0.7.3 before restarting Hermes.

Set these nonsecret values in the active Hermes profile's .env file or the backend environment.

| Setting | Value |
| --- | --- |
| `WARLOCK_REPO` | Absolute path to the trusted checkout to analyze. |
| `WARLOCK_HOME` | Absolute path to the extracted Warlock bundle containing `bin/` and `adapters/`. |
| `WARLOCK_EMBEDDING_ENDPOINT` | Optional approved Arcana plain HTTP embedding URL, for example `http://127.0.0.1:9876/v1`. |
| `WARLOCK_CONSUMER_PRESETS` | Optional absolute path to an operator-owned JSON file of approved consumer definitions. |

Enable the package and start a new Hermes session.

```sh
hermes plugins enable warlock
hermes plugins list
```

Ask Hermes to call `warlock_status`. Hermes discovers the connection at session startup. The launcher uses uv offline and checks the bundle's `VERSION` and `warlock-mcp --version` before opening stdio. Restart the backend after changing the authorized checkout or bundle. A gateway or container needs the checkout, bundle, uv, and Python on its own machine.

Windows and Linux use x86-64 Warlock binaries. macOS supports Apple Silicon and Intel. Additional language runtimes follow the [Warlock installation reference](https://github.com/Lokee86/warlock-toolchain/blob/main/docs/reference/installation.md).

## Workflows

Start with `warlock_status` and `warlock_help` using topic `tools`. Follow the live server's tool names and input schemas. The released bundle pin above stays in force until a new bundle is published. The same tool count can span different toolsets.

The following workflows require toolset `0.3.0` or a matching live catalog. For other versions, use the connected server's help and schemas. With toolset `0.3.0`, `warlock_arcana_init` publishes one generation for semantic lookup and graph analysis. `warlock_arcana_scan` refreshes both after edits. Record `analysis.generation` and keep it with the returned graph node IDs. Pass that generation as `snapshot`. The separate `analysis.snapshot_id` identifies the underlying semantic index.

- Find code with `warlock_arcana_find` using a query and optional language, kind, or path. Inspect the match with `warlock_arcana_show` and trace direct references or calls. Verify material conclusions against the source span.
- Trace a cross-service call with `warlock_arcana_resolve_symbol` or `warlock_arcana_search_nodes`. Carry the returned generation and both node IDs into `warlock_arcana_paths` or `warlock_arcana_shortest_call_chain`.
- Record the starting generation and query `warlock_arcana_impact`. After editing, approve `warlock_arcana_scan`. Compare the graphs with `warlock_arcana_diff` and the policy results with `warlock_pitlord_diff`.
- Run architecture diagnostics with `warlock_pitlord_inspect` or `warlock_pitlord_scan`. The default scan runs architecture and semantic analyzers. Choose `clippy` or `all` explicitly to include Cargo Clippy.
- Manage policy using `warlock_pitlord_schema`, `warlock_pitlord_validate`, and `warlock_pitlord_check` against a selected snapshot. Use `warlock_pitlord_baseline` to preview a baseline. A separate approved `warlock_pitlord_save` writes a candidate policy or baseline. To update a file, supply its current SHA-256 so changed bytes trigger a new review.
- Request `save_report: true` on a supported Pitlord report tool for a complete approved export into profile artifacts. Use graph pagination and narrower scopes for inline evidence.
- Search and govern Markdown documentation with `warlock_archivist_search`, `warlock_archivist_get`, `warlock_archivist_check`, and `warlock_archivist_codemap`. Preview index/link reconciliation with `warlock_archivist_sync` (`{"dry_run": true}`) before approving writes, relocate docs with `warlock_archivist_mv`, and roll back unmodified transactions with `warlock_archivist_undo`.

Hermes prefixes tool names with `mcp__warlock__`. Ask for `warlock_help` with topic `tools` for the command list, an exact tool name for its input schema, or a skill name for guidance. The command reference comes from the tool definitions.

## State and approval

The plugin reads the configured trusted checkout and Warlock state and runs separately installed executables as the local user. Snapshot queries keep their published snapshot identity. Initialization, scans, rebuilds, watches, and Archivist syncs can write local indexes and add the state folder to `.gitignore`. Approved Archivist actions can also create indexes, edit Markdown, move documents and rewrite inbound links. Exports write to the package's profile data directory. Indexing, cleanup, watch control, consumer changes, saves, report exports, Clippy, embeddings, and Archivist file/queue mutations require interactive MCP consent. A client without interactive consent receives an approval error.

Indexing reads trusted project inputs and can launch language adapters. Optional Cargo Clippy can run build scripts and resolve dependencies. A watcher may run approved local consumers until stopped or until its MCP connection ends. For toolset `0.3.0`, Arcana publishes the graph directly. To add a custom consumer, supply its exact definition in the preset file and use its name with `warlock_arcana_consumer_add`.

```json
{
  "my-consumer": {
    "command": "/absolute/path/to/approved-consumer",
    "args": ["--local-mode"],
    "timeout_seconds": 60
  }
}
```

Embeddings send graph-derived text or query text to the configured HTTP endpoint and cache vectors in the checkout. Use an endpoint you trust. Backend children receive a limited OS and toolchain environment. The plugin uses zero provider credentials and telemetry. The launcher uses the Python standard library and starts the locally installed Warlock executable.

## Troubleshooting

- For `setup_required`, confirm the active backend sees both paths and the extracted release includes its adapters. `warlock_status` reports component versions.
- For `needs_index`, approve initialization. On a stale checkout, approve the scan offered by the connected server and check `warlock_status` again.
- For `unapproved_consumer`, review local definitions and configure a matching preset or remove the stale registration. Reinitialize against the selected bundle if the stored adapter root points elsewhere.
- For `approval_required`, rerun in an interactive Hermes session that supports MCP form consent.
- If Warlock fails to start, check the backend log. Confirm uv can find Python with `uv python find`, and run `bin/warlock-mcp --version` from the extracted bundle. The launcher expects `warlock-mcp 0.7.3`. Use `bin\warlock-mcp.exe` on Windows.
- Archivist puts search hits in the `result` field of the structured MCP response. In Hermes, decode the tool result as JSON and read its `result` list.
- Before retrying an interrupted move or undo, inspect both paths, links and the working diff. Archivist uses the ledger to distinguish completed changes from unfinished ones. The next document writer rolls back unfinished work unless it finds conflicting edits. See [recovery instructions](https://github.com/Lokee86/warlock-toolchain/blob/v0.7.3/archivist/docs/README.md#write-modes-and-recovery).
- For a result limit, narrow the path, depth, or page. Use an approved report export for a complete large Pitlord report.

## Catalogue review

The package ships portable manifests, a launcher, and five skills. Validate the source pin with `hermes plugins validate /path/to/integrations/hermes --install-deps`. Tools register through MCP. Verify the official Warlock ZIP before setup and review the checkout and requested effects at each approval.

See the [submission instructions](../../docs/development/hermes-plugin.md) and the [Hermes catalogue admission rules](https://hermesagent.com/docs/developer-guide/plugins/catalog-submission).
