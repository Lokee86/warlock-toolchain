# Warlock MCP

Parent index: [Reference](INDEX.md)

## Purpose

Give local MCP clients 67 Warlock operations for repository indexing, snapshot-bound queries, architecture diagnostics, policy review and Markdown maintenance.

## Overview

`warlock-mcp` serves the linked Warlock Rust operations over stdio using MCP `2025-11-25`. It registers the same names and schemas as native Mercury. Call `warlock_help` for the manual, six skill guides, or an exact tool schema. [Warlock manual](../../warlock-operations/MANUAL.md) · [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

## Install and configure

Use the executable under `bin/` in a combined Warlock bundle that includes MCP. Build it from source with `cargo build --locked -p warlock-mcp`. Set `--bundle` to an extracted matching bundle to supply language adapters and the Arcana executable for consumer registration.

Example configuration for clients using `mcpServers`.

```json
{
  "mcpServers": {
    "warlock": {
      "command": "/opt/warlock/bin/warlock-mcp",
      "args": [
        "--repo", "/work/service",
        "--data-dir", "/home/operator/.local/state/warlock-service",
        "--bundle", "/opt/warlock"
      ]
    }
  }
}
```

Select one absolute checkout and a separate absolute data directory with an existing parent. Open a second connection for a second checkout. The server creates the artifact store when an approved export needs it. `warlock_status` reports setup and snapshot state. Optional `--consumer-presets` and `--embedding-endpoint` come from operator configuration.

## Command line

Without a subcommand, `warlock-mcp` runs the stdio MCP server shown above. Two utility subcommands support onboarding and environment checks.

`warlock-mcp doctor [--repo <path>] [--bundle <path>] [--json]` verifies the toolchain. It resolves `lexicon`, `arcana`, `pitlord`, `scribe`, `warlock-mcp`, and `warlock` from `--bundle`, the executable directory, then `PATH`, runs `--version` on each, and reports version parity against the running build. The v0.7.0 release server checks the five tools shipped in that release (`lexicon`, `arcana`, `pitlord`, `scribe`, `warlock-mcp`); a server built from `main` checks those five plus `warlock`, even if you [install only the server](installation.md#component-selection). The optional desktop app is outside this check.

When you pass `--bundle`, it checks the server in that bundle. It also probes the optional `go`, `dotnet`, and `node` helper runtimes used by external adapters — missing runtimes are advisories with degradation hints, not failures. With `--repo`, it reports `.warlock/` component state and next steps. `--json` emits `warlock.doctor.v1`. Exit `0` when all expected binary versions match, `1` on missing binaries, mismatches, or a bad `--repo`, `2` on bad flags.

`warlock-mcp init --repo <path> [--client <name>] [--data-dir <path>] [--bundle <path>] [--command <path>] [--server-name <name>] [--write <path>] [--force] [--json]` renders a ready-to-paste client configuration. `--client` accepts `claude-code`, `cursor`, `codex`, `devin`, `hermes`, or `generic` (default). JSON clients emit `mcpServers` (`mcp_servers` for Hermes); `codex` emits TOML. `--data-dir` defaults to a per-checkout directory under the platform state directory, outside the repository. `--bundle` is inferred when the executable sits in a bundle `bin/`. `--write` creates parent directories and refuses to overwrite without `--force`. `--json` emits `warlock.mcp-init.v1` including the rendered text and a per-client target hint.

## Approvals and outputs

Index writes, exports, changes to policies and baselines, Clippy, embeddings, and consumer or watcher effects require confirmation. The server sends a form request for the actual operation and checkout. Clients without form support receive `approval_required` for those calls. Approval expires after 60 seconds. Cancellation before dispatch leaves the operation unapplied. [Form elicitation](https://modelcontextprotocol.io/specification/2025-11-25/client/elicitation)

Tool results carry structured JSON and an equivalent text block. When an operation returns a list, read it from `result` in the response object. For example, `warlock_archivist_search` returns `{"result":[]}` for no hits. A Pitlord evaluation can return `passed: false` with findings. Execution failures carry `isError: true` and a stable error code. For large results, use paging or a saved report. Artifact handles resolve under the selected data directory.

A running `warlock_lexicon_scan` checks for cancellation after source discovery and after analysis. A cancellation can report a snapshot recovered from an earlier scan. Once finalization starts, Lexicon finishes publication. Warlock checks for cancellation before consumers run and again before graph sync. After cancellation or a `sync_error`, call `warlock_status`. If the Lexicon snapshot advanced while Arcana stayed behind, queries of the current graph return `needs_sync`. Approve `warlock_arcana_sync` to build the graph from the published facts. A later scan can pick up subsequent edits.

If cancellation interrupts `warlock_lexicon_set_languages` after it saves the new selection, approve `warlock_lexicon_scan` to apply the selection. Matching snapshot IDs only confirm agreement on the last published facts.

## Code map

| Boundary | Implementation | Verification |
| --- | --- | --- |
| MCP lifecycle, discovery, and consent | [Stdio server](../../warlock-mcp/src/main.rs) | [Wire fixture](../../warlock-mcp/tests/stdio.rs) |
| Toolchain diagnostics and client config rendering | [doctor](../../warlock-mcp/src/doctor.rs), [init](../../warlock-mcp/src/init.rs) | [Subcommand fixture](../../warlock-mcp/tests/cli_subcommands.rs) |
| Shared schemas, snapshots, and execution | [Operations library](../../warlock-operations/src/lib.rs) | [Native workflow fixture](../../warlock-operations/tests/workflow.rs) |

## Related docs

- [Warlock manual](../../warlock-operations/MANUAL.md)
- [Install a bundle](installation.md)
- [Release workflow](../development/release-workflow.md)

## Notes

Native and stdio hosts share the tool catalog and generated repository state. The server treats stdout as the protocol stream. Startup and diagnostics go to stderr.
