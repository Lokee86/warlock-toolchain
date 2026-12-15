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

Build or install the release bundle using [Installation](installation.md) (`scripts/install.py` or `cargo build --release --locked`). The active binaries are `lexicon`, `arcana`, `pitlord`, `scribe`, and `warlock-mcp`.

### Consolidated `.warlock/` state directory

By default, Warlock stores all generated repository state inside a single hidden `.warlock/` directory at the repository root (dot-hidden on Linux/macOS and marked hidden via `attrib +h` on Windows):

| Path | Owner | Contents |
| --- | --- | --- |
| `.warlock/lexicon/` | Lexicon | `config.json`, immutable content-addressed fact objects, snapshot manifests, `CURRENT`, lookup index, interstack proofs |
| `.warlock/arcana/` | Arcana | `repository.manifest`, `graph.manifest`, `repository.arcana`, packed `graph.arcana`, optional overlays and semantic vectors |
| `.warlock/archivist/` | Archivist (`scribe`) | `cache/validation.json`, `search/bm25.json`, `review/ledger.json`, `review/queue.json`, `demon/status.json`, `txn/pending.json`, lock file |

Each tool supports an explicit override (`LEXICON_STATE_DIR`, `ARCANA_STATE_DIR`, `ARCHIVIST_STATE_DIR`, or per-command flags) and falls back to reading legacy directories (`.lexicon/`, `.arcana/`, `.demon-docs/`) when migrating older checkouts. See [State Layout and Migration Policy](state-and-migration.md).

---

## Lexicon: semantic indexing and direct code lookup

Lexicon owns language parsing and normalized fact extraction. It never depends on Arcana, Pitlord, or Archivist. Every scan publishes an immutable snapshot identified by a `sha256:` content digest; if an optional downstream consumer (such as Arcana sync) fails, the Lexicon snapshot itself remains intact and queryable.

### Setting up and scanning a repository

- `lexicon init`: detects languages in the repository, writes `config.json`, and publishes the initial snapshot. Pass `--register-consumer arcana` to automatically trigger Arcana synchronization after each Lexicon publication.
- `lexicon scan`: performs an incremental scan of changed files, reuses verified unchanged objects and interstack no-op proofs, and publishes a new snapshot generation.
- `lexicon status` / `lexicon doctor`: inspects enabled languages, active adapters, registered consumers, and current snapshot health.
- `lexicon languages` / `lexicon set-languages`: inspects or updates which language adapters run for the repository.

### Direct lookup commands

Lexicon provides fast, snapshot-bound lookup commands that auto-refresh `CURRENT` before answering (pass `--no-refresh` to query an existing snapshot without scanning):

- `lexicon find <query>` — searches the flat declaration index, ranking definitions ahead of locals; supports `--kind`, `--lang`, `--path`, `--all`, and `--json`.
- `lexicon show <selector>` — prints the full declaration record, span, owner, and attributes for a symbol.
- `lexicon refs <selector>` — lists incoming and outgoing references to a symbol (with explicit undercount warnings when unresolved candidates exist).
- `lexicon calls <selector>` — shows direct callers and callees for a callable symbol.
- `lexicon grep <pattern>` — groups source matches by their enclosing Lexicon symbol, ranked by graph `in_degree` descending so core shared symbols appear first.

### Exports, retention, and watching

- `lexicon export` — writes canonical `facts-v1` JSONL for downstream tools or archival.
- `lexicon gc --retain <N>` — previews or prunes old unpinned snapshot generations and stale interstack proofs.
- `lexicon watch` — watches repository files and runs batched incremental scans on edit.

---

## Arcana: repository graph engine and traversal

Arcana compiles one verified Lexicon snapshot into a compact binary repository store (`repository.arcana`) and packed forward/reverse adjacency graph (`graph.arcana`). Because node IDs are dense integers local to a single graph generation, always pair any `node_id` you pass to a query with the snapshot ID that produced it.

### Synchronization and lifecycle

- `arcana sync`: ingests the current Lexicon snapshot, incrementally updates or rebuilds the graph, and atomically publishes `repository.manifest` and `graph.manifest`. No-op syncs reuse existing metadata without rereading Lexicon fact objects.
- `arcana status` / `arcana stats`: reports the active snapshot ID, node/edge counts by kind, and whether Arcana matches Lexicon's `CURRENT` generation.
- `arcana overlay` / `arcana compact`: applies temporary changed-file overlays for fast interactive exploration and compacts overlays into a clean base generation.

### Graph query operations

All queries run both via CLI and via the machine-readable `arcana.query.v1` protocol:

