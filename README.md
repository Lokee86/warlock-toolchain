# Warlock Toolchain

[![Release](https://img.shields.io/github/v/release/Lokee86/warlock-toolchain?style=flat-square)](https://github.com/Lokee86/warlock-toolchain/releases/latest)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square)](LICENSE.md)
[![Rust](https://img.shields.io/badge/rust-workspace-orange?style=flat-square)](Cargo.toml)

**Deterministic code intelligence, call graphs, and architecture linting for large repositories and coding agents.**

Stop grepping blind and burning context windows rediscovering how a codebase fits together. Warlock Toolchain compiles your repository once into immutable, content-addressed semantic facts and binary call graphs — then answers symbol, caller, blast-radius, and architectural health questions in milliseconds to seconds, locally, with zero cloud services or LLM calls.

Warlock includes four standalone Rust CLIs and a local MCP server under Apache 2.0.

| Tool | What it does |
| --- | --- |
| **`lexicon`** | Polyglot static analyzer across **13+ languages** + cross-stack HTTP/message/config linker. Publishes content-addressed facts into `.warlock/lexicon/` by default and serves instant `find`, `show`, `refs`, and `calls` lookups with automatic incremental refresh. |
| **`arcana`** | Packed binary repository graph engine (`graph.arcana` + `repository.arcana`). Answers multi-hop traversal, transitive impact, shortest call paths, architecture communities, unresolved references, and serves coding agents over `arcana.query.v1` JSONL. |
| **`pitlord`** | Structural & semantic architecture linter. Diagnoses dependency knots (SCCs), hub bottlenecks, blast radius, boundary bypasses, unstable dependency direction, swallowed errors, and unobserved async outcomes — with CI policy rules and baselines. Checks [cyclomatic complexity](docs/development/architecture-verification.md#cyclomatic-complexity) against configurable limits. |
| **`scribe`** | [Archivist](docs/reference/warlock-manual.md) checks Markdown links and frontmatter, maintains indexes and code maps, searches documents and can undo managed edits. |
| **`warlock-mcp`** | Exposes 67 tools over stdio, including nine Archivist operations. |

---

## Why it matters (measured, not hand-waved)

### Real-repo scale (`hermes-agent`: 13,585 Python files · 1.50M nodes · 3.33M edges · 6.77M facts)

| Operation | Measured wall time |
| --- | ---: |
| Cold full semantic index (`lexicon init`) | **114 s** *(mirror-free, zero repo copy)* |
| Incremental no-op check (`lexicon scan`) | **0.43 s** |
| Architecture community map (`pitlord inspect`) | **2.4 s** |
| Full 12-analyzer architecture + semantic audit (`pitlord scan`) | **11.8 s** |

### Coding-agent impact (Detekt investigation benchmark)

On a frozen real-world investigation, giving a coding agent Lexicon + Arcana alongside standard file/grep tools cut:

- **−36% wall time** (`470.2 s` → `300.6 s`)
- **−42% fresh input tokens** (`195k` → `113k`)
- **−23% total input tokens** (`1.906M` → `1.472M`)
- **−24% agent turns** (`25` → `19`)

while preserving full answer quality and source grounding. *(Task-specific benchmark — see [Agent benchmark findings](docs/development/agent-benchmark-findings.md).)*

---

## 60-Second Quick Start

### 1. Install

**Pre-built binaries (Windows and Linux x86-64, macOS Apple Silicon and Intel):** download the latest bundle from [GitHub Releases](https://github.com/Lokee86/warlock-toolchain/releases/latest) (`lexicon`, `arcana`, `pitlord`, `scribe`, `warlock-mcp`, packaged language adapters, and the agent `SKILL.md` included).

**Or build from source** (single Rust Cargo workspace):

```bash
cargo build --release --locked --workspace
```

**External language toolchains:** native Rust adapters (Rust, Python, C/C++, Java, Kotlin, Ruby, GDScript, LotusScript) require no external runtime. Repositories containing **Go** (including this repo), **C#**, or **TypeScript/JavaScript/Svelte** require `go`, the packaged Roslyn/.NET helper, or Node.js respectively. `lexicon init` publishes all detected languages atomically: if a required helper/toolchain is missing for any detected language (for example, no `go` on `PATH` when `.go` files are present), `lexicon init` fails the scan instead of publishing a partial snapshot for the other languages. Run `lexicon doctor` to verify runtime helpers, and see the [installation guide](docs/reference/installation.md) for setup details.

### 2. Index a repository once

```bash
# Extract semantic facts directly from your working tree (no repo mirroring)
lexicon init --repo /path/to/repo

# Compile the binary call/dependency graph into .warlock/arcana/ and auto-sync after future scans
arcana sync --repo /path/to/repo --register
```

### 3. Ask real questions immediately

```bash
# Instant symbol, caller, and symbol-grouped grep lookups (auto-refreshes changed files on read)
lexicon find ScanEngine --repo /path/to/repo --kind type
lexicon refs ScanEngine --repo /path/to/repo
lexicon calls handle_request --repo /path/to/repo
lexicon grep "ScanRatchet" --repo /path/to/repo

# See the real architectural communities & coupling knots in seconds
pitlord inspect --repo /path/to/repo

# Run structural + semantic architecture diagnostics (plain `pitlord scan` defaults to `architecture` only)
pitlord scan --repo /path/to/repo --analyzers architecture,semantic

# Check docs, search with BM25, and preview index/link reconciliation
scribe check --repo /path/to/repo
scribe search "installation" --repo /path/to/repo
scribe sync --repo /path/to/repo --dry-run
```

---

## Supported Languages

| Surface | Engine | Semantics |
| --- | --- | --- |
| **Rust, Python, C/C++, Java, Kotlin, Ruby, GDScript, LotusScript** | Native Rust (in-process) | Declarations, imports/includes, inheritance, call resolution, dataflow, error handling, async outcomes |
| **Go** | Native Rust + `go-semantic` helper | Full `go/packages` + SSA type-checked resolution |
| **C#** | Native Rust + packaged Roslyn binary | Full Roslyn compiler symbol & call semantics |
| **TypeScript, JavaScript, Svelte** | Native Rust + Node/TS bridge | TypeScript compiler-backed symbols, imports & calls |
| **Cross-stack (`interstack`)** | Native Rust (built-in) | Links HTTP routes ↔ clients, message queues, CLI/process spawns, and shared config keys across languages |
| **Generic fallback** | Native Rust | Conservative structural surface for other text/source files |

---

## What Pitlord Catches

Pitlord ships **13 parallel deterministic analyzers** over your Arcana graph — no config required. Plain `pitlord scan` defaults to `--analyzers architecture` (11 structural and complexity analyzers); pass `--analyzers all` or `--analyzers architecture,semantic` to include semantic safety checks:

- **Architecture, coupling & complexity:** dependency pressure, dependency knots (strongly connected component cycles), dependency depth, unstable dependency direction, hub bottlenecks, transitive impact blast radius, boundary cohesion, boundary bypasses, symbol & cross-file intermediary bypasses, and cyclomatic complexity.
- **Semantic safety:** swallowed errors (`try`/`except` or error handlers that drop failures silently) and unobserved async/fallible outcomes.
- **CI enforcement & ratcheting:** define explicit architectural & complexity rules with `pitlord check` (plus one-way `--baseline ... --ratchet`), and ratchet legacy scan debt across all 13 detectors with `pitlord scan --ratchet` (including complete directed cyclic-edge set comparison for `dependency-knots`).

---

## Built for Coding Agents

Warlock Toolchain is designed to **augment** direct source reading and `ripgrep`, never replace them:

1. Use `lexicon find / show / refs / calls` to jump straight to semantic owners and callers (with automatic incremental refresh; pass `--no-refresh` to skip working-tree checks).
2. Use `arcana` (`arcana.query.v1` JSONL protocol or `arcana query`) when you need multi-hop impact, shortest call chains, or architectural communities.
3. Use `pitlord inspect / scan` before refactoring to see where the actual load-bearing boundaries and dependency knots sit.
4. Read the owning source files directly to verify and edit.

The release bundle ships [`skills/lexicon-arcana/SKILL.md`](skills/lexicon-arcana/SKILL.md), ready to drop into coding-agent skill directories.

Warlock v0.5.3 includes **67 MCP tools** and **six built-in skill guides**. [Warlock Usage Manual](docs/reference/warlock-manual.md) · [Configure Warlock MCP](docs/reference/warlock-mcp.md)

The [Hermes plugin](integrations/hermes/README.md) ships all six workflow skills (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, `archivist`).

---

## How It Fits Together

```text
your working tree (Git or non-Git)
   │
   ▼  lexicon init / scan            (racy-stat direct scan, zero repo duplication)
.warlock/lexicon/                    content-addressed binary v2 facts + snapshots
   │
   ▼  arcana sync                    (incremental overlays or packed rebuild)
.warlock/arcana/                     binary graph.arcana + repository.arcana
   │
   ├─► lexicon find / refs / calls / grep   (instant semantic lookups)
   ├─► arcana query / protocol              (multi-hop graph, impact, paths, agent JSONL)
   ├─► pitlord inspect / scan / check       (architecture, CC, CI policy & ratchets)
   ├─► scribe check / search / sync / mv    (docs, links, codemaps & BM25 in .warlock/archivist/)
   └─► warlock-mcp                          (67 approval-gated MCP tools + 6 workflow skills)
```

Each layer is **deterministic**, **immutable**, and **independently usable** — `lexicon`, `arcana`, `pitlord`, and `scribe` all work standalone or together. Generated state defaults to hidden `.warlock/` (with standalone `.lexicon/`, `.arcana/`, `.archivist/` fallbacks), is added to `.gitignore` automatically on write, and all tools ignore common VCS, editor, and AI-agent metadata folders automatically. Commit `.lexiconignore` or `.docignore` when sharing repo-specific exclusions.

---

## Development

```bash
# Build all workspace crates (lexicon, lexicon-cli, arcana, pitlord-*, archivist-*, warlock-*)
cargo build --release --locked --workspace

# Run the full Rust workspace test suite
cargo test --workspace --all-targets --locked

# Run combined build, test, and packaging workflow
python scripts/workflow.py test
```

---

## Documentation

- **Getting started:** [Installation](docs/reference/installation.md) · [Lexicon Reference](docs/reference/lexicon.md) · [Arcana Reference](docs/reference/arcana.md) · [Lexicon How-To](lexicon/docs/HOWTO.md) · [Arcana How-To](arcana/docs/HOWTO.md)
- **Component docs:** [Lexicon Docs](lexicon/docs/README.md) · [Lexicon Spec Contracts](lexicon/spec/README.md) · [Arcana Docs](arcana/docs/README.md) · [Lexicon → Arcana Contract](arcana/docs/LEXICON_CONTRACT.md)
- **Architecture & governance:** [Documentation Index](docs/INDEX.md) · [Component Architecture](docs/architecture/components.md) · [Analysis Stack](docs/architecture/analysis-stack.md) · [Architecture Decisions](docs/decisions/INDEX.md)

## License

Licensed under the [Apache License, Version 2.0](LICENSE.md). See [LICENSING.md](LICENSING.md) and [CONTRIBUTING.md](CONTRIBUTING.md).
