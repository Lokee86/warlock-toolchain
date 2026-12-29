# Warlock MCP

Parent index: [Reference](INDEX.md)

## Purpose

A coding agent can use Warlock to find definitions, trace callers, check architecture and read repository files. You choose one checkout when you configure the server. [Review access](#what-you-authorize) before connecting a client.

## Overview

`warlock-mcp` is a local process. Your client starts it and exchanges tool requests and results over standard input and output. It shares a catalog of 66 operations with native Warlock hosts. Call `warlock_help` for the manual, five workflow guides or an exact tool schema. [Operator manual](../../warlock-operations/MANUAL.md) · [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)

This reference describes the 0.8 source build and toolset 0.3.0. The [0.7.3 bundle](https://github.com/Lokee86/warlock-toolchain/releases/tag/v0.7.3) uses toolset 0.1.0 and separate Lexicon and Arcana commands. Use its [tagged documentation](https://github.com/Lokee86/warlock-toolchain/tree/v0.7.3) and the connected server's live schemas for that bundle.

The default build has 66 tools. Enabling the [optional Cerberus integration](cerberus.md) adds one tool, `warlock_cerberus_apply`. It requires a host-enforced sandbox, the `--cerberus-inherit-sandbox` startup flag and approval for each call. The release server does not accept that flag.

## What you authorize

**Choose a checkout you trust and are willing to share with the agent.** Starting the server does not index the checkout or start a watcher. It does make reads available immediately. Your client may pass tool results to a remote model or retain them in its history.

| Action through Warlock MCP | When it can happen | Consequence |
| --- | --- | --- |
| Check status, search docs or read file lines | Without a Warlock prompt, even before indexing | The client can receive paths and file contents. `warlock_archivist_get` can read text outside Markdown files. Index exclusions such as `.lexiconignore` and `.docignore` do not prevent direct reads. |
| Find definitions, callers and downstream dependencies | Without a Warlock prompt once indexed | The agent gets names, locations and relationships from a saved snapshot. Unscanned edits can be missing. |
| Initialize, scan or rebuild | After approval | Arcana runs selected helpers and writes one analysis under `.warlock/arcana/v2/`. Scans can execute approved consumer commands. |
| Save, edit or clean up | After approval | Exports and saved reports go to the data directory. Other operations can write policy or baseline files, move or edit Markdown, rewrite links, clear a review queue or prune old snapshots. |
| Run Clippy, manage registered programs or start a watcher | After approval | Clippy can fetch dependencies and execute build scripts. A watcher can keep rescanning and running approved programs until stopped or disconnected. |
| Build or search an optional embedding index | After approval with an endpoint configured | Vector indexing sends text derived from the code graph to the configured service. Semantic search sends the query. Ordinary caller and dependency lookups need no embedding service. |

A [CLI skill](installation.md#agent-integration) gives instructions to an agent that can already run commands. Its shell, file and Git tools follow the permissions you set in the client.

## Try it on one checkout

Extract a [verified release bundle](installation.md#combined-bundle) and keep `bin/` and `adapters/` together. For this example, use a disposable clone of Warlock without credentials or private files. From the clone’s root, replace `/opt/warlock` with the absolute path to the extracted bundle.

```bash
/opt/warlock/bin/warlock-mcp init --repo . --client codex --bundle /opt/warlock
```

This prints client configuration. It does not connect the client or index the repository. Choose another [client format](#command-line) if needed. Check the command, repository and data paths, then add the printed configuration to your client and reconnect.

1. Ask the agent to call only `warlock_status`. Check `repo` and `adapters_present`. On a fresh checkout, both snapshot IDs in `state` are empty. You can stop here without creating an index.
2. To try the [README example](../../README.md#what-can-an-agent-do), ask for `warlock_arcana_init` with `{"languages":["rust"]}`. Review the checkout and effects before accepting. This indexes Rust and builds the graph. Omit the language filter for automatic detection in your own project.
3. Read `analysis.generation`, `analysis.snapshot_id` and `analysis.freshness` from `warlock_status`. Use `warlock_arcana_calls` with `{"selector":"respond"}` to inspect direct calls.
4. After edits, approve `warlock_arcana_scan` once and use the generation it returns. Lookups never start scans.

If your client cannot display approval forms, calls that require approval return `approval_required`. You can query an existing index or [prepare it yourself with the CLI](../../README.md#3-map-your-own-repository) before connecting. To end the trial, disconnect and remove the server entry from the client. Generated files and any `.gitignore` change remain in the checkout.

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

Run `warlock-mcp --help` for server options. Use `warlock-mcp init --help` or `warlock-mcp help doctor` for command examples. Help exits before opening a checkout or writing configuration.

`-v` or `--verbose` reports stages and elapsed time on stderr. `-vv` adds setup decisions and tool call timings without logging request arguments or results. `--quiet` hides progress and configuration hints while preserving results and errors. For example, `warlock-mcp doctor --repo . --json -vv` still emits a single JSON report on stdout. In server mode, stdout remains reserved for MCP.

`warlock-mcp doctor [--repo <path>] [--bundle <path>] [--json]` checks version parity for the bundled `arcana`, `pitlord`, `scribe` and `warlock-mcp`. The `warlock.doctor.v2` result includes `repo.analysis` for an explicitly selected checkout. A directory left by an older installation does not count as an initialized repository.

When you pass `--bundle`, all four commands must be in that bundle. Doctor ignores the optional source-built `warlock` CLI. Without it, doctor checks the server and resolves companion commands beside it or on `PATH`. Doctor also probes the optional `go`, `dotnet`, and `node` helper runtimes used by external adapters. Missing runtimes are advisories with degradation hints, not failures. With `--repo`, it reports `.warlock/` component state and next steps. `--json` emits `warlock.doctor.v2`. Exit `0` when all expected binary versions match, `1` on missing binaries, mismatches, or a bad `--repo`, `2` on bad flags.

`warlock-mcp init --repo <path> [--client <name>] [--data-dir <path>] [--bundle <path>] [--command <path>] [--server-name <name>] [--write <path>] [--force] [--json]` renders a ready-to-paste client configuration. `--client` accepts `claude-code`, `cursor`, `codex`, `devin`, `hermes`, or `generic` (default). JSON clients emit `mcpServers` (`mcp_servers` for Hermes); `codex` emits TOML. `--data-dir` defaults to a per-checkout directory under the platform state directory, outside the repository. `--bundle` is inferred when the executable sits in a bundle `bin/`. `--write` creates parent directories and refuses to overwrite without `--force`. `--json` emits `warlock.mcp-init.v1` including the rendered text and a per-client target hint.

## Approvals and outputs

For [operations that need approval](#what-you-authorize), the server sends the client a form naming the operation, checkout, arguments and effects. Review each request. Even `warlock_archivist_sync` with `dry_run` asks for confirmation. Declining, timing out after 60 seconds or cancelling before dispatch leaves the operation unapplied. [Form elicitation](https://modelcontextprotocol.io/specification/2025-11-25/client/elicitation)

Tool results carry structured JSON and an equivalent text block. When an operation returns a list, read it from `result` in the response object. For example, `warlock_archivist_search` returns `{"result":[]}` for no hits. A Pitlord evaluation can return `passed: false` with findings. Execution failures carry `isError: true` and a stable error code. For large results, use paging or a saved report. Artifact handles resolve under the selected data directory.

Cancellation before publication leaves the last complete generation available. After commit, check `analysis.generation` and any delivery or cleanup error. Consumer failure does not roll back the index or graph.

If cancellation interrupts `warlock_arcana_set_languages` after the selection is saved, approve `warlock_arcana_scan` to publish it. Refresh a client’s cached catalog and tool allowlist when upgrading to toolset `0.3.0`.

## Code map

| Boundary | Implementation | Verification |
| --- | --- | --- |
| MCP lifecycle, discovery, and consent | [Stdio server](../../warlock-mcp/src/main.rs) | [Wire fixture](../../warlock-mcp/tests/stdio.rs) |
| Toolchain diagnostics and client config rendering | [doctor](../../warlock-mcp/src/doctor.rs), [init](../../warlock-mcp/src/init.rs) | [Subcommand fixture](../../warlock-mcp/tests/cli_subcommands.rs) |
| Shared schemas, snapshots, and execution | [Operations library](../../warlock-operations/src/lib.rs) | [Native workflow fixture](../../warlock-operations/tests/workflow.rs) |
| File reads and approval decisions | [Archivist operations](../../warlock-operations/src/archivist.rs), [line reader](../../archivist/archivist-search/src/get.rs), [operation catalog](../../warlock-operations/src/catalog.json), [checkout and approval checks](../../warlock-operations/src/workspace.rs) | [Archivist tests](../../archivist/archivist-search/tests/search_tests.rs), [MCP parity tests](../../warlock-mcp/tests/parity/mod.rs) |

## Related docs

- [Warlock manual](../../warlock-operations/MANUAL.md)
- [Install a bundle](installation.md)
- [Release workflow](../development/release-workflow.md)

## Notes

Native and stdio hosts share the tool catalog and generated repository state. The server treats stdout as the protocol stream. Startup and diagnostics go to stderr.
