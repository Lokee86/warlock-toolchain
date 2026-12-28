# Warlock Toolchain

[![Release](https://img.shields.io/github/v/release/Lokee86/warlock-toolchain?style=flat-square)](https://github.com/Lokee86/warlock-toolchain/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/Lokee86/warlock-toolchain/ci.yml?style=flat-square&label=CI)](https://github.com/Lokee86/warlock-toolchain/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square)](LICENSE.md)
[![Rust](https://img.shields.io/badge/rust-workspace-orange?style=flat-square)](Cargo.toml)

**Find the callers and tests worth checking before you change a function.**

[![Warlock’s Architecture view shows 38 code regions in a graph of 124,189 nodes, with arrows for dependencies and diamonds for Pitlord findings.](docs/assets/warlock-architecture.jpg)](docs/assets/warlock-architecture.jpg)

[Watch the 28-second demo](docs/assets/warlock-map.mp4) · [Quick start](#quick-start) · [Agent access](#what-can-an-agent-do) · [Supported languages](#supported-languages)

Warlock maps your code locally, without a language model. Arrows show dependencies and diamonds mark architecture findings.

In [Reliquary](https://github.com/Lokee86/Reliquary/tree/33994fc21bf707cf3c8bb90663a1c8273f0d82ad), `rg -w create_path` matches **186 lines in 69 files**. `lexicon find create_path` narrows that to **two methods**. Pick one to [see which callers depend on its return value](#explore-a-change-on-the-desktop).

## Would you use Warlock?

We designed Warlock primarily for coding agents to install and use. You can also use it yourself in the terminal or desktop app. If you’re unsure how it works or whether it’s worth using, give your agent this prompt.

```text
What does this tool do, would you use it, and why?
https://github.com/Lokee86/warlock-toolchain
```

You can also point your agent to [`docs/AGENT.md`](docs/AGENT.md) to help it assess Warlock for your project. No installation required.

## What can an agent do?

An agent can trace callers, read source and suggest tests. Try this after [connecting it to an indexed copy of Warlock](docs/reference/warlock-mcp.md#try-it-on-one-checkout).

> Use only Warlock MCP. Check `warlock_status`. Stop if the index or graph is missing or out of sync. If `build_analysis_scope` kept only the edited file, which test would fail? Cite the assertion. Make no changes.

**On connection**, Warlock MCP lets the agent read text files in one checkout, even before indexing. Index exclusions don’t block direct reads. Your client may send results to its model provider. Choose a trusted checkout without secrets.

**With approval**, Warlock can index code, save reports, edit Markdown, run Clippy or send data to an optional embedding service. Indexing writes `.warlock/` and may update `.gitignore`. This experimental branch adds [Cerberus](docs/reference/cerberus.md) for local testing. Stable releases through 1.0 exclude it. Hosts can explicitly enable approved source edits and arbitrary check commands inside the caller’s sandbox. The agent’s separate shell, editor and Git permissions still apply.

[Access and approvals](docs/reference/warlock-mcp.md#what-you-authorize) · [MCP setup](docs/reference/warlock-mcp.md#try-it-on-one-checkout) · [CLI skill](skills/lexicon-arcana/SKILL.md) · [Hermes plugin](integrations/hermes/README.md)

## Quick start

### 1. Get the tools

Download a [release archive](https://github.com/Lokee86/warlock-toolchain/releases/latest), verify it against `SHA256SUMS.txt`, extract it and add `bin/` to your session’s `PATH`. No agent or installation required.

<details>
<summary>Install on Linux, macOS or Windows</summary>

These installers also copy the CLI skill into `~/.agents/skills/` and `~/.hermes/skills/`. Agents can follow it using their existing shell permissions. [Skip or relocate the skill](docs/reference/installation.md#agent-integration).

```bash
# Linux / macOS
curl -fsSL https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.sh | sh
```

```powershell
# Windows PowerShell
irm https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.ps1 | iex
```

[Platforms, runtimes and source builds](docs/reference/installation.md)

</details>

### 2. Try the caller lookup

From the root of a fresh clone of this repository, index the Rust code and find who calls `build_analysis_scope`.

```bash
lexicon init --repo . --languages rust
lexicon find build_analysis_scope --repo . --limit 1 --no-refresh
lexicon calls build_analysis_scope --repo . --no-refresh
```

The `in` rows show who calls the [Rust function](lexicon/src/scope.rs#L8). Here are the two callers with IDs and module paths omitted.

```text
in  calls  execute_plan
in  calls  package_scoped_incremental_matches_full_changed_owner
```

[`execute_plan`](lexicon/src/scan/execute.rs#L152) prepares files for a scan. The [Go adapter test](lexicon/src/adapters/go/incremental_tests.rs#L121-L132) shows why scanning just the edited file would fail. When `pkg/a.go` changes, the scan must also include `pkg/b.go` from the same package.

`--no-refresh` uses the saved index. Omit it to check for edits. Static analysis [can miss callers](docs/limits/current-limitations.md), so verify the source and run the tests.

### 3. Map your own repository

From a trusted project’s root, run the following commands. For an existing index, replace `lexicon init` with `lexicon scan`.

```bash
lexicon init --repo .
arcana sync --repo . --fail-on-warnings
arcana status --repo .
```

Once `arcana status` shows `synced=true`, [open the desktop map](docs/reference/warlock-manual.md#optional-native-gui-warlock-ui) or [connect an agent](docs/reference/warlock-mcp.md#try-it-on-one-checkout). Add [`--register`](lexicon/docs/HOWTO.md) to `arcana sync` for automatic syncs on future scans.

<details>
<summary>Check architecture and documentation from the terminal</summary>

```bash
# Inspect dependency cycles and run architecture and error-handling checks
pitlord inspect --repo .
pitlord scan --repo . --analyzers architecture,semantic

# Check docs, search them and preview link and index changes
scribe check --repo .
scribe search "installation" --repo .
scribe sync --repo . --dry-run
```

</details>

<details>
<summary>Watch the terminal walkthrough</summary>

<p align="center">
  <img src="docs/assets/warlock-demo.gif" alt="Warlock Toolchain terminal demo showing lexicon init, arcana sync, lexicon calls, pitlord scan, and scribe check" width="820" />
</p>

</details>

## Explore a change on the desktop

In the [Reliquary demo](docs/assets/INDEX.md), [search for `rel_writer.rs`](docs/assets/warlock-search.jpg), select [`RelWriter::create_path`](https://github.com/Lokee86/Reliquary/blob/33994fc21bf707cf3c8bb90663a1c8273f0d82ad/crates/reliquary-owner-session/src/session/rel_writer.rs#L86-L94) and choose **Model change**. Try each option separately.

| Change the number of parameters | Change the number of return values |
| :--- | :--- |
| [![Seven regions with the target in gold and direct dependents in pink.](docs/assets/warlock-parameters.jpg)](docs/assets/warlock-parameters.jpg) | [![Six regions with a single direct caller and downstream dependents in green.](docs/assets/warlock-returns.jpg)](docs/assets/warlock-returns.jpg) |
| **352** symbols across **7** regions · 107 direct, 245 downstream | **150** symbols across **6** regions · 1 direct, 149 downstream |

These estimates follow up to four levels of dependencies. Parameter changes include calls and signature references. Return changes focus on code that uses the result, such as [`create_current_path`](docs/assets/warlock-caller.jpg), which forwards it directly.

[How estimates work](docs/reference/warlock-manual.md#model-a-function-change) · [Map counts](docs/reference/gui-counts.md) · [Controls](docs/reference/desktop-controls.md) · [Themes](docs/assets/INDEX.md#switch-themes)

---

## Tools

The [v0.7.1 bundle](https://github.com/Lokee86/warlock-toolchain/releases/tag/v0.7.1) includes five [individually installable tools](docs/reference/installation.md#component-selection).

| Tool | Command | Use it to |
| --- | --- | --- |
| [Lexicon](docs/reference/lexicon.md) | `lexicon` | Index source files and find definitions, references and callers. |
| [Arcana](docs/reference/arcana.md) | `arcana` | Trace call paths and find downstream dependencies. |
| [Pitlord](#what-pitlord-catches) | `pitlord` | Check architecture, complexity and error handling. |
| [Archivist](archivist/docs/README.md) | `scribe` | Search docs, check Markdown and repair links after moves. |
| [Warlock MCP](docs/reference/warlock-mcp.md) | `warlock-mcp` | Connect a coding agent to one checkout through the Model Context Protocol. |

The [source build](docs/reference/installation.md#recommended-installation) adds [`cerberus`](docs/reference/cerberus.md) for editing and verification and the unified [`warlock` command](docs/reference/warlock-manual.md#warlock-unified-cli-warlock). Build [`warlock-ui`](docs/reference/warlock-manual.md#optional-native-gui-warlock-ui) separately for the desktop map.

## Benchmarks

### Real-repo scale (`hermes-agent`: 13,585 Python files · 1.50M nodes · 3.33M edges · 6.77M facts)

| Operation | Measured wall time |
| --- | ---: |
| Cold full semantic index (`lexicon init`) | **114 s** *(mirror-free, zero repo copy)* |
| Incremental no-op check (`lexicon scan`) | **0.43 s** |
| Architecture community map (`pitlord inspect`) | **2.4 s** |
| Full 12-analyzer architecture + semantic audit (`pitlord scan`) | **11.8 s** |

### Coding-agent impact on one Detekt investigation

On one Detekt investigation, an agent took **470 seconds** with file and search tools. With a prepared index, dependency graph and explicit stopping instructions, it took **301 seconds** and used **113k** fresh input tokens versus **195k**. Both answers passed the grounding check.

With the original skill wording, the same tools took **533 seconds**. [Compare the prompts, timing and scoring](docs/development/agent-benchmark-findings.md#september-3-detekt-bounded-completion-experiment).

---

## Supported Languages

Warlock indexes 14 languages. [Analysis depth varies by language](docs/reference/warlock-manual.md#supported-languages-and-capability-matrix).

| Analysis | Languages |
| --- | --- |
| Built in | Rust, Python, Blood, Java, Kotlin, Ruby, C/C++, GDScript, LotusScript |
| With packaged helpers | Go, C#, TypeScript, JavaScript, Svelte |

Across languages, Warlock links HTTP routes to clients, message producers to consumers and code that shares configuration keys.

---

## What Pitlord Catches

Plain `pitlord scan` checks for dependency cycles, bottlenecks, boundary violations and [complex functions](docs/development/architecture-verification.md#cyclomatic-complexity). Add `--analyzers architecture,semantic` to flag swallowed errors and unchecked results, or `--analyzers all` to include Clippy on Rust workspaces.

In CI, use `pitlord check` to enforce your architecture rules and [`pitlord scan --ratchet`](docs/development/warlock-self-review.md) to flag regressions.

---

## How It Fits Together

```text
your working tree (Git or non-Git)
   │
   ▼  lexicon init / scan            (index source files and record changes)
.warlock/lexicon/                    content-addressed binary v2 facts + snapshots
   │
   ▼  arcana sync --repo .           (incremental overlays or packed rebuild)
.warlock/arcana/                     binary graph.arcana + repository.arcana
   │
   ├─► lexicon find / refs / calls / grep   (definitions, references and callers)
   ├─► arcana status / query / protocol     (multi-hop graph, impact, paths, agent JSONL)
   ├─► pitlord inspect / scan / check       (architecture, CC, semantic safety, CI ratchets)
   ├─► scribe check / search / sync / mv    (docs, links, codemaps & BM25 in .warlock/archivist/)
   ├─► warlock-ui                           (optional 3D map, change estimates and findings)
   └─► warlock-mcp                          (68 tools, 6 workflow guides, per-operation approvals)
```

Use `.lexiconignore` and `.docignore` to narrow what gets indexed. [Generated state](docs/reference/state-and-migration.md) defaults to `.warlock/`.

---

## Development

[See how Warlock reviews its own changes in CI.](docs/development/warlock-self-review.md)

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
