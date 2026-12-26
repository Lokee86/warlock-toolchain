# Warlock Toolchain

[![Release](https://img.shields.io/github/v/release/Lokee86/warlock-toolchain?style=flat-square)](https://github.com/Lokee86/warlock-toolchain/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Lokee86/warlock-toolchain/ci.yml?style=flat-square&label=CI)](https://github.com/Lokee86/warlock-toolchain/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square)](LICENSE.md)
[![Rust](https://img.shields.io/badge/rust-workspace-orange?style=flat-square)](Cargo.toml)

**Deterministic code intelligence, call graphs, and architecture linting for large repositories and coding agents.**

Stop grepping blind and burning context windows rediscovering how a codebase fits together. Warlock Toolchain compiles your repository once into immutable, content-addressed semantic facts and packed binary call graphs — then answers symbol, caller, blast-radius, architectural health, and documentation questions in milliseconds to seconds, locally, with zero cloud services or LLM calls.

<p align="center">
  <img src="docs/assets/warlock-demo.gif" alt="Warlock Toolchain terminal demo showing lexicon init, arcana sync, lexicon calls, pitlord scan, and scribe check" width="820" />
</p>

Warlock ships five standalone Rust CLIs and a local MCP server under Apache 2.0:

| Tool | What it does |
| --- | --- |
| **`warlock`** | Unified front-door CLI: `warlock init` (Lexicon init + scan + Arcana sync, or `--mcp <client>` for MCP config), `warlock sync`, `warlock status` (`warlock.status.v1`), `warlock doctor`, `warlock review` (`warlock.review.v1`), `warlock watch`, `warlock find`/`impact`/`query`, and `lexicon`/`arcana`/`pitlord`/`scribe`/`mcp` pass-throughs. `warlock ui` launches the optional [native GUI](docs/reference/warlock-manual.md#optional-native-gui-warlock-ui) when installed. Explore architecture regions, inspect Pitlord findings and preview the effects of function changes on one zoomable 3D map. |
| **`lexicon`** | Polyglot static analyzer across **14 languages** + cross-stack HTTP/message/config linker. Publishes content-addressed facts into `.warlock/lexicon/` and serves instant `find`, `show`, `refs`, `calls`, and symbol-grouped `grep` lookups with automatic incremental refresh. |
| **`arcana`** | Packed binary repository graph engine (`graph.arcana` + `repository.arcana`). Answers multi-hop traversal, transitive impact, shortest call paths, architecture communities, unresolved references, and serves coding agents over `arcana.query.v1` JSONL. |
| **`pitlord`** | Structural & semantic architecture linter. Diagnoses dependency knots (SCCs), hub bottlenecks, blast radius, boundary bypasses, unstable dependency direction, [cyclomatic complexity](docs/development/architecture-verification.md#cyclomatic-complexity), swallowed errors, and unobserved outcomes — with CI policies, baselines, and universal ratcheting. |
| **`scribe`** | [Archivist](docs/reference/warlock-manual.md#archivist-scribe-documentation-governance-and-bm25-search) validates Markdown links and frontmatter, reconciles indexes and code maps, runs Okapi BM25 doc search, and performs link-aware moves with hash-guarded undo. |
| **`warlock-mcp`** | Approval-gated local stdio MCP server exposing **67 tools** and **6 built-in workflow skill guides** across all four engines. |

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

**Pre-built binaries (Windows and Linux x86-64, macOS Apple Silicon and Intel):**

```bash
# Linux / macOS — one command: download, verify SHA-256, install
curl -fsSL https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.sh | sh
```

```powershell
# Windows PowerShell
irm https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.ps1 | iex
```

Or download the latest release archive from [GitHub Releases](https://github.com/Lokee86/warlock-toolchain/releases/latest) (`warlock`, `lexicon`, `arcana`, `pitlord`, `scribe`, `warlock-mcp`, packaged language adapters, and `skills/lexicon-arcana/SKILL.md` included), verify `SHA256SUMS.txt`, and run `python install.py`. Homebrew (`packaging/homebrew/warlock-toolchain.rb`), Scoop (`packaging/scoop/warlock-toolchain.json`), and winget (`packaging/winget/Lokee86.WarlockToolchain.yaml`) manifests ship in every release's `warlock-packaging-<VERSION>.zip` asset.

**Or build from source** (single Rust Cargo workspace):

```bash
cargo build --release --locked --workspace
```

**Language toolchains.** Native Rust adapters (Rust, Python, Blood, C/C++, Java, Kotlin, Ruby, GDScript, LotusScript) require zero external runtimes. Go projects need `go` on `PATH` + the `go-semantic` helper; C# uses the packaged Roslyn helper; TypeScript/JavaScript/Svelte use Node.js 22. Run `lexicon doctor` to verify your environment. See the [installation guide](docs/reference/installation.md).

### 2. Index a repository once

```bash
# Extract semantic facts directly from your working tree (no repo mirroring)
lexicon init --repo /path/to/repo

# Build the packed Arcana graph and register automatic syncs on future scans
arcana sync --repo /path/to/repo --register --fail-on-warnings
arcana status --repo /path/to/repo
```

### 3. Ask real questions immediately

```bash
# Instant symbol, caller, and symbol-grouped grep lookups (auto-refreshes changed files)
lexicon find ScanEngine --repo /path/to/repo --kind type
lexicon refs ScanEngine --repo /path/to/repo
lexicon calls handle_request --repo /path/to/repo
lexicon grep "ScanRatchet" --repo /path/to/repo

# See the real architectural communities & coupling knots in seconds
pitlord inspect --repo /path/to/repo

# Run structural + semantic architecture diagnostics (add --json or --format sarif for CI)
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
| **Rust, Python, Blood** | Native Rust (in-process) | Full declarations, imports, `implements`/`overrides`, calls, dataflow, Pitlord AST complexity, and `semantic-facts-v1` (error handlers + fallible/async outcomes) |
| **Java, Kotlin, Ruby** | Native Rust (in-process) | Declarations, imports, inheritance, calls, dataflow, Pitlord AST complexity, and `semantic-facts-v1` (Java/Kotlin: error handlers + outcome obligations; Ruby: error-handling only) |
| **C/C++, GDScript, LotusScript** | Native Rust (in-process) | Declarations, imports/includes, inheritance, call resolution, conservative dataflow, Pitlord AST complexity (excluding LotusScript) |
| **Go** | Native Rust + `go-semantic` helper | Full `go/packages` + SSA/VTA type-checked resolution and `semantic-facts-v1` (error handlers + fallible outcomes) |
| **C#** | Native Rust + packaged Roslyn binary | Full Roslyn compiler symbol & call semantics and `semantic-facts-v1` (error handlers + async outcomes) |
| **TypeScript, JavaScript, Svelte** | Native Rust + Node/TS bridge | TypeScript compiler-backed symbols, imports, calls, and `semantic-facts-v1` |
| **Cross-stack (`interstack`)** | Native Rust (built-in) | Links HTTP routes ↔ clients, message queues, CLI/process spawns, and shared config keys across languages |
| **Generic fallback** | Native Rust | Conservative structural surface for other text/source files |

See the full [adapter capability matrix](docs/reference/warlock-manual.md#supported-languages-and-capability-matrix) in the Usage Manual.

---

## What Pitlord Catches

Plain `pitlord scan` runs 11 architecture and complexity analyzers. Pass `--analyzers architecture,semantic` to run all 13 graph/AST/semantic analyzers, or `--analyzers all` to also run Clippy on Rust workspaces.

- **Architecture, coupling & complexity:** dependency pressure, dependency knots (strongly connected component cycles), dependency depth, unstable dependency direction, hub bottlenecks, transitive impact blast radius, boundary cohesion, boundary bypasses, symbol & cross-file intermediary bypasses, and AST cyclomatic complexity.
- **Semantic safety:** swallowed errors (`try`/`except`/`catch` handlers that drop failures silently) and unobserved fallible/async outcomes (fail-closed per language capability).
- **CI enforcement & ratcheting:** define explicit architectural & complexity policies with `pitlord check` (plus one-way `--baseline ... --ratchet`), and ratchet legacy scan debt across all 13 detectors with `pitlord scan --ratchet`.

---

## Built for Coding Agents

Warlock Toolchain is designed to **augment** direct source reading and `ripgrep`, never replace them:

1. Use `lexicon find / show / refs / calls` to jump straight to semantic owners and callers (with automatic incremental refresh; pass `--no-refresh` to skip working-tree checks).
2. Use `arcana` (`arcana.query.v1` JSONL protocol or `warlock-mcp`) when you need multi-hop impact, shortest call chains, or architectural communities.
3. Use `pitlord inspect / scan` before refactoring to see load-bearing boundaries, coupling knots, and error-handling gaps.
4. Read the owning source files directly to verify and edit.

The release bundle ships [`skills/lexicon-arcana/SKILL.md`](skills/lexicon-arcana/SKILL.md), ready to drop into coding-agent skill directories.

Warlock v0.7.0 includes **67 MCP tools** and **six built-in skill guides**. [Warlock Usage Manual](docs/reference/warlock-manual.md) · [Configure Warlock MCP](docs/reference/warlock-mcp.md)

The [Hermes plugin](integrations/hermes/README.md) ships all six workflow skills (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, `archivist`).

---

## How It Fits Together

```text
your working tree (Git or non-Git)
   │
   ▼  lexicon init / scan            (racy-stat direct scan, zero repo duplication)
.warlock/lexicon/                    content-addressed binary v2 facts + snapshots
   │
   ▼  arcana sync --repo .           (incremental overlays or packed rebuild)
.warlock/arcana/                     binary graph.arcana + repository.arcana
   │
   ├─► lexicon find / refs / calls / grep   (instant semantic lookups)
   ├─► arcana status / query / protocol     (multi-hop graph, impact, paths, agent JSONL)
   ├─► pitlord inspect / scan / check       (architecture, CC, semantic safety, CI ratchets)
   ├─► scribe check / search / sync / mv    (docs, links, codemaps & BM25 in .warlock/archivist/)
   └─► warlock-mcp                          (67 approval-gated MCP tools + 6 workflow skills)
```

Each layer is **deterministic**, **immutable**, and **independently usable** — `lexicon`, `arcana`, `pitlord`, and `scribe` all work standalone or together. Generated state defaults to hidden `.warlock/`, is added to `.gitignore` automatically on write, and all tools permanently ignore VCS, editor, compiler-cache (`.blood/`, `target/`), and AI-agent metadata folders. Commit `.lexiconignore` or `.docignore` for shared repo-specific exclusions.

---

## Development

[See Warlock review its own changes](docs/development/warlock-self-review.md). Reproduce the exact analysis and Pitlord ratchet report that CI runs on pull requests:

```bash
# Build all workspace crates
cargo build --release --locked --workspace

# Run the full Rust workspace test suite
cargo test --workspace --all-targets --locked

# Run combined build, test, and packaging workflow
python scripts/workflow.py test
```

---

## Documentation & Stability

- **Product manual & setup:** [Warlock Toolchain Usage Manual](docs/reference/warlock-manual.md) · [Installation](docs/reference/installation.md) · [Configure Warlock MCP](docs/reference/warlock-mcp.md) · [Stability & Compatibility Policy](STABILITY.md) · [Road to v1.0.0](docs/planning/v1-roadmap.md)
- **Component references:** [Lexicon Reference](docs/reference/lexicon.md) · [Arcana Reference](docs/reference/arcana.md) · [Lexicon How-To](lexicon/docs/HOWTO.md) · [Arcana How-To](arcana/docs/HOWTO.md) · [Archivist Docs](archivist/docs/README.md)
- **Architecture & governance:** [Documentation Index](docs/INDEX.md) · [Component Architecture](docs/architecture/components.md) · [Analysis Stack](docs/architecture/analysis-stack.md) · [Architecture Decisions](docs/decisions/INDEX.md)

## License

Licensed under the [Apache License, Version 2.0](LICENSE.md). See [LICENSING.md](LICENSING.md) and [CONTRIBUTING.md](CONTRIBUTING.md).