- `resolve-symbol`: maps a symbol name, qualified name, or file path to its exact snapshot-local `node_id`s and source spans.
- `neighbours`: lists immediate incoming and/or outgoing edges around a node, filterable by relationship kind (`calls`, `imports`, `implements`, `references`, etc.).
- `impact`: performs bounded reverse-BFS from a symbol or file seed to calculate blast radius, propagating `definite` vs `inferred` certainty across hops.
- `paths` / `call-chain`: finds shortest dependency or call paths between two nodes.
- `unresolved`: lists unresolved references and their upstream reasons so you can see where static analysis is incomplete.
- `architecture`: computes community structure, cross-boundary edges, and operational roles.
- `diff`: compares two retained graph generations to show added/removed nodes and edges after a refactor.
- `vectorize` / `semantic-query` (optional): builds and queries semantic graph embeddings using an external embedding endpoint while keeping exact graph traversal independent.

---

## Pitlord: architecture diagnostics, policies, and complexity

Pitlord evaluates code health and architectural boundaries against an Arcana snapshot and the live repository checkout. It splits cleanly into two workflows: **exploratory scanning** (`pitlord scan`) and **declarative policy gating** (`pitlord check`).

### Exploratory scanning (`pitlord scan`)

`pitlord scan` runs built-in detectors over the prepared graph and checkout:

- **Architecture detectors:** `dependency-pressure`, `dependency-knots` (multi-file cycles), `dependency-depth`, `unstable-dependency-direction`, `boundary-bypass`, `symbol-intermediary-bypass`, `cross-file-intermediary-bypass`, `boundary-cohesion`, `hub-bottleneck`, `impact-blast-radius`, and `cyclomatic-complexity`.
- **Semantic hygiene detectors:** `swallowed-error` and `unobserved-outcome`.
- **Optional lint analyzer:** `clippy` (runs Cargo Clippy in Rust checkouts; gated behind approval in MCP).

### Declarative policy enforcement (`pitlord check`)

Policies are JSON documents (for example `tools/pitlord/policy.json`) defining `areas` (named directory/path ownership groups) and `rules`:

