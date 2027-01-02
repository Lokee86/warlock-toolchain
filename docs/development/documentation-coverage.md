# Documentation Coverage

Parent index: [Development Documentation](INDEX.md)

## Purpose

Map active Warlock Toolchain product ownership to canonical current documentation after Grimoire retirement.

## Overview

Arcana owns repository analysis and publication. Lexicon provides reusable language adapters. Pitlord, Archivist (`scribe`), Warlock Operations/MCP, the unified CLI, and optional GUI consume the published evidence.

## Product and component coverage

| Boundary | Implementation | Canonical current owner |
| --- | --- | --- |
| Cerberus editing and verification | `cerberus/src/`, `warlock-operations/src/cerberus.json` | [Cerberus](../reference/cerberus.md), [CLI manual](../../man/cerberus.1), [MCP](../reference/warlock-mcp.md) |
| Arcana repository analysis, publication, and recovery | `arcana/src/managed/`, `arcana/src/publication.rs`, `arcana/index/src/` | [Arcana architecture](../../arcana/docs/ARCHITECTURE.md), `arcana/tests/managed_publication.rs` |
| Lexicon language adapters and facts | `lexicon/src/adapters/`, `lexicon/src/facts/` | [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md), `lexicon/tests/` |
| Arcana lookup, verified reuse and graph protocol | `arcana/src/commands/`, `arcana/index/src/lookup/`, `arcana/graph/src/` | [Arcana reference](../reference/arcana.md), [Repository snapshots](../../arcana/docs/repository-snapshots.md), `arcana/src/commands/lookup_tests.rs`, `arcana/index/tests/lookup.rs` |
| Lexicon Rust migration foundation, storage/publication, materialization, dependency/topology, scan planning, transaction, configuration/repository-state, adapter-host, scope/execution, scan-engine parity, and oracle | `lexicon/src/`, `lexicon/evaluation/rust_migration/` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Lexicon language semantics, including Python calls, Ruby imports and Maven dependencies, plus Blood workspace ownership and dependency origins | `lexicon/src/adapters/`, `lexicon/adapters/`, `lexicon/spec/` | [Lexicon architecture](../../lexicon/docs/ARCHITECTURE.md), [Lexicon contracts](../../lexicon/spec/README.md), [Blood adapter](../../lexicon/adapters/blood/README.md), [Blood adapter tests](../../lexicon/tests/blood_adapter.rs) |
| C# adapter project loading, Warlock state/bundle exclusions, and Windows MSBuild worker cleanup | `lexicon/adapters/csharp/` | [C# adapter](../../lexicon/adapters/csharp/README.md), [Lexicon reference](../reference/lexicon.md) |
| Python task outcomes, exception handling and Pitlord scan defaults | `lexicon/src/adapters/python/extract/`, `lexicon/src/adapters/python/semantic/`, `pitlord/pitlord-scan/src/semantic_swallowed_error.rs`, `pitlord/pitlord-cli/src/scan_cmds.rs` | [Lexicon](../reference/lexicon.md), [Warlock manual](../reference/warlock-manual.md) |
| Python incremental scope and caller context | `lexicon/src/adapters/python/scope.rs`, `arcana/index/src/scope.rs`, `arcana/index/src/storage/dependency_index_read.rs` | [Lexicon](../reference/lexicon.md), [Arcana managed deltas](../../arcana/docs/ARCHITECTURE.md#managed-delta) |
| Python parsing and arbitrary-precision integer literals | `lexicon/Cargo.toml`, `lexicon/src/adapters/python/`, `lexicon/tests/python_adapter.rs` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Archivist move and undo recovery, deleted documents, link edits and ledger publication | `archivist/archivist-core/src/filetxn.rs`, `archivist/archivist-links/src/review.rs`, `archivist/archivist-cli/src/lib.rs` | [Write modes and recovery](../../archivist/docs/README.md#write-modes-and-recovery), [Warlock manual](../reference/warlock-manual.md) |
| Stability tiers (including the `1.x` external-adapter boundary freeze for `csharp`/`typescript` subprocess seams), v1.0.0 roadmap, CLI consistency (`arcana scan --repo`, `arcana status`, `pitlord --json`), and full Usage Manual | `STABILITY.md`, `arcana/src/cli.rs`, `arcana/src/cli_status.rs`, `pitlord/pitlord-cli/src/args.rs`, `docs/planning/v1-roadmap.md` | [Stability Policy](../../STABILITY.md), [Warlock manual](../reference/warlock-manual.md), [Road to v1.0.0](../planning/v1-roadmap.md) |
| Release build-provenance attestations and conditional macOS/Windows signing hooks | `.github/workflows/release.yml` (`publish` permissions + `attest-build-provenance`, `build` signing hooks) | [Release workflow](release-workflow.md#build-provenance-and-optional-signing) |
| Shared Warlock build, installation rollback, release and production agent skill | `Cargo.toml`, `scripts/workflow.py`, `scripts/install.py`, `.github/workflows/release.yml`, `skills/lexicon-arcana/SKILL.md` | [Release workflow](release-workflow.md), [Installation](../reference/installation.md) |
| One-command installers, package-manager manifests, and Hermes release pin (manual plus the automated post-release `sync-distribution` PR job and `scripts/open_sync_pr.py` fallback) | `install.sh`, `install.ps1`, `scripts/sync_distribution.py`, `scripts/open_sync_pr.py`, `packaging/`, `.github/workflows/release.yml` (`sync-distribution`), `scripts/test_distribution.py` | [Installation](../reference/installation.md), [Release workflow](release-workflow.md#post-release-distribution-sync) |
| Nix flake packages for the CLI bundle, adapters and optional GUI | `flake.nix`, `nix/` | [Installation](../reference/installation.md#nix-flake) |
| Managed packed symbol lookups, shared-node adapter labels, pinned MCP requests and CLI parity | `arcana/src/managed/store.rs`, `arcana/src/projection/origins.rs`, `warlock-operations/src/analysis.rs`, `arcana/src/commands/commands_lookup.rs`, `arcana/graph/src/repository_store/packed_symbols.rs` | [Managed symbol lookups](../../arcana/docs/repository-snapshots.md#managed-symbol-lookups), `arcana/tests/packed_lookup.rs`, `arcana/src/projection/tests/mixed.rs`, `arcana/src/commands/lookup_tests.rs` |
| Warlock stdio MCP lifecycle, approval, native result parity and interrupted scans | `warlock-mcp/src/main.rs`, `warlock-mcp/tests/stdio.rs`, `warlock-mcp/tests/parity/`, `warlock-operations/tests/publication.rs` | [Warlock MCP reference](../reference/warlock-mcp.md), [Lexicon publication and recovery](../../lexicon/docs/ARCHITECTURE.md#publication-and-recovery) |
| `warlock-mcp doctor` toolchain/runtime/repo checks and `warlock-mcp init` per-client config rendering | `warlock-mcp/src/doctor.rs`, `warlock-mcp/src/init.rs`, `warlock-mcp/tests/cli_subcommands.rs` | [Warlock MCP reference](../reference/warlock-mcp.md), [Warlock manual](../reference/warlock-manual.md) |
| Optional native `iced` GUI with three themes, an orbiting 3D map with depth cues for architecture, interstack connections and regional what-if change effects, file and symbol search with callable targets, combined node filters, scoped totals and hover explanations, architecture and semantic Pitlord overlays, blast radius and shortest directed call-path tracing, neighborhood isolation, back/forward selection history, Explore · Source reader with in-file symbols/callers/findings, Decisions · ADR browser, Territories and Symbols views, read-only diagnostics, Status with live auto-reload, explicit initialization, snapshot reload with custom store support, and strict `--bundle` resolution before or after `ui` | `warlock-ui/src/`, `warlock-ui/tests/cli.rs` | [Warlock manual](../reference/warlock-manual.md#optional-native-gui-warlock-ui), [Desktop controls and shortcuts](../reference/desktop-controls.md), [GUI counts](../reference/gui-counts.md), [Map walkthrough](../assets/INDEX.md), [Road to v1.0.0](../planning/v1-roadmap.md) |
| Optional, separately built `warlock` CLI and `warlock.sync.v2`/`warlock.status.v2`/`warlock.review.v2` schemas | `warlock-cli/src/`, `warlock-cli/tests/cli.rs`, `warlock-cli/src/bin/warlock-test-stub.rs` | [Warlock manual](../reference/warlock-manual.md#warlock-unified-cli-warlock), [Stability Policy](../../STABILITY.md) |
| Linked Warlock operations, setup diagnostics, Archivist MCP tools, and host tool schemas | `warlock-operations/src/`, `arcana/src/operator.rs`, `pitlord/pitlord-cli/src/lib.rs`, `archivist/archivist-cli/src/lib.rs` | [Warlock manual](../reference/warlock-manual.md), [Warlock operator manual](../../warlock-operations/MANUAL.md) |
| Hermes Warlock plugin, pinned bundle checks, Archivist and catalogue submission | `integrations/hermes/`, `scripts/hermes_catalog_entry.py`, `scripts/submit_hermes_catalog.py`, `.github/workflows/hermes-plugin.yml` | [Hermes plugin manual](../../integrations/hermes/README.md), [Catalogue submission](hermes-plugin.md#catalogue-submission) |
| Pitlord complexity scanning, live snapshot verification with `--verify-current`, thresholds and universal scan/policy ratchets (including untruncated `dependency-knots` cyclic-edge ratcheting) | `pitlord/pitlord-arcana/src/snapshot.rs`, `pitlord/pitlord-core/src/complexity.rs`, `pitlord/pitlord-core/src/complexity/`, `pitlord/pitlord-core/src/ratchet.rs`, `pitlord/pitlord-scan/src/analyzer.rs`, `pitlord/pitlord-scan/src/dependency_knots.rs`, `pitlord/pitlord-policy/src/complexity.rs`, `pitlord/pitlord-policy/src/baseline.rs`, `pitlord/pitlord-cli/src/scan_cmds.rs`, `pitlord/pitlord-cli/src/policy_cmds.rs` | [Cyclomatic complexity](architecture-verification.md#cyclomatic-complexity), [Warlock manual](../reference/warlock-manual.md) |
| Architecture enforcement | `tools/pitlord/` | [Architecture verification](architecture-verification.md) |
| Repository-analysis benchmark evidence | `evaluation/` | [Testing and benchmarks](testing-and-benchmarks.md), [Agent benchmark findings](agent-benchmark-findings.md) |
| Documentation governance | `.standards/`, `docs-standard*.json`, `scripts/check_docs.py` | [Documentation policy](../documentation-policy.md), [Documentation procedure](../documentation-procedure.md) |
| Archivist documentation engine and `scribe` CLI including `check --no-write-cache`, subsystem selectors, `--changed-from` staleness, codemap path/coverage drift gates (workspace coverage honors Cargo `[workspace].exclude` for glob-expanded members while `ignore_members` stays additive), managed codemap blocks, review decisions, and `init`/`new`/`config`/`schema` setup | `archivist/` (`archivist-core`, `archivist-policy`, `archivist-links`, `archivist-codemap`, `archivist-search`, `archivist-watch`, `archivist-cli`) | [Archivist documentation](../../archivist/docs/README.md) |

## Machine-readable contracts

| Contract | Implementation owner | Canonical current owner |
| --- | --- | --- |
| Rust call evidence in macro arguments | `lexicon/src/adapters/rust/expr_values.rs`, `lexicon/src/adapters/rust/expr_eval.rs`, `lexicon/src/adapters/rust/macro_scope.rs` | [Rust adapter](../../lexicon/adapters/rust/README.md#calls-in-macro-arguments) |
| Rust-language analysis, Tree-sitter file shards, deterministic merge, cross-file linking, module implementation dependency ownership, Cargo target identity and path-dependency endpoints, incomplete-source evidence, and unloadable Cargo manifest evidence | `lexicon/src/adapters/rust/`, `lexicon/adapters/rust/`, `lexicon/src/languages/definition.rs` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md), [Lexicon status](../../lexicon/docs/STATUS.md), [Lexicon reference](../reference/lexicon.md), [Rust adapter](../../lexicon/adapters/rust/README.md), [Dependency semantics](../../lexicon/docs/DEPENDENCY_SEMANTICS.md), [Behavioral contract matrix](behavioral-contract-matrix.md), [Arcana ingestion contract](../../arcana/docs/LEXICON_CONTRACT.md) |
| `semantic-facts-v1` adapter coverage across Java, Kotlin, Ruby (error-handling-only scope), Go (observation protocol v3), and C# — capabilities, error-handler/outcome protocol nodes, generated-source suppression, and adapter version bumps | `lexicon/src/adapters/java/semantic.rs`, `lexicon/src/adapters/kotlin/semantic.rs`, `lexicon/src/adapters/ruby/semantic_facts.rs`, `lexicon/adapters/go-semantic/semantic_protocol.go`, `lexicon/src/adapters/go/semantic_protocol_facts.rs`, `lexicon/adapters/csharp/AnalysisSemanticFacts.cs` | [Lexicon status](../../lexicon/docs/STATUS.md), [Go adapter](../../lexicon/docs/GO_ADAPTER.md), [C# adapter](../../lexicon/adapters/csharp/README.md), [Ruby adapter](../../lexicon/adapters/ruby/README.md), [Warlock manual](../reference/warlock-manual.md) |
| Private Go semantic-observation protocol v3, Go `Test` naming classification, scoped conversion targets, generic frontend transport, native Rust policy/materialization, packaged helper/version boundary, runtime discovery/diagnostics, and installed-tree execution | `lexicon/adapters/go-semantic/`, `lexicon/src/adapters/frontend/`, `lexicon/src/adapters/go/`, `scripts/workflow.py`, `scripts/install.py` | [Go adapter](../../lexicon/docs/GO_ADAPTER.md), [Adapter authoring](../../lexicon/docs/ADAPTER_AUTHORING.md), [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md) |
| Ruby-language analysis, Tree-sitter declarations, line-based semantic enrichment, expression-closed block tracking, and its source-existence guard for edges and unresolved evidence | `lexicon/src/adapters/ruby/` | [Lexicon Rust migration](../../lexicon/docs/RUST_MIGRATION.md), [Behavioral contract matrix](behavioral-contract-matrix.md) |

`grimoire.discovery.v1`, Grimoire MCP framing, stable discovery handles, investigation sessions, document-vector manifests, and Grimoire repository-state contracts are retired historical interfaces. They have no active implementation owner.

## Stateful flows

| Flow | Canonical current owner |
| --- | --- |
| State selection, incremental scan, publication, recovery and current-source checks | [Arcana application](../../arcana/docs/APPLICATION.md), [State layout and migration](../reference/state-and-migration.md) |
| Adapter exclusions, dispatch and manifest inputs | [Lexicon semantic acceptance](../../lexicon/docs/SEMANTIC_ACCEPTANCE.md) |
| Live policy checks and filtered scan ratchets | [Warlock manual](../reference/warlock-manual.md), [Operations](../../warlock-operations/MANUAL.md) |
| Documentation cache invalidation and undoable writes | [Archivist](../../archivist/docs/README.md) |
| Combined build, protocol verification, packaging and installation of the [bundled commands](../reference/installation.md#overview) on Windows and Linux x86-64 and macOS Apple Silicon and Intel | [Release workflow](release-workflow.md) |
| Higher-level agent/task/context orchestration | Warlock or another consumer; not owned by this repository |

## Interactive query runtime

Arcana owns immutable query generations, persisted index reads and bounded graph traversal in `arcana/index/src/` and `arcana/graph/src/`. Readers pin a generation across related queries.

## Metadata inspection lifetime

Arcana owns validated metadata access and pinned publication lifetimes. See [Repository snapshots](../../arcana/docs/repository-snapshots.md).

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
| Warlock Operations library and stdio MCP server | `warlock-operations/`, `warlock-mcp/` | `cargo test -p warlock-operations -p warlock-mcp --all-targets --locked` |
| Unified `warlock` CLI and optional `warlock-ui` GUI | `warlock-cli/`, `warlock-ui/` | `cargo test -p warlock-cli -p warlock-ui --all-targets --locked` |
| [Command help and output controls](../reference/warlock-manual.md#command-help-and-output) across all six executables | `warlock-cli-support/`, each executable's command topics and [manual pages](../../man) | Shared flag parser tests, component CLI tests and `warlock-mcp/tests/stdio.rs` |
| Package-manager manifests, one-command installers, Hermes plugin, and post-release sync PR fallback | `packaging/`, `integrations/hermes/`, [install.sh](../../install.sh), [install.ps1](../../install.ps1), `scripts/sync_distribution.py`, `scripts/open_sync_pr.py` | `scripts/test_distribution.py`, `tests/test_hermes_warlock.py` |
| Checkout and release installation, runtime adapter destinations and the installed L+A skill | `scripts/workflow.py`, `scripts/install.py`, [skills/lexicon-arcana/SKILL.md](../../skills/lexicon-arcana/SKILL.md) | `scripts/test_workflow.py` and Pitlord policy |
| Manual pages for bundled commands and optional tools, with [installation and lookup](../reference/installation.md#manual-pages) per component | [man](../../man), `scripts/workflow.py`, `scripts/install.py`, [install.sh](../../install.sh), [install.ps1](../../install.ps1), `packaging/homebrew/warlock-toolchain.rb` | `scripts/check_docs.py` man-page drift check and `scripts/test_workflow.py` |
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

## Historical pre-cutover coverage

These entries record earlier contracts and their original test or documentation paths. Retired paths describe the previous implementation and do not define current guarantees.

- CLI failure output and exit codes · `lexicon-cli/src/diagnostics.rs`, `arcana/src/cli_diagnostics.rs`, `pitlord/pitlord-cli/src/diagnostics.rs` · Diagnostics and exit classes
- Lexicon application, selective rebuilds and publication lifecycle · `lexicon-cli/src/`, `lexicon/src/api/`, `lexicon/src/scan/`, `lexicon/src/storage/`, `lexicon/src/repository/` · Lexicon application, Lexicon operator how-to, Lexicon Rust migration
- Existing generation validation and reuse · `arcana/src/cli_sync_build.rs`, `arcana/src/repository/repository_query_snapshot.rs` · Arcana sync
- Arcana application and graph lifecycle · `arcana/src/` · Arcana documentation
- Lexicon â†’ Arcana ingestion · `arcana/src/lexicon/`, `arcana/src/repository/` · Lexicon contract
- C# bundle exclusions, Rust handler identity and typed unresolved reasons · `lexicon/adapters/csharp/Discovery.cs`, `lexicon/src/adapters/rust/semantic_facts.rs`, `arcana/src/repository/unresolved.rs` · C# adapter, Rust adapter, Arcana ingestion
- Interstack proof validation, file limits and consumer refresh · `lexicon/src/interstack/proof.rs` · Incremental interstack refresh
- Go discovery, module caches, fixtures and helper errors · `lexicon/src/adapters/go/discovery.rs`, `lexicon/src/repository/ignore.rs`, `lexicon/src/interstack/source.rs`, `lexicon/src/adapters/frontend/runner.rs` · Go source discovery
- Incremental scope construction and ignored tool bundles · `lexicon/src/scope.rs`, `lexicon/src/scan/execute.rs`, `lexicon/src/repository/ignore.rs` · Lexicon application
- Repository state selection, adapter trust and legacy migration · `lexicon/src/config/`, `arcana/src/cli.rs`, `pitlord/pitlord-arcana/src/snapshot.rs`, `warlock-operations/src/workspace.rs` · State layout and migration
- Archivist core boundaries, `.archivist/` fallback, auto-`.gitignore`, schema validation, frontmatter, unified metadata/agent ignores, and cache tests · `archivist/archivist-core/`, `archivist/archivist-policy/`, `lexicon/src/repository/ignore.rs`, `pitlord/pitlord-policy/src/filesystem.rs`, `scripts/workflow.py` · Architecture verification, Warlock manual
- Snapshot-bound Lexicon dependency topology index, legacy bootstrap and scoped planning · `lexicon/src/storage/dependency_index_*.rs`, `lexicon/src/storage/materialize.rs`, `lexicon/src/storage/store.rs` · Phase 2 index and acceptance, Phase 3 delta and lifecycle, Phase 4 isolated legacy bootstrap, Lexicon architecture, Snapshot contract
- Incremental source additions, deletions, and renames for all six scoped structural adapters (`python`, `rust`, `blood`, `go`, `typescript`, `javascript`) with exact full-scan parity: shared-fact path-invalidation merging, transitive forward context, Go same-package sibling expansion and forward-target re-emission, orphaned `directory` pruning, source-side relative-import staging, shadowed-module re-emission, and fail-closed guards (new Go packages, Go `interface` additions, import-alias configs, unresolved-candidate collisions) · `lexicon/src/scan/planner.rs`, `lexicon/src/scan/planner_changes.rs`, `lexicon/src/scan/script_scope.rs`, `lexicon/src/scan/execute.rs`, `lexicon/src/storage/dependency_support.rs`, `lexicon/src/storage/dependency_index_read.rs`, `lexicon/src/storage/materialize_merge.rs`, `lexicon/tests/incremental_structural.rs`, `lexicon/tests/dependency_topology.rs` · Lexicon status, Lexicon application, Snapshot contract, Behavioral contract matrix
- Opt-in production Lexicon scan diagnostics, disposable benchmarks and blocked pinned-Hermes acceptance · `lexicon/src/perf.rs`, `lexicon/src/repository/`, `lexicon/src/storage/dependency.rs`, `lexicon/src/scan/`, `lexicon/evaluation/performance/incremental_phase0*.py`, `incremental_phase5_*.py` · Phase 0 instrumentation, Phase 1 Git mirror, Phase 5 failed acceptance, Lexicon development
- Graph query certainty, file impact seeds and unresolved lookup warnings · `arcana/src/protocol/`, `lexicon/src/lookup/query.rs`, `lexicon-cli/src/commands_lookup.rs` · Arcana protocol, Lexicon commands
- Direct Lexicon lookup (`find`/`show`/`refs`/`calls`), snapshot-bound lookup index, pre-query auto-refresh, `source-state-v1` scanning and recovery, batched watch events, and Interstack contribution proofs, scoped refresh and garbage collection · `lexicon-cli/src/commands_lookup.rs`, `lexicon/src/lookup/`, `lexicon/src/api/scan.rs`, `lexicon/src/repository/source_state.rs`, `lexicon/src/scan/direct.rs`, `lexicon/src/watch/`, `lexicon/src/interstack/proof.rs` · Lexicon application, Lexicon architecture, Lexicon reference, Lexicon operator how-to
- Lexicon source search, snapshot verification and ranked hit limits · `lexicon/src/lookup/grep.rs`, `lexicon-cli/src/commands_lookup.rs` · Lexicon application, Lexicon reference
- Lexicon normalized declaration facts (`declaration-facts-v1`), verification capability reporting, and the stateless `inspect` artifact command (`lexicon.artifact-inspect.v1`) · `lexicon/src/facts/declaration.rs`, `lexicon/src/adapters/capabilities.rs`, `lexicon/src/inspect.rs`, `lexicon-cli/src/commands_inspect.rs`, `lexicon/tests/declaration_inspection.rs` · Declaration facts spec, Lexicon status, Lexicon operator how-to
- Lexicon facts, immutable objects, snapshot manifests, and consumer definitions · `lexicon/spec/`, `lexicon/src/facts/`, `lexicon/src/storage/`, `lexicon/src/consumer/` · Lexicon architecture, Lexicon application, Lexicon Rust migration
- Lexicon fact-object binary v2 and compatibility rules · `lexicon/src/storage/`, `lexicon/spec/objects-v2.md` · Fact-object v2, Lexicon application, Lexicon Rust migration
- Blood-language analysis, vendored `tree-sitter-blood` grammar, `package.blood`/`workspace.blood` discovery, package-scoped incremental expansion, trait/service `overrides`, `semantic-facts-v1` handler/outcome protocol evidence, and honest unresolved evidence · `lexicon/src/adapters/blood/`, `lexicon/tree-sitter-blood/`, `lexicon/src/languages/definition.rs`, `lexicon/src/scope.rs` · Blood adapter, Lexicon status
- Lexicon v1 snapshot ingestion, including the optional dependency index field · `arcana/src/lexicon/`, `scripts/workflow.py` · Arcana ingestion contract, Release workflow
- `arcana.query.v1` · `arcana/src/protocol/` · Arcana application, Arcana architecture
- Arcana graph traversal APIs · `arcana/src/traversal.rs` · Traversal API
- Arcana repository, binary repository-store, graph, snapshot, and overlay formats · `arcana/src/repository/`, `arcana/src/repository_store/`, `arcana/src/storage/`, `arcana/src/snapshot/` · Repository snapshots, Arcana architecture
- Optional Arcana semantic graph index · `arcana/src/vector/` · Arcana vector index
