# Architecture verification

Parent index: [Development](INDEX.md)

## Purpose

Define the executable policy and focused test gates that protect Warlock Toolchain ownership, component independence, active release boundaries, and documentation contracts.

## Overview

Arcana uses `arcana-index` and `arcana-graph` at runtime. Its tests and delta benchmark also construct normalized Lexicon facts. The graph check includes this edge, and the Cargo metadata check restricts it to `dev-dependencies`, including renamed packages.

Pitlord owns repository-level architectural invariants that are reliable to detect statically. Focused Go, Rust, Python, and workflow tests remain the executable proof for detailed runtime behavior.

Grimoire's former runtime, MCP lifecycle, repository state, and Lodestone integration are retired and are no longer protected as active compatibility surfaces.

## Pitlord gate

Run:

```bash
pitlord validate --policy tools/pitlord/policy.json
pitlord check --repo . --policy tools/pitlord/policy.json
```

The current policy protects:

- ADR 0006 and the active retirement decision;
- presence of the `lexicon` and `arcana` workspace manifests in the root workspace;
- Lexicon independence from retired Grimoire implementation packages;
- timeout-bounded Arcana external-consumer execution (`arcana/src/managed/consumer/`);
- explicit root build/test/release ownership;
- absence of Grimoire from active build, install, and release surfaces;
- generated-state ignore ownership.

## Cyclomatic complexity

For a local estimate, run `pitlord scan --repo . --analyzers cyclomatic-complexity` against a checkout with an up-to-date Arcana snapshot. The scanner counts decision points in callable source spans, starting at one. It reports scores above 15 as warnings and above 25 as high severity. Both are advisory by default. Add `--guard-analyzers cyclomatic-complexity` to fail the scan on findings. The [self-review](warlock-self-review.md) compares both revisions with the same scorer and blocks new or increased findings.

Pitlord uses Tree-sitter to parse Rust, Python, JavaScript, TypeScript (including JSX and TSX), Go, Ruby, C, C++, C#, Java, Kotlin and GDScript. It matches declarations to graph spans and assigns each decision to its innermost function or closure. Nested functions missing from the graph get names scoped to their indexed parent and a source fingerprint. Editing such a function, including its formatting, can require a new ceiling. Moving it among siblings preserves its fingerprint. Comments, literal text, type syntax and identifiers such as Python's `case` add no decisions. Branches inside parsed string interpolations still count.

Each function starts at one. Conditions, short-circuit operators, conditional expressions, guards and exception handlers add paths. Each parsed `for`, `while` or `do ... while` loop adds one, including a `for` loop without a condition. A default arm adds no decision. An exhaustive Rust `match` with N arms adds N minus one. A plain return adds nothing. A Rust `?` or `let ... else` adds one for its conditional exit.

Scores are estimates. Pitlord does not expand macros or evaluate compile-time conditions. Incomplete syntax can limit parser recovery. LotusScript and unrecognized extensions use a lexical estimate. When upgrading a persisted ratchet, compare both revisions with the new scorer before reviewing ceiling changes.

To enforce a limit, add a rule to a policy and use `pitlord check`. For example, this policy checks Rust sources under `src/` and excludes generated code.

```json
{
  "version": 1,
  "rules": [{
    "id": "branch-count",
    "type": "max_cyclomatic_complexity",
    "include_paths": ["src/*.rs"],
    "exclude_paths": ["src/generated"],
    "warn_complexity": 12,
    "max_complexity": 20
  }]
}
```

An omitted scope checks all callable sources. `ignore_functions` matches a symbol, qualified name or `path#symbol`. The wildcard `*` can cross directories. Live checks compare source bytes with the indexed file digest before scoring. Missing, inaccessible or stale files in scope fail the policy. Run `arcana scan` after editing source files. Snapshot-only diffs lack the original source text. Compare live checkouts with matching snapshots using `pitlord check --no-tighten`.

For legacy code, set `ratchet_file` to a repository-relative JSON file with reviewed ceilings such as `{"version":1,"entries":{"src/lib.rs#route":27}}`. Unlisted functions must meet the policy limit. With `ratchet_tighten` enabled, a check without complexity errors can lower observed ceilings and remove entries that meet the limit. Review the diff before committing. Unobserved entries stay intact. Same-name functions in one file share the highest observed score. Baseline generation, MCP checks and `--no-tighten` leave the file unchanged.

The repository CI checker remains pinned. Adding a detector to this workspace does not enable complexity enforcement in that job.

## Rust imports

[`imports.json`](../../tools/pitlord/imports.json) lists each package's permitted direct internal dependencies. Permission never passes through another crate. For example, MCP can use Warlock operations, but it cannot import Arcana through that permission.

| Package | Internal boundary |
| --- | --- |
| CLI support, standalone Rust adapter, tree-sitter-blood | No internal dependencies |
| Lexicon and Pitlord core | tree-sitter-blood only |
| Lexicon CLI | Lexicon and CLI support |
| Arcana, Warlock CLI and desktop launcher | CLI support only |
| Pitlord | Only `pitlord-arcana` may link Arcana. Each Pitlord crate has a separate list of permitted peers. Only the CLI may use CLI support. |
| Archivist | Only `archivist-cli` may use CLI support. Each crate has its own permitted peers. |
| Warlock operations | Integrates the tools and can use their existing CLI library entry points |
| Warlock MCP | Warlock operations and CLI support |

