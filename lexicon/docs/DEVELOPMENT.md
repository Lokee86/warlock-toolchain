# Lexicon development and verification

Parent index: [Lexicon Documentation](README.md)

## Purpose

Define the current source-build, focused-test, migration-parity, documentation, and release verification workflow for Lexicon.

## Overview

As of `0.2.0`, the Rust `lexicon` library plus the separate Rust `lexicon-cli` host are the production Lexicon implementation. Legacy Go engine code (`cmd/`, `internal/`, `go.mod`) and legacy Go adapters (`c-family`, `gdscript`, `generic`, `java`, `kotlin`, `lotusscript`) have been retired; only the private Go semantic helper (`adapters/go-semantic/`) remains in Go for analyzing Go repositories.

The root `scripts/workflow.py` command remains the canonical composition point for building, testing, and releasing Lexicon + Arcana.

## Prerequisites

The complete shared build requires:

- Python 3.12 or newer for the root workflow and validation tooling;
- Rust 1.90 or newer for the Lexicon library/CLI and Arcana;
- Go 1.22 or newer for the `adapters/go-semantic/` helper binary and its tests;
- Node.js 22 for the TypeScript adapter;
- a compatible .NET SDK for the C# adapter.

A focused change only needs the runtimes used by the affected component. Java analysis runs in pure Rust and requires no JDK.

## Build Lexicon

From the shared repository root:

```text
python scripts/workflow.py build --version 0.2.0 --component lexicon
```

Or build only the Rust CLI directly:

```text
cargo build --release --locked --manifest-path lexicon-cli/Cargo.toml
```

Verify it with:

```text
build/bin/lexicon version
```

## Focused Rust verification

When adding CLI flags, update [command help and value-taking options](../../lexicon-cli/src/help.rs). The [command tests](../../lexicon-cli/tests/commands.rs) check that help cannot register a consumer and that literal arguments such as `--arg --help` reach the consumer unchanged.

Lexicon library:

```text
cargo fmt --manifest-path lexicon/Cargo.toml -- --check
cargo test --all-targets --locked --manifest-path lexicon/Cargo.toml
cargo clippy --manifest-path lexicon/Cargo.toml --all-targets --locked -- -D warnings
```

Use `support::TestDirectory` for temporary repositories in parallel adapter tests. The helper uses the process ID and a sequence number to create a fresh directory. If a name is already in use, it tries the next number. The guard removes only the directory it created. Run `cargo test --locked -p lexicon --test ruby_adapter -- --test-threads=9` to exercise the Ruby fixtures together.

Lexicon CLI:

```text
cargo fmt --manifest-path lexicon-cli/Cargo.toml -- --check
cargo test --all-targets --locked --manifest-path lexicon-cli/Cargo.toml
cargo clippy --manifest-path lexicon-cli/Cargo.toml --all-targets --locked -- -D warnings
```

Migration parity fixtures and the pinned Go oracle are documented in [Rust migration](RUST_MIGRATION.md). When changing a migrated language adapter, run its Rust parity tests. When changing a still-transitional runtime/oracle path, also run the owning legacy suite.

For repository changes, check both Linux and Windows CI results. Windows uses the native hidden attribute for repository state. Other platforms skip that step. Keep platform-specific imports under the same conditions as their callers so both builds pass Clippy.

## Complete repository verification

The canonical bounded root suite is:

```text
python scripts/workflow.py test
```

It checks the repository policy and documentation, then runs adapter and Rust workspace tests. The root workflow also tests every Archivist crate with the workspace lockfile. The standalone Rust adapter has its own lockfile. The root runner tests it explicitly with `cargo test --locked --all-targets --manifest-path lexicon/adapters/rust/Cargo.toml`.

