# Warlock Toolchain Usage Manual

Parent index: [Reference Documentation](INDEX.md)

## Purpose

Use **Warlock Toolchain** from the [desktop app](#optional-native-gui-warlock-ui), the command line or the MCP server. This manual covers installation, repository state, adapter capabilities, exit codes and workflows for developers, CI pipelines and coding agents.

## Overview

Warlock is a collection of Rust programs developed together in this repository under Apache 2.0. Each has its own executable. Lexicon indexes your code, Arcana turns that index into a dependency graph, and Pitlord checks the graph for architectural problems. Archivist runs as `scribe` and checks your documentation. All four run locally without a cloud service or language model.

You can use the tools directly, connect a coding agent through Warlock MCP or explore the graph in the optional desktop app. See [installation options](installation.md#overview) for the programs included in each build.

| Executable | Owns | State directory | Primary interface |
| --- | --- | --- | --- |
| **`lexicon`** | Language adapters (14 languages + `interstack`), normalized `facts-v1` / `semantic-facts-v1`, immutable snapshots, direct semantic lookup | `.warlock/lexicon/` | CLI (`init`, `scan`, `find`, `show`, `refs`, `calls`, `grep`, …) |
| **`arcana`** | Verified Lexicon ingestion, packed binary graph storage (`graph.arcana`, `repository.arcana`), multi-hop traversal, impact, paths, vectors | `.warlock/arcana/` | CLI (`sync`, `status`, `query`, `protocol`) & `arcana.query.v1` JSONL |
| **`pitlord`** | Architecture diagnostics, cyclomatic complexity, `semantic-facts-v1` safety checks, declarative CI policies, baselines, universal ratcheting | `.warlock/pitlord/` | CLI (`scan`, `inspect`, `check`, `diff`, `baseline`, `analyze`, …) |
| **`scribe`** | Archivist Markdown governance, frontmatter & link validation, atomic moves, hash-guarded undo, codemaps, Okapi BM25 doc search | `.warlock/archivist/` | CLI (`check`, `sync`, `mv`, `search`, `get`, `codemap`, `undo`, …) |
| **`warlock-mcp`** | Approval-gated stdio JSON-RPC MCP server exposing 67 linked tools and 6 workflow skill guides across all four engines | Operator data dir + `.warlock/` | MCP stdio (`warlock-mcp --repo … --data-dir …`) |
| **`warlock-ui`** *(optional)* | Native `iced` GUI for exploring the Arcana graph, blast radius, Pitlord findings, Archivist diagnostics, and doctor parity | Sync updates Lexicon and Arcana state | GUI ([`warlock-ui [--repo …] [--bundle …]`](desktop-controls.md)) |
| **`warlock`** | Unified front-door CLI composing Lexicon + Arcana + Pitlord + Archivist into single commands and forwarding per-tool pass-throughs | None (drives each tool's own state) | CLI (`init`, `sync`, `status`, `doctor`, `review`, `watch`, `find`, `impact`, `query`, `ui`) |

Warlock **augments** direct source reading, `ripgrep`, IDEs, and Git — never replaces them. Every claim traces back to a source file and span, and unprovable relationships remain explicit `unresolved` evidence rather than guesses.

---

## Installation and state layout

### Installing the toolchain

The [one-command installers](installation.md#one-command-installers) download the release for your platform, verify it against `SHA256SUMS.txt` and run `install.py`. The [v0.7.1 and v0.7.0 bundles](installation.md#overview) include five commands (`lexicon`, `arcana`, `pitlord`, `scribe`, `warlock-mcp`), the packaged language adapters and the [optional CLI skill](installation.md#agent-integration).

```bash
curl -fsSL https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.sh | sh   # Linux/macOS
irm https://raw.githubusercontent.com/Lokee86/warlock-toolchain/main/install.ps1 | iex        # Windows
```

Homebrew, Scoop and winget manifests ship in `warlock-packaging-<version>.zip`. For the unified [`warlock` command](#warlock-unified-cli-warlock), build the full bundle from `main` in the repository root.

```bash
python scripts/workflow.py build --version 0.7.0-dev
```

The build puts six commands in `build/bin/` and the language adapters in `build/adapters/`. See [source installation](installation.md#recommended-installation), [desktop setup](#optional-native-gui-warlock-ui) or the [Hermes plugin guide](../development/hermes-plugin.md) for the next steps.

**Language runtime requirements:**
- **Native Rust adapters (zero external runtime):** Rust, Python, Blood, C/C++, Java, Kotlin, Ruby, GDScript, LotusScript, Generic, and `interstack`.
- **External compiler/helper adapters:** Go (`go` on `PATH` + `go-semantic` helper), C# (self-contained Roslyn binary), TypeScript/JavaScript/Svelte (Node.js 22 + packaged TS bridge).

Run `lexicon doctor --repo /path/to/repo` to verify adapter availability and state health before scanning.

### Consolidated `.warlock/` state directory

By default, all tools store generated state inside a hidden `.warlock/` directory at the repository root and automatically add `.warlock/` to `.gitignore` on first write:

```text
<repo>/
  .warlock/
    lexicon/
      CURRENT                  # active published snapshot ID (atomic pointer)
      PENDING                  # in-flight publication marker (auto-recovered on crash)
      LOCK                     # single-writer lock
      config.json              # enabled languages and adapter configuration
      consumers.json           # registered post-publication consumers (e.g. Arcana)
      objects/                 # content-addressed binary v2 fact objects
      snapshots/               # immutable snapshot manifests
    arcana/
      CURRENT                  # active Arcana snapshot directory pointer
      snapshots/<id>/
        graph.arcana           # packed adjacency & relation graph
        repository.arcana      # packed symbol catalogue & spans
        graph.manifest         # graph metadata & checksum
        repository.manifest    # catalogue metadata & checksum
        lexicon.snapshot       # source Lexicon snapshot ID
        compatibility.warnings # ingestion warnings (empty when 0 warnings)
    pitlord/                   # cached scan/ratchet artifacts (when configured)
    archivist/                 # BM25 search index, review queue, undo ledger
```

Standalone legacy directories (`.lexicon/`, `.arcana/`, `.archivist/`) are still recognized for migration; if both `.warlock/lexicon/` and `.lexicon/` exist, Lexicon fails closed and asks you to select one explicitly via `LEXICON_STATE_DIR` (see [State Layout and Migration](state-and-migration.md)).

All tools permanently ignore Warlock state folders, VCS/editor/AI-agent metadata directories (`.git/`, `.vscode/`, `.idea/`, `.claude/`, `.cursor/`, `.codex/`, `.gemini/`, `.hermes/`, etc.), and compiler caches (such as `target/` and `.blood/`). Commit `.lexiconignore` or `.docignore` at the repository root for shared project-specific exclusions.

---

## Supported languages and capability matrix

| Language | Engine | Manifests / Scope | `overrides` | `semantic-facts-v1` | Pitlord AST complexity |
| --- | --- | --- | :---: | :---: | :---: |
| **Rust** | Native Rust (`tree-sitter-rust` + `cargo metadata`) | `Cargo.toml` (crate) | Yes | Yes | Yes |
| **Python** | Native Rust (`rustpython-parser`) | `pyproject.toml`, `requirements.txt` (package) | Yes | Yes | Yes |
| **Blood** | Native Rust (`tree-sitter-blood`) | `workspace.blood`, `package.blood`, `package.lock` (package) | Yes | Yes | Yes |
| **Go** | Native Rust + `go-semantic` (`go/packages` + SSA/VTA) | `go.mod` (multi-module, package) | Yes | Yes | Yes |
| **TypeScript / JS / Svelte** | Native Rust + Node/TS compiler bridge | `package.json`, `tsconfig.json` | Yes | Yes | Yes |
| **C#** | Native Rust + Roslyn helper | `.sln`, `.csproj` | Yes | Yes | Yes |
| **C / C++** | Native Rust (`tree-sitter-c` / `tree-sitter-cpp`) | `CMakeLists.txt`, `compile_commands.json` | — | — | Yes |
| **Java** | Native Rust (pure Rust, zero JDK) | `pom.xml`, `build.gradle*` | Yes | Yes | Yes |
| **Kotlin** | Native Rust | `build.gradle.kts`, `settings.gradle.kts` | Yes | Yes | Yes |
| **Ruby** | Native Rust (`tree-sitter-ruby`) | `Gemfile`, `*.gemspec` | Yes | Error-handling | Yes |
| **GDScript** | Native Rust | `project.godot` | Yes | — | Yes |
| **LotusScript** | Native Rust | `.lss` / Notes sources | — | — | — |
| **Interstack** | Native Rust (built-in cross-language linker) | HTTP routes/clients, queues, CLI spawns, config keys | — | — | — |
| **Generic** | Native Rust | Conservative file/symbol fallback | — | — | — |

---

## Lexicon: semantic indexing and direct code lookup

Lexicon owns language discovery, static analysis, normalized facts (`facts-v1` and `semantic-facts-v1`), immutable snapshot publication, and direct semantic code lookup.

### Setting up and scanning a repository

| Command | Purpose | Common flags |
| --- | --- | --- |
| `lexicon init` | Detect languages, initialize `.warlock/lexicon/`, analyze, and publish the first snapshot | `--repo <PATH>`, `--languages <LIST>`, `--json` |
| `lexicon scan` | Incrementally refresh changed files and publish a new snapshot (notifies registered consumers) | `--repo <PATH>`, `--languages <LIST>`, `--json` |
| `lexicon rebuild` | Force complete analysis for all or selected enabled languages | `--repo <PATH>`, `--languages <LIST>`, `--json` |
| `lexicon languages` | Inspect or update enabled languages | `--repo <PATH>`, `--set <LIST>`, `--json` |
| `lexicon status` | Report repository path, active snapshot ID, enabled/detected languages, and consumers | `--repo <PATH>`, `--json` |
| `lexicon doctor` | Validate state integrity, adapter binaries/runtimes, and consumer configuration | `--repo <PATH>`, `--json` |

### Direct lookup commands

Lookup commands automatically perform a fast incremental refresh if working-tree files changed since `CURRENT` (pass `--no-refresh` to query `CURRENT` without touching the working tree):

| Command | Purpose | Key flags |
| --- | --- | --- |
| `lexicon find <QUERY>` | Search declarations by name or qualified name | `--repo`, `--kind <KIND>`, `--language <LANG>`, `--in <PATH>`, `--limit <N>`, `--no-refresh`, `--json` |
| `lexicon show <TARGET>` | Inspect a single declaration's kind, owner, span, and attributes | `--repo`, `--snapshot <ID>`, `--no-refresh`, `--json` |
| `lexicon refs <TARGET>` | List incoming and outgoing semantic references (including unresolved evidence) | `--repo`, `--relation <REL>`, `--no-refresh`, `--json` |
| `lexicon calls <TARGET>` | List direct callers, callees, and unresolved call sites | `--repo`, `--direction <in\|out\|both>`, `--no-refresh`, `--json` |
| `lexicon grep <PATTERN>` | Regex or literal search over the snapshot manifest, grouped by owning symbol | `--repo`, `--in <PATH>`, `--fixed`, `--ignore-case`, `--limit <N>`, `--json` |

### Exports, retention, and watching

| Command | Purpose | Key flags |
| --- | --- | --- |
| `lexicon export` | Export normalized `facts-v1` JSONL artifacts for external consumers | `--repo`, `--snapshot <ID>`, `--output <PATH>` |
| `lexicon gc` | Preview or prune unreferenced objects while preserving pinned/retained snapshots | `--repo`, `--apply`, `--keep <N>`, `--json` |
| `lexicon consumer` | List, add, remove, or run registered post-publication consumers (e.g. Arcana) | `list`, `add`, `remove`, `run` |
| `lexicon demon` | Run the background filesystem watcher daemon to keep snapshots warm | `--repo`, `--debounce <MS>` |
| `lexicon version` | Print the `lexicon` version | — |

---

## Arcana: repository graph engine and traversal

Arcana ingests published Lexicon snapshots into compact binary graph files (`graph.arcana` + `repository.arcana`) and executes deterministic multi-hop graph queries.

### Synchronization and lifecycle

| Command | Purpose | Key flags |
| --- | --- | --- |
| `arcana sync` | Synchronize `.warlock/arcana/` from the active Lexicon snapshot (incremental overlay or packed rebuild) | `--repo <DIR>`, `--lexicon <DIR>`, `--state <DIR>`, `--register`, `--fail-on-warnings` |
| `arcana status` | Report Arcana state directory, active snapshot/generation, source Lexicon snapshot ID, and compatibility warnings | `--repo <DIR>`, `--state <DIR>`, `--json` |
| `arcana import-facts` | Build a standalone packed graph from a `facts-v1` JSONL file | `--facts <FILE>`, `--output <DIR>`, `--adapter <NAME>`, `--adapter-version <VER>` |
| `arcana update-facts` | Apply changed-file facts to an existing packed graph | `--base <MANIFEST>`, `--facts <FILE>`, `--changed <PATH>...`, `--output <DIR>` |
| `arcana vectorize` | Build semantic graph embeddings using an operator-configured embedding endpoint | `--snapshot <DIR>`, `--endpoint <URL>` |
| `arcana semantic-query` | Query the semantic vector index | `--snapshot <DIR>`, `--query <TEXT>`, `--limit <N>` |
| `arcana benchmark` | Run synthetic storage and query latency benchmarks | — |

Passing `--register` on `arcana sync` registers Arcana as a Lexicon post-publication consumer so every subsequent `lexicon scan` automatically updates the graph. Passing `--fail-on-warnings` turns any unrecognized node kind, relation, or unresolved reason into a non-zero exit (recommended in CI).

### Graph query operations

For quick one-off lookups on a packed snapshot:

```bash
arcana query --graph .warlock/arcana/snapshots/<id>/graph.arcana \
             --catalogue .warlock/arcana/snapshots/<id>/repository.arcana \
             --name "module.symbol" [--reverse] [--relation calls]
```

For programmatic and agent access, run the line-delimited JSON stdio protocol:

```bash
arcana protocol --snapshot .warlock/arcana/snapshots/<id>
```

Every request carries `{"protocol":"arcana.query.v1","id":"<id>","op":"<op>",...}`. Supported operations:

| Operation | What it answers |
| --- | --- |
| `capabilities` | Protocol version, supported operations, and dataset checksum |
| `stats` | Node/edge counts by kind and relation, call-resolution summary, unresolved counts by canonical reason |
| `search_nodes` | Ranked text search over node names, qualified names, and paths |
| `resolve_symbol` | Resolve an exact or qualified symbol name to candidate nodes |
| `resolve_file` | Return all declarations and symbols owned by a repository-relative file path |
| `list_nodes` / `export_graph` | Paginated listing of nodes and edges within a scope |
| `neighbors` | Direct incoming or outgoing relationships (optionally filtered by relation) |
| `paths` / `shortest_call_chain` | Bounded multi-hop paths or shortest call chains between two nodes |
| `reachability` / `dead_symbols` | Transitive call reachability from entry points, or unreachable symbols |
| `impact` | Transitive reverse dependents (blast radius) of a node |
| `operational_role` | Callers, targets, relation breakdown, and optional reachability for one node |
| `architecture_summary` | Detected architectural communities, coupling knots, and boundary crossings |
| `unresolved` | Filtered unresolved references with canonical reason and source span |
| `diff` | Structural delta between two retained Arcana snapshots |

---

## Pitlord: architecture diagnostics, policies, and complexity

Pitlord evaluates architectural health, AST cyclomatic complexity, and `semantic-facts-v1` safety rules against an Arcana snapshot and repository working tree.

### Exploratory scanning (`pitlord scan`)

`pitlord scan` runs built-in analyzers without requiring a hand-authored policy file:

```bash
# Default: 11 architecture + AST cyclomatic-complexity analyzers
pitlord scan --repo /path/to/repo

# Add semantic safety analyzers (swallowed-error, unobserved-outcome)
pitlord scan --repo /path/to/repo --analyzers architecture,semantic

# Machine-readable JSON or SARIF output
pitlord scan --repo /path/to/repo --json
pitlord scan --repo /path/to/repo --format sarif
```

For live analysis of a custom Arcana store, run `pitlord scan --repo /path/to/repo --snapshot /path/to/store/snapshots/<id> --verify-current` with the actual snapshot directory in place of the example. Pitlord checks that the store still points to that snapshot and verifies the matching Lexicon manifest and indexed sources. If the sources changed, scan with Lexicon and sync Arcana again. For intentional historical comparisons, plain `--snapshot` retains its existing behavior.

| Analyzer group | Analyzers included |
| --- | --- |
| `architecture` (default) | `dependency-pressure`, `dependency-knots` (SCC cycles), `dependency-depth`, `unstable-dependency-direction`, `hub-bottleneck`, `impact-blast-radius`, `boundary-cohesion`, `boundary-bypass`, `symbol-intermediary-bypass`, `cross-file-intermediary-bypass`, `cyclomatic-complexity` |
| `semantic` | `swallowed-error`, `unobserved-outcome` (requires `semantic-facts-v1` capability nodes; fails closed for languages without capabilities) |
| `all` | All 13 graph/AST/semantic analyzers plus `clippy` for Rust workspaces |

Use `pitlord inspect --repo /path/to/repo` to print the detected architectural communities, coupling knots, and hub boundaries before writing policy rules.

### Declarative policy enforcement (`pitlord check`)

Define explicit area ownership, allowed import edges, and complexity limits in a Pitlord policy file (validate with `pitlord validate` and inspect JSON Schemas with `pitlord schema`):

| Command | Purpose | Key flags |
| --- | --- | --- |
| `pitlord check` | Enforce declarative policy rules and return pass/fail gate outcome | `--repo`, `--policy <FILE>`, `--baseline <FILE>`, `--ratchet`, `--json`, `--format <text\|json\|sarif>` |
| `pitlord analyze` | Analyze area ownership, cross-area dependencies, and cycles | `--repo`, `--policy <FILE>`, `--json` |
| `pitlord validate` | Validate a policy, baseline, or Homunculus manifest against versioned schemas | `--policy <FILE>`, `--baseline <FILE>`, `--json` |
| `pitlord schema` | Emit the versioned JSON Schema for policies or baselines | `--kind <policy\|baseline>` |
| `pitlord generate` | Generate a candidate policy from a fixture manifest | `--manifest <FILE>` |
| `pitlord docs` | Check code-to-doc drift using Archivist codemaps and git diff | `--repo`, `--base <REV>`, `--json` |
| `pitlord calibrate` / `verify-mutation` | Evaluate analyzer accuracy against calibration references or mutation manifests | `--reference <FILE>`, `--manifest <FILE>`, `--json` |

### Baselines, universal ratcheting, and snapshot diffs

- **Policy baselines (`pitlord baseline`):** Capture existing violations into a reviewed baseline file, then enforce `pitlord check --baseline <FILE> --ratchet` so legacy debt can only shrink and new violations fail CI immediately.
- **Scan ratchets (`pitlord scan --ratchet <FILE>`):** Seed (`--ratchet-seed`) or tighten (`--ratchet-tighten`) a universal ratchet across all 13 scan analyzers — including full directed cyclic-edge comparison for `dependency-knots`.
- **Snapshot diffs (`pitlord diff`):** Compare diagnostics between a base and candidate snapshot (`--base`, `--candidate`, `--json`) to isolate newly introduced regressions in pull requests.

**Pitlord exit codes (`warlock.diagnostic.v1`):**
- `0` — clean pass (no blocking findings)
- `1` — policy or ratchet violation (blocking findings detected)
- `2` — usage, configuration, or schema error

---

## Archivist (`scribe`): documentation governance and BM25 search

Archivist (`scribe`) governs Markdown documentation trees, validates links and frontmatter, maintains code maps, and indexes sections for fast local Okapi BM25 search.

### Setup and authoring

| Command | Purpose | Key flags |
| --- | --- | --- |
| `scribe init` | Write a default `archivist.toml`, create the docs root and `.warlock/archivist/` state dir, and add the state dir to `.gitignore` | `--repo <PATH>`, `--docs-root <DIR>`, `--force`, `--json` |
| `scribe config paths` / `scribe config show` | Report resolved repo/docs/config/state paths or the full resolved configuration | `--repo <PATH>`, `--json` |
| `scribe schema init` | Write the five starter document schemas (`general`, `architecture`, `reference`, `guide`, `decision`) | `--repo <PATH>`, `--force`, `--json` |
| `scribe new <TYPE> <PATH>` | Author a new document with YAML frontmatter and required schema sections under `docs_root` | `--repo <PATH>`, `--force`, `--json` |

`warlock init` invokes `scribe init` automatically when `<repo>/docs` exists and no `archivist.toml`/`demon-docs.toml` is present; a missing `scribe` binary is skipped gracefully.

### Validation and reconciliation

| Command | Purpose | Key flags |
| --- | --- | --- |
| `scribe check` | Validate frontmatter, section/size policies, local links, heading fragments, codemap paths on disk, drift guards, and workspace coverage | `--repo <PATH>`, `--arcana <SNAP>`, `--json`, `--no-write-cache`, `--changed-from <REF>`, `--coverage`, `--all`/`--docs`/`--frontmatter`/`--format`/`--links`/`--indexes`/`--reverse` |
| `scribe sync` | Reconcile marker-bounded `INDEX.md` files, repair uniquely relocated links, normalize frontmatter, render `[reverse_index].roots` files | `--repo <PATH>`, `--dry-run`, `--fix-frontmatter`, selector flags, `--json` |
| `scribe status` | Report documentation root, `.warlock/archivist/` state path, indexed doc count, and undo ledger depth | `--repo <PATH>`, `--json` |

### Link-aware moves, review queue, and hash-guarded undo

- **`scribe mv <SRC> <DST>`:** Moves a Markdown document and atomically rewrites every inbound and outbound relative link across the documentation tree.
- **`scribe review`:** Lists or clears ambiguous broken-link repair candidates that could not be uniquely resolved automatically. `review decline`/`declined`/`reconsider` persist human rejections in `review/declined.json`, and `review select` rewrites a single ambiguous link to a chosen target with full `scribe undo` support.
- **`scribe undo`:** Rolls back the most recent Archivist file transaction if and only if every affected file still matches its recorded post-write SHA-256 hash (refusing to overwrite manual edits made afterward).

### Code maps and reverse indexes

- **`scribe codemap`:** `inspect` lists authored `doc -> code` entries; `check` verifies them against the filesystem (`CODEMAP_MISSING_PATH`) and optionally an Arcana snapshot; `fix` rewrites managed codemap blocks to drop stale targets (`--dry-run` previews); `verify`/`recommend`/`reverse-index` cover Arcana verification, candidate suggestions, and the reverse `code -> docs` lookup table. Historical docs and `## Historical` sections are skipped.

### BM25 documentation search and bounded reading

- **`scribe search <QUERY>`:** Section-level Okapi BM25 search over indexed repository Markdown docs (`--limit`, `--json`).
- **`scribe get <PATH>`:** Bounded line-range reader for documentation files (`--start`, `--end`, `--json`).

### Concurrent AV-safe writes and watcher daemon

- Archivist uses atomic rename transactions with retry/backoff safe for Windows Defender / antivirus scanners and records a durable review ledger so interrupted writes roll back cleanly on the next operation.
- **`scribe watch` / `scribe demon`:** Keeps the BM25 index warm as Markdown files change.

---

## Warlock unified CLI (`warlock`)

`warlock` is the front-door entry point: it composes the standalone tools into single commands and forwards anything else unchanged. Pass `--bundle <path>` (or set `WARLOCK_BUNDLE`) to resolve all toolchain binaries strictly from `<path>/bin`; otherwise `warlock` resolves each tool next to its own executable, then on `PATH`.

Core commands:

- `warlock init [--repo <path>] [--json]` runs `lexicon init`, `scribe init` (only when `<repo>/docs` exists and no `archivist.toml`/`demon-docs.toml` yet; skipped gracefully when `scribe` is unavailable), `lexicon scan`, and `arcana sync` in order and reports `warlock.sync.v1` (`ok`, `failed_step`, `exit_code` on failure).
- `warlock init --mcp <client> [--repo <path>]` forwards to `warlock-mcp init --client <client>` for ready-to-paste MCP client configs.
- `warlock sync [--repo <path>] [--json]` runs `lexicon scan` followed by `arcana sync`, failing closed with the failing step's exit code. `LEXICON_STATE_DIR` forwards as `arcana sync --lexicon` and `ARCANA_STATE_DIR` as `--state` (relative paths resolve against `--repo`).
- `warlock status [--repo <path>] [--json]` probes `lexicon status`, `arcana status` (with `--state` when `ARCANA_STATE_DIR` is set), `scribe check`, and Pitlord policy presence under `warlock.status.v1`; exits `1` when any component fails.
- `warlock doctor [...]` forwards to `warlock-mcp doctor`, injecting `--bundle` when set.
- `warlock review [--repo <path>] [--json] [--policy <file>]` runs `pitlord check --policy <file>` when a policy exists — an explicit `--policy` argument wins over auto-detected files (`tools/pitlord/policy.{json,toml}`, `.warlock/pitlord/policy.{json,toml}`, `pitlord.{json,toml}`) — `pitlord scan` otherwise, plus `scribe check`, under `warlock.review.v1`. Conflicting `--policy` values are rejected with a usage error.
- `warlock watch` → `lexicon demon`; `warlock find` → `lexicon find`; `warlock impact`/`query` → `arcana impact`/`query`.
- `warlock ui` launches the [optional native GUI](#optional-native-gui-warlock-ui) when installed. It exits `1` with a clear message when the component is missing.
- `warlock lexicon|arcana|pitlord|scribe|mcp [args...]` pass-throughs forward every argument and the child's exit code unchanged.

Unknown commands exit `2`. A bare `warlock` prints help. Use `--version`, `-V` or `version` for the installed version.

### Command help and output

Use `-h` or `--help` at any command level to see usage, effects, options and examples. `help <command>` works too. Help exits successfully without running the requested operation, opening the desktop app or starting an MCP session.

```bash
warlock help sync
warlock find --help
lexicon consumer add -h
warlock scribe help codemap verify
warlock sync --verbose --json > sync.json
```

Use `-v` or `--verbose` for stages and elapsed time. Use `-vv` or repeat `-v` for troubleshooting details such as resolved executables, adapter paths and snapshot choices. Traces go to stderr and can include local paths. Results and protocol traffic stay on stdout.

Commands with [structured errors](diagnostics.md) defer traces until success in JSON mode so failures still produce one parseable diagnostic. Set `WARLOCK_DIAGNOSTIC_FORMAT=json` to suppress human-readable traces even on success.

Use `-q` or `--quiet` to suppress progress and routine notices. Requested results, errors and exit codes remain available. Quiet takes precedence over verbosity. The common parser leaves option values and arguments following a literal `--` for the owning command.

## Warlock MCP (`warlock-mcp` and `warlock-operations`)

`warlock-mcp` exposes all four engines behind a single stdio JSON-RPC MCP server with explicit checkout authorization and approval gates for mutating actions.

### Checkout grants and approval model

Review [what you authorize](warlock-mcp.md#what-you-authorize) before you [connect a client](warlock-mcp.md#try-it-on-one-checkout). The client starts the server with a repository, a data directory and the path to the extracted bundle.

```bash
warlock-mcp --repo /path/to/repo --data-dir /path/to/warlock-data --bundle /path/to/bundle
```

Call `warlock_status` first to confirm the checkout, adapters and published snapshots. Lexicon lookups and Arcana graph queries use saved snapshots. Archivist can read current file contents without a snapshot or a Warlock prompt. Operations such as indexing, saving policies, moving documents and sending embedding requests require approval.

### Utility subcommands

- `warlock-mcp doctor [--repo <path>] [--bundle <path>] [--json]` checks that the [commands for your build](warlock-mcp.md#command-line) resolve from the bundle, executable directory or `PATH` and report matching versions. It probes the optional `go`, `dotnet` and `node` runtimes and reports `.warlock/` health for a given checkout. Exits `0` on full parity, `1` on failures, `2` on bad flags.
- `warlock-mcp init --repo <path> [--client <claude-code|cursor|codex|devin|hermes|generic>] [--write <path>] [--force] [--json]` renders a ready-to-paste client configuration (JSON `mcpServers`/`mcp_servers`, or TOML for Codex) with an absolute `--repo` and a data directory that defaults outside the checkout. `--write` refuses to overwrite existing files without `--force`.

### Discovering tools and skills inside an agent session

- Call `warlock_help` to read the bundled manual, any of the **six built-in workflow skill guides** (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, `archivist`), or the exact JSON Schema for any tool.
- The release bundle also installs `skills/lexicon-arcana/SKILL.md` into agent skill directories via `scripts/install.py`.

### Summary of MCP tool families

`warlock-mcp` ships **67 tools** across five families:

#### Core & Session (2 tools)
`warlock_status`, `warlock_help`

#### Lexicon — Indexing, Lookup & Lifecycle (20 tools)
- *Setup & indexing:* `warlock_lexicon_doctor`, `warlock_lexicon_init`, `warlock_lexicon_scan`, `warlock_lexicon_rebuild`, `warlock_lexicon_languages`, `warlock_lexicon_set_languages`
- *Semantic lookup:* `warlock_lexicon_find`, `warlock_lexicon_show`, `warlock_lexicon_refs`, `warlock_lexicon_calls`
- *Export & GC:* `warlock_lexicon_export`, `warlock_lexicon_gc_preview`, `warlock_lexicon_gc_apply`
- *Watcher:* `warlock_lexicon_watch_status`, `warlock_lexicon_watch_start`, `warlock_lexicon_watch_stop`
- *Consumers:* `warlock_lexicon_consumer_list`, `warlock_lexicon_consumer_add`, `warlock_lexicon_consumer_remove`, `warlock_lexicon_consumer_run`

#### Arcana — Graph Queries, Diffs & Vectors (24 tools)
- *Sync & metadata:* `warlock_arcana_sync`, `warlock_arcana_capabilities`, `warlock_arcana_stats`, `warlock_arcana_diff`
- *Symbol & node discovery:* `warlock_arcana_search_nodes`, `warlock_arcana_resolve_symbol`, `warlock_arcana_resolve_file`, `warlock_arcana_list_nodes`, `warlock_arcana_export_graph`
- *Traversal, impact & architecture:* `warlock_arcana_neighbors`, `warlock_arcana_paths`, `warlock_arcana_reachability`, `warlock_arcana_impact`, `warlock_arcana_shortest_call_chain`, `warlock_arcana_dead_symbols`, `warlock_arcana_operational_role`, `warlock_arcana_architecture_summary`, `warlock_arcana_unresolved`
- *Standalone & benchmarks:* `warlock_arcana_import_facts`, `warlock_arcana_update_facts`, `warlock_arcana_query_packed`, `warlock_arcana_benchmark`
- *Semantic vectors:* `warlock_arcana_vectorize`, `warlock_arcana_semantic_query`

#### Pitlord — Diagnostics, Policies & Calibration (12 tools)
`warlock_pitlord_inspect`, `warlock_pitlord_scan`, `warlock_pitlord_schema`, `warlock_pitlord_validate`, `warlock_pitlord_check`, `warlock_pitlord_diff`, `warlock_pitlord_analyze`, `warlock_pitlord_baseline`, `warlock_pitlord_generate`, `warlock_pitlord_save`, `warlock_pitlord_calibrate`, `warlock_pitlord_verify_mutation`

#### Archivist — Documentation Governance & Search (9 tools)
`warlock_archivist_status`, `warlock_archivist_check`, `warlock_archivist_search`, `warlock_archivist_get`, `warlock_archivist_codemap`, `warlock_archivist_review`, `warlock_archivist_sync`, `warlock_archivist_mv`, `warlock_archivist_undo`

---

## Optional native GUI (`warlock-ui`)

[Watch a change propagate through Reliquary (28-second MP4)](../assets/warlock-map.mp4) · [Screenshots and walkthrough](../assets/INDEX.md) · [What do the numbers mean?](gui-counts.md)

Use the **[desktop controls reference](desktop-controls.md)** for every screen, keyboard shortcuts and recovery steps. Jump to [search and filters](desktop-controls.md#search-and-filters), [the nine change options](desktop-controls.md#which-change-should-i-check), [source and call paths](desktop-controls.md#constellation-and-the-inspector) or [diagnostics](desktop-controls.md#pitlord).

The native desktop app uses `iced` and the same repository data as the CLI and MCP server. Build the optional crate separately from the standard release bundle. Its Tree-sitter grammars require a C/C++ compiler at build time.

If you already have the matching CLI tools on `PATH` and an indexed repository, run this from the Warlock source checkout.

```bash
cargo run --release --locked -p warlock-ui -- --repo /path/to/repo
```

For a first run from source, check the [bundle build requirements](../development/release-workflow.md#requirements). From the Warlock checkout, build the tools and launch the app. Replace `/path/to/repo` with its absolute path.

```bash
python scripts/workflow.py build --version 0.7.0-dev
cargo build --release --locked -p warlock-ui
./target/release/warlock-ui --repo /path/to/repo --bundle ./build
```

On a fresh checkout, choose **Initialize & sync**. Lexicon publishes its first snapshot, then Arcana syncs it. Lexicon uses `LEXICON_ADAPTERS` when configured. Otherwise it discovers adapters beside the executable or in the bundle’s adapters directory. On subsequent visits, **Sync repository** scans changed files and updates Arcana. If there is already a Lexicon store, the app leaves initialization to you even when the store is damaged. Check the error before attempting repairs.

Opening the app or choosing **Refresh** reads the available snapshot. The GUI asks Archivist for diagnostics with `scribe check --no-write-cache`, so it can browse a read-only checkout. Use a bundle built from the same revision as the GUI. Older versions of Scribe or Pitlord may reject the new flags. The map and other tools remain available.

Use `--repo <path>` to inspect another repository. The default is the current directory. With `--bundle <path>` or `WARLOCK_BUNDLE`, the GUI looks for tools only in `<path>/bin`. Otherwise it checks beside the executable and then searches `PATH`. When the GUI is installed alongside the CLI, `warlock ui` launches it. Both `warlock ui --bundle ./build` and `warlock --bundle ./build ui` select the same executable and backend tools in `./build/bin`. Use `warlock-ui --help` (`-h`) for usage and `--version` (`-V`) for the version. Unknown flags and missing option values exit with code `2`.

Choose **Theme** at the bottom of the sidebar to switch between **Warlock** (violet and gold, the default), **Moonlit Tide** (teal and silver) and **Parchment** (light paper and dark ink). On Parchment, solid stars and outlined regions keep their color at a distance. Follow the arrows between regions. A pale border separates overlapping paths. The choice lasts for the current window. Illustrations and the Cinzel title font are embedded and work offline.

### Read the numbers on the map

On the [demo map](../assets/warlock-parameters.jpg), find the gold **owner-session** label in **What if?**. The label **133 affected** counts possible effects in this region. The diamond counts findings Pitlord already reported in the files represented here.

[![In owner-session, 133 symbols could be affected. The diamond marks seven existing Pitlord findings in three files.](../assets/warlock-region-label.svg)](gui-counts.md#what-does-the-diamond-count)

Select the region to see **66 direct** and **67 downstream**. Choose **Open 7 Pitlord findings** to read the existing issues. For the whole change, use the totals under **Change effects**. If you apply a filter, the banner above the map tells you [how many affected symbols match](gui-counts.md#why-do-i-see-13-of-352).

[Read the illustrated guide](gui-counts.md) for arrow direction, checkbox letters, links, sidebar totals and the difference between zero and unavailable results.

### Explore the map

**Architecture**, **Constellation** and **What if?** share one orbiting 3D map. Regions group symbols by top-level directory. Each project under `crates`, `packages`, `services` or `apps` has its own region. Single-directory projects use the next path component. Regions occupy a volume, and the stars inside each region spread out in all three dimensions. Each region and star keeps its coordinates when you switch views, lenses or checkboxes.

Drag the map a quarter turn to separate regions that overlap. As you orbit, nearby stars look larger and brighter. When stars overlap, the map favors pins, affected callers and neighbors of the selection. Among equally relevant stars it favors the nearer one. Depth and proximity help you navigate. Follow the arrows to read dependencies. The graduated gold ring shows orientation.

Use **Find function or file** in any of the three views, including when expanded. Press **Ctrl+F** (**Command+F** on macOS) and type part of a symbol name, filename or path. Results show the kind and location, with exact names first. Click a result or use **Up**, **Down** and **Enter** to zoom to its ringed star. **Esc** closes the results. A path search offers one file pin and lists functions and methods in that file in source order. Try `rel_writer.rs`, then choose `create_path` and click **Model change**. Use **Next** for more matches. If it has no file node, the marker uses its first indexed symbol. Click the pinned name to center it again or **Clear** to remove the marker. **Source** opens a file or symbol. Directory pins have no source preview.

Search leaves neighboring stars, filters and the current change target in place. Open **Filters** to narrow the map by node group, exact kind, language and region. For example, combine **Functions & methods** with **python**, or choose **Nodes in flagged files** to keep symbols in files flagged by Pitlord. **Has callers** matches resolved, observed and possible calls. Publishing a message to a channel does not make that channel a called function. The controls combine and carry across views. **Reset** restores all nodes. Search still covers the loaded graph and marks a result outside the filters. In **What if?** the target stays visible, the banner counts matching effects and the side panel shows **After filters** alongside **All affected**. A hidden intermediate caller leaves a gap in the route.

**Architecture** opens first. Arrows run from the user of a dependency to that dependency. The overview draws the strongest outgoing link by relationship count for each region. Select a region or its name to see its incoming and outgoing links, inspect example source files or model a change. The inspector lists up to 80 links per direction. **Dependencies** includes observed and resolved calls, imports, dependencies, inheritance and references. **Calls** narrows this to observed and resolved calls. **Interstack** shows connections to shared contracts such as configuration keys and state paths. A shared contract can connect code in the same language.

Use **Expand** to give the map the entire window and **Restore** to bring back the panels. Drag to orbit, right-drag or middle-drag to pan, and scroll to zoom. The arrow keys rotate the map and `+` and `-` adjust zoom. **Fit** resets the camera and returns from a regional change detail to its overview. **Orbit** toggles automatic rotation.

The GUI requests up to 100,000 nodes from Arcana and pins up to 100,000 additional node IDs in the same export to preserve edges across the page boundary. Partial results cannot show links to omitted nodes. The renderer limits labels, stars and lines to keep dense areas readable. Search, call paths and change estimates use the full loaded graph.

The app requests both architecture and semantic checks. With `ARCANA_STATE_DIR` set, the GUI points Pitlord at the same snapshot as the map and passes `--verify-current`. If the snapshot is missing or stale, the app reports the error and withholds findings. Choose **Sync repository** after editing indexed files. Without an override Pitlord uses its normal repository freshness checks. **Pitlord findings** place diamonds on matching files’ stars and show counts beside region labels. **Blast radius** highlights regions with Pitlord’s `impact-blast-radius` findings. Select one and open its findings to see the files and direct dependent counts reported by Pitlord. These file-level results are separate from the hypothetical changes below.

### Model a function change

Find a function or method and choose **Model change** on its pin. You can also select an architecture region and open **What if?** to choose from that region, or use **What if?** in a star’s inspector. While modeling, search for a caller to see its location and the reason for its inclusion. Only choosing a new target changes the function under study. Check one or more changes. Hover over a checkbox to see which callers it checks. The number beside it counts direct dependents for that change alone. Matching letters identify the same set of direct dependents. Multiple checks combine the sets, counting each dependent once. Clearing all checks leaves the target alone.

The gold star marks the target. Follow arrows outward to potential dependents up to four hops away. For changes spanning multiple regions, each label shows how many dependents fall inside that region. Gold marks the target region, pink marks other regions with direct dependents and green marks regions with only downstream dependents. Select a region to see the split and narrow the source links. Choose **Zoom in** to inspect the affected callers there. Changes confined to one region open at this scale automatically. Each hop shows individual functions for up to six dependents and groups wider sets by caller file. Select a star or its label to narrow the list further. Use **Show more** to continue past 50 results.

- **Number of parameters** checks direct calls and signature references. **Parameter type** considers supplied arguments. **Rename a parameter** checks matching named arguments and forwarded keywords when possible. Positional-only calls do not depend on parameter names.
- **Rename the function** includes calls, imports and references. **Remove the function** also checks reads. **Behavior** follows calls and reads.
- **Return values** looks for callers that consume results. **Number of return values** looks for destructuring, indexing and forwarded results. **Return type** also includes signature references. The same caller may need review for multiple reasons.

These are read-only estimates. The app inspects the current source of up to 64 direct caller files using Rust, Python, Go, JavaScript, TypeScript and C# grammars. It labels missing call-site evidence and inferred calls for review. It follows parentheses, `await` and Rust’s `?` to see whether the result is forwarded or unpacked. For example, `return (fetch())` and `x, y = await fetch()` both count. A standalone `fetch()` or a call used as an index in `data[fetch()]` does not establish a dependency on the number of results. Aliases, dynamic calls and unindexed files can still make the estimate incomplete. The app cannot prove type compatibility or predict runtime behavior. Sync after source edits and verify results with focused tests. Arcana's unfiltered symbol impact and Pitlord's file-level findings remain separate checks.

### Explore the constellation

**Constellation** shows individual symbols. The initial layout prioritizes 600 linked stars and cross-region endpoints. Zooming in reveals more symbols at their fixed coordinates. The number drawn depends on screen area, zoom and crowding. A line is an indexed relationship, which can include definitions and reads.

- Choose a territory in the overview to zoom in.
- **Display** controls glow, region outlines, edges, labels and neighborhood isolation.
- Click a star to inspect its source location and query Arcana for dependents up to four levels deep. The inspector shows up to 24 dependents. Entries outside the loaded graph can open in **Source**. Use the bottom arrows to revisit selections.
- Choose **Set Path Start** and select another star to trace the shortest directed call path on the map. **Isolate** keeps the selected symbol, adjacent nodes, impacted nodes and the traced path in focus.

### Read code and diagnostics

**Territories** summarizes languages, edges and findings by directory. **Symbols** filters the loaded graph by symbol kind and text. Choose **Show more symbols** for the next 200 matches. Select a row to focus the map or choose **Source** to read the file. The reader highlights the requested line and shows up to 400 lines from a UTF-8 file of at most 4 MiB inside the repository. Its side panel lists mapped symbols, callers, outgoing calls and Pitlord findings.

**Pitlord** filters scan findings by severity and text. **Archivist** shows documentation diagnostics. Each search view keeps its own query. **Decisions** reads up to 32 KiB per Markdown file from `docs/decisions/`, falling back to `docs/adr/`.

**Status** shows snapshot details, node counts by language, tool versions and warnings. **Refresh** rereads the results. **Sync repository** runs `lexicon scan` and `arcana sync`, updating the local indexes. Live auto-reload checks for a changed snapshot marker every two seconds and can be disabled in **Status**. Reloading clears map pins, filters, selections, navigation history and source previews that refer to the previous graph. **Territories** shows **Pitlord unavailable** when the scan fails. Choose **Check Status** to [diagnose the problem](desktop-controls.md#status-and-recovery). A count of zero means a successful scan returned no findings for that territory.

While a load or sync runs, the GUI animates a braille spinner in the header status line and on the sync button with a live elapsed timer, and pending probes ("Querying Arcana…", "Scanning for findings…", "Checking documentation…", "Reading source…", "Checking call sites…") carry the animated glyph on every tab.

---

## Interactive progress indicators

Every CLI in the toolchain — `warlock`, `lexicon`, `arcana`, `pitlord`, `scribe`, and the interactive `warlock-mcp doctor`/`init` utilities — renders an animated spinner with a live elapsed timer on **stderr** while work is running, so long scans and syncs never appear hung. `warlock` multi-step commands (`init`, `sync`, `status`, `review`) additionally print one `✓`/`✗` step-result line per completed step on stderr.

Progress indicators appear only on an interactive terminal and never contaminate machine-readable output: they are suppressed automatically for `--json`/`--json-diagnostics`, non-TTY stderr (pipes, redirects, CI capture), and the `warlock-mcp` stdio server mode. `warlock` runs captured child tools with `WARLOCK_NO_PROGRESS=1` so only one spinner renders at a time, while pass-through commands (for example `warlock find` or `warlock doctor`) let the child binary render its own native spinner. Set `WARLOCK_NO_PROGRESS=1` (any non-empty value other than `0`) to opt out explicitly; `TERM=dumb` falls back to ASCII frames.

---

## Common end-to-end workflows

### 1. Onboarding a fresh checkout

```bash
# 1. Verify adapters and environment
lexicon doctor --repo /path/to/repo

# 2. Index semantic facts and build the Arcana graph (registering automatic syncs)
lexicon init --repo /path/to/repo
arcana sync --repo /path/to/repo --register --fail-on-warnings
arcana status --repo /path/to/repo

# 3. Map architectural communities and run baseline diagnostics
pitlord inspect --repo /path/to/repo
pitlord scan --repo /path/to/repo --analyzers architecture,semantic

# 4. Verify documentation health
scribe check --repo /path/to/repo
```

### 2. Reviewing a refactor before merging

```bash
# Refresh facts and graph incrementally after edits
lexicon scan --repo .

# Check direct callers and transitive blast radius of modified symbols
lexicon calls target_symbol --repo .
# (Or query impact over arcana protocol / warlock_arcana_impact)

# Enforce architecture, complexity, and semantic ratchets
pitlord scan --repo . --analyzers architecture,semantic --json

# Check documentation links, codemaps, and indexes
scribe check --repo .
```

For repositories using Warlock's full PR self-review pipeline (comparing base vs. candidate snapshots with Pitlord ratchets and Archivist checks), see [Warlock Self-Review](../development/warlock-self-review.md).

### 3. Running Pitlord and Archivist as a CI gate

```bash
# Fail if any unrecognized fact reasons appear during graph ingestion
lexicon init --repo .
arcana sync --repo . --fail-on-warnings

# Enforce policy + complexity ratchets and emit SARIF for code scanning
pitlord check --repo . --policy tools/pitlord/policy.json --baseline tools/pitlord/baseline.json --ratchet --format sarif > pitlord.sarif

# Enforce zero broken doc links or frontmatter violations
scribe check --repo .
```

### 4. Troubleshooting and recovery

- **Competing state directories (`.warlock/lexicon` vs. `.lexicon`):** Set `LEXICON_STATE_DIR` explicitly or migrate following [State Layout and Migration](state-and-migration.md).
- **Interrupted Lexicon publication (`PENDING` file left after crash/kill):** Run `lexicon scan --repo .` — Lexicon detects the incomplete `PENDING` marker and recovers cleanly without corrupting `CURRENT`.
- **Missing external adapter runtime (`go`, `dotnet`, `node`):** Run `lexicon doctor --repo .` to see which language helper is missing, or scope enabled languages with `lexicon languages --repo . --set rust,python,blood`.
- **Unexpected Archivist rewrite:** Run `scribe undo --repo .` immediately (succeeds as long as the files haven't been manually edited since the transaction).

---

## Related docs

- [Installation](installation.md)
- [Stability and Compatibility Policy](../../STABILITY.md)
- [Warlock MCP Reference](warlock-mcp.md)
- [Warlock Operator Manual](../../warlock-operations/MANUAL.md)
- [Lexicon Reference](lexicon.md) · [Arcana Reference](arcana.md)
- [State Layout and Migration](state-and-migration.md)
- [Architecture Verification](../development/architecture-verification.md)
- [Road to v1.0.0](../planning/v1-roadmap.md)

## Notes

All CLI commands, flags, exit codes, and the 67-tool MCP catalog in this manual reflect the current workspace implementation. Update this manual alongside any CLI flag, protocol operation, or MCP tool change.
