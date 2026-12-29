# Arcana development and verification

Parent index: [Arcana Documentation](README.md)

## Purpose

This document defines Arcana's build, formatting, focused correctness, full verification, benchmark, synthetic-workload, and documentation workflows.

## Overview

Use the workspace packages `arcana`, `arcana-index` and `arcana-graph`. When language behavior changes, also run the `lexicon` tests. Exercise adapter-dependent integration tests with the helpers required by the configured languages.

## Prerequisites

- Use a stable Rust toolchain with Cargo, Clippy and `rustfmt` that supports Rust edition 2024. The crate declares edition 2024 in [`Cargo.toml`](../Cargo.toml), and the release workflow installs the stable toolchain.
- Keep the checked-in `Cargo.lock` authoritative. Build, check, test, and benchmark commands below use `--locked` so dependency resolution cannot silently rewrite it.
- Use Python when running the repository documentation checker or the root workflow. Python is not part of Arcana's Rust library or binary build.
- Run direct Cargo commands from `arcana/`. From the repository root, use `--manifest-path arcana/Cargo.toml` instead.

[`build.rs`](../build.rs) reads `ARCANA_RELEASE_VERSION` when the root release workflow supplies it. Ordinary standalone builds do not need that variable; the build script falls back to the package version from `Cargo.toml`.

## Build boundaries

From the workspace root build the executable with `cargo build --locked -p arcana`. The three packages share the workspace lockfile. `cargo tree -p arcana-graph` must not pull in `arcana-index` or `lexicon`. `arcana-index` may depend on `lexicon`, and must remain independent of graph projection and the executable.

## Correctness verification

Run focused tests before the complete checks. Here are examples from the workspace root.

```sh
cargo test --locked -p arcana --lib publication::
cargo test --locked -p arcana --lib projection::
cargo test --locked -p arcana --test repository_commands
cargo test --locked -p arcana-graph --lib protocol::
cargo test --locked -p arcana-index --lib
cargo test --locked -p arcana -p arcana-index -p arcana-graph --all-targets
cargo fmt -p arcana -p arcana-graph -p arcana-index -- --check
cargo clippy --locked -p arcana -p arcana-index -p arcana-graph --all-targets -- -D warnings
```

### Focused test ownership

Keep [command help and value-taking options](../src/commands/help.rs) synchronized with the parser. The [CLI output tests](../tests/cli_output.rs) cover side-effect-free help, JSON stability and diagnostic output.

| Change | Verification |
| --- | --- |
| Input identities and direct decoding | Index storage and reader tests, facade `projection::tests` |
| Incremental equivalence | `publication::overlay_tests` and repository-store rewrite tests |
| Journal, cancellation, GC, strict warnings | `publication::recovery_tests`, `publication::tests` and managed integration tests |
| CLI and diagnostics | `cli_tests`, `cli_status_tests`, `commands::`, the binary tests and `tests/repository_commands.rs` |
| Graph formats, traversal, protocol and optional embeddings | `arcana-graph` library tests |

Ignored tests require their documented inputs or measure performance. Keep them separate from routine correctness claims. Run `cargo test --locked -p arcana-graph --lib -- --ignored --list` to inspect the available checks.

## Formatting and check expectations

- Run `cargo fmt -- --check` as a non-mutating gate. Use `cargo fmt` to apply required Rust formatting, then rerun the check.
- Run `cargo check --all-targets --locked`, not only a library check, because Arcana has both library and binary owners and test-only modules in each target.
- Do not omit `--locked`; `Cargo.lock` is checked in and is part of reproducible verification.
- The explicit Rust lint policy in `Cargo.toml` is `unsafe_code = "forbid"`. The current crate metadata and root workflow do not define a separate Clippy gate, so Clippy output is supplemental rather than a substitute for format, check, and test verification.
- Markdown is validated by [`scripts/check_docs.py`](../../scripts/check_docs.py). It checks required documentation, local link targets, and index visibility across the repository; it is not a Rust formatter or test runner.

## Correctness tests versus performance evidence

Keep the two claims separate in change reports and reviews.

| Evidence | Command path | What it supports | What it does not support |
| --- | --- | --- | --- |
| Correctness | Focused `cargo test` filters, then `cargo test --all-targets` | Determinism, invariants, parsing, validation, corruption rejection, publication, query behavior, and overlay/rebuilt result equivalence | Throughput, latency, memory, or scaling claims |
| Compile and command checks | `cargo fmt -- --check`, `cargo check --all-targets`, `cargo run -- --help`, and `--version` | Formatting, compilation of every target, and basic executable dispatch | Behavioral completeness or performance |
| Performance evidence | `cargo run --release -- benchmark ...` | Timings, throughput, file sizes, and backend comparisons for the exact graph, seed, query count, sample count, revision, toolchain, and machine used | Permanent product guarantees or correctness outside the benchmark's checked equivalence |

