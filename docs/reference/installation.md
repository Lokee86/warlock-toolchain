# Installation

Parent index: [Reference](INDEX.md)

## Purpose

Define installation and source-build behavior for the active Lexicon + Arcana product family.

## Overview

Both **Lexicon** (`lexicon-cli` + `lexicon`) and **Arcana** (`arcana`) build and run as native Rust binaries from a single Cargo toolchain, covering every supported language (with packaged external runtimes for `go-semantic`, Roslyn `csharp`, and `typescript`). Grimoire itself is retired and is not required at runtime.

## Prerequisites

Building Lexicon and Arcana from source requires Rust 1.90 or newer (plus any language-native runtimes needed to build external frontend helpers: Go 1.26 for `lexicon-go-semantic`, .NET 8 SDK for self-contained `lexicon-csharp`, and Node.js 22 for the TypeScript adapter).

## Recommended installation

From a checkout, build the packaged runtimes and install from the repository root. Each build replaces `build/`. Keep all installation destinations outside that directory.

```bash
python scripts/workflow.py build
python scripts/install.py
```

The installer reads `build/bin` and `build/adapters`. Without `build/bin`, it looks for Cargo binaries in `target/release`. Lexicon requires the packaged Go and C# helpers, Python adapter directory, compiled TypeScript entrypoint and TypeScript runtime dependency. A Cargo build alone does not package them.

Executables default to `%LOCALAPPDATA%\warlock\bin` on Windows (falling back to `~/AppData/Local/warlock/bin`) and `~/.local/bin` on macOS and Linux. Add that directory to `PATH` or pass `--bin-dir`.

Lexicon adapters default to the `adapters` child of the binary directory. For a separate tree, pass `--adapters-dir /path/to/adapters`. For CLI-managed repositories, use the resolved absolute path printed by the installer with `lexicon init --repo /path/to/repository --adapters /path/to/adapters` or set `LEXICON_ADAPTERS` before initialization. Scans and watchers use the saved path.

The installer rejects linked commands and overlapping adapter paths before copying. It reuses identical adapters with executable helpers and preserves other nonempty directories. Installing both Lexicon and Arcana also installs their skill unless you pass `--skip-skills`.

The installer takes a lock beside each destination before staging commands, skills and any new adapters. Overlapping installs fail immediately. After an interrupted install, confirm no installer is still running before removing a leftover `.<name>.warlock-install.lock` directory. It publishes adapters last. If a replacement fails, it restores earlier files and removes newly installed ones. If restoration itself fails, check the reported recovery paths before retrying. Keep a separate backup for power loss or process termination.

For native-only analysis, `cargo build --release --locked -p lexicon-cli -p arcana -p pitlord-cli` produces executables in `target/release/`. Select a trusted runtime tree at initialization before analyzing languages with external helpers.

### Upgrade an existing installation

Stop watchers, record the current executable and adapter paths, and back up both state directories, including Lexicon's `config.json`. Keep the previous release for rollback.

#### CLI-managed repositories

Stage the new release in a **fresh binary directory** with its own adapters. Use `--bin-dir /path/to/new/bin --skip-skills` for the trial. If using `--adapters-dir`, also choose a fresh adapter directory.

In a separate test shell, unset `LEXICON_STATE_DIR` and `ARCANA_STATE_DIR`. Put the staged binary directory first on `PATH` and verify the executable versions. Run `lexicon init --repo /path/to/trial --adapters /path/to/new/bin/adapters` on a disposable checkout using the actual adapter path printed by the installer. Check the saved `adapter_root` and verify synchronization there. Close the trial shell.

Return to the production shell, confirm the original state overrides and switch to the staged commands. In each target checkout, run `lexicon init --repo . --adapters /path/to/new/bin/adapters` with the actual adapter path. Review the saved consumers and run `arcana sync --register` with the matching CLI. Change a source file and run `lexicon scan --repo .`. Check scan warnings, both stores and each custom consumer before restarting watchers. Install the matching skill if needed.

#### Gateway-managed repositories

Select the newly approved [combined bundle](warlock-mcp.md) in the operator profile. Reopen the gateway using the matching executable and extracted bundle. Run `warlock_lexicon_init` to save the bundle's adapter path, then `warlock_arcana_sync` with `{"register_consumer": true}`. Change a source file and run `warlock_lexicon_scan` through the gateway. Verify both `CURRENT` files advance to the same identity. Check the response for `warnings` and `sync_error` and verify each approved custom consumer before restarting watchers. Keep scans and registration inside the gateway so its consumer approval rules apply.

#### Rollback

