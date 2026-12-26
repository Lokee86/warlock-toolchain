# Documentation Coverage

Parent index: [Development Documentation](INDEX.md)

## Purpose

Map active Lexicon + Arcana product ownership to canonical current documentation after Grimoire retirement.

## Overview

Current coverage contains two independently usable analysis products plus shared release, documentation, policy, and benchmark infrastructure. Historical Grimoire documentation is retained only as historical evidence and is not listed as an active owner here.

## Product and component coverage

| Boundary | Implementation | Canonical current owner |
| --- | --- | --- |
| CLI failure output and exit codes | `lexicon-cli/src/diagnostics.rs`, `arcana/src/cli_diagnostics.rs`, `pitlord/pitlord-cli/src/diagnostics.rs` | [Diagnostics and exit classes](../reference/diagnostics.md) |
| Lexicon application, selective rebuilds and publication lifecycle | `lexicon-cli/src/`, `lexicon/src/api/`, `lexicon/src/scan/`, `lexicon/src/storage/`, `lexicon/src/repository/` | [Lexicon application](../../lexicon/docs/APPLICATION.md), [Lexicon operator how-to](../../lexicon/docs/HOWTO.md), [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Lexicon Rust migration foundation, storage/publication, materialization, dependency/topology, scan planning, transaction, configuration/repository-state, adapter-host, scope/execution, scan-engine parity, and oracle | `lexicon/src/`, `lexicon/evaluation/rust_migration/` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Lexicon language semantics, including Python calls, Ruby imports and Maven dependencies | `lexicon/src/adapters/`, `lexicon/adapters/`, `lexicon/spec/` | [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md), [Lexicon contracts](../../lexicon/spec/README.md) |
| Python task outcomes, exception handling and Pitlord scan defaults | `lexicon/src/adapters/python/extract/`, `lexicon/src/adapters/python/semantic/`, `pitlord/pitlord-scan/src/semantic_swallowed_error.rs`, `pitlord/pitlord-cli/src/scan_cmds.rs` | [Lexicon](../reference/lexicon.md), [Warlock manual](../reference/warlock-manual.md) |
| Python parsing and arbitrary-precision integer literals | `lexicon/Cargo.toml`, `lexicon/src/adapters/python/`, `lexicon/tests/python_adapter.rs` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Existing generation validation and reuse | `arcana/src/cli_sync_build.rs`, `arcana/src/repository/repository_query_snapshot.rs` | [Arcana sync](../reference/arcana.md) |
| Arcana application and graph lifecycle | `arcana/src/` | [Arcana documentation](../../arcana/docs/README.md) |
| Lexicon â†’ Arcana ingestion | `arcana/src/lexicon/`, `arcana/src/repository/` | [Lexicon contract](../../arcana/docs/LEXICON_CONTRACT.md) |
| C# bundle exclusions, Rust handler identity and typed unresolved reasons | `lexicon/adapters/csharp/Discovery.cs`, `lexicon/src/adapters/rust/semantic_facts.rs`, `arcana/src/repository/unresolved.rs` | [C# adapter](../../lexicon/adapters/csharp/README.md#project-loading), [Rust adapter](../../lexicon/adapters/rust/README.md#error-handlers), [Arcana ingestion](../../arcana/docs/LEXICON_CONTRACT.md) |
| Interstack proof validation, file limits and consumer refresh | `lexicon/src/interstack/proof.rs` | [Incremental interstack refresh](../../lexicon/docs/DEVELOPMENT.md#incremental-interstack-refresh) |
| Incremental scope construction and ignored tool bundles | `lexicon/src/scope.rs`, `lexicon/src/scan/execute.rs`, `lexicon/src/repository/ignore.rs` | [Lexicon application](../../lexicon/docs/APPLICATION.md) |
| Repository state selection, adapter trust and legacy migration | `lexicon/src/config/`, `arcana/src/cli.rs`, `pitlord/pitlord-arcana/src/snapshot.rs`, `warlock-operations/src/workspace.rs` | [State layout and migration](../reference/state-and-migration.md) |
| Archivist move and undo recovery, deleted documents, link edits and ledger publication | `archivist/archivist-core/src/filetxn.rs`, `archivist/archivist-links/src/review.rs`, `archivist/archivist-cli/src/lib.rs` | [Write modes and recovery](../../archivist/docs/README.md#write-modes-and-recovery), [Warlock manual](../reference/warlock-manual.md) |
| Archivist core boundaries, `.archivist/` fallback, auto-`.gitignore`, schema validation, frontmatter, unified metadata/agent ignores, and cache tests | `archivist/archivist-core/`, `archivist/archivist-policy/`, `lexicon/src/repository/ignore.rs`, `pitlord/pitlord-policy/src/filesystem.rs`, `scripts/workflow.py` | [Architecture verification](architecture-verification.md), [Warlock manual](../reference/warlock-manual.md) |
| Stability tiers (including the `1.x` external-adapter boundary freeze for `csharp`/`typescript` subprocess seams), v1.0.0 roadmap, CLI consistency (`arcana sync --repo`, `arcana status`, `pitlord --json`), and full Usage Manual | `STABILITY.md`, `arcana/src/cli.rs`, `arcana/src/cli_status.rs`, `pitlord/pitlord-cli/src/args.rs`, `docs/planning/v1-roadmap.md` | [Stability Policy](../../STABILITY.md), [Warlock manual](../reference/warlock-manual.md), [Road to v1.0.0](../planning/v1-roadmap.md) |
| Release build-provenance attestations and conditional macOS/Windows signing hooks | `.github/workflows/release.yml` (`publish` permissions + `attest-build-provenance`, `build` signing hooks) | [Release workflow](release-workflow.md#build-provenance-and-optional-signing) |
| Shared Warlock build, installation rollback, release and production agent skill | `Cargo.toml`, `scripts/workflow.py`, `scripts/install.py`, `.github/workflows/release.yml`, `skills/lexicon-arcana/SKILL.md` | [Release workflow](release-workflow.md), [Installation](../reference/installation.md) |
| One-command installers, package-manager manifests, and Hermes release pin (manual plus the automated post-release `sync-distribution` PR job) | `install.sh`, `install.ps1`, `scripts/sync_distribution.py`, `packaging/`, `.github/workflows/release.yml` (`sync-distribution`), `scripts/test_distribution.py` | [Installation](../reference/installation.md), [Release workflow](release-workflow.md#post-release-distribution-sync) |
| Warlock stdio MCP lifecycle, approval, native result parity and interrupted scans | `warlock-mcp/src/main.rs`, `warlock-mcp/tests/stdio.rs`, `warlock-mcp/tests/parity/`, `warlock-operations/tests/publication.rs` | [Warlock MCP reference](../reference/warlock-mcp.md), [Lexicon publication and recovery](../../lexicon/docs/ARCHITECTURE.md#publication-and-recovery) |
| `warlock-mcp doctor` toolchain/runtime/repo checks and `warlock-mcp init` per-client config rendering | `warlock-mcp/src/doctor.rs`, `warlock-mcp/src/init.rs`, `warlock-mcp/tests/cli_subcommands.rs` | [Warlock MCP reference](../reference/warlock-mcp.md), [Warlock manual](../reference/warlock-manual.md) |
| Unified `warlock` front-door CLI (`init`, `sync`, `status`, `doctor`, `review`, `watch`, `find`, `impact`, `query`, `ui`, pass-throughs) and `warlock.sync.v1`/`warlock.status.v1`/`warlock.review.v1` schemas | `warlock-cli/src/`, `warlock-cli/tests/cli.rs`, `warlock-cli/src/bin/warlock-test-stub.rs` | [Warlock manual](../reference/warlock-manual.md#warlock-unified-cli-warlock), [Stability Policy](../../STABILITY.md) |
| Linked Warlock operations, setup diagnostics, Archivist MCP tools, and host tool schemas | `warlock-operations/src/`, `arcana/src/operator.rs`, `pitlord/pitlord-cli/src/lib.rs`, `archivist/archivist-cli/src/lib.rs` | [Warlock manual](../reference/warlock-manual.md), [Warlock operator manual](../../warlock-operations/MANUAL.md) |
| Hermes Warlock plugin, v0.5.5 bundle checks, Archivist and catalogue entry generation | `integrations/hermes/`, `scripts/hermes_catalog_entry.py`, `.github/workflows/hermes-plugin.yml` | [Hermes plugin manual](../../integrations/hermes/README.md) |
| Pitlord complexity scanning, source verification, thresholds and universal scan/policy ratchets (including untruncated `dependency-knots` cyclic-edge ratcheting) | `pitlord/pitlord-core/src/complexity.rs`, `pitlord/pitlord-core/src/complexity/`, `pitlord/pitlord-core/src/ratchet.rs`, `pitlord/pitlord-scan/src/analyzer.rs`, `pitlord/pitlord-scan/src/dependency_knots.rs`, `pitlord/pitlord-policy/src/complexity.rs`, `pitlord/pitlord-policy/src/baseline.rs`, `pitlord/pitlord-cli/src/scan_cmds.rs`, `pitlord/pitlord-cli/src/policy_cmds.rs` | [Cyclomatic complexity](architecture-verification.md#cyclomatic-complexity), [Warlock manual](../reference/warlock-manual.md) |
| Architecture enforcement | `tools/pitlord/` | [Architecture verification](architecture-verification.md) |
| Repository-analysis benchmark evidence | `evaluation/` | [Testing and benchmarks](testing-and-benchmarks.md), [Agent benchmark findings](agent-benchmark-findings.md) |
| Snapshot-bound Lexicon dependency topology index, legacy bootstrap and scoped planning | `lexicon/src/storage/dependency_index_*.rs`, `lexicon/src/storage/materialize.rs`, `lexicon/src/storage/store.rs` | [Phase 2 index and acceptance](lexicon-incremental-phase2-2026-10-01.md), [Phase 3 delta and lifecycle](lexicon-incremental-phase3-2026-10-01.md), [Phase 4 isolated legacy bootstrap](lexicon-incremental-phase4-2026-10-01.md), [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md), [Snapshot contract](../../lexicon/spec/snapshots-v1.md) |
| Incremental source additions, deletions, and renames for all six scoped structural adapters (`python`, `rust`, `blood`, `go`, `typescript`, `javascript`) with exact full-scan parity: shared-fact path-invalidation merging, transitive forward context, Go same-package sibling expansion and forward-target re-emission, orphaned `directory` pruning, source-side relative-import staging, shadowed-module re-emission, and fail-closed guards (new Go packages, Go `interface` additions, import-alias configs, unresolved-candidate collisions) | `lexicon/src/scan/planner.rs`, `lexicon/src/scan/planner_changes.rs`, `lexicon/src/scan/script_scope.rs`, `lexicon/src/scan/execute.rs`, `lexicon/src/storage/dependency_support.rs`, `lexicon/src/storage/dependency_index_read.rs`, `lexicon/src/storage/materialize_merge.rs`, `lexicon/tests/incremental_structural.rs`, `lexicon/tests/dependency_topology.rs` | [Lexicon status](../../lexicon/docs/STATUS.md), [Lexicon application](../../lexicon/docs/APPLICATION.md), [Snapshot contract](../../lexicon/spec/snapshots-v1.md), [Behavioral contract matrix](behavioral-contract-matrix.md) |
| Opt-in production Lexicon scan diagnostics, disposable benchmarks and blocked pinned-Hermes acceptance | `lexicon/src/perf.rs`, `lexicon/src/repository/`, `lexicon/src/storage/dependency.rs`, `lexicon/src/scan/`, `lexicon/evaluation/performance/incremental_phase0*.py`, `incremental_phase5_*.py` | [Phase 0 instrumentation](lexicon-incremental-phase0-2026-10-01.md), [Phase 1 Git mirror](lexicon-incremental-phase1-2026-10-01.md), [Phase 5 failed acceptance](lexicon-incremental-phase5-2026-10-01.md), [Lexicon development](../../lexicon/docs/DEVELOPMENT.md) |
| Graph query certainty, file impact seeds and unresolved lookup warnings | `arcana/src/protocol/`, `lexicon/src/lookup/query.rs`, `lexicon-cli/src/commands_lookup.rs` | [Arcana protocol](../../arcana/docs/APPLICATION.md#reachability-and-impact-certainty), [Lexicon commands](../../lexicon/docs/APPLICATION.md#commands) |
| Direct Lexicon lookup (`find`/`show`/`refs`/`calls`), snapshot-bound lookup index, pre-query auto-refresh, `source-state-v1` scanning and recovery, batched watch events, and Interstack contribution proofs, scoped refresh and garbage collection | `lexicon-cli/src/commands_lookup.rs`, `lexicon/src/lookup/`, `lexicon/src/api/scan.rs`, `lexicon/src/repository/source_state.rs`, `lexicon/src/scan/direct.rs`, `lexicon/src/watch/`, `lexicon/src/interstack/proof.rs` | [Lexicon application](../../lexicon/docs/APPLICATION.md), [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md), [Lexicon reference](../reference/lexicon.md), [Lexicon operator how-to](../../lexicon/docs/HOWTO.md) |
| Lexicon source search, snapshot verification and ranked hit limits | `lexicon/src/lookup/grep.rs`, `lexicon-cli/src/commands_lookup.rs` | [Lexicon application](../../lexicon/docs/APPLICATION.md), [Lexicon reference](../reference/lexicon.md) |
| Documentation governance | `.standards/`, `docs-standard*.json`, `scripts/check_docs.py` | [Documentation policy](../documentation-policy.md), [Documentation procedure](../documentation-procedure.md) |
| Archivist documentation engine and `scribe` CLI | `archivist/` (`archivist-core`, `archivist-policy`, `archivist-links`, `archivist-codemap`, `archivist-search`, `archivist-watch`, `archivist-cli`) | [Archivist documentation](../../archivist/docs/README.md) |

## Machine-readable contracts

| Contract | Implementation owner | Canonical current owner |
| --- | --- | --- |
| Lexicon facts, immutable objects, snapshot manifests, and consumer definitions | `lexicon/spec/`, `lexicon/src/facts/`, `lexicon/src/storage/`, `lexicon/src/consumer/` | [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md), [Lexicon application](../../lexicon/docs/APPLICATION.md), [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Lexicon fact-object binary v2 and compatibility rules | `lexicon/src/storage/`, `lexicon/spec/objects-v2.md` | [Fact-object v2](../../lexicon/spec/objects-v2.md), [Lexicon application](../../lexicon/docs/APPLICATION.md), [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Rust call evidence in macro arguments | `lexicon/src/adapters/rust/expr_values.rs`, `lexicon/src/adapters/rust/expr_eval.rs`, `lexicon/src/adapters/rust/macro_scope.rs` | [Rust adapter](../../lexicon/adapters/rust/README.md#calls-in-macro-arguments) |
| Rust-language analysis, Tree-sitter file shards, deterministic merge, cross-file linking, incomplete-source evidence, and unloadable Cargo manifest evidence | `lexicon/src/adapters/rust/`, `lexicon/src/languages/definition.rs` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md), [Lexicon status](../../lexicon/docs/STATUS.md), [Lexicon reference](../reference/lexicon.md), [Arcana ingestion contract](../../arcana/docs/LEXICON_CONTRACT.md) |
| Blood-language analysis, vendored `tree-sitter-blood` grammar, `package.blood`/`workspace.blood` discovery, package-scoped incremental expansion, trait/service `overrides`, `semantic-facts-v1` handler/outcome protocol evidence, and honest unresolved evidence | `lexicon/src/adapters/blood/`, `lexicon/tree-sitter-blood/`, `lexicon/src/languages/definition.rs`, `lexicon/src/scope.rs` | [Blood adapter](../../lexicon/adapters/blood/README.md), [Lexicon status](../../lexicon/docs/STATUS.md) |
| `semantic-facts-v1` adapter coverage across Java, Kotlin, Ruby (error-handling-only scope), Go (observation protocol v3), and C# — capabilities, error-handler/outcome protocol nodes, generated-source suppression, and adapter version bumps | `lexicon/src/adapters/java/semantic.rs`, `lexicon/src/adapters/kotlin/semantic.rs`, `lexicon/src/adapters/ruby/semantic_facts.rs`, `lexicon/adapters/go-semantic/semantic_protocol.go`, `lexicon/src/adapters/go/semantic_protocol_facts.rs`, `lexicon/adapters/csharp/AnalysisSemanticFacts.cs` | [Lexicon status](../../lexicon/docs/STATUS.md), [Go adapter](../../lexicon/docs/GO_ADAPTER.md), [C# adapter](../../lexicon/adapters/csharp/README.md), [Ruby adapter](../../lexicon/adapters/ruby/README.md), [Warlock manual](../reference/warlock-manual.md) |
| Private Go semantic-observation protocol v3, generic frontend transport, native Rust policy/materialization, packaged helper/version boundary, runtime discovery/diagnostics, and installed-tree execution | `lexicon/adapters/go-semantic/`, `lexicon/src/adapters/frontend/`, `lexicon/src/adapters/go/`, `scripts/workflow.py`, `scripts/install.py` | [Go adapter](../../lexicon/docs/GO_ADAPTER.md), [Adapter authoring](../../lexicon/docs/ADAPTER_AUTHORING.md), [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Ruby-language analysis, Tree-sitter declarations, line-based semantic enrichment, expression-closed block tracking, and its source-existence guard for edges and unresolved evidence | `lexicon/src/adapters/ruby/` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md), [Behavioral contract matrix](behavioral-contract-matrix.md) |
| Lexicon v1 snapshot ingestion, including the optional dependency index field | `arcana/src/lexicon/`, `scripts/workflow.py` | [Arcana ingestion contract](../../arcana/docs/LEXICON_CONTRACT.md), [Release workflow](release-workflow.md) |
| `arcana.query.v1` | `arcana/src/protocol/` | [Arcana application](../../arcana/docs/APPLICATION.md), [Arcana architecture](../../arcana/docs/ARCHITECTURE.md) |
| Arcana graph traversal APIs | `arcana/src/traversal.rs` | [Traversal API](../../arcana/docs/ARCHITECTURE.md#traversal-api) |
| Arcana repository, binary repository-store, graph, snapshot, and overlay formats | `arcana/src/repository/`, `arcana/src/repository_store/`, `arcana/src/storage/`, `arcana/src/snapshot/` | [Repository snapshots](../../arcana/docs/repository-snapshots.md), [Arcana architecture](../../arcana/docs/ARCHITECTURE.md) |
| Optional Arcana semantic graph index | `arcana/src/vector/` | [Arcana vector index](../../arcana/docs/vector-index.md) |

`grimoire.discovery.v1`, Grimoire MCP framing, stable discovery handles, investigation sessions, document-vector manifests, and Grimoire repository-state contracts are retired historical interfaces. They have no active implementation owner.

## Stateful flows

| Flow | Canonical current owner |
| --- | --- |
| State path validation and write refusal | [Lexicon application](../../lexicon/docs/APPLICATION.md#transaction-and-recovery), [Arcana application](../../arcana/docs/APPLICATION.md#sync) |
| Lexicon analysis, immutable publication, recovery, and incremental scan | [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md), [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Arcana warning handling, `sync --fail-on-warnings`, Warlock watch reports and Pitlord source verification | [Arcana application](../../arcana/docs/APPLICATION.md), [Arcana sync](../reference/arcana.md), [State layout and migration](../reference/state-and-migration.md) |
| Arcana verified ingestion, graph publication, overlays, and compaction | [Arcana architecture](../../arcana/docs/ARCHITECTURE.md), [Repository snapshots](../../arcana/docs/repository-snapshots.md) |
| Combined build, protocol verification, packaging and installation of all five executables on Windows and Linux x86-64 and macOS Apple Silicon and Intel | [Release workflow](release-workflow.md) |
| Higher-level agent/task/context orchestration | Warlock or another consumer; not owned by this repository |

## Interactive query runtime

`arcana/src/repository/repository_query_snapshot.rs`, `arcana/src/repository/architecture.rs`, `repository_store/reader_file_queries.rs`, and `repository_store/search_scratch.rs` own immutable query generations, persisted index reads, bulk section-buffered node entry loading (`load_entries` / `load_node_kinds_and_paths`), bounded scans, and temporary search scratch. Canonical contracts are [Repository snapshots](../../arcana/docs/repository-snapshots.md), [Arcana architecture](../../arcana/docs/ARCHITECTURE.md), and [Arcana development](../../arcana/docs/DEVELOPMENT.md). Workspace owns downstream child-process session reuse.

## Metadata inspection lifetime

Arcana owns transferable validated metadata access in `arcana/src/repository/repository_metadata_reader.rs` and `repository_query_snapshot.rs`. The contract is [Repository snapshots](../../arcana/docs/repository-snapshots.md). Consumers own render-generation associations, synchronization, invalidation and request coordination; the API retains no projection graph.

## Code map

| Concern | Primary implementation | Related verification |
| --- | --- | --- |
| Root Cargo workspace and licensing | [Cargo.toml](../../Cargo.toml), [Cargo.lock](../../Cargo.lock), [LICENSE.md](../../LICENSE.md), [LICENSING.md](../../LICENSING.md), [CONTRIBUTING.md](../../CONTRIBUTING.md) | `cargo test --workspace --all-targets --locked` |
| Shared documentation policy | `.standards/docs_policy/`, [docs-standard.json](../../docs-standard.json), [docs-standard.lexicon.json](../../docs-standard.lexicon.json), [docs-standard.arcana.json](../../docs-standard.arcana.json) | documentation-standard CI and `scripts/check_docs.py` |
| Architecture policy | [tools/pitlord/policy.json](../../tools/pitlord/policy.json), [tools/pitlord/repository.json](../../tools/pitlord/repository.json), [tools/pitlord/imports.json](../../tools/pitlord/imports.json), `scripts/check_architecture.py` | [Pinned CI and local verification](architecture-verification.md#workflow-integration) and `scripts/test_architecture.py` |
| Warlock self-review | `scripts/self_review.py`, `scripts/test_self_review.py`, [repository ignores](../../.lexiconignore) | [Local impact, checks and CI reports](warlock-self-review.md) |
| Pull request tests, Rust formatting and Clippy | [.github/workflows/ci.yml](../../.github/workflows/ci.yml), `scripts/workflow.py` | [Linux, Windows, and macOS checks](release-workflow.md#pull-request-checks), [Local verification](../../CONTRIBUTING.md#verification-before-submitting-a-pull-request) |
| Pitlord Rust workspace crates | `pitlord/` (`pitlord-core`, `pitlord-arcana`, `pitlord-policy`, `pitlord-scan`, `pitlord-docguard`, `pitlord-calibrate`, `pitlord-report`, `pitlord-cli`) | `cargo test -p pitlord-* --all-targets --locked` |
| Archivist Rust workspace crates (`scribe`) | `archivist/` (`archivist-core`, `archivist-policy`, `archivist-links`, `archivist-codemap`, `archivist-search`, `archivist-watch`, `archivist-cli`) | `cargo test -p archivist-* --all-targets --locked` |
| Checkout and release installation, runtime adapter destinations and the installed L+A skill | `scripts/workflow.py`, `scripts/install.py`, [skills/lexicon-arcana/SKILL.md](../../skills/lexicon-arcana/SKILL.md) | `scripts/test_workflow.py` and Pitlord policy |
| Lexicon | `lexicon/` | Lexicon package and adapter tests, including [parallel Ruby fixture checks](../../lexicon/docs/DEVELOPMENT.md#focused-rust-verification) |
| Arcana | `arcana/` | Arcana Cargo tests and protocol capability check |
| Benchmark evidence | `evaluation/benchmark_collection.py`, `scripts/process_rss.py`, `scripts/arcana_sync_profile.py`, `scripts/lexicon_lifecycle_baseline.py`, `scripts/benchmark_scale.py` | [Lexicon scale benchmark](testing-and-benchmarks.md#lexicon-scale-benchmark), [Reading benchmark results](testing-and-benchmarks.md#benchmark-results), `scripts/test_benchmark_scale.py`, `scripts/test_advisories.py` |

## Related docs

- [Behavioral contract matrix](behavioral-contract-matrix.md)
- [Component architecture](../architecture/components.md)
- [Analysis stack](../architecture/analysis-stack.md)
- [Architecture verification](architecture-verification.md)

## Notes

Update this map when an active public command, machine-readable contract, stateful flow, release surface, or component boundary changes. Do not add retired Grimoire responsibilities back as active owners merely to preserve historical documentation shape.