- `forbid_dependency`: forbids specified relations between areas or paths (used with `tools/pitlord/imports.json` to enforce exact crate dependency boundaries).
- `require_ownership`: ensures every file in scope belongs to a unique owning area.
- `forbid_area_cycles`: fails on cyclic dependencies between areas.
- `forbid_content` / `require_content` / `forbid_path` / `require_path`: enforces repository hygiene and release-surface invariants.
- `max_cyclomatic_complexity`: enforces McCabe cyclomatic complexity limits per area or path, derived directly from Lexicon/Arcana callable spans + source slices (Rust, Go, Python, TS/JS, C#, Ruby, LotusScript).

#### Configuring complexity limits, ignores, and legacy ratchets

A `max_cyclomatic_complexity` rule supports:

- `max_complexity` (required hard threshold) and `warn_complexity` (optional lower warning threshold).
- `areas` / `include_paths` to scope the rule, and `exclude_paths` (prefixes or `*` globs) to ignore generated or third-party files.
- `ignore_functions` to exempt specific functions by symbol name, qualified name, `path#symbol`, or `*` wildcard.
- `ratchet_file` + `ratchet_tighten: true` for improving already-tangled legacy codebases: existing over-threshold functions are recorded at their current complexity ceiling in a JSON ratchet file. Any regression above a function's ceiling fails CI immediately; whenever a developer simplifies a function, `ratchet_tighten` lowers its ceiling automatically (and removes the entry once it drops `<= max_complexity`), so complexity can only improve over time.

### Baselines and snapshot diffs

- `pitlord validate`: validates policy syntax and invariants.
- `pitlord analyze`: inspects area statistics, external edges, and area cycles.
- `pitlord baseline`: generates a fingerprinted baseline for gradual adoption.
- `pitlord diff`: compares policy findings between two snapshots to report introduced, resolved, and persistent violations.

---

## Archivist (`scribe`): documentation governance and BM25 search

Archivist keeps repository Markdown documentation accurate, navigable, and fast to search. It reads configuration from `archivist.toml` (preferred) or legacy `demon-docs.toml`, and respects `.docignore` exclusions.

### Validation and reconciliation

- `scribe check [--repo <dir>] [--arcana <dir>] [--json]`: evaluates frontmatter schemas, declarative section rules (required headings, forbidden headings, `Parent index:` markers, maximum line counts loaded from `schema_dir`), local link targets, GitHub-style heading fragments, orphan detection, and — when `--arcana` is provided — verifies every authored code-map target in-process against the Arcana snapshot. Uses a policy-fingerprinted content-hash cache so unchanged files are validated instantaneously.
- `scribe sync [--dry-run] [--fix-frontmatter] [--json]`:
  1. Reconciles recursive `INDEX.md` files across the docs tree. When an `INDEX.md` contains managed marker comments (`<!-- archivist:files:start -->` ... `<!-- archivist:files:end -->`, or legacy `demon-docs` markers), Archivist splices only the generated list while preserving all hand-written prose outside markers and custom `- <title> - <description>` entry summaries.
  2. Deterministically repairs broken local links (inline, reference-style, and HTML `<a href>`) when a unique filename match exists elsewhere in the tree, and queues ambiguous multi-match broken links in `.warlock/archivist/review/queue.json`.
  3. With `--fix-frontmatter`, generates deterministic UUIDv5 IDs and ISO dates for `generated = true` fields, fills `default_from`, and strips unknown fields when `unknown_fields = "remove"`.
  4. Incrementally refreshes the BM25 search index.

### Link-aware moves, review queue, and hash-guarded undo

- `scribe mv <from> <to>`: moves a Markdown document and rewrites both outbound links inside the moved file and all inbound links (inline, reference-style, HTML) across the entire docs tree.
- `scribe review list | clear`: inspects or clears ambiguous broken links that require manual disambiguation.
- `scribe undo`: rolls back the most recent recorded transaction from `.warlock/archivist/review/ledger.json`. Undo is **hash-guarded**: if any file in the transaction was edited externally after Archivist wrote it, undo refuses with a conflict error rather than clobbering user edits.

### Code maps and reverse indexes

- `scribe codemap verify --arcana <dir>`: checks every backticked file, folder, and `path#symbol` entry under `## Code map` sections directly against Arcana (no subprocesses).
- `scribe codemap recommend --arcana <dir> <doc>`: ranks candidate symbols and files from Arcana that match distinctive identifiers in a document.
- `scribe codemap reverse-index`: renders a deterministic Markdown (or JSON) reverse index mapping source files, folders, and symbols back to the docs that describe them.

### BM25 documentation search and bounded reading

- `scribe search <query> [--limit <N>] [--json]`: queries Archivist's pure-Rust Okapi BM25 section-level index (weighted across document title, heading hierarchy, and body text) and returns the best-matching section per document with exact line numbers and snippets.
- `scribe get <path> --from <line> --lines <count>`: reads a bounded line slice from a doc file so agents and humans can inspect exact sections without loading huge files.

### Concurrent AV-safe writes and watcher daemon

Bulk doc updates run through Archivist's two-phase transaction engine configured via `[io]` in `archivist.toml`:

- `write_mode = "auto" | "inplace" | "atomic"` (default `"auto"`: writes a single atomic pre-image WAL at `.warlock/archivist/txn/pending.json`, then commits existing files in-place on Windows to avoid temp-file/rename bursts that trigger Defender/EDR heuristics, and uses atomic rename on Unix).
- `max_concurrent_writes` (`0` = 4 on Windows, `min(cpus, 8)` on Unix), `retry_attempts` (default 5 with exponential backoff on transient sharing/access locks), and `batch_yield_ms` (optional pacing for strict EDR hosts).
- `scribe watch [--once] [--debounce <ms>]` and `scribe demon status | stop`: runs a debounced, `StateLock`-serialized reconciliation loop and persists lifecycle state in `.warlock/archivist/demon/status.json`.

---

## Warlock MCP (`warlock-mcp` and `warlock-operations`)

`warlock-mcp` is a local stdio Model Context Protocol server backed by the host-neutral `warlock-operations` library. It binds one explicitly authorized checkout root and exposes **67 typed tools** and **6 bundled workflow skills** (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, `archivist`).

### Checkout grants and approval model

- **Read-only tools** (such as `warlock_status`, `warlock_help`, `warlock_lexicon_find`, `warlock_arcana_impact`, `warlock_pitlord_check`, `warlock_archivist_search`, `warlock_archivist_get`, `warlock_archivist_check`, `warlock_archivist_codemap`, `warlock_archivist_review` with `action: "list"`) execute immediately without mutating the repository.
- **Effectful tools** (such as `warlock_lexicon_init`, `warlock_lexicon_scan`, `warlock_arcana_sync`, `warlock_pitlord_save`, `warlock_archivist_sync`, `warlock_archivist_mv`, `warlock_archivist_undo`, `warlock_archivist_review` with `action: "clear"`, and `warlock_pitlord_scan` when Clippy is enabled) declare their exact side effects and require explicit MCP confirmation before running. Declined or cancelled confirmations leave the checkout untouched.

### Discovering tools and skills inside an agent session

- Call `warlock_help` with `{"topic": "manual"}` for the built-in operator manual.
- Call `warlock_help` with `{"topic": "tools"}` for the full 67-tool catalog.
- Call `warlock_help` with an exact tool name (for example `{"topic": "warlock_archivist_sync"}`) for its description, strict JSON input schema, and declared effects.
- Call `warlock_help` with any skill name (`warlock`, `lexicon`, `arcana`, `pitlord-diagnostics`, `pitlord-policy`, `archivist`) for step-by-step workflow guidance.

### Summary of MCP tool families

| Family | Read-only tools | Approval-gated / effectful tools |
| --- | --- | --- |
| Core | `warlock_status`, `warlock_help` | — |
| Lexicon | `warlock_lexicon_status`, `warlock_lexicon_doctor`, `warlock_lexicon_languages`, `warlock_lexicon_find`, `warlock_lexicon_show`, `warlock_lexicon_refs`, `warlock_lexicon_calls`, `warlock_lexicon_consumers`, `warlock_lexicon_gc_preview`, `warlock_lexicon_watch_status` | `warlock_lexicon_init`, `warlock_lexicon_scan`, `warlock_lexicon_set_languages`, `warlock_lexicon_export`, `warlock_lexicon_consumer_add`, `warlock_lexicon_consumer_remove`, `warlock_lexicon_gc_apply`, `warlock_lexicon_watch_start`, `warlock_lexicon_watch_stop` |
| Arcana | `warlock_arcana_status`, `warlock_arcana_stats`, `warlock_arcana_resolve_symbol`, `warlock_arcana_neighbours`, `warlock_arcana_impact`, `warlock_arcana_paths`, `warlock_arcana_call_chain`, `warlock_arcana_architecture`, `warlock_arcana_unresolved`, `warlock_arcana_diff`, `warlock_arcana_semantic_query` | `warlock_arcana_sync`, `warlock_arcana_import_facts`, `warlock_arcana_update_facts`, `warlock_arcana_compact`, `warlock_arcana_vectorize` |
| Pitlord | `warlock_pitlord_schema`, `warlock_pitlord_validate`, `warlock_pitlord_check`, `warlock_pitlord_analyze`, `warlock_pitlord_scan` (without Clippy), `warlock_pitlord_diff`, `warlock_pitlord_baseline`, `warlock_pitlord_calibrate`, `warlock_pitlord_verify_mutation` | `warlock_pitlord_save`, `warlock_pitlord_scan` (with Clippy or `save_report: true`) |
| Archivist (`scribe`) | `warlock_archivist_status`, `warlock_archivist_check`, `warlock_archivist_search`, `warlock_archivist_get`, `warlock_archivist_codemap`, `warlock_archivist_review` (`list`) | `warlock_archivist_sync`, `warlock_archivist_mv`, `warlock_archivist_undo`, `warlock_archivist_review` (`clear`) |

---

## Common end-to-end workflows

### 1. Onboarding a fresh checkout

1. Run `warlock_status` (or `lexicon status`) to verify adapters and confirm no corrupt snapshot exists.
2. Run `warlock_lexicon_init` (or `lexicon init --register-consumer arcana && arcana sync`) to publish the first Lexicon snapshot and Arcana graph.
3. Run `warlock_archivist_sync` (`{"dry_run": true}` first, or `scribe sync --dry-run`) to preview `INDEX.md` reconciliation and build the initial BM25 documentation index.
4. Run `warlock_pitlord_check` and `warlock_archivist_check` to establish a clean baseline.

### 2. Reviewing a refactor before merging

1. Record the current snapshot IDs via `warlock_status`.
2. Locate target symbols with `warlock_lexicon_find` / `warlock_lexicon_calls`, then trace blast radius with `warlock_arcana_resolve_symbol` → `warlock_arcana_impact`.
3. Search relevant architecture docs with `warlock_archivist_search` and read exact sections with `warlock_archivist_get`.
4. After editing code and docs, run `warlock_lexicon_scan` (which updates Arcana) and `warlock_archivist_sync`.
5. Compare before/after graphs with `warlock_arcana_diff`, policy findings with `warlock_pitlord_diff`, and codemap accuracy with `warlock_archivist_codemap` (`{"action": "verify"}`).

### 3. Troubleshooting and recovery

- **Exit codes & JSON errors:** all four CLIs share the `warlock.diagnostic.v1` JSON error envelope and standardized exit classes (`0` ok, `1` findings, `2` usage error, `3` state error, `7` I/O error). See [Diagnostics and Exit Classes](diagnostics.md).
- **Interrupted Archivist bulk write:** the next `scribe sync` or `scribe watch` run automatically inspects `.warlock/archivist/txn/pending.json` and rolls back any interrupted batch before starting new work.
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
