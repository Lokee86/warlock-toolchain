# Installation

Parent index: [Reference](INDEX.md)

## Purpose

Define installation and source-build behavior for the active Lexicon + Arcana product family.

## Overview

Both **Lexicon** (`lexicon-cli` + `lexicon`) and **Arcana** (`arcana`) build and run as native Rust binaries from a single Cargo toolchain, covering every supported language (with packaged external runtimes for `go-semantic`, Roslyn `csharp`, and `typescript`). Grimoire itself is retired and is not required at runtime.

## Prerequisites

Building Lexicon and Arcana from source requires Rust 1.90 or newer (plus any language-native runtimes needed to build external frontend helpers: Go 1.26 for `lexicon-go-semantic`, .NET 8 SDK for self-contained `lexicon-csharp`, and Node.js 22 for the TypeScript adapter).

## Recommended installation

Build all executables from the workspace root:

```bash
cargo build --release --locked -p lexicon-cli -p arcana -p pitlord-cli
```

Place `target/release/lexicon`, `target/release/arcana`, and `target/release/pitlord` on `PATH` or invoke them by explicit path. Built-in Rust adapters work without an external adapter directory; external adapters (`go-semantic`, Roslyn `csharp`, `typescript`) are discovered automatically from adjacent install paths, the workspace `lexicon/adapters` directory, `%LOCALAPPDATA%\warlock\adapters` / `~/.local/share/warlock/adapters`, `--adapters`, or `LEXICON_ADAPTERS`. See [State Layout and Migration Policy](state-and-migration.md).

## Combined bundle

The shared `scripts/workflow.py` build and release path packages Lexicon, Arcana, Pitlord, and the Warlock MCP executable with the adapters and production skill. [Warlock MCP setup](warlock-mcp.md)

[GitHub Releases](https://github.com/Lokee86/warlock-toolchain/releases/latest) provides macOS bundles for Apple Silicon (`darwin-aarch64`) and Intel (`darwin-x86_64`), plus Windows and Linux x86-64 bundles.

## Component selection

Lexicon and Arcana may be built and installed independently:

```bash
python scripts/install.py --bin-dir /path/on/your/PATH --component lexicon
python scripts/install.py --bin-dir /path/on/your/PATH --component arcana
```

`grimoire` is not a valid component and no Grimoire runtime is installed.

## Verify the installation

Run:

```bash
lexicon version
arcana --version
```

## Expected result

A successful installation reports the requested Lexicon and Arcana versions, exposes Lexicon runtime adapters when Lexicon is installed, and can produce a Lexicon snapshot that Arcana accepts for synchronization and bounded graph queries.

Then verify the deterministic repository-analysis path against a repository:

```bash
lexicon init --repo /path/to/repository
arcana sync --register
```

By default, state is stored under the hidden `.warlock/` directory (`<repo>/.warlock/lexicon` and `<repo>/.warlock/arcana`), with automatic fallback to existing legacy `.lexicon/` and `.arcana/` directories. Single-tool users can override locations with `LEXICON_STATE_DIR`, `ARCANA_STATE_DIR`, or `--state`.

Later repository changes use the normal Lexicon lifecycle:

```bash
lexicon scan --repo /path/to/repository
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
python scripts/workflow.py build --version 0.2.0-dev
```

## Agent integration

The retired Grimoire MCP/skill surface is not installed. Agents and higher-level consumers should combine:

- direct source/Git/file tools for exact implementation evidence;
- Lexicon semantic facts/snapshots when language-semantic ownership is useful;
- Arcana protocol queries for bounded graph questions.

The production skill is `skills/lexicon-arcana/SKILL.md`. It discovers normal repository-owned `.lexicon/` and `.arcana/` state through the public component commands, uses Lexicon for semantic facts and Arcana for bounded graph questions, and keeps direct source inspection authoritative. The separate skill under `evaluation/skills/` remains a frozen benchmark condition and may use benchmark-only environment variables; it is not installed.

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
