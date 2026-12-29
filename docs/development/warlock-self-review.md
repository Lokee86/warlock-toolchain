# Warlock self-review

Parent index: [Development](INDEX.md)

## Purpose

Use Warlock to select tests before editing and to review the finished change. The [CI job](../../.github/workflows/ci.yml) and local command run the same review.

## Overview

Install the [build prerequisites](release-workflow.md#requirements). Run from the repository root. Building replaces the generated `build/` directory. Rebuild when changing the tools or adapters.

```bash
python scripts/workflow.py build --version 0.8.0 --jobs 2
python scripts/self_review.py --base origin/main
```

Supply a different base commit with `--base` or an existing bundle root with `--bundle`. Use a build containing the discovery and strict-sync fixes below. The released v0.5.4 binaries predate them. The command makes a private copy of the binaries and adapters, checks its digest against the source and records `bundle_sha256` in `summary.json`. A rebuild during copying can abort the run. After copying, later builds cannot replace the tools used by either side. The command compares that base against the files in your checkout, including uncommitted edits and untracked files visible to Git. It stages two temporary trees with the same name because Go can use that name as repository identity. Only the base seeds the comparison. Temporary trees start without your registered consumers.

The base revision alone sets the ratchet. A tracked rename can give an unchanged function a new finding ID. The review records the full comparison in `raw-regressions.json` and lists exact matches in `moved-complexity.json` with both findings and the file hash. Only an advisory complexity finding with a unique match on both sides of a Git rename can be listed as a move. The entire file must be byte-identical in the two staged trees. The function name, line range, file extension, severity and measurement evidence must also match. Pitlord checks the candidate again with a copy of the original ceilings under their new IDs. The review fails if that changes any unrelated result. Changed bodies, copies, ambiguous matches and other detectors stay in the regression check. The full advisory count includes moves.

Every run prints a fresh directory under `.warlock/self-review/`. Read `report.md` inside it. Use `--output PATH` to choose a new directory. Existing destinations are refused so parallel reviews keep separate evidence. CI publishes the summary and a `warlock-self-review` artifact. Use `summary.json` for revisions, graph IDs and totals, `impact.json` for dependents, `scan.json` for all findings, `regressions.json` for the new or worsened findings and `docs.json` for documentation diagnostics. The area report, generated policy and SARIF cover the dependency checks. Keep reports local until you have checked the source paths and symbol names they disclose.

## Before editing

For ongoing work, keep a current analysis in your checkout. On a fresh clone, after the build, use these commands from the root. For an initialized checkout use `build/bin/arcana scan --repo . --fail-on-warnings`.

```bash
build/bin/arcana init --repo . --adapters build/adapters --fail-on-warnings
build/bin/arcana doctor --repo .
build/bin/arcana find build_analysis_scope --repo . --no-refresh
build/bin/arcana refs build_analysis_scope --repo . --no-refresh
```

With [Warlock MCP](../../warlock-operations/MANUAL.md), check `warlock_status`, then call `warlock_arcana_resolve_symbol` for `build_analysis_scope`. Pass the returned `snapshot` and `node_id` to `warlock_arcana_impact`. The [Arcana protocol](../reference/arcana.md#query-protocol) exposes the same operations as `resolve_symbol` and `impact`. Refresh with `arcana scan` after edits and resolve again. Pin the returned generation for related reads.

The [scope builder](../../arcana/index/src/scope.rs) connects to [execute_plan](../../arcana/index/src/scan/execute.rs) and the [Go incremental test](../../arcana/tests/managed_go.rs). A Rust change can affect which Go files reach analysis. Run `cargo test -p arcana --test managed_go package_scoped_incremental_matches_full_changed_owner` alongside `cargo test -p arcana --test managed_scope_execution`. Check unresolved references and inspect source before concluding that a caller is unaffected.

## What the review checks

- Arcana initializes both staged trees with strict warning handling. A doctor check and a repeat scan must preserve each tree’s generation and semantic snapshot ID. The review checks the managed head and graph, the MCP catalog and the analysis reported by `warlock_status`. Set `WARLOCK_INDEX_TIMEOUT` to a positive number of seconds for unusually slow cold initializations. The default is 300 seconds.
- Arcana resolves each changed file independently on both sides. This keeps deletions and former callers visible. Impact includes up to 25 dependents per file within three steps. Inspect `truncated` before relying on a short list. Unindexed files have no graph result.
- Pitlord runs the repository policy and checks Cargo imports, graph coverage and cycles. Its native ratchet blocks new cyclic edges, new or worse complexity findings, swallowed errors and unobserved outcomes. Other findings remain visible. The [separate pinned checker](architecture-verification.md#workflow-integration) retains its own rules.
- Archivist checks the shared `docs/` tree against the current graph, including active code maps. [Historical maps](../documentation-procedure.md#code-maps-and-historical-pages) retain retired paths. The repository link check and all three documentation policies still run separately.

## Interpreting error findings

Pitlord looks for action or flow evidence attached to the handler in the same source file. A neighboring handler or another file cannot supply that evidence. Check the [Rust recovery rules](../../lexicon/adapters/rust/README.md#error-handlers) and [TypeScript identity rules](../../lexicon/adapters/typescript/README.md) before treating a moved finding as a new defect. The two discarded results in the [Rust semantic fixture](../../lexicon/adapters/rust/tests/fixtures/semantic_fixture/src/lib.rs) exercise the detector.

## A measured run on Warlock

On 19 December 2026, two clean Windows archives of [632c4cc](https://github.com/Lokee86/warlock-toolchain/commit/632c4cc9f11038f7172c6e42a8c23cb57cd6150e) produced the same snapshot, `sha256:3cff01282d6ca12c2174c79702052963914c2ec4d8b63ab6b5fb8976e0b62a0b`. Both indexed 1,273 source paths, 88,650 nodes and 207,301 edges. Neither graph contained any `.warlock/` nodes. Archivist reported zero findings. Pitlord reported 297 advisories, including 262 complexity findings.

To repeat the comparison, build that revision and extract two Git archives of it into separate directories both named `warlock-toolchain`. Keep the bundle outside the first tree and copy it into `.warlock/tools/` in the second. In each tree use the corresponding binaries, run `lexicon init --repo . --adapters <absolute-adapter-directory>` and `arcana sync --register --fail-on-warnings`. Compare both tools’ `CURRENT` files and run Arcana `stats` and `architecture_summary` with the latter scoped to `.warlock/`. Compare the two installations on the same machine. Tool versions and subsequent commits can change the totals.

The original v0.5.4 trial added 752 hidden C# nodes when the bundle was inside the checkout. Strict sync also rejected two known labels. The corrected graph retains 299 unresolved symbols and seven incomplete analyses without treating either label as an unknown format. An unknown future label still triggers a warning. Local build outputs exposed another discrepancy. MSBuild sources and directory facts from Rust and C# builds now stay out of the repository graph.

This workflow also caught a regression in its own implementation. Adding the two labels increased four already complex match expressions. A single list now defines both translations. Tests pin the original 15 persisted codes and verify that both additional labels keep their previous string encoding. No thresholds changed.

## Code map

| Responsibility | Implementation and evidence |
| --- | --- |
| Review, staging and comparison | `scripts/self_review.py`, `scripts/check_architecture.py`, `scripts/test_self_review.py` |
| Discovery and ignored directories | `lexicon/adapters/csharp/Discovery.cs`, `lexicon/src/adapters/go/discovery.rs`, `lexicon/src/adapters/host.rs`, `arcana/index/src/storage/analysis.rs`, [repository exclusions](../../.lexiconignore) |
| Reason labels and persisted codes | `arcana/graph/src/repository/unresolved.rs`, `arcana/graph/src/repository_store/format_tests.rs` |
| Handler identity and intentional cleanup | `lexicon/src/adapters/rust/semantic_facts.rs`, `lexicon/tests/rust_adapter.rs` |

## Related docs

- [Contributor verification](../../CONTRIBUTING.md#verification-before-submitting-a-pull-request)
- [Behavioral contract matrix](behavioral-contract-matrix.md)
- [Warlock manual](../reference/warlock-manual.md)

## Notes

A zero regression count can coexist with existing advisories. The full scan and the pinned Rust-only comparison cover different inputs. Compare each with its own baseline. Run focused component tests and the platform tests as well.