A benchmark run includes correctness guards: overlay and rebuilt-packed visible dataset checksums must match, and every paired query workload must return the same item count and fingerprint. Those guards protect the comparison; they do not turn measured durations into a correctness suite or make one run a general performance guarantee.

## Benchmark usage

Arcana's graph-storage benchmark is a custom release-mode CLI harness, not a Cargo `#[bench]` target. Run it from `arcana/`:

```text
cargo run --release --locked -- benchmark \
  --tier small \
  --topology modular \
  --queries 10000 \
  --samples 3 \
  --seed 0 \
  --csv target/benchmarks/small-modular-mutations.csv
```

Use `cargo run --release --locked -- benchmark --help` for the current option surface. The implemented options are:

- `--tier <small|medium|large|stress>`;
- `--topology <modular|entangled|hub-heavy|layered|dense-subsystem>`;
- `--queries <COUNT>`;
- `--samples <COUNT>`;
- `--seed <NUMBER>`;
- `--csv <PATH>`;
- `--work-dir <PATH>`; and
- `--keep-files`.

Without overrides, the command uses the small modular preset, 1,000 queries, three samples, seed zero, `target/arcana-benchmark` as its work directory, no CSV, and cleanup of generated files.

The harness in [`graph/src/benchmark/mutation_runner.rs`](../graph/src/benchmark/mutation_runner.rs):

1. validates the configuration;
2. generates one synthetic dataset, writes one shared packed base, and opens it before measured samples;
3. creates the five standard mutation plans and shared deterministic query workloads outside the measured sample windows;
4. measures overlay creation against writing a rebuilt packed graph, alternating which backend runs first by sample;
5. verifies visible dataset checksum equality;
6. measures fully validated overlay-snapshot and packed-graph reopen;
7. warms both query backends before timing six forward/reverse random, sequential, and hot-node workloads, alternating query order; and
8. rejects an item-count or query-fingerprint mismatch.

The report emits human-readable median timings, query throughput, speedup, and file sizes. Its overlay file-size sample is the incremental overlay artifact; its rebuilt-packed sample is the complete replacement packed file. The shared packed base is setup state and is not added to the overlay sample's file size. `--csv` writes every raw sample with graph, backend, metric, workload, sample number, duration in nanoseconds, operation and item counts, file size, and fingerprint. The CSV does not contain the repository revision, Rust version, operating system, hardware, or ambient machine load; record those alongside retained results.

Use `small` for routine harness exercises. The tier sizes are fixed by [`graph/src/synthetic/spec.rs`](../graph/src/synthetic/spec.rs):

| Tier | Nodes | Edges |
| --- | ---: | ---: |
| `small` | 10,000 | 100,000 |
| `medium` | 100,000 | 1,000,000 |
| `large` | 1,000,000 | 10,000,000 |
| `stress` | 5,000,000 | 50,000,000 |

Large and stress runs are performance experiments, not routine correctness gates. Report the exact tier, topology, query count, sample count, seed, release mode, CSV artifact, revision, toolchain, operating system, and hardware with any result. Compare runs only when those conditions and the benchmark methodology are compatible.

## Synthetic workload ownership

Shared node, edge and dataset types live in [the synthetic model](../graph/src/synthetic/model.rs). Generation and mutation consume these types through the existing public exports.

[`graph/src/synthetic/`](../graph/src/synthetic/) owns deterministic graph inputs shared by storage/snapshot tests and the benchmark harness. It is not part of the Lexicon-to-repository production ingestion path.

- `spec.rs` owns `GraphSpec`, scale tiers, topology parameters, and request validation.
- `generator.rs` dispatches to the modular, entangled, hub-heavy, layered, and dense-subsystem generators.
- `sampling.rs` owns deterministic sampling primitives used by generators.
- `mutation/` owns deterministic mutation selection, replacement, application, and mutation invariants.
- `synthetic::NodeId`, `EdgeKind`, `Edge`, and `GraphDataset` are also the current dense graph primitives reused by repository compilation, storage, and snapshots.

Synthetic tests require exact requested edge counts, stable output for a specification and seed, canonical ordering, unique directed non-self edges, distinct topology outputs, and validation of invalid specifications. Mutation tests require deterministic plans, equal removed and added counts, preserved edge-kind counts, unchanged node/edge totals after application, and canonical unique output.

