# Warlock Toolchain

[![Release](https://img.shields.io/github/v/release/Lokee86/warlock-toolchain?style=flat-square)](https://github.com/Lokee86/warlock-toolchain/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Lokee86/warlock-toolchain/ci.yml?style=flat-square&label=CI)](https://github.com/Lokee86/warlock-toolchain/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square)](LICENSE.md)
[![Rust](https://img.shields.io/badge/rust-workspace-orange?style=flat-square)](Cargo.toml)

**ripgrep tells you where a name appears. Warlock shows you what it refers to and what might break if you change it.**

Warlock is a collection of local code analysis tools written in Rust. They're separate programs built in this repository and [installed together](#tools).

**Lexicon** finds definitions and callers. **Arcana** traces dependencies. **Pitlord** checks your architecture. **Archivist** (`scribe`) checks your docs. Explore the graph in the optional desktop app or connect a coding agent through the bundled `warlock-mcp` server. Analysis runs offline without a language model.

**[Watch the 28-second demo (MP4)](docs/assets/warlock-map.mp4)** · [Quick start](#60-second-quick-start) · [Run the GUI](docs/reference/warlock-manual.md#optional-native-gui-warlock-ui) · [Connect an agent](#built-for-coding-agents)

[![Warlock’s Architecture view shows 38 code regions in a graph of 124,189 nodes, with arrows for dependencies and diamonds for Pitlord findings.](docs/assets/warlock-architecture.jpg)](docs/assets/warlock-architecture.jpg)

Drag to orbit the map. [A quarter turn](docs/assets/warlock-side.jpg) separates overlapping regions. Follow the arrows to trace dependencies and look for diamonds marking Pitlord findings. [What do the numbers mean?](docs/reference/gui-counts.md) · [Desktop controls and shortcuts](docs/reference/desktop-controls.md) · [See the same map in Moonlit Tide and Parchment](docs/assets/INDEX.md#switch-themes).

## What would a change to `create_path` affect?

In [this Reliquary snapshot](https://github.com/Lokee86/Reliquary/tree/33994fc21bf707cf3c8bb90663a1c8273f0d82ad), `rg -w create_path` matches **186 lines in 69 files**. After indexing, `lexicon find create_path` identifies **two methods**, `PhyWriter::create_path` and `RelWriter::create_path`. What if we change only the second one?

In the map, [search for `rel_writer.rs`](docs/assets/warlock-search.jpg), choose **Next** and pick [`create_path` at line 86](https://github.com/Lokee86/Reliquary/blob/33994fc21bf707cf3c8bb90663a1c8273f0d82ad/crates/reliquary-owner-session/src/session/rel_writer.rs#L86). Choose **Model change** and try each checkbox on its own.

| Change the number of parameters | Change the number of return values |
| :--- | :--- |
| [![Seven regions with the target in gold and direct dependents in pink.](docs/assets/warlock-parameters.jpg)](docs/assets/warlock-parameters.jpg) | [![Six regions with a single direct caller and downstream dependents in green.](docs/assets/warlock-returns.jpg)](docs/assets/warlock-returns.jpg) |
| **352** symbols across **7** regions · 107 direct, 245 downstream | **150** symbols across **6** regions · 1 direct, 149 downstream |

Why the difference? The first check includes calls and signature references. The second looks for code that unpacks, indexes or forwards the result. Here, [`create_current_path`](docs/assets/warlock-caller.jpg) returns the result directly. Search for it to highlight the caller while keeping `create_path` as the change target.

These estimates follow indexed relationships up to four hops. They can miss callers, so use the map to pick where to read code and run tests. [Follow the demo step by step](docs/assets/INDEX.md) · [How change estimates work](docs/reference/warlock-manual.md#model-a-function-change)

## 60-Second Quick Start

### 1. Install

**Install the CLI tools** on Windows or Linux x86-64, or on Apple Silicon or Intel Macs.

```bash
# Linux / macOS — one command: download, verify SHA-256, install
curl -fsSL https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.sh | sh
```

```powershell
# Windows PowerShell
irm https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.ps1 | iex
```

For a manual install, download the [release archive](https://github.com/Lokee86/warlock-toolchain/releases/latest), verify `SHA256SUMS.txt` and run `python install.py`. See the [installation guide](docs/reference/installation.md) for language runtimes, adapters and package managers. Run `lexicon doctor` to check your environment.

Building from source? Follow the [bundle and desktop build instructions](docs/reference/warlock-manual.md#optional-native-gui-warlock-ui) to prepare the CLI tools, adapters and optional GUI together.

### 2. Index a repository once

```bash
# Extract semantic facts directly from your working tree (no repo mirroring)
lexicon init --repo /path/to/repo

# Build the packed Arcana graph and register automatic syncs on future scans
arcana sync --repo /path/to/repo --register --fail-on-warnings
arcana status --repo /path/to/repo
```

### 3. Open the map or use the CLI

The [optional desktop app](docs/reference/warlock-manual.md#optional-native-gui-warlock-ui) builds separately. For the full set of checks, build the tools and app from the same revision. With the CLI tools on your `PATH`, run this from the Warlock source checkout to open the repository you just indexed.

```bash
cargo run --release --locked -p warlock-ui -- --repo /path/to/repo
```

Press **Ctrl+F** (**Command+F** on macOS) in any map view to find a symbol or file. Use [Filters](docs/assets/warlock-constellation.jpg) to narrow the graph by kind, language or region.

For a terminal workflow, try these queries.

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

<details>
<summary>Watch the terminal walkthrough</summary>

<p align="center">
  <img src="docs/assets/warlock-demo.gif" alt="Warlock Toolchain terminal demo showing lexicon init, arcana sync, lexicon calls, pitlord scan, and scribe check" width="820" />
</p>

</details>

---

## Tools

The [Warlock v0.7.0 bundle](https://github.com/Lokee86/warlock-toolchain/releases/tag/v0.7.0) installs these five programs by default. You can also [install individual tools](docs/reference/installation.md#component-selection).

| Warlock tool | Command | What it does |
| --- | --- | --- |
| [Lexicon](docs/reference/lexicon.md) | `lexicon` | Index 14 languages. Find definitions, references and calls, including connections across HTTP endpoints, messages and configuration. |
| [Arcana](docs/reference/arcana.md) | `arcana` | Build a graph from Lexicon’s index. Trace call paths, find transitive dependents and inspect unresolved references. |
| [Pitlord](#what-pitlord-catches) | `pitlord` | Flag dependency cycles, bottlenecks, large blast radii and [complex functions](docs/development/architecture-verification.md#cyclomatic-complexity). Compare findings with a baseline in CI. |
| [Archivist](docs/reference/warlock-manual.md#archivist-scribe-documentation-governance-and-bm25-search) | `scribe` | Search documentation, validate Markdown, reconcile indexes and update links when files move. |
| [Warlock MCP](docs/reference/warlock-mcp.md) | `warlock-mcp` | Give coding agents access to 67 tools and six workflow guides through a local server with approval controls. |

The [source build](docs/reference/installation.md#recommended-installation) on `main` also includes the [`warlock` command](docs/reference/warlock-manual.md#warlock-unified-cli-warlock). It calls the same programs for you. For example, `warlock find create_path` runs `lexicon find create_path`. If you also build and install [`warlock-ui`](docs/reference/warlock-manual.md#optional-native-gui-warlock-ui), `warlock ui` opens the desktop app.

## Benchmarks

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
   ├─► warlock-ui                           (optional 3D map, change estimates and findings)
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
