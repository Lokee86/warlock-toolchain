# Behavioral Contract Matrix

Parent index: [Development Documentation](INDEX.md)

## Purpose

Map active Lexicon + Arcana invariants to focused tests and release gates.

## Overview

The matrix protects independently usable component boundaries, immutable publication, graph compatibility, deterministic release composition, and documentation/architecture governance. Retired Grimoire discovery behavior is historical evidence rather than a compatibility target.

## Contracts

| Contract | Primary verification owner |
| --- | --- |
| CLI errors preserve human output by default and pair JSON diagnostics with the process exit class when requested | `lexicon-cli/src/lib.rs`, `arcana/src/cli_diagnostics.rs`, `pitlord/pitlord-cli/tests/diagnostics.rs` |
| Lexicon adapters integrate the authoritative language frontend and own normalized semantic facts | Lexicon adapter, frontend-boundary, contract, scan, and publication tests |
| Rust migration preserves facts-v1 identities, validation, ordering, and canonical JSONL against pinned historical oracles; the Go language adapter additionally preserves its frozen semantic fixture corpus byte-for-byte | `lexicon/tests/facts_contract.rs`, `lexicon/src/identity.rs` tests, `lexicon/evaluation/rust_migration/compare.py`, and `lexicon/src/adapters/go/oracle_parity_tests.rs` |
| The private Go semantic-helper protocol is versioned, fail-closed, repository-relative, and independent of facts-v1 IDs and persistence state | `lexicon/adapters/go-semantic/protocol_test.go`, `lexicon/src/adapters/go/protocol.rs`, and native protocol/fact validation tests |
| Native Go adapter ownership is Rust-side; the generic frontend runner validates protocol framing, bounds stderr, never owns Go semantics, and the Go boundary validates helper versions, packages `lexicon-go-semantic[.exe]`, and fails explicitly when the required Go toolchain is absent | `lexicon/src/adapters/frontend/`, `lexicon/src/adapters/go/tests.rs`, `lexicon/tests/go_packaged_runtime.rs`, `lexicon/adapters/go-semantic/runtime_test.go`, and `scripts/test_workflow.py` |
| Go repository discovery, exclusions, module ownership, repository identity, and repository/directory/file facts are Rust-owned and preserve the frozen Go oracle | `lexicon/src/adapters/go/discovery_tests.rs`, `discovery_boundary_tests.rs`, and the frozen Go oracle goldens |
| Go structural/compiler observations live in the private semantic helper without Lexicon IDs/facts ownership; Rust materializes package/import/type/callable/closure declarations and preserves inactive build-tag variants | `lexicon/adapters/go-semantic/`, `lexicon/src/adapters/go/semantic_facts*.rs`, `seam_reconciliation_tests.rs`, and the frozen oracle suite |
| Rust owns canonical Go identity strings, semantic-prefix ÃƒÂ¢Ã¢â‚¬Â Ã¢â‚¬â„¢ Lexicon-kind mapping, `_test` namespace canonicalization, and final node SHA generation; absolute checkout paths never enter identities | `lexicon/src/adapters/go/identities.rs`, `semantic_identity_policy.rs`, identity tests, seam reconciliation, and frozen node-ID oracle parity |
| The private Go helper owns typed package/type indexing with test-enabled `go/packages`, generic origins, alias unwrapping, completed interfaces, pointer/value method sets, Rust-inventory target filtering, and structured diagnostics | `lexicon/adapters/go-semantic/semantic_index*.go`, `semantic_targets.go`, `semantic_types.go`, helper typed-index and package tests |
| Go typed relationships are helper-reported observations and Rust-owned Lexicon edges; Rust maps relationship policy while preserving ownership, external/stdlib contracts, endpoint validity, and no-implements-self-edge invariants | `lexicon/adapters/go-semantic/semantic_relationship*.go`, `lexicon/src/adapters/go/semantic_relationship_facts.rs`, `semantic_policy.rs`, `relationship_tests.rs`, and frozen oracle parity |
| Go typed calls are helper-reported callsite evidence and Rust-owned facts; Rust owns canonical target identity, definite/possible/conversion relation policy, target representation, unresolved reasons, and final materialization while preserving source spans and compiler evidence | `lexicon/adapters/go-semantic/semantic_call*.go`, `lexicon/src/adapters/go/semantic_call*.rs`, `semantic_identity_policy.rs`, `semantic_policy.rs`, helper call tests, and exact frozen-oracle parity |
| Go SSA/VTA remains the semantic authority for higher-order dispatch without algorithmic cleanup; function variables, callbacks, returned functions, method values, interface invokes, closure call targets, synthetic SSA functions, and the concrete-target merge rule preserve legacy behavior while Rust owns final IDs/facts | `lexicon/adapters/go-semantic/semantic_ssa*.go`, helper SSA/merge tests, `ssa_tests.rs`, and frozen-oracle call-target parity |
| Go closure capture semantics preserve frontend closure identity/ownership and SSA free-variable evidence; positioned variables retain canonical identities/spans, positionless captures derive identity from the closure Lexicon node ID in Rust, and `references` relationships match the frozen oracle | `lexicon/adapters/go-semantic/semantic_captures.go`, `semantic_ssa_test*.go`, `lexicon/src/adapters/go/semantic_capture_facts.rs`, `capture_tests.rs`, seam reconciliation, and frozen oracle parity |
| Native Go compatibility parity compares the Rust+helper adapter against immutable frozen canonical facts for the complete fixture corpus; semantic headers, nodes, IDs, attributes, edges, relations, spans, unresolved reasons, ownership, and serial/parallel execution shapes must match exactly | `lexicon/src/adapters/go/oracle_parity_tests.rs`, `oracle_compare.rs`, and `lexicon/testdata/go_oracle/` |
| Newly full-materialized Lexicon languages publish only verified generation-bound dependency indexes; scoped queries load only visited immutable partitions; legacy snapshot bootstraps are once-per-exact-snapshot; corrupt or mismatched indexes fail closed | `lexicon/tests/dependency_index.rs`, `dependency_topology.rs`, `scan_planning.rs`, `scan_transaction.rs`, `storage_export.rs`, and the Phase 2 disposable CLI benchmark |
| Lexicon safe incremental publications update only changed dependency-index partitions; reference and reverse links follow node ownership changes; shared-node path additions, exact full-index parity, crash recovery, consumer-pinned retention and stale GC plan rejection are protected | `lexicon/tests/dependency_delta.rs`, `dependency_recovery.rs`, `dependency_index.rs`, `dependency_upgrade.rs`, `storage_gc.rs`, `storage_topology_gc.rs`, `scan_engine.rs`, and the Phase 3 repeated-edit CLI benchmark |
| Lexicon ordinary incremental planning never reconstructs repository-wide fact ownership; old snapshots bootstrap once through the canonical builder; production CLI edit gates detect unrelated source reads, index fact loads, unscoped topology-safety decodes and unexpected full fallback | `dependency_legacy_cutover.rs`, `dependency_index.rs`, `scan_planning.rs`, `python_adapter.rs`, and `lexicon/evaluation/performance/test_incremental_phase4_gate.py` plus the Phase 4 two-size CLI evidence |
| Phase 5 release acceptance requires completed pinned-Hermes cold and warm scans, independently adjudicated exported-fact identity, measured full-adapter ratio and ten-file bound, and verified failure/cancellation recovery; **the 2026-10-01 acceptance attempt did not pass** | `lexicon/tests/phase5_adapter_drift.rs`, `lexicon/evaluation/performance/incremental_phase5_compare.py`, `test_incremental_phase5_compare.py` and [Phase 5 blocked report](lexicon-incremental-phase5-2026-10-01.md) |
| Lexicon opt-in scan diagnostics do not alter facts, planner fallbacks or publication; racy-stat guarded mirror caching and Git-backed source mirroring skip only verified clean paths and fail closed on dirty, ambiguous, or interrupted state | `lexicon/src/repository/mirror_stat.rs`, `lexicon/src/repository/mirror_index_tests.rs`, `lexicon/tests/source_mirror.rs`, `dependency_topology.rs`, `scan_planning.rs`, `scan_engine.rs`, and disposable CLI benchmarks |
| Interstack refresh preserves full-scan facts, rechecks affected constant and HTTP consumers, and rebuilds if proof integrity fails. GC retains proofs for live objects. | `lexicon/src/interstack/proof/tests.rs`, `lexicon/tests/interstack_build.rs` and `lexicon/tests/interstack_delta_oracle.rs` |
| Definite shortest paths win ties in reachability and impact. File impact omits every seed. Name-based lookup warnings leave JSON results unchanged | `arcana/src/protocol/tests.rs`, `lexicon-cli/tests/lookup.rs` |
| Direct Lexicon lookup (`find`/`show`/`refs`/`calls`) auto-refreshes `CURRENT` before querying (notifying consumers only on new publications) unless `--no-refresh` is set, serves `find` from a snapshot-bound flat index, ranks declarations ahead of locals, and supports `--kind`/`--lang`/`--path`/`--all`/`--json` | `lexicon-cli/tests/lookup.rs` and `lexicon/src/lookup/` |
| Lexicon grep requires relationship evidence, checks manifest digests, skips redirected sources and retains the highest ranked matching lines under the hit limit | `lexicon/tests/lookup.rs` and `lexicon-cli/tests/lookup.rs` |
| Repeated Ruby analysis produces identical records and unique node IDs. Fixtures preserve existing repositories even when a process ID and counter repeat. | `lexicon/tests/ruby_adapter.rs` (`ids_and_output_are_deterministic`, `restarted_fixture_sequence_preserves_existing_repository`), `lexicon/tests/support/mod.rs` (`TestDirectory`) |
| Native Rust macro argument calls respect local bindings and generic paths. Bounded parsing marks skipped argument regions with `incomplete-analysis`. Function declarations and nested `stringify!` tokens add no calls | `lexicon/tests/rust_adapter.rs`, `rust_resolves_function_calls_inside_macro_token_trees_and_skips_stringify` |
| Ruby semantic enrichment balances block frames closed inside expressions (such as `end)` and chained `end.*`), avoids spurious `do` opens in strings or identifiers, and guards edges and unresolved evidence so every source node exists | `lexicon/tests/ruby_adapter.rs` (`blocks_closed_inside_expressions_preserve_frame_tracking_and_calls`) |
| The Rust-language adapter emits the same canonical facts across worker, shard, and merge fan-in settings. It retains declarations around incomplete source, links `#[path]` modules to their owners, and resolves renamed imports from implicit Cargo workspace members through Windows source mirrors | `lexicon/tests/rust_adapter.rs` |
| Direct scans validate every notified path before rebuilding missing or invalid source state. A child event reconciles file and directory replacements, and reloading ignore rules preserves explicitly notified edits. | `lexicon/src/repository/source_state.rs` tests, `lexicon/tests/source_state_scan.rs`, `lexicon/tests/watch_daemon.rs` |
| Rust ignore rules exclude the selected manifest and source while retaining their siblings | `lexicon/src/adapters/rust/discovery.rs` tests for workspace filtering and case-sensitive paths |
| A nested Cargo manifest that `cargo metadata` cannot load is skipped and recorded as repository-level `compiler-analysis-failed` evidence with its repository-relative path, excluding its unreferenced sources from ancestor-crate fallback while preserving file facts, independently loaded children, and explicit module paths; a repository-root manifest failure, or a repository where no manifest loads, still fails the Rust scan | `lexicon/src/adapters/rust/discovery.rs` tests for unloadable nested, root and all-unloadable manifests |
| Lexicon snapshots are immutable, content-addressed, and crash-safe | Go object-store/pending/recovery tests plus Rust `publication.rs` and `recovery.rs` parity tests |
| Fact-object binary encoding is deterministic, semantic-preserving, and backward-readable across v2, v1, and legacy JSON | Go `binary_codec_test.go` / `binary_golden_test.go` / `nodes_test.go`, Rust `storage_binary.rs` / `storage_compat.rs`, and Arcana `lexicon::binary_tests` |
| Lexicon storage and Arcana sync refuse redirected state paths before writing. Explicit parent-relative Arcana state stays outside checkout ignore rules when it resolves outside the repository. | `lexicon/src/config/path.rs`, `lexicon/src/storage/io.rs`, `arcana/src/cli_sync_state.rs` and `arcana/src/repository_state.rs` |
| Lexicon consumers are bounded and cannot corrupt a valid publication | `lexicon/tests/consumer_execution.rs` and Rust scan/publication tests |
| Arcana consumes verified Lexicon state rather than duplicating language parsers; sync starts from verified snapshot metadata, reuses query-validated state without materializing all facts or rereading Lexicon objects, shared-object changes select rebuilds without loading previous full Lexicon/Arcana state, and full current ingestion never accumulates repository-wide raw fact records | Arcana Lexicon-ingestion and sync tests, including `metadata_load_does_not_read_referenced_fact_objects`, `bounded_two_pass_builder_matches_monolithic_conversion`, `existing_sync_does_not_read_current_lexicon_objects`, `existing_sync_rebuilds_a_mismatched_unresolved_count`, and `shared_object_change_bypasses_previous_full_state` |
| Arcana build/update publication keeps one authoritative full metadata representation in memory: `repository.arcana` is written from borrowed canonical/string views, graph compilation retains only dense node IDs + graph edges, and graph-only publication validates a writer-returned node-key/count summary without reopening the store, constructing a `RepositoryCatalogue`, or duplicating unresolved payloads | `writer_is_byte_deterministic_for_reordered_equivalent_input`, `graph_only_publication_avoids_full_metadata_compilation`, graph-compile tests, and sync rebuild/update tests |
| `repository.arcana` v1 has a deterministic, bounded binary layout with fixed section order, stable semantic codes, raw 32-byte SHA-256 external identities, occurrence-preserving edge records, independently checksummed sections, deterministic lexical string interning, sentinel optional strings, exact compact metadata round-trips, direct-to-disk deterministic writing, lazy borrowed reading, persisted binary query indexes, and file ownership over canonical record IDs | `repository_store::format::tests`, `repository_store::tests`, `repository_store::writer_tests`, `repository_store::reader_tests`, and `arcana/evaluation/results/hermes-arcana-storage-performance-2026-09-27/` |
| Arcana overlay planning opens only prior manifest+graph up front; `repository.arcana` remains deferred until an overlay is attempted. Store-backed planning then uses the persisted ownership index to read only changed-path node identities, never reconstructs prior `RepositoryFacts`, compiles the complete current snapshot once for graph decisions, and retains linear packed-edge differencing. | `update_base_defers_repository_store_until_facts_are_requested`, `incremental_ownership_materializes_only_requested_file`, `store_backed_plan_uses_complete_current_snapshot_without_old_fact_materialization`, node-set/sync overlay tests, and the Hermes Phase 8 storage/sync evidence |
| Arcana accepts indexed Lexicon v1 manifests and preserves the consumed snapshot identity | Arcana manifest and snapshot tests, plus `verify_lexicon_snapshot_sync` in the combined build |
| Arcana publishes complete graph generations before replacing active state | repository/snapshot publication-failure tests |
| Arcana overlays validate base identity and compact without changing graph meaning | overlay and compaction tests |
| Exact graph traversal remains independent of optional semantic vectors | protocol/traversal tests and vector-disabled tests |
| `arcana.query.v1` capabilities required by consumers are negotiated before a combined build is accepted | root workflow protocol verification |
| Lexicon and Arcana remain independently installable | workflow packaging/install smoke tests |
| Lexicon and Arcana have no internal dependencies. Crates may use only approved direct dependencies, and crate cycles fail CI | [Import rules and graph checks](architecture-verification.md#rust-imports), `scripts/test_architecture.py` |
| Combined build fixtures ignore inherited Lexicon and Arcana state overrides | `scripts/test_workflow.py::test_build_fixture_does_not_initialize_live_state` |
| Checkout and bundle installs preflight runtimes and preserve command links, source trees and unrelated adapter directories | `scripts/test_workflow.py` |
| New checkouts default to `.warlock/` without state overrides. Existing legacy stores remain readable. Standalone Lexicon requires an explicit repository for competing ancestor configurations. With both Lexicon stores present, standalone Lexicon writes and the Arcana sync CLI require explicit input selection. Configuration replacement preserves the previous file until publication. The gateway checks for redirected state at operation boundaries and pins Lexicon writes to the selected directory. Initialization rejects missing explicit adapters | `lexicon/tests/consumer_execution.rs`, `lexicon/tests/config_state.rs`, `lexicon/tests/public_api.rs`, `lexicon/tests/doctor_report.rs`, `lexicon-cli/tests/commands.rs`, `arcana/src/cli_sync_tests.rs`, `pitlord/pitlord-arcana/src/snapshot.rs`, `warlock-operations/tests/workflow.rs` |
| Combined release bundles contain L+A executables, Lexicon adapters, the production L+A skill, installer, and legal metadata | `scripts/test_workflow.py` |
| macOS release archives run all three CLI entry points after extraction on the matching native runner | macOS matrix jobs in `.github/workflows/release.yml` |
| The Hermes launcher enforces its release pin. Stock Hermes discovers all five skills and all 58 tools and passes form consent to the bundled server. Queries stay bound to authorized snapshots and policy reports retain findings | `tests/test_hermes_warlock.py` and the [Hermes plugin manual](../../integrations/hermes/README.md) |
| The production L+A skill uses installed repository state and contains no benchmark-only environment contract | Pitlord repository policy and workflow smoke tests |
| Active release surfaces do not build, install, or publish Grimoire | Pitlord repository policy and workflow smoke tests |
| Root, Lexicon, and Arcana documentation trees pass without baselines | shared documentation policy and `scripts/check_docs.py` |
| Historical Grimoire benchmark artifacts remain evidence, not current product contracts | ADR 0006 and documentation ownership rules |
| Warlock MCP publishes all shared schemas and returns matching structured and text results. Declined, cancelled, and unsupported consent leave the checkout unapplied | [Stdio contract fixture](../../warlock-mcp/tests/stdio.rs) |
| Warlock reports unreadable or malformed Lexicon state and offers initialization on a fresh checkout | `warlock-operations/tests/workflow.rs` |
| A failed staged diff aborts legacy mirror publication before any amend | `lexicon/tests/private_state.rs` |
| Warlock requires approval for effectful tools, keeps published graph queries snapshot-bound, and rechecks reviewed policy inputs before writing | [Native Warlock workflow fixture](../../warlock-operations/tests/workflow.rs) |

## Release gates

```bash
python scripts/workflow.py smoke
python scripts/workflow.py test
python .standards/docs_policy/check.py --repo .
python .standards/docs_policy/check.py --repo . --config docs-standard.lexicon.json
python .standards/docs_policy/check.py --repo . --config docs-standard.arcana.json
python scripts/check_docs.py
```

## Query runtime invariants

Interactive query opening performs no repository compiler invocation or fact reconstruction; all protocol operations use one file-backed generation owner. Persisted indexes, bounded search ranking, duplicate unresolved collapse, corruption rejection, overlays, and generation-local differences are protected by `repository_snapshot_tests.rs`, `repository_store/reader_file_tests.rs`, `repository_store/search_scratch.rs`, and `protocol/tests.rs`. The manual executable-parity gate compares exact JSON responses for all operations.

## Code map

| Matrix concern | Primary implementation or artifact | Protecting tests/gates |
| --- | --- | --- |
| Lexicon semantics/publication | `lexicon/src/adapters/`, `lexicon/src/scan/`, `lexicon/src/storage/`; transitional/oracle `lexicon/adapters/` | Lexicon Rust parity/oracle and complete test matrix |
| Lexicon Rust migration parity | `lexicon/src/`, `lexicon/evaluation/rust_migration/` | Rust fmt/test/clippy, facts/storage/publication/recovery/materialization/dependency/topology/scan-planning/config/repository-state/adapter-host/scope/execution/scan-engine parity tests, Arcana Lexicon compatibility tests, Go planner/fingerprint oracles, Go state/config/adapter/scope/scan tests, and migration comparator |
| Arcana graph publication/traversal | `arcana/src/repository/`, `arcana/src/storage/`, `arcana/src/snapshot/`, `arcana/src/protocol/` | Arcana Cargo test suite |
| Documentation/change impact | `.standards/docs_policy/`, `scripts/check_docs.py` | documentation-standard workflow |
| Pitlord Rust test paths and anonymous callback handling | `pitlord/pitlord-scan/src/source_role.rs`, `pitlord/pitlord-scan/src/symbol_intermediary_bypass.rs` | Source role tests, anonymous closure fixture and positive named wrapper fixture |
| Pitlord cyclomatic complexity scanning, policy thresholds, file/function ignores, and snapshot verification before tightening legacy limits | `pitlord/pitlord-core/src/complexity.rs`, `pitlord/pitlord-scan/src/cyclomatic_complexity.rs`, `pitlord/pitlord-policy/src/complexity.rs` | `pitlord/pitlord-policy/tests/complexity_policy.rs`, `pitlord-scan` analyzer tests and `warlock-operations/tests/workflow.rs` |
| Architecture invariants | `tools/pitlord/`, `scripts/check_architecture.py` | Pitlord repository checks, crate boundaries and comparison with the base commit |
| Release packaging | `scripts/workflow.py`, `scripts/install.py`, `.github/workflows/release.yml` | [Smoke and component tests on all four release targets](release-workflow.md#pull-request-checks) and native release builds |

## Related docs

- [Documentation coverage](documentation-coverage.md)
- [Release workflow](release-workflow.md)
- [Component architecture](../architecture/components.md)
- [Architecture verification](architecture-verification.md)

## Notes

Update this matrix when an active invariant, focused test location, component boundary, or release gate changes. Retired Grimoire contracts belong in historical reports/ADRs, not this matrix.
