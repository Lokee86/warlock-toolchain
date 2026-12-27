# Testing and benchmarks

Parent index: [Development Documentation](INDEX.md)

## Purpose

Define the active Lexicon + Arcana correctness, documentation, packaging, and repository-agent benchmark workflows while preserving historical Grimoire evidence.

## Overview

Current verification is owned by Lexicon, Arcana, and the shared L+A release tooling. Grimoire runtime tests, MCP tests, discovery tests, and installed-release smokes were retired with the implementation under ADR 0006.

The active repository-agent comparison is normally:

```text
Plain repository tools
vs.
Plain repository tools + Lexicon + Arcana
```

CBM remains available as an explicit comparison condition when a competitive control is useful. Grimoire is not a selectable condition for new runs.

Historical Grimoire benchmark results, grounding reports, audit logs, and adapters remain checked in so earlier conclusions can still be inspected and revalidated against their pinned revisions.

## Root verification

Follow [Contributing](../../CONTRIBUTING.md#verification-before-submitting-a-pull-request) to reproduce any of the [four platform jobs](release-workflow.md#pull-request-checks). These cover packaging and installation, the Go, C#, TypeScript and standalone Rust adapters, and the Rust workspace. CI runs [architecture verification](architecture-verification.md) and documentation checks separately.

## Direct component verification

Lexicon:

```bash
cargo test --locked -p lexicon -p lexicon-cli --all-targets
cargo test --locked --manifest-path lexicon/adapters/rust/Cargo.toml --all-targets
go -C lexicon/adapters/go-semantic test ./...
```

Arcana:

```bash
cargo test --all-targets --locked --manifest-path arcana/Cargo.toml
```

Component-specific adapter and corpus validation remains documented under the owning component trees.

## Documentation verification

Run all three current documentation checks:

```bash
python .standards/docs_policy/check.py --repo .
python .standards/docs_policy/check.py --repo . --config docs-standard.lexicon.json
python .standards/docs_policy/check.py --repo . --config docs-standard.arcana.json
python scripts/check_docs.py
```

No documentation baseline is permitted.

## Lexicon performance regression

The Lexicon performance-restoration suite is a separate deterministic performance gate rather than part of every root correctness run.

Run the fast local tier with:

```bash
python scripts/lexicon_perf_regression.py --tier quick
```

It exercises three permanent fast gates: production fact-ordering/cardinality scaling, a deterministic nine-language matrix across every adapter currently registered by the Rust host plus generic fallback, and the frozen small Go oracle fixture with `LEXICON_PERF` enabled.

Run only the registered-host matrix with:

```bash
python scripts/lexicon_perf_regression.py --tier multilang
```

That tier freezes canonical hashes and fact counts for C-family, Python, GDScript, Go, LotusScript, Kotlin, Rust, Ruby, and generic Lua. Its wall-time ceilings are intentionally loose and exist to catch pathological regressions rather than machine noise. Java, C#, and TypeScript are not registered by the current Rust host and remain covered by their adapter-specific migration suites.

Run the real-repository tier when changing scan complexity, semantic cardinality, helper IPC, materialization, canonicalization, or execution planning:

```bash
python scripts/lexicon_perf_regression.py --tier repositories
```

That tier expects sibling Demon Docs and Space Rocks checkouts at their pinned revisions and also scans the current Lexicon checkout. Use `--demon-docs PATH` or `--space-rocks PATH` when the pinned checkouts live elsewhere. `--tier all` runs both tiers.

The thresholds in `scripts/lexicon_perf_baselines.json` intentionally prefer deterministic hashes, exact small-fixture fact counts, and cardinality/lifetime ceilings over tight wall-clock assertions. Rust examples are built and run directly from this repository and the private Go helper is built into a temporary directory; the regression runner does not install Lexicon.

See [Lexicon-wide Performance Restoration](lexicon-wide-performance-restoration.md) for the Rust-wide restoration measurements and Phase 8 regression coverage. The older [Go-path Performance Restoration](lexicon-performance-restoration.md) remains historical evidence for the Go-specific gates.

## Lexicon scale benchmark

`scripts/benchmark_scale.py` benchmarks the release `lexicon` and `arcana` binaries against a deterministic, git-initialized synthetic corpus generated in a temporary directory. The corpus writes roughly 65-line modules under `Cargo.toml`/`src`, `pyproject.toml`/`pkg`, and `workspace.blood`/`package.blood`/`src` layouts; `--files N` defaults to 300 split across `--languages` (default `rust,python,blood`), `--quick` uses 60 files for smoke runs, and `--scale` uses 1500 files (~100k LOC). Binary paths resolve from `--lexicon`/`--arcana`, `build/bin/`, then `target/release/`.

Each run measures cold `lexicon init` + `lexicon scan`, cold `arcana sync --repo`, then one-file edit (`M`), add (`A`), rename (`R`), and delete (`D`) rounds, each followed by `lexicon scan` + `arcana sync`. It records wall time, LOC/s, and process-tree peak RSS (via `scripts/process_rss.py`), and asserts from `LEXICON_PERF` output that every incremental phase runs `scan.adapter.<lang>.incremental` with zero `scan.adapter.<lang>.full` fallbacks — any fallback fails the run. `--json PATH` writes machine-readable results; `--markdown` prints a results table. `scripts/test_benchmark_scale.py` covers corpus determinism, perf-stage parsing, and a `--quick` end-to-end run when release binaries exist.

```bash
python scripts/benchmark_scale.py --quick --markdown
python scripts/benchmark_scale.py --scale --json results.json
```

## Lexicon production incremental scan diagnosis

The disposable `lexicon/evaluation/performance/incremental_phase0.py` harness profiles the actual CLI `init`/`scan` path, supports generated Python fixtures and archived pinned Git HEAD checkouts, and optionally enables a disposable source Git repository with `--git-source`. It covers unchanged scans, repeated edits, dirty private mirror repair, additions, deletions, renames and optional interruption. Runs report `LEXICON_PERF` stage timings and sampled memory. Bound expensive cold runs explicitly; never equate full-adapter time with full cold publication. See [Phase 0](lexicon-incremental-phase0-2026-10-01.md), the [Git source-mirror Phase 1 proof](lexicon-incremental-phase1-2026-10-01.md), and [Phase 2 persistent topology and CLI evidence](lexicon-incremental-phase2-2026-10-01.md). [Phase 3](lexicon-incremental-phase3-2026-10-01.md) establishes that consecutive one-file edits use bounded index lookups and copy-on-write index maintenance with zero unrelated fact-object reads and no post-incremental bootstrap. Repeated edit, deletion, shared-node activation, corrupted pending recovery, and pinned-snapshot GC have dedicated regressions. [Phase 4](lexicon-incremental-phase4-2026-10-01.md) removes the last whole-language dependency loader from normal planning. Its production CLI `--assert-bounded` gate covers both one-file edits, checks related topology-safety reads separately, and compares partition-load counts across unrelated fixture growth. [Phase 5 pinned-Hermes acceptance evidence](lexicon-incremental-phase5-2026-10-01.md) records the **failed** full cold attempt, censored 320-file attempt, complete paired pinned-package runs, exported-fact discrepancies and successful package cancellation recovery. Treat that report as an open release blocker, not a benchmark sign-off. [Phase 5 follow-up repairs](lexicon-incremental-phase5-repairs-2026-10-01.md) confirm exact pinned-package fact parity with no full retry for comment edits, and demonstrate completed cold publication on the previously censored 302-file pinned Hermes agent/ subset after indexing Python source offsets. Neither result replaces completed full-repository before/after acceptance. [Cold index and interstack follow-up](lexicon-phase5-cold-partitions-interstack-2026-10-01.md) adds fail-closed paired 302-file diagnostics with exact Python export hashes, parallel CAS shard publication, measured contract-detector stages and a deterministic partition regression; a subsequent indexed callable-ownership run reduced interstack detection to 3.196 s with exact Python fact parity. [Phase 5 scaling and publication diagnosis](lexicon-phase5-scaling-publication-2026-10-01.md) distinguishes an incomplete 1,000-file cold attempt from a completed 544-file cold/no-change/edit run. That run identifies full interstack refresh as the current edited warm-scan bottleneck and records finer publication timers; [the interstack delta-refresh design](../planning/lexicon-interstack-delta-refresh.md) specifies a safe next repair. Full-Hermes acceptance is still required.


## Repository-agent benchmark

The active runner is:

```bash
python evaluation/run_agent_benchmark.py --help
python evaluation/run_agent_benchmark.py --check
```

Default conditions are:

```text
plain
lexicon-arcana
```

The L+A condition builds only Lexicon, Arcana, and Lexicon adapters. It prepares aligned immutable Lexicon and Arcana state, exposes the frozen `evaluation/skills/lexicon-arcana/SKILL.md`, and keeps normal shell, Git, and direct source inspection available.

CBM can be requested explicitly:

```bash
python evaluation/run_agent_benchmark.py --condition plain --condition lexicon-arcana --condition cbm
```

`grimoire` is deliberately absent from the accepted condition set. New benchmark summaries use `lexicon-arcana.agent-benchmark.v2` and new provenance uses `lexicon-arcana.agent-benchmark.provenance.v1`.

## Retired task handling

The task catalogue retains the historical `grimoire-state-maintenance-ownership` case with `retired: true`. The new-run selector excludes retired tasks and rejects an explicit attempt to run one.

The task remains in the catalogue because historical summaries and grounding reports may still need their original rubric and repository identity during revalidation. Retired tasks skip current-checkout evidence-prefix validation because the implementation they reference has intentionally been deleted from current HEAD.

## Historical Grimoire evidence

The following remain evidence, not active product surfaces:

- saved Plain/CBM/Grimoire benchmark summaries and reports;
- `grimoire.mcp-audit.jsonl` recordings;
- historical Grimoire grounding-handle support in the result validator;
- historical import and revalidation utilities;
- the `grimoire-context` agent-discovery adapter for frozen context-package artifacts;
- old Grimoire knowledge/Arcana evaluation corpora tied to retired implementation revisions.

Do not rewrite or delete those artifacts merely because the product was retired. Their original names are part of the experimental record.

Historical results may be revalidated without rerunning the retired product:

```bash
python evaluation/revalidate_agent_benchmark.py --task <historical-task-id>
```

The revalidator reconstructs the pinned repository revision when needed and understands old Grimoire audit evidence. It does not make Grimoire a runnable current condition.

## Benchmark controls

The component comparison and incremental measurement scripts select the legacy `.lexicon` directory explicitly so older and newer binaries use the same fixture paths. The Arcana comparison likewise selects `.arcana`. Release verification separately exercises the default `.warlock` layout.

A fair current comparison uses:

- the same repository revision and task wording;
- the same model/provider and completion criteria;
- equivalent warm/cold state, reported explicitly;
- normal shell, Git, and direct file access in every condition;
- only the named optional analysis surface for each assisted condition;
- all model calls, token usage, preparation cost, and elapsed time;
- exact citation validation against the pinned checkout;
- no hidden prepared answer or free preassembled context package.

Measure answer quality separately from grounding validity and efficiency. Prepared analysis is useful only if it improves the task outcome or reduces discovery cost without degrading correctness.

## Benchmark results

The [Homunculus and Cerberus benchmark](homunculus-cerberus-benchmarks.md) compares manual editing, write-and-verify and boilerplate generation. It reports token use, elapsed time and independent grades, with a separate comparison of native and synchronous MCP calls.

[Benchmark collection](../../evaluation/benchmark_collection.py) records `timed_out` separately from `termination_confirmed`. A timed-out run cannot score, even if it later exits successfully. An unconfirmed stop leaves `exit_code` null. [Revalidation](../../evaluation/revalidate_agent_benchmark.py) skips answer and audit files for timed-out or unconfirmed runs and preserves their exclusion from scoring. Check for a surviving process before reusing that checkout. A malformed usage file sets `usage_error` on its own run.

The Arcana and Lexicon profilers share a [process-tree sampler](../../scripts/process_rss.py). Treat `peak_process_tree_rss_bytes` as a lower bound if `process_tree_rss_complete` is false. A null peak means no readable sample was obtained.

## Interpretation

Repository graphs and semantic facts are not expected to win every task. Exact identifiers and small local call chains often remain cheaper with direct inspection. Larger or ambiguous ownership, cross-language, dependency, or architecture investigations are the intended cases where L+A may reduce rediscovery.

The Detekt completion-bounded experiment is retained as current evidence that L+A can reduce fresh input and total investigation work while preserving accepted answer quality. It does not establish a universal performance guarantee.

Historical Grimoire results remain useful specifically as evidence for why the umbrella discovery layer was retired.

## Code map

| Verification surface | Primary implementation or artifact | Protecting checks |
| --- | --- | --- |
| Root active matrix | `scripts/workflow.py` | `scripts/test_workflow.py` and component suites |
| Architecture policy | [tools/pitlord/policy.json](../../tools/pitlord/policy.json), [tools/pitlord/repository.json](../../tools/pitlord/repository.json) | root workflow and standards CI |
| Documentation governance | `scripts/check_docs.py`, `.standards/docs_policy/` | root and component documentation checks |
| Lexicon correctness | `lexicon/` | package, adapter, corpus, and publication tests |
| Lexicon performance regression | `scripts/lexicon_perf_regression.py`, `scripts/lexicon_perf_multilang.py`, [scripts/lexicon_perf_baselines.json](../../scripts/lexicon_perf_baselines.json), `lexicon/examples/fact_stream_perf.rs`, `lexicon/examples/multilang_perf.rs` | quick micro + nine-language semantic matrix + Go oracle gate, plus explicit pinned repository tier |
| Lexicon scale benchmark | `scripts/benchmark_scale.py`, `scripts/process_rss.py` | `scripts/test_benchmark_scale.py` (corpus determinism, perf parsing, `--quick` end-to-end) |
| Arcana correctness | `arcana/` | Cargo storage, snapshot, ingestion, traversal, protocol, and vector tests |
| Current agent benchmark | `evaluation/run_agent_benchmark.py`, `evaluation/benchmark_runner.py`, `evaluation/benchmark_component_ablation.py` | preflight/provenance and grounding validation |
| Historical result compatibility | `evaluation/benchmark_grounding.py`, `evaluation/revalidate_agent_benchmark.py`, `evaluation/import_agent_benchmark_run.py` | frozen saved reports and pinned checkout reconstruction |

## Related docs

- [Agent benchmark findings](agent-benchmark-findings.md)
- [Release workflow](release-workflow.md)
- [Behavioral contract matrix](behavioral-contract-matrix.md)
- [Architecture verification](architecture-verification.md)
- [ADR 0006](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md)

## Notes

Historical benchmark compatibility is intentionally narrower than product compatibility: old evidence remains readable, but no retired Grimoire runtime, installation, MCP, or discovery behavior is protected for future execution.
