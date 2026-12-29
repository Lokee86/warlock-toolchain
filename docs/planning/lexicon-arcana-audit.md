# Audit of the Lexicon and Arcana boundary

Parent index: [Planning](INDEX.md) · [Target architecture](lexicon-arcana-refactor.md) · [Cutover gates](arcana-migration.md)

## Purpose

Identify what has to move, what can be shared and which defects could survive a mechanical crate split. This audit describes [the common branch base at `332da70`](https://github.com/Lokee86/warlock-toolchain/tree/332da70aae472b7b2e827d7bc750b5bb70d5051c). Paths and counts refer to that revision. Planning documents describe the proposed changes separately.

## Overview

The main duplication is lifecycle management. The current Lexicon CLI can publish facts and invoke a registered Arcana consumer. Operations can then request another graph update. Each store has its own current pointer. A single visible command today can therefore perform two graph checks, and a successful fact publication can precede a failed graph build.

The [original Lexicon description](https://github.com/Lokee86/warlock-toolchain/blob/2896676ff7e8f1cf92dcb8f83b7e708c6291b877/README.md#L3-L31) treated language support as shared infrastructure. [Consolidation was considered](https://github.com/Lokee86/warlock-toolchain-legacy/blob/40fa994ba74c51b9cbd82e6d2e2c9f720f37110d/docs/LEXICON_ARCANA_BOUNDARY_REVIEW.md#L34-L107) before the [repository-only consolidation decision](https://github.com/Lokee86/warlock-toolchain-legacy/blob/6fa823656111327464442c40652c502df49e58ae/docs/LEXICON_ARCANA_BOUNDARY_REVIEW.md#L5-L71). Today's product decision changes that boundary. Preserve those records as history.

## Current publication path

| Boundary in the checkout | Observation and consequence |
| --- | --- |
| [Direct scan](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/scan/direct.rs), [engine](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/scan/engine.rs), [transaction](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/scan/transaction.rs#L22) | Both scan paths can finish publication. Changing just the CLI leaves other writers intact. Include initialization, rebuild and watch. |
| [Pending recovery](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/storage/pending.rs) and [store](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/storage/store.rs#L122) | Pending work protects fact publication. Recovery must cover the graph before advancing the live head. |
| [Arcana sync](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/cli_sync.rs#L39-L79) and [registration](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/cli_sync.rs#L97-L126) | Reads the fact head, selects an existing graph, rebuild or delta, writes another head and can register itself for subsequent scans. A library call to this routine as-is still reads a mutable head. |
| [Operations lifecycle](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-operations/src/lexicon.rs#L156-L193), [sync path](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-operations/src/lexicon.rs#L622) and [read guard](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-operations/src/workspace.rs#L378) | Hooks and explicit refresh can overlap. Readers handle `needs_sync`. Replace all three paths together. |
| [Graph operations](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-operations/src/arcana.rs), [Pitlord](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-operations/src/pitlord.rs), [Archivist](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-operations/src/archivist.rs) and [UI catalog](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-ui/src/catalog.rs) | Consumers need the same pinned generation across requests that combine source evidence and graph answers. Preserve bounded results, repository authorization and read-only modes. |

The [Warlock CLI](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-cli/src/commands.rs#L193-L257) runs both executables and reports separate phase outputs. Its [shortcuts](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-cli/src/main.rs#L106-L110) still send watch and find to Lexicon. The [UI backend](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-ui/src/backend.rs#L228-L242) also invokes both commands. [MCP doctor](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-mcp/src/doctor.rs), [self-review](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/scripts/self_review.py#L144-L153) and [Hermes](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/integrations/hermes/README.md) refer to retiring binaries, fields or tool names. Update these callers in the same cutover. The inventory covers this repository. Third-party scripts may need manual changes.

Review used a fresh index of the baseline, graph impact queries (depth 3, limit 60), exact references and direct source inspection. The impact results included 13 dependents of `finish_scan_publication`, 22 of `run_sync_with_warnings`, 35 of `recover_pending` and nine of `graph_snapshot`. These are bounded graph results. Trait dispatch, fixtures, subprocesses, config and packaging require separate searches. An empty impact result for `LanguageAdapter` missed the visible registrations.

## Extraction inventory

The source inventory counted lines containing Rust tokens in tracked `src` files, excluding test paths and common test attributes, retained parity suites and vendored grammar code. It covered 750 files and 137,931 token-bearing lines. Of 73,658 in the Lexicon library, 52,566 (71%) are in dedicated adapter directories plus generic fallback. Storage, scanning, repository handling, lookup and cross-stack analysis account for another 5,515, 3,268, 2,695, 1,339 and 3,773 respectively. These figures indicate ownership and scale. They do not estimate deletions or speedup.

| Area | Evidence and disposition |
| --- | --- |
| Language registry | [Definitions](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/languages/definition.rs) and [host](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/adapters/host.rs#L29-L40) register 12 dedicated families plus generic support. Keep candidates, overrides and capability queries in Lexicon. |
| Contracts | [Adapter contract](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/adapters/contract.rs), [analysis](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/storage/analysis.rs), [fingerprint](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/adapters/fingerprint.rs), [inspection](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/inspect.rs) share types across the intended split. Separate pure validation from storage errors and inject version inputs. |
| Repository engine | Move `api` repository calls, `repository`, `scope`, `scan`, `storage`, `interstack` and `lookup` to Arcana's index and lifecycle layers. Split config, watch and consumer policy at the writer boundary. |
| Graph | Split [fact ingestion](https://github.com/Lokee86/warlock-toolchain/tree/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/lexicon) into verified index reads and graph projection. Keep [repository](https://github.com/Lokee86/warlock-toolchain/tree/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/repository) and [repository store](https://github.com/Lokee86/warlock-toolchain/tree/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/repository_store) together. Move update planning out of CLI handlers. Preserve standalone import, packed graph and vector paths. |
| Helpers | [Adapter inventory](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/adapters/README.md) identifies active Roslyn, TypeScript and Go helpers. They add 57 non-test source files outside the Rust count. Historical Python, Ruby and Rust trees are parity or fixture material. Preserve excluded workspaces and Blood grammar build paths. |
| Tests and policy | 59 of 69 top-level Lexicon Rust test files use `mod support`. Split [test support](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/tests/support/mod.rs) before moving store fixtures. The [imports](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/tools/pitlord/imports.json) and [repository rules](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/tools/pitlord/repository.json) encode package names and dependencies. [Architecture checks](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/scripts/check_architecture.py) enforce them. |

**The two packages already implement parts of the same storage format.** Both [Lexicon](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/storage/snapshot.rs) and [Arcana](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/lexicon/snapshot.rs) define the snapshot hash domain. Both [Lexicon binary storage](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/storage/binary/mod.rs) and [Arcana ingestion](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/lexicon/binary_v2.rs) define the v2 magic and record limits. Consolidate these in the index. Preserve Arcana's [selective two-pass reads](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/lexicon/snapshot_compact_visit.rs) and [compact projection](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/lexicon/stream_compact.rs). Replacing selected reads with full object materialization would change memory behavior.

All 15 named language surfaces must remain covered. Count C and C++ separately under `c-family`, and TypeScript, JavaScript and Svelte under `typescript`. The remaining ten are Blood, C#, GDScript, Go, Java, Kotlin, LotusScript, Python, Ruby and Rust. Generic fallback is a separate path. A shared family does not imply equal analysis depth or an available test runner.

### Where shared facts help

- Five tables hold 105 suffix entries over 40 distinct suffixes. Lexicon dedicated routing has 39, Pitlord 27, UI parsing 12, UI labels 17 and interstack routing 10. Generic routing adds 49 entries. Inspection and [capabilities](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/adapters/capabilities.rs#L116) also repeat the same 24 names and aliases. One registry can answer different questions without making every consumer parse everything.
- Lexicon, Pitlord and UI declare 5, 13 and 6 grammar dependencies across 13 packages. UI's 12 suffix-to-grammar choices already agree with Pitlord. Share selection without making a grammar mandatory for a caller asking only about a suffix. [Pitlord syntax selection](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/pitlord/pitlord-core/src/complexity/syntax.rs#L22) assumes C for headers. A paired C and C++ fixture selected different languages for the same header suffix.
- [Java manifest parsing](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/adapters/java/dependencies.rs#L243-L841) and [Kotlin Gradle](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/adapters/kotlin/gradle.rs) and [Maven](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/src/adapters/kotlin/maven.rs) readers span 1,018 token-bearing lines in the measured regions. Comment handling already diverges. Consolidate shared parsing behind equivalent fixtures. Preserve language-specific resolutions.
- Three ignore lists share 41 entries out of 51, 42 and 48. Keep exclusions specific to the task. Pitlord production status also mixes vendor, fixture and test policies. It cannot identify a runnable test suite.
- In a mixed fixture all 66 exported graph node identities matched fact identifiers. Eighteen had source attributes and zero exported rows carried language. [Graph serialization](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/protocol/response.rs#L29-L40) and [UI fallback](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/warlock-ui/src/model.rs#L376-L389) explain why the catalog loses labels. Join by immutable identity within the same generation. Keep graph-local IDs for traversal.

## Incremental graph correctness

Tested the current two-command workflow on Windows with local binaries from `90a70c9` after checking the relevant engine and frontend sources against `332da70`. These are baseline probes. They do not measure the proposed design.

For [#80](https://github.com/Lokee86/warlock-toolchain/issues/80), create `alpha.gd` and `beta.gd`, substituting the file stem for `NAME` below. Use LF and UTF-8.

```gdscript
extends RefCounted
func NAME_one():
    return 1
func NAME_two():
    return 2
func NAME_call():
    return NAME_one()
```

Initialize with `lexicon init --repo . --adapters <bundle>/adapters --languages gdscript`. After initialization and each `lexicon scan --repo .` run `arcana sync --lexicon .warlock/lexicon --state <managed>`. Edit the return call in alpha, then beta, scanning after each. Build a control from the same final facts into another empty state directory. Resolve symbols afresh per graph using `arcana.query.v1`. Compare outgoing and incoming `calls` with `neighbors`.

| State | Call from alpha | Call from beta | Incoming to alpha_two |
| --- | --- | --- | --- |
| Initial | alpha_one | beta_one | none |
| First overlay | alpha_two | beta_one | alpha_call |
| Second overlay | **alpha_one** | beta_two | **none** |
| Clean control | alpha_two | beta_two | alpha_call |

The second update succeeded with zero compatibility warnings. Reopening the existing graph kept the stale answer. A matching snapshot ID alone cannot establish correctness. Check [planning against the prior store](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/cli_sync_build.rs#L265-L344) and [copying the packed graph](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/arcana/src/cli_update.rs#L60-L78) together. This identifies a failure boundary without assuming a specific fix.

For [#81](https://github.com/Lokee86/warlock-toolchain/issues/81), a single call-target edit in separate C, Blood and Java fixtures returned exit 3 with `replacement repository delta changes the owned node set`. Retrying reproduced the failure. A clean graph from the same final facts succeeded. Both regressions block enabling the affected incremental paths in the unified workflow. A verified full build is a safe interim path. Do not reuse an old graph solely because its ID matches.

## Filed defects

Each issue includes reproduction steps, observed behavior and a proposed regression check. Keep unrelated fixes separate from the extraction.

| Issue | Reproduced finding | Test to preserve |
| --- | --- | --- |
| [#79](https://github.com/Lokee86/warlock-toolchain/issues/79) | Kotlin reads a Maven dependency inside an XML comment. | Commented and active dependency pair across Java and Kotlin. |
| [#80](https://github.com/Lokee86/warlock-toolchain/issues/80) | A second graph overlay loses the first edit. | Compare both edge directions with a clean graph over successive edits. |
| [#81](https://github.com/Lokee86/warlock-toolchain/issues/81) | Valid C, Blood and Java changes cannot update the graph. | Require correct delta or one classified rebuild. |
| [#82](https://github.com/Lokee86/warlock-toolchain/issues/82) | Ruby loses single-quoted gems and treats test-only gems as runtime. | Quote styles, group blocks and runtime controls. |
| [#83](https://github.com/Lokee86/warlock-toolchain/issues/83) | Archivist requires a code map for an excluded Cargo member. | Glob with and without workspace exclusion. |
| [#84](https://github.com/Lokee86/warlock-toolchain/issues/84) | Packaged C# helper lacks the Roslyn MSBuild host directory. | Project load from an installed bundle in an empty directory. |
| [#85](https://github.com/Lokee86/warlock-toolchain/issues/85) | Windows extended paths cause C# project loading to fall back to files. | Equivalent normal and extended paths with the host present. |
| [#86](https://github.com/Lokee86/warlock-toolchain/issues/86) | Blood drops structured `test_deps` entries. | Static dependency and test dependency with distinct roles. |
| [#87](https://github.com/Lokee86/warlock-toolchain/issues/87) | Blood loses explicit workspace members lacking local manifests. | Root declaration with two distinct member directories. |
| [#88](https://github.com/Lokee86/warlock-toolchain/issues/88) | Go reports `Testhelper` as a test. | Lowercase helper beside a valid test. |
| [#89](https://github.com/Lokee86/warlock-toolchain/issues/89) | UI groups indexed C++ files under `other`. | File facts through graph export and catalog filtering. |
| [#90](https://github.com/Lokee86/warlock-toolchain/issues/90) | Rust emits a runtime edge to a dependency's integration test. | Separate library and feature-gated test targets. |
| [#91](https://github.com/Lokee86/warlock-toolchain/issues/91) | On Windows with long paths disabled, self-review failed to stage a tracked benchmark at 275 characters. | Exercise staging with long and short temporary roots. |

## Related docs

- [Target architecture](lexicon-arcana-refactor.md) and [cutover plan](arcana-migration.md)
- [Current component ownership](../architecture/components.md) and [analysis stack](../architecture/analysis-stack.md)
- [Dependency semantics](https://github.com/Lokee86/warlock-toolchain/blob/332da70aae472b7b2e827d7bc750b5bb70d5051c/lexicon/docs/DEPENDENCY_SEMANTICS.md) and [behavioral contracts](../development/behavioral-contract-matrix.md)

## Notes

A missing feature, unsupported dynamic construct or unproven runner is a coverage gap. The issue list is limited to observed contradictions or failures. Keep prior measurements and benchmark prompts intact. Recheck active workflows when the implementation lands.