CI runs `test --components-only` on each release target. The separate [architecture job](../../docs/development/architecture-verification.md#rust-imports) checks that Lexicon and the standalone adapter remain independent of other internal packages. Only the CLI may depend on Lexicon within this component.

Use `--jobs N` only when additional concurrency is intentional:

```text
python scripts/workflow.py test --jobs 2
```

The [required Rust checks](../../CONTRIBUTING.md#verification-before-submitting-a-pull-request) also run against the standalone adapter, which sits outside the root Cargo workspace.

## Adapter development

For a new language adapter or a substantial semantic expansion, start with [Adapter authoring](ADAPTER_AUTHORING.md). All first-party adapter work targets the native Rust `LanguageAdapter` contract.

## Semantic acceptance

Parser completion or nonzero output is not sufficient. Semantic changes must preserve:

- deterministic stable identities;
- canonical ordering;
- definite versus possible relationships;
- explicit unresolved evidence rather than invented targets;
- source ownership and spans;
- positive fixtures for promised behavior;
- negative gates for relationships that must not be emitted;
- deterministic output across repeat runs.

The detailed semantic contract is [Semantic acceptance](SEMANTIC_ACCEPTANCE.md). Versioned exchange/storage contracts live under [`spec/`](../spec/README.md).

## Rust migration workflow

The migration rule is parity first:

1. identify the current legacy/oracle behavior for the slice;
2. port ownership into the Rust `LanguageAdapter`/library boundary;
3. compare deterministic observable output;
4. keep the legacy implementation only while it still owns untranslated behavior or serves as the explicit oracle;
5. remove production dependence on the old path once its parity gate is satisfied;
6. update [Rust migration](RUST_MIGRATION.md), [Status](STATUS.md), and the owning adapter documentation.

Do not add a compatibility bridge merely to preserve obsolete process/JSONL mechanics. The Rust adapter contract returns typed facts directly.

## Repository smoke path

Verify a new repository under `.warlock/lexicon` and an existing one under `.lexicon`. The release workflow checks the default paths with both state overrides unset. The historical smoke and incremental profiling fixtures request `LEXICON_STATE_DIR=.lexicon` explicitly.

After a CLI, scan, storage, consumer, or adapter change, exercise a real repository:

```text
build/bin/lexicon init --repo /path/to/repository
build/bin/lexicon status --repo /path/to/repository
build/bin/lexicon doctor --repo /path/to/repository
build/bin/lexicon scan --repo /path/to/repository
```

Use `find`, `show`, `refs`, and `calls` to verify semantic lookup behavior when affected.

## Incremental production-scan profiling

Use `LEXICON_PERF=1` to separate source inventory, Git metadata/skips, fallback source-byte comparisons, dependency reconstruction, adapter analysis, materialization and publication. `evaluation/performance/incremental_phase0.py` runs disposable real CLI transactions on generated Python sources or archived Git HEAD trees. Pass `--git-source` to initialize a Git repository inside that disposable source, exercising the production Git metadata fast path. `--max-steps`, `--cold-timeout`, `--timeout` and optional `--interrupt` bound runs. Memory sampling reports parent-plus-child RSS with `psutil`, otherwise parent-only on Windows.

The Git source path compares the published private Git HEAD tree with source Git blob IDs and verifies clean worktree state, EOL equivalence and no checkout-transforming attributes. Ambiguous/untracked/filtered/non-Git paths retain byte-exact comparison. See the shared [Phase 0 baseline](../../docs/development/lexicon-incremental-phase0-2026-10-01.md), [Phase 1 source mirror evidence](../../docs/development/lexicon-incremental-phase1-2026-10-01.md) and [Phase 2 snapshot-bound dependency index](../../docs/development/lexicon-incremental-phase2-2026-10-01.md). Indexed lookups report loaded partitions and zero unrelated fact-object reads. Legacy indexes bootstrap only once for the exact immutable snapshot. New incremental generations rewrite only affected index partitions and retain a new generation-bound index root; use `scan.dependency_index_delta` counters and verify that successive edits do not generate bootstrap or dependency-rebuild events. See [Phase 3 verification](../../docs/development/lexicon-incremental-phase3-2026-10-01.md). For the [Phase 4 production gate](../../docs/development/lexicon-incremental-phase4-2026-10-01.md), run the disposable harness with `--git-source --assert-bounded --max-steps 4` at both small and large unrelated-file counts, then compare the two JSON reports with `evaluation/performance/incremental_phase4_gate.py`. An indexed one-file lookup reads zero stored facts; `scan.topology_safety_check` separately counts legitimate selected-prior-file reads. `scan.shared_merge` exposes the separate O(shared records + touched files) merge cost if complete shared replacement is requested. Planner `fallback_reason`: 0 scoped, 1 topology requires full, 2 invalid/verification failure, 3 other index or migration error. The [2026-10-01 Phase 5 pinned-Hermes attempt](../../docs/development/lexicon-incremental-phase5-2026-10-01.md) **did not pass production acceptance**: full cold publication timed out; pinned-package scoped shared-fact updates repeatedly retried full analysis and exported fact hashes diverged from the earlier implementation. `evaluation/performance/incremental_phase5_run.py` captures resource-capped scenarios and exported hashes, and `incremental_phase5_compare.py` rejects censored runs or mismatched facts. Do not use the passed synthetic bounded-work gate or package-only timings as full-Hermes release acceptance. This diagnostic runner does not replace semantic parity tests.


The [December Phase 5 report](../../docs/development/lexicon-phase5-acceptance-2026-12-14.md) records the measured Hermes timings. Production acceptance still needs a paired ten-edit and RSS comparison, full-checkout semantic parity and recovery evidence. Run `cargo test --locked -p lexicon --test interstack_delta_oracle` to compare incremental facts with fresh scans and check proof recovery and garbage collection.

### Incremental interstack refresh

Run `cargo test --locked -p lexicon --lib interstack::proof` to verify the reuse path directly. The proof must match the repository, adapter, language set and shared objects. Unchanged files require no object reads. A different object ID with identical content, node identities and relevant callable spans only updates the proof. When a constant or HTTP provider changes, the refresh also checks the consumers recorded in the proof.

The initial change limit is one quarter of current files, bounded to 16–128. Rechecking more than 128 files after consumer expansion requires a full scan. A missing or invalid proof, an untracked eligible source or unsafe global callable changes also trigger full resolution. Object and source read errors still propagate. All intermediate changes stay local until refresh succeeds.

## Documentation checks

From the shared repository root:

```text
python .standards/docs_policy/check.py --repo .
python .standards/docs_policy/check.py --repo . --config docs-standard.lexicon.json
python .standards/docs_policy/check.py --repo . --config docs-standard.arcana.json
python scripts/check_docs.py
```

Update documentation in the same change when ownership, commands, state, contracts, adapters, performance guidance, or supported behavior change. Operator-facing docs should continue to recommend the pinned Go runtime until the Rust optimization gap is explicitly closed; implementation-facing migration docs should point to the current Rust owner where appropriate.

## Release packaging

Build a disposable distribution:

```text
python scripts/workflow.py build --version <version>
```

Create release archives and checksums:

```text
python scripts/workflow.py release --version <version>
```

See [Release packaging](RELEASE_PACKAGING.md) and the shared [installation guide](../../docs/reference/installation.md).

## Code map

| Concern | Current owner | Verification |
| --- | --- | --- |
| Reusable Lexicon library | `src/` | `tests/`, module tests |
| CLI host | `../lexicon-cli/src/` | `../lexicon-cli/tests/`, module tests |
| Native adapters | `src/adapters/` | adapter-specific Rust parity tests |
| Legacy/parity adapter sources | `adapters/` | owning oracle/runtime suites while migration remains |
| Migration comparator | `evaluation/rust_migration/` | pinned fixture comparisons |
| Versioned contracts | `spec/` | contract/golden tests |
| Root build/test/release composition | `../scripts/workflow.py` | `../scripts/test_workflow.py` |
| Documentation policy | `../.standards/docs_policy/`, `../docs-standard.lexicon.json` | documentation checks above |

## Related docs

- [Operator how-to](HOWTO.md)
- [Lexicon architecture](ARCHITECTURE.md)
- [Rust migration](RUST_MIGRATION.md)
- [Status](STATUS.md)
- [Semantic acceptance](SEMANTIC_ACCEPTANCE.md)
- [Release packaging](RELEASE_PACKAGING.md)

## Notes

The presence of a legacy Go or external adapter source tree does not by itself make that path the current product owner. Use [Rust migration](RUST_MIGRATION.md) and the current source tree to determine ownership.

`lexicon`, `lexicon-cli`, `arcana`, and the `pitlord/*` crates share the root Cargo workspace (`Cargo.toml` and `Cargo.lock`), emitting Cargo build artifacts under the repository root `target/` directory while `lexicon/adapters/rust` remains an excluded standalone adapter crate. `scripts/workflow.py` builds, tests, and packages `lexicon`, `arcana`, and `pitlord` together.
