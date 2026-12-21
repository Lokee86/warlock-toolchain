# Warlock Toolchain Usage Manual

Parent index: [Reference](INDEX.md)

## Purpose

Provide a complete, end-to-end usage manual explaining what each Warlock toolchain component (`lexicon`, `arcana`, `pitlord`, `scribe` / Archivist, and `warlock-mcp`) does, how they compose, how their state and approval models work, and how to operate them via CLI or MCP.

## Overview

Warlock is a suite of four deterministic, local-first engineering tools that work together over a software repository — plus an MCP host (`warlock-mcp`) that exposes all four tools safely to AI agents and editors:

1. **Lexicon (`lexicon`)** parses source code across languages (Rust, Go, Python, TypeScript/JavaScript, C#, Ruby, LotusScript) and publishes immutable, content-addressed semantic snapshots of declarations, spans, calls, imports, type relationships, and unresolved references.
2. **Arcana (`arcana`)** ingests a verified Lexicon snapshot and compiles it into a compact, packed forward/reverse repository graph for fast traversal: symbol resolution, impact blast radius, call chains, shortest paths, snapshot diffs, and architecture communities.
3. **Pitlord (`pitlord`)** enforces architecture health and boundaries over the Arcana graph and repository checkout: import/dependency rules, cycle detection, hub bottlenecks, boundary bypasses, error-handling hygiene, cyclomatic complexity limits with legacy ratchets, and CI gating.
4. **Archivist (`scribe`)** governs repository Markdown documentation: marker-preserving `INDEX.md` reconciliation, frontmatter validation and normalization, local link and heading-fragment checking, link-aware file moves, hash-guarded undo, in-process Arcana codemap verification, and pure-Rust Okapi BM25 documentation search.

The dependency direction is strictly layered so each tool can be used independently or as a pipeline:

```text
repository source ──▶ Lexicon (semantic facts & snapshots)
                          │
                          ▼
                      Arcana (packed repository graph & queries)
                       │  │
           ┌───────────┘  └───────────┐
           ▼                          ▼
       Pitlord                    Archivist (scribe)
  (architecture & CC)       (docs, links, codemaps, BM25)
           │                          │
           └───────────┬──────────────┘
                       ▼
           Warlock MCP (warlock-mcp / warlock-operations)
```

Ordinary source reads, search, IDEs, and Git remain first-class evidence surfaces alongside Warlock — none of the four tools hides or replaces direct inspection of source code.

---

## Installation and state layout

### Installing the toolchain

[Installation](installation.md) covers the v0.5.4 bundle, including the 67-tool server and `scribe`. To build those two commands from source, run `cargo build --release --locked -p archivist-cli -p warlock-mcp`. Both executables are in `target/release/`. The [Hermes plugin](../development/hermes-plugin.md) pins the same v0.5.4 bundle and provides 67 tools and six skills.

### Consolidated `.warlock/` state directory

By default, Warlock stores all generated repository state inside a single hidden `.warlock/` directory at the repository root (dot-hidden on Linux/macOS and marked hidden via `attrib +h` on Windows):

| Path | Owner | Contents |
| --- | --- | --- |
| `.warlock/lexicon/` | Lexicon | `config.json`, immutable content-addressed fact objects, snapshot manifests, `CURRENT`, lookup index, interstack proofs |
| `.warlock/arcana/` | Arcana | `CURRENT`, snapshots under `snapshots/<digest>/` with `repository.manifest`, `graph.manifest` and packed data |
| `.warlock/archivist/` | Archivist (`scribe`) | `cache/validation.json`, `cache/search-index.json`, `review/ledger.json`, `review/queue.json`, `demon/status.json`, `txn/pending.json`, lock file |

See [State layout and migration](state-and-migration.md) for Lexicon and Arcana. The standalone `scribe` CLI accepts `ARCHIVIST_STATE_DIR` and falls back to an existing `.archivist/` when `.warlock/archivist/` is absent. Leave the override unset when running the MCP server. All Warlock tools automatically add their in-repository state directory (`/.warlock/`, `/.archivist/`, or custom override) to `<repo>/.gitignore` on write and automatically ignore common VCS, editor, and AI-agent metadata folders (`.git/`, `.warlock/`, `.lexicon/`, `.arcana/`, `.pitlord/`, `.archivist/`, `.obsidian/`, `.vscode/`, `.idea/`, `.claude/`, `.cursor/`, `.codex/`, `.gemini/`, `.hermes/`, `.mercury/`, etc.).

---

## Lexicon: semantic indexing and direct code lookup

Lexicon owns language parsing and normalized fact extraction. It never depends on Arcana, Pitlord, or Archivist. Every scan publishes an immutable snapshot identified by a `sha256:` content digest; if an optional downstream consumer (such as Arcana sync) fails, the Lexicon snapshot itself remains intact and queryable.

### Setting up and scanning a repository

- `lexicon init` selects languages, writes configuration and publishes the first snapshot. Run `arcana sync --register` to publish its graph and register Arcana for future updates.
- `lexicon scan`: performs an incremental scan of changed files, reuses verified unchanged objects and interstack no-op proofs, and publishes a new snapshot generation.
- `lexicon status` / `lexicon doctor`: inspects enabled languages, active adapters, registered consumers, and current snapshot health.
- `lexicon languages` shows the selection. Use `lexicon languages set --languages rust,go` to change it.

### Direct lookup commands

Lexicon provides fast, snapshot-bound lookup commands that auto-refresh `CURRENT` before answering (pass `--no-refresh` to query an existing snapshot without scanning):

- `lexicon find <query>` — searches the flat declaration index, ranking definitions ahead of locals; supports `--kind`, `--lang`, `--path`, `--all`, and `--json`.
- `lexicon show <selector>` — prints the full declaration record, span, owner, and attributes for a symbol.
- `lexicon refs <selector>` — lists incoming and outgoing references to a symbol (with explicit undercount warnings when unresolved candidates exist).
- `lexicon calls <selector>` — shows direct callers and callees for a callable symbol.
- `lexicon grep <pattern>` — groups source matches by their enclosing Lexicon symbol, ranked by graph `in_degree` descending so core shared symbols appear first.

### Exports, retention, and watching

- `lexicon export` — writes canonical `facts-v1` JSONL for downstream tools or archival.
- `lexicon gc --retain 20 --dry-run` previews cleanup. Remove `--dry-run` to apply the plan.
- `lexicon demon` watches repository files and batches incremental scans.

---

## Arcana: repository graph engine and traversal

Arcana compiles one verified Lexicon snapshot into a compact binary repository store (`repository.arcana`) and packed forward/reverse adjacency graph (`graph.arcana`). Because node IDs are dense integers local to a single graph generation, always pair any `node_id` you pass to a query with the snapshot ID that produced it.

### Synchronization and lifecycle

- `arcana sync`: ingests the current Lexicon snapshot, incrementally updates or rebuilds the graph, and atomically publishes `repository.manifest` and `graph.manifest`. No-op syncs reuse existing metadata without rereading Lexicon fact objects.
- Use `warlock_status` for snapshot alignment and `warlock_arcana_stats` for graph statistics.
- `arcana update-facts` publishes an overlay from changed-file facts. Use `arcana sync` to manage the graph associated with the current Lexicon snapshot.

### Graph query operations

Start `arcana protocol --snapshot <directory>` for [Arcana JSONL queries](arcana.md). Common operations include the following.

- `resolve_symbol`: maps a symbol name, qualified name, or file path to its exact snapshot-local `node_id`s and source spans.
- `neighbors`: lists immediate incoming and/or outgoing edges around a node, filterable by relationship kind (`calls`, `imports`, `implements`, `references`, etc.).
- `impact`: performs bounded reverse-BFS from a symbol or file seed to calculate blast radius, propagating `definite` vs `inferred` certainty across hops.
- `paths` / `shortest_call_chain`: finds shortest dependency or call paths between two nodes.
- `unresolved`: lists unresolved references and their upstream reasons so you can see where static analysis is incomplete.
- `architecture_summary`: computes community structure, cross-boundary edges, and operational roles.
- `diff`: compares two retained graph generations to show added/removed nodes and edges after a refactor.
The optional CLI commands `arcana vectorize` and `arcana semantic-query` send embedding requests to the configured endpoint. Review the endpoint before use.

---

## Pitlord: architecture diagnostics, policies, and complexity

Pitlord evaluates code health and architectural boundaries against an Arcana snapshot and the live repository checkout. It splits cleanly into two workflows: **exploratory scanning** (`pitlord scan`) and **declarative policy gating** (`pitlord check`).

### Exploratory scanning (`pitlord scan`)

`pitlord scan` defaults to `architecture`. The default text report lists skipped semantic checks. Use `--analyzers architecture,semantic` to include them, `--analyzers semantic` to run them alone, or `--analyzers all` to include Clippy as well.

`swallowed-error` checks production paths. An assertion alone can pass or be omitted under optimization, so it leaves the handler reportable. For an intentional Python `pass` handler, write `# pitlord: ignore swallowed-error` or `# intentionally ignored`. `unobserved-outcome` checks discarded Python `asyncio.create_task` and `asyncio.ensure_future` results, including visible aliases and `create_task` on directly obtained or locally assigned asyncio event loops.

- **Architecture detectors:** `dependency-pressure`, `dependency-knots` (multi-file cycles), `dependency-depth`, `unstable-dependency-direction`, `boundary-bypass`, `symbol-intermediary-bypass`, `cross-file-intermediary-bypass`, `boundary-cohesion`, `hub-bottleneck`, `impact-blast-radius`, and `cyclomatic-complexity`.
- **Semantic hygiene detectors:** `swallowed-error` and `unobserved-outcome`.
- **Optional lint analyzer:** `clippy` (runs Cargo Clippy in Rust checkouts; gated behind approval in MCP).

### Declarative policy enforcement (`pitlord check`)

Pitlord policies are versioned JSON documents defining `areas` and `rules`. Use `pitlord schema --kind policy` to inspect the supported fields.

- `forbid_dependency` restricts relations between paths or areas. The separate [architecture check](../development/architecture-verification.md) enforces Rust crate boundaries using `tools/pitlord/imports.json`.
- `require_ownership`: ensures every file in scope belongs to a unique owning area.
- `forbid_area_cycles`: fails on cyclic dependencies between areas.
- `forbid_content` / `require_content` / `forbid_path` / `require_path`: enforces repository hygiene and release-surface invariants.
- `max_cyclomatic_complexity`: enforces McCabe cyclomatic complexity limits per area or path, using graph spans and the [same syntax and fallback rules as the scanner](../development/architecture-verification.md#cyclomatic-complexity). Nested functions and closures in parsed sources have separate scores.

#### Configuring complexity limits, ignores, and legacy ratchets

A `max_cyclomatic_complexity` rule supports:

- `max_complexity` (required hard threshold) and `warn_complexity` (optional lower warning threshold).
- `areas` / `include_paths` to scope the rule, and `exclude_paths` (prefixes or `*` globs) to ignore generated or third-party files.
- `ignore_functions` to exempt specific functions by symbol name, qualified name, `path#symbol`, or `*` wildcard.
- `ratchet_file` points to a repository-relative JSON file of reviewed ceilings, for example `{"version":1,"entries":{"src/lib.rs#parse":18}}`. A new over-limit function fails the rule. With `ratchet_tighten` enabled, a successful local check can lower existing ceilings and remove entries that reach the configured maximum. Review and commit the resulting diff. Keep automatic updates disabled in read-only hosts.

### Baselines, universal ratcheting, and snapshot diffs

- `pitlord validate`: validates policy syntax and invariants.
- `pitlord analyze`: inspects area statistics, external edges, and area cycles.
- `pitlord baseline`: generates a fingerprinted baseline for gradual policy adoption. Pass `--ratchet` to `pitlord check --baseline <file> --ratchet` to automatically prune resolved fingerprints whenever zero new violations occur, turning any policy baseline into a one-way ratchet.
- `pitlord scan --ratchet <file>` fails on new findings or increases above recorded ceilings. Seed a new file with `--ratchet-seed` on the trusted base revision. Run the same scan on the candidate without that flag. Use `--ratchet-tighten` to save improvements and prune resolved entries after a clean scan.
  - `dependency-knots` ratchets the complete untruncated set of directed cyclic file dependencies (`candidate - base`) across every qualifying strongly connected component before the top-20 display limit, so removing edges, shrinking a knot, splitting a knot, or breaking all cycles passes and tightens while adding or rewiring any cyclic edge fails. Migrate legacy v0.5.2 knot entries once with `--ratchet-seed` on the trusted base. A knot-only migration preserves entries from other detectors. Resume the full analyzer selection for normal tightening so only resolved findings are pruned.
  - `dependency-pressure` measures outgoing file dependencies. `hub-bottleneck` counts direct dependents. `dependency-depth` counts hops. `impact-blast-radius` uses transitive dependents when available and direct dependents otherwise. `cyclomatic-complexity` tracks the reported score.
- `pitlord diff`: compares policy findings between two snapshots to report introduced, resolved, and persistent violations.

---

## Archivist (`scribe`): documentation governance and BM25 search

Archivist keeps repository Markdown documentation accurate, navigable, and fast to search. It reads configuration from `archivist.toml` (preferred) or legacy `demon-docs.toml`, and respects `.docignore` exclusions.

### Validation and reconciliation

- `scribe check [--repo <dir>] [--arcana <dir>] [--json]`: evaluates frontmatter schemas, declarative section rules (required headings, forbidden headings, `Parent index:` markers, maximum line counts loaded from `schema_dir`), local link targets, GitHub-style heading fragments, orphan detection, and — when `--arcana` is provided — verifies every authored code-map target in-process against the Arcana snapshot. Uses a policy-fingerprinted content-hash cache so unchanged files are validated instantaneously.
- `scribe sync [--dry-run] [--fix-frontmatter] [--json]`:
  1. Creates missing indexes and updates only managed lists in handwritten pages. Bound the file list with `<!-- archivist:files:start -->` and `<!-- archivist:files:end -->`. Existing legacy `demon-docs` markers are recognized.
  2. Deterministically repairs broken local links (inline, reference-style, and HTML `<a href>`) when a unique filename match exists elsewhere in the tree, and queues ambiguous multi-match broken links in `.warlock/archivist/review/queue.json`.
  3. With `--fix-frontmatter`, fills generated path-based IDs and UTC dates, applies configured defaults and removes unknown fields only when `unknown_fields = "remove"`.
  4. Incrementally refreshes the BM25 search index.

### Link-aware moves, review queue, and hash-guarded undo

- `scribe mv <from> <to>` moves a scanned document to an unused path under the documentation root and updates relative links. Supply checkout-relative paths.
- `scribe review list | clear`: inspects or clears ambiguous broken links that require manual disambiguation.
- `scribe undo` reverts the latest recorded batch. Undoing a move restores the source and affected links. Subsequent edits can block undo. A sync can record several batches.
- Move and undo log writes and deletions together and publish undo history last. After an interruption, check the working tree before repeating a command. The next writer rolls back unfinished changes or clears the log for a completed operation. Unexpected edits block rollback. See [recovery instructions](../../archivist/docs/README.md#write-modes-and-recovery).

### Code maps and reverse indexes

- `scribe codemap verify --arcana <dir>`: checks every backticked file, folder, and `path#symbol` entry under `## Code map` sections directly against Arcana (no subprocesses).
- `scribe codemap recommend --arcana <dir> <doc>`: ranks candidate symbols and files from Arcana that match distinctive identifiers in a document.
- `scribe codemap reverse-index`: renders a deterministic Markdown (or JSON) reverse index mapping source files, folders, and symbols back to the docs that describe them.

### BM25 documentation search and bounded reading

- `scribe search <query> [--limit <N>] [--json]`: queries Archivist's pure-Rust Okapi BM25 section-level index (weighted across document title, heading hierarchy, and body text) and returns the best-matching section per document with exact line numbers and snippets.
- `scribe get <path> --from <line> --lines <count>`: reads a bounded line slice from a doc file so agents and humans can inspect exact sections without loading huge files.

### Concurrent AV-safe writes and watcher daemon

Bulk doc updates run through Archivist's two-phase transaction engine configured via `[io]` in `archivist.toml`:

- The default `write_mode = "auto"` uses a recovery log and writes existing single-link files in place on Windows. New files, hard links, moves and undo use atomic writes. See [write modes and recovery](../../archivist/docs/README.md#write-modes-and-recovery) for `"atomic"` and `"inplace"`.
- Set `max_concurrent_writes` to zero for platform defaults. `retry_attempts` defaults to five. `batch_yield_ms` adds an optional delay between writes.
- `scribe watch [--once] [--debounce <ms>]` and `scribe demon status | stop`: runs a debounced, `StateLock`-serialized reconciliation loop and persists lifecycle state in `.warlock/archivist/demon/status.json`.

---

## Warlock MCP (`warlock-mcp` and `warlock-operations`)

`warlock-mcp` is a local stdio Model Context Protocol server backed by the host-neutral `warlock-operations` library. It binds one explicitly authorized checkout root and exposes **67 typed tools** and **6 bundled workflow skills** (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, `archivist`).

### Checkout grants and approval model

Read-only calls include `warlock_status`, `warlock_help`, `warlock_archivist_search`, `warlock_archivist_check` and `warlock_archivist_review` with `action: "list"`. They require no approval. The MCP host keeps Archivist check and search caches in memory for these calls.
Approve changes only after reviewing the target checkout and declared effects. This includes `warlock_archivist_sync` even for a preview, `warlock_archivist_review` with `action: "clear"`, and embedding requests. A declined call stops before execution.

### Discovering tools and skills inside an agent session

- Call `warlock_help` with `{"topic": "manual"}` for the built-in operator manual.
- Call `warlock_help` with `{"topic": "tools"}` for the full 67-tool catalog.
- Call `warlock_help` with an exact tool name (for example `{"topic": "warlock_archivist_sync"}`) for its description, strict JSON input schema, and declared effects.
- Call `warlock_help` with any skill name (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, `archivist`) for step-by-step workflow guidance.

### Summary of MCP tool families

| Family | Read-only tools | Approval-gated / effectful tools |
| --- | --- | --- |
| Core | `warlock_status`, `warlock_help` | — |
| Lexicon | `warlock_lexicon_doctor`, `warlock_lexicon_languages`, `warlock_lexicon_find`, `warlock_lexicon_show`, `warlock_lexicon_refs`, `warlock_lexicon_calls`, `warlock_lexicon_gc_preview`, `warlock_lexicon_watch_status`, `warlock_lexicon_consumer_list` | `warlock_lexicon_init`, `warlock_lexicon_scan`, `warlock_lexicon_rebuild`, `warlock_lexicon_set_languages`, `warlock_lexicon_export`, `warlock_lexicon_gc_apply`, `warlock_lexicon_watch_start`, `warlock_lexicon_watch_stop`, `warlock_lexicon_consumer_add`, `warlock_lexicon_consumer_remove`, `warlock_lexicon_consumer_run` |
| Arcana | `warlock_arcana_capabilities`, `warlock_arcana_stats`, `warlock_arcana_search_nodes`, `warlock_arcana_resolve_symbol`, `warlock_arcana_resolve_file`, `warlock_arcana_list_nodes`, `warlock_arcana_export_graph`, `warlock_arcana_neighbors`, `warlock_arcana_paths`, `warlock_arcana_reachability`, `warlock_arcana_impact`, `warlock_arcana_shortest_call_chain`, `warlock_arcana_dead_symbols`, `warlock_arcana_operational_role`, `warlock_arcana_architecture_summary`, `warlock_arcana_unresolved`, `warlock_arcana_diff`, `warlock_arcana_query_packed` | `warlock_arcana_sync`, `warlock_arcana_import_facts`, `warlock_arcana_update_facts`, `warlock_arcana_benchmark`, `warlock_arcana_vectorize`, `warlock_arcana_semantic_query` |
| Pitlord | `warlock_pitlord_inspect`, `warlock_pitlord_scan` (without Clippy), `warlock_pitlord_schema`, `warlock_pitlord_validate`, `warlock_pitlord_check`, `warlock_pitlord_diff`, `warlock_pitlord_analyze`, `warlock_pitlord_baseline`, `warlock_pitlord_generate`, `warlock_pitlord_calibrate`, `warlock_pitlord_verify_mutation` | `warlock_pitlord_scan` (with Clippy), `warlock_pitlord_save` |
| Archivist (`scribe`) | `warlock_archivist_status`, `warlock_archivist_check`, `warlock_archivist_search`, `warlock_archivist_get`, `warlock_archivist_codemap`, `warlock_archivist_review` (list) | `warlock_archivist_review` (clear), `warlock_archivist_sync`, `warlock_archivist_mv`, `warlock_archivist_undo` |

---

## Common end-to-end workflows

### 1. Onboarding a fresh checkout

1. Run `warlock_status` (or `lexicon status`) to verify adapters and confirm no corrupt snapshot exists.
2. Run `warlock_lexicon_init` and `warlock_arcana_sync` or use `lexicon init` followed by `arcana sync --register`.
3. Preview index and link changes with `scribe sync --dry-run` or `warlock_archivist_sync` with `{"dry_run":true}`. Run sync without the preview flag to write changes and build the search index.
4. Run `warlock_pitlord_check` and `warlock_archivist_check` to establish a clean baseline.

### 2. Reviewing a refactor before merging

1. Record the current snapshot IDs via `warlock_status`.
2. Locate target symbols with `warlock_lexicon_find` / `warlock_lexicon_calls`, then trace blast radius with `warlock_arcana_resolve_symbol` → `warlock_arcana_impact`.
3. Search relevant architecture docs with `warlock_archivist_search` and read exact sections with `warlock_archivist_get`.
4. After editing code and docs, run `warlock_lexicon_scan` (which updates Arcana) and `warlock_archivist_sync`.
5. Compare before/after graphs with `warlock_arcana_diff`, policy findings with `warlock_pitlord_diff`, and codemap accuracy with `warlock_archivist_codemap` (`{"action": "verify"}`).

### 3. Troubleshooting and recovery

- For command errors, consult [Diagnostics and exit classes](diagnostics.md). `scribe` returns 1 for findings, 2 for invalid arguments, 3 for state errors and 7 for I/O errors.
- After an interrupted write, the next document mutation checks the recovery log. A conflicting edit or partial write stops rollback. Back up the affected files and `txn/pending.json` before reconciling them.
- **Mismatched Lexicon/Arcana generations:** if `warlock_status` reports `graph_matches_lexicon: false`, run `warlock_arcana_sync` (or `arcana sync`) before querying the current graph.

## Related docs

- [Warlock MCP reference](warlock-mcp.md)
- [Installation](installation.md)
- [State Layout and Migration Policy](state-and-migration.md)
- [Diagnostics and Exit Classes](diagnostics.md)
- [Lexicon reference](lexicon.md)
- [Arcana reference](arcana.md)
- [Archivist documentation](../../archivist/docs/README.md)

## Notes

Component-specific contracts remain authoritative in their respective reference pages and `archivist/docs/README.md`. Update this manual whenever a top-level Warlock component, CLI command family, MCP tool group, or state directory convention changes.