Cargo metadata identifies actual package names for renamed, optional, build, development and target-specific declarations. The checker rejects unknown packages, unclassified manifests, targets outside their owning crate, unapproved internal dependencies and cyclic permission lists. Ordinary third-party dependencies remain outside the internal allowlist.

The checker stages Rust sources and Cargo manifests and lockfiles in a temporary directory. It omits `lexicon/adapters/rust/tests/fixtures/` because those parser inputs include incomplete Cargo projects. The standalone adapter and its tests remain in scope. Arcana indexes Rust and publishes the matching graph in one scan. Each package becomes a Pitlord area, with nested packages assigned to their own areas. Pitlord checks ownership, forbidden relationships and cycles. Every area must contain indexed files. Observed direct links must match the reviewed list, so removing a dependency also requires removing its permission.

## Workflow integration

The platform test jobs include every Archivist crate. Run `cargo test --locked --all-targets -p "archivist-*"` to check them locally. The core scanner and file operations have no dependency on other Warlock tools.

The [Pitlord architecture job](../../.github/workflows/documentation-standard.yml) builds Lexicon, Arcana and Pitlord from commit `d334237b22a0f2f7be42a8e18e7b705ea259708f` in a separate checkout before checking out the proposed code. The proposed checkout supplies the policy, orchestration and source files. Review changes to those files together. To upgrade the checker, review the new commit and run both sides of the comparison with the same binaries.

The separate [Warlock self-review](warlock-self-review.md) builds the proposed bundle and analyzes the entire checkout on both sides of the change. It verifies strict sync, MCP and live documentation targets and uses Pitlord's native ratchet for cyclic edges, complexity and semantic errors. It runs alongside the trusted checker. The separate checkout protects the pinned build from the proposed Cargo configuration. Proposed Python tests and orchestration still run on the same runner afterward and can replace or bypass those binaries. Review changes to those steps.

The repository rules and crate boundaries always apply in the pinned job. For scan findings, the comparison uses the PR base commit or the previous push tip. If a rebase removes the previous tip from the checkout, CI fetches that exact commit and fails if it cannot be retrieved. If there is no previous tip, the job records the current findings without a comparison.

- New dependency knots fail the job. Pitlord identifies a knot by its member files. An existing knot may shrink in place if its first member stays the same. Changing that first member can require review of a new finding.
- Other new findings, including hubs, bypasses, swallowed errors and unobserved outcomes, produce warnings. Growth in the reported direct or transitive dependent count also produces a warning.
- The job annotates changes and saves the generated policy, area analysis and full SARIF reports in the `pitlord-architecture` artifact. The full scan includes existing findings. Each Pitlord policy check has a two-minute process limit. The complete comparison step has a ten-minute limit.

To reproduce CI locally, use all three binaries and the adapters from the pinned checker checkout. The `--legacy-adapters` option selects its split indexing commands for both revisions. Omit it when using a local 0.8 bundle, which uses `arcana init` instead.

```bash
python -m unittest discover -s scripts -p test_architecture.py
python scripts/check_architecture.py --bin-dir ../checker/target/release \
  --legacy-adapters ../checker/lexicon/adapters --base "$(git merge-base HEAD origin/main)"
```

Reports default to `.tmp/pitlord/`. The [platform jobs](release-workflow.md#pull-request-checks) run component tests independently. Local `python scripts/workflow.py test` and release builds still run the repository file policy with the local Pitlord binary.

### Interpreting Rust findings

The workspace scanner excludes `tests.rs`, `*_tests.rs`, `*_test_support.rs` and `*_bench.rs` from production counts. Inline test modules can still contribute edges. A location-based `closure@line:column` name identifies an anonymous callback and cannot establish a reusable wrapper.

## Review requirements

Changes to component ownership, module identities, public protocols, persisted formats, process boundaries, or source-of-truth rules require:

1. an update to the canonical architecture or contract owner;
2. an ADR when the decision is consequential, surprising, cross-cutting, or difficult to reverse;
3. focused tests and an updated Pitlord rule when the invariant is mechanically enforceable;
4. migration and compatibility notes when existing state or consumers are affected.

A passing Pitlord check does not waive those review requirements.

## Code map

| Verification responsibility | Implementation | Related tests or gates |
| --- | --- | --- |
| Canonical policy composition | [tools/pitlord/policy.json](../../tools/pitlord/policy.json) | `pitlord validate` in root workflow and CI |
| Repository architecture rules | [tools/pitlord/repository.json](../../tools/pitlord/repository.json) | `pitlord check` in root workflow and CI |
| Rust dependency boundaries and scan comparison | [tools/pitlord/imports.json](../../tools/pitlord/imports.json), `scripts/check_architecture.py` | `scripts/test_architecture.py` and the Pitlord architecture job |
| Shared release workflow | `scripts/workflow.py` | `scripts/test_workflow.py` |
| Arcana consumer lifecycle | `arcana/src/managed/consumer/` | `arcana/tests/managed_consumer_execution.rs` |
| Lexicon language semantics | `lexicon/` | Lexicon package and adapter tests |
| Arcana publication and graph/protocol | `arcana/src/`, `arcana/index/`, `arcana/graph/` | Arcana Cargo tests and root protocol capability verification |

## Related docs

- [Component architecture](../architecture/components.md)
- [Behavioral contract matrix](behavioral-contract-matrix.md)
- [Release workflow](release-workflow.md)
- [Architecture decisions](../decisions/INDEX.md)

## Notes

New Pitlord rules should protect a named durable invariant. Do not turn architecture policy into a style checker, encode historical Grimoire behavior as a current contract, or speculate about future package structures.