[`graph/src/benchmark/`](../graph/src/benchmark/) owns how those datasets become performance evidence:

- `cli.rs` owns presets and benchmark options;
- `common.rs` owns configuration and shared query workload setup;
- `mutation_plan.rs` owns the single-node, local-range, scattered, hub, and one-percent mutation set;
- `mutation_runner.rs` owns setup, measured boundaries, backend ordering, reopen measurement, and checksum comparison;
- `mutation_query.rs` owns warmup, timed query execution, ordering, and fingerprint comparison; and
- `report.rs` owns human summaries and raw CSV serialization.

When adding or changing a topology, update the synthetic specification/dispatcher and owning topology tests, then update benchmark CLI presets/help/tests and user-facing topology lists. When changing mutation or measurement methodology, update the narrow benchmark owner, its focused tests, this guide, and any retained report description. Do not describe a synthetic test fixture as a repository-ingestion workload or a benchmark timing as production behavior.

## Documentation update requirements

Documentation is part of the owning seam. Update it in the same change when current behavior changes:

- Update [APPLICATION.md](APPLICATION.md) for CLI syntax, state layout, indexing, publication, locking, operational failures, or diagnostics.
- Update [ARCHITECTURE.md](ARCHITECTURE.md) for ownership, dependency direction, runtime flows, failure boundaries, or cross-component invariants.
- Update the owning document's code map when implementation or test paths move. Update [MAINTAINER_MAP.md](MAINTAINER_MAP.md) only when cross-document routing changes.
- Update this guide when prerequisites, Cargo targets, verification commands, focused test ownership, synthetic tiers/topologies, benchmark options, measured boundaries, or reporting requirements change.
- Update [LEXICON_CONTRACT.md](LEXICON_CONTRACT.md), [repository-snapshots.md](repository-snapshots.md), or [vector-index.md](vector-index.md) with changes to their focused contracts. Source constants and tests remain authoritative for versioned formats and protocol behavior.
- Update [`../README.md`](../README.md) when product-level commands, supported topology/tier lists, or end-to-end examples change.

For every documentation change, run from the repository root:

```text
python scripts/check_docs.py
```

If documentation changes because Rust behavior changed, also run the owning focused tests and the complete Arcana verification sequence. Keep benchmark results labeled as evidence for their exact recorded conditions; do not rewrite them as timeless guarantees.

## Query runtime verification

Run `cargo test`, `cargo fmt --check`, and `cargo clippy --all-targets -- -D warnings`. Query gates include file-reader index/metadata parity, corruption rejection, a zero-compiler invocation assertion, source ownership checks, and rank-scratch spill/cleanup tests. Existing protocol tests protect traversal, overlays, unresolved filters, search ranking, pagination, and generation-local diffs.

The ignored `every_operation_matches_pre_cutover_json_responses` test compares every operation with a separately retained pre-cutover executable. Set `ARCANA_PARITY_BASELINE` to that executable and run `cargo test every_operation_matches_pre_cutover_json_responses -- --ignored`. The fixture includes duplicate node, edge, and unresolved facts. See [Query runtime evidence](../evaluation/results/hermes-query-runtime-2026-10-02/report.md) for measured conditions and remaining measurement limits.

## Code map

| Development concern | Primary implementation or artifact | Related verification |
| --- | --- | --- |
| Crate configuration and build identity | `Cargo.toml`, `Cargo.lock`, `build.rs` | Cargo check and locked builds |
| Library and CLI tests | `src/**` | module-local Rust tests |
| Packed-storage correctness | `graph/src/storage/` | round-trip and corruption tests |
| Snapshot/update correctness | `graph/src/snapshot/`, repository snapshot modules, `src/cli_*` | snapshot and CLI update and publication tests |
| Protocol correctness | `graph/src/protocol/` | protocol tests |
| Semantic-vector correctness | `graph/src/vector/` | vector index/document tests |
| Synthetic generation | `graph/src/synthetic/` | synthetic spec and mutation tests |
| Benchmark methodology | `graph/src/benchmark/` | mutation-runner and report tests |
| Documentation | `docs/`, root documentation checker | Arcana documentation gate |

Benchmark results are performance evidence. They are not substitutes for storage, snapshot, or protocol correctness tests.

## Related docs

- [Arcana architecture](ARCHITECTURE.md)
- [Application and operations](APPLICATION.md)
- [Repository snapshots](repository-snapshots.md)
- [Vector index](vector-index.md)

## Notes

Benchmark measurements never replace deterministic graph, storage, snapshot, or protocol correctness tests.