A failed initialization can already have saved new settings. To roll back, stop writers, restore the earlier binaries, adapters, configuration and stores together, then follow the [layout and registration rollback steps](state-and-migration.md#moving-an-existing-repository) for your CLI or gateway.

## Combined bundle

The shared `scripts/workflow.py` build and release path packages Lexicon, Arcana, Pitlord, Archivist (`scribe`) and Warlock MCP with the adapters and production skill. [Warlock MCP setup](warlock-mcp.md)

[GitHub Releases](https://github.com/Lokee86/warlock-toolchain/releases/latest) provides macOS bundles for Apple Silicon (`darwin-aarch64`) and Intel (`darwin-x86_64`), plus Windows and Linux x86-64 bundles.

From an extracted combined bundle, run `python install.py` in the bundle directory. The same destination and component options apply.

## Component selection

Use `--component` to install individual tools. From a checkout, run the packaged build first. Inside an extracted bundle use `python install.py` with the same options.

```bash
python scripts/install.py --bin-dir /path/on/your/PATH --component lexicon
python scripts/install.py --bin-dir /path/on/your/PATH --component arcana
python scripts/install.py --bin-dir /path/on/your/PATH --component scribe
```

`grimoire` is not a valid component and no Grimoire runtime is installed.

## Verify the installation

Run:

```bash
lexicon version
arcana --version
pitlord version
scribe --version
warlock-mcp --version
```

## Expected result

A complete installation reports the requested version for all five executables, exposes Lexicon runtime adapters when Lexicon is installed, and can produce a Lexicon snapshot that Arcana accepts for synchronization and bounded graph queries.

For gateway-managed checkouts, use the [approved bundle procedure](#gateway-managed-repositories) above.

The following commands apply to CLI-managed checkouts. If you installed a separate tree, include `--adapters /path/to/adapters` on the following `lexicon init` command or set `LEXICON_ADAPTERS` to that absolute path first. Omitting both can select a different tree and save it in the repository configuration. Check the saved `adapter_root` before running `arcana sync`.

```bash
cd /path/to/repository
lexicon init --repo .
arcana sync --register
```

By default, state is stored under the hidden `.warlock/` directory (`<repo>/.warlock/lexicon` and `<repo>/.warlock/arcana`), with automatic fallback to existing legacy `.lexicon/` and `.arcana/` directories. See [state layout and migration](state-and-migration.md) for overrides and moving existing stores.

For later changes in CLI-managed repositories, run the normal Lexicon scan.

```bash
lexicon scan
```

Arcana can also be synchronized explicitly when needed.

## Source build

Lexicon and Arcana:

```bash
cargo build --release --locked --manifest-path lexicon-cli/Cargo.toml
cargo build --release --locked --manifest-path arcana/Cargo.toml
cargo test --all-targets --locked --manifest-path lexicon/Cargo.toml
cargo test --all-targets --locked --manifest-path lexicon-cli/Cargo.toml
cargo test --all-targets --locked --manifest-path arcana/Cargo.toml
```

Or via the combined workflow:

```bash
python scripts/workflow.py build --version 0.5.4-dev
```

## Agent integration

The retired Grimoire MCP/skill surface is not installed. Agents and higher-level consumers should combine:

- direct source/Git/file tools for exact implementation evidence;
- Lexicon semantic facts/snapshots when language-semantic ownership is useful;
- Arcana protocol queries for bounded graph questions.

The production skill is `skills/lexicon-arcana/SKILL.md`. It discovers repository-owned Lexicon and Arcana state through the public component commands, uses Lexicon for semantic facts and Arcana for bounded graph questions, and keeps direct source inspection authoritative. The separate skill under `evaluation/skills/` remains a frozen benchmark condition and may use benchmark-only environment variables; it is not installed.

## Optional Arcana semantic vectors

Arcana can explicitly build its optional semantic graph index against a compatible OpenAI-style embedding endpoint. The embedding runtime is external to Arcana; the active release does not include Lodestone or the retired Grimoire model runtime.

See [Arcana vector index](../../arcana/docs/vector-index.md).

## Failure and recovery

### Command not found

Confirm the selected binary directory is on the current shell's `PATH`.

### Lexicon cannot find an adapter

Install Lexicon from the combined bundle or ensure the adapter tree remains beside the installed Lexicon command in the expected layout.

### Arcana synchronization fails

Check that the Lexicon repository state is a current, valid published snapshot. Arcana records and validates the exact Lexicon snapshot it consumes.

### Agent expects `grimoire` or `grimoire_discover`

That integration is retired. Remove the old MCP/skill configuration and use direct Lexicon/Arcana plus normal repository tools. Historical Grimoire benchmark configurations remain available only as historical evidence.

## Related docs

- [Release workflow](../development/release-workflow.md)
- [Lexicon documentation](../../lexicon/docs/README.md)
- [Arcana documentation](../../arcana/docs/README.md)
- [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md)

## Notes

The combined bundle is an installation convenience only. Lexicon and Arcana remain independently installable products and no umbrella Grimoire process is installed.
