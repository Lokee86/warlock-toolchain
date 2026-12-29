# Arcana cutover and acceptance plan

Parent index: [Planning](INDEX.md) · [Target architecture](lexicon-arcana-refactor.md) · [Baseline audit](lexicon-arcana-audit.md)

## Purpose

Replace the two current analysis tools in one pre-1.0 release. Migrate first-party callers together, rebuild generated state from source and leave the old installation's data untouched. This document preserves the pre-cutover inventory and acceptance gates. [ADR 0008](../decisions/0008-unified-arcana.md) records the decision. The [operator guide](../reference/state-and-migration.md) covers the new source tree. The combined catalog has 66 operations.

## Overview

**One executable for repository analysis, one MCP catalog, one state format.** Remove the standalone Lexicon CLI and `arcana sync`. No old command aliases, compatibility catalog, dual writes, automatic imports, snapshot converters or deprecation period. Ship a concise breaking-change note in a minor release. The [stability table](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/STABILITY.md) lists guarantees for 1.0. Settle the final names and schemas before that freeze.

Users with automation must update command names, cached MCP tool lists, allowlists and parsers of changed responses. Old local graphs need a fresh build. The practical costs are one client update, reapplying custom settings, a cold scan and temporary space for two stores. No compatibility code follows those users into the steady-state workflow.

## Command and client changes

| Current entry point | Target behavior |
| --- | --- |
| `lexicon init`, `scan`, `rebuild` | `arcana init` creates config and the first complete pair. `arcana scan` updates it. `arcana rebuild` forces a clean build. Carry over language selection, scope, cancellation, budgets, progress and warning policy. |
| `lexicon demon` and watch controls | `arcana watch` uses the same writer. Support start, stop, status, cancellation, lock ownership and change coalescing. |
| `lexicon status`, `doctor`, `languages`, `inspect` | Merge both status views under `arcana status`. Keep diagnostics, language selection, capability reporting and standalone artifact inspection. Invalidate affected inputs on configuration changes. |
| `lexicon find`, `show`, `refs`, `calls`, `grep` | Same subcommands under `arcana` for bounded direct lookup. Keep explicit read-only mode. Any authorized automatic refresh uses the unified transaction. Pinned reads and MCP lookups never start a writer. |
| `lexicon export`, `gc`, `consumer` | Same operations under `arcana`. Keep fact export, preview/apply, named consumers, retry, timeouts, results and approval checks. |
| `arcana sync`, `--register` | Delete both. Eliminate built-in self-registration, post-scan sync and repair prompts. All graph construction for managed repositories occurs inside publication. |
| `arcana query`, `impact`, `protocol`, `status` | Open one pinned pair. Keep traversal limits and direction, relation filters, diffs and warnings. Distinguish generation, semantic ID and explicit standalone artifact. Reject expired or unrelated handles. |
| `arcana import-facts`, `update-facts`, `benchmark`, `vectorize`, `semantic-query` | Retain standalone artifacts and optional vectors. An import cannot change the managed head. Vectors must match their graph. |
| `warlock init`, `sync`, `status`, `review` | Keep these as Warlock's own front door. Init calls Arcana init once. `warlock sync` means one Arcana scan. Preserve independent Scribe setup and review steps. Report a single analysis result. |
| `warlock watch`, `find`, `impact`, `query` and pass-through | Route [shortcuts](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/warlock-cli/src/main.rs#L106-L110) to Arcana. Remove `warlock lexicon`. Keep `warlock arcana` as the analysis pass-through. |
| `warlock-mcp doctor`, `warlock-mcp init` and UI | Update bundle discovery, health checks, approved operations, progress and recovery. MCP init remains client setup. UI uses the same Arcana lifecycle through its packaged backend. |

### Rust and wire contracts

- Update repository callers to the Arcana facade. Remove obsolete Rust modules and imports. Keep adapter-only builds independent of Arcana. Move shared command capture out of [the Lexicon operation handler](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/warlock-operations/src/lexicon.rs#L717-L743) for Pitlord.
- Replace dual-head checks in [Operations](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/warlock-operations/src/workspace.rs), UI, Pitlord and Archivist. Use the same selector, repository authorization and pinned read handle in each. A packaging boundary can invoke Arcana once. No client polls for a matching graph.
- Change the [67-tool catalog](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/warlock-operations/src/catalog.json) in place. Rename the 20 `warlock_lexicon_*` entries to `warlock_arcana_*` with the same suffix. They cover doctor, init, scan, rebuild, languages and set_languages, four lookups, export, two GC operations, three watch controls and four consumer operations. Delete `warlock_arcana_sync`. Retain 17 graph queries, six other Arcana operations, 12 Pitlord, nine Archivist, status and help. **66 tools** if no others change.
- Bump the toolset version. Change dispatch, watch cancellation, mutation approvals, schemas, generated help, [Hermes integration](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/integrations/hermes/README.md), [Hermes tests](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/tests/test_hermes_warlock.py), [production skill](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/skills/lexicon-arcana/SKILL.md) and [self-review assertions](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/scripts/self_review.py#L144-L153) in the same release. Reject removed tool names. Recheck permissions on the renamed operations.
- Replace split `lexicon_scan` and `arcana_sync` results and `graph_matches_lexicon` with one analysis result carrying generation, semantic ID, freshness, outcome, mode and warnings. Update `warlock sync`, status, review, doctor and MCP consumers together. Give changed response shapes new schema identifiers. No dual serialization.
- Continue using the current fact model, compiler helpers, graph query protocol and diagnostic vocabulary where they fit. Test deterministic identities, bounded requests, validation and error handling. Do not add old format readers to support this cutover. Version any wire format whose meaning changes.

## Fresh initialization

1. **Stop old writers.** Stop the old watch process. Install matching binaries and helpers together. Refresh the client's tool catalog. The release notes map removed commands to the new ones above.
2. **Select one root.** For direct CLI use, explicit `--state` precedes `ARCANA_STATE_DIR` and the checkout default `.warlock/arcana`. Resolve relative overrides from the working directory. Gateway state remains confined to the authorized checkout. Remove `--lexicon` and `LEXICON_STATE_DIR` from selection. Reject ambiguous repositories, unsafe paths and source/state overlap.
3. **Start fresh.** `arcana init --repo <root>` uses the new versioned directory only. If old directories are present, report their locations and that custom settings must be reapplied. Never read a legacy head, execute old hooks, copy registrations, import pins or trust an old graph. Exclude old state directories from scanning. Leave their contents untouched. Refuse to overwrite an existing new configuration silently.
4. **Review settings.** Allow language, exclusion and helper choices at initialization. Changes after initialization require the next unified scan. Re-register only trusted custom consumers. There is no built-in Arcana registration. Deliver one pinned generation under the new documented consumer contract.
5. **Verify and retain.** Run status, direct lookup and impact on the new generation. Old IDs need resolving again against the new index. Recovery and GC operate only on new state. Operators may remove old data separately after review. A failed initialization must leave both the source checkout and old data intact.

## Implementation sequence and exit gates

These are future changes. Keep each step buildable, with package policy and tests updated alongside the affected code.

1. **Characterize the baseline.** Record deterministic fixtures for all 15 named language surfaces plus generic fallback, helper failure modes, exported fact IDs, direct lookups, CLI JSON, MCP catalog and graph answers. Include Blood and mixed projects. Mark known defects explicitly so they cannot become golden expectations.
2. **Isolate Lexicon.** Split shared types, validation and test support, move index code, then retire reverse imports. Prove that an adapter-only consumer resolves language candidates and analyzes a fixture without repository state. Check the normal and dev dependency graph for cycles. Preserve custom hosts, disabled helpers and frontend fallback diagnostics.
3. **Separate graph construction.** Unify the index codecs and verify full and selected reads against the existing reader fixtures. Move graph creation, update, compaction and query code behind pinned inputs. Make the facade compose an index and graph in disposable state. Compare with clean builds before allowing incremental reuse. No dual publication to a live checkout.
4. **Introduce the single writer.** Add fresh initialization, locking, crash recovery, reader retention, hooks, GC and watch through one transaction. Exercise the failure matrix below. Prove old state is never modified or needed to initialize.
5. **Switch clients and distribution.** Replace lifecycle callers together. The [build](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/scripts/workflow.py#L158-L171) and [test list](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/scripts/workflow.py#L431-L432) select explicit manifests. Include both new packages. Update workspace members, lockfile, build inputs, Pitlord import and package rules, architecture checks, CI, release matrix, helpers, installers, manuals, skills, smoke fixtures and packaging assertions. Remove `lexicon-cli` and its binary. Update live release names and checksums. Leave published releases alone.
6. **Update current contracts at cutover.** Record the superseding decision for [component independence](../decisions/0001-monorepo-independent-components.md), [process boundaries](../decisions/0004-process-protocol-boundaries.md) and [product ownership](../decisions/0006-retire-grimoire-lead-with-lexicon-arcana.md). Update root and component guidance, code maps, state migration reference, onboarding, CLI and MCP references, stability policy, [coverage](../development/documentation-coverage.md) and [behavioral matrix](../development/behavioral-contract-matrix.md). Leave historical ADRs, benchmark prompts and prior measurements intact.

| Gate | Required evidence |
| --- | --- |
| Semantic parity | Compare canonical facts, IDs, unresolved evidence, ordering and diagnostics across clean, no-op, edit, add, delete, rename, configuration and worker-count changes. Verify interstack consumer/provider invalidation, exports and direct lookup limits. |
| Graph parity | Run [both regressions](lexicon-arcana-audit.md#incremental-graph-correctness), disjoint and repeated edits, removal, revert, compaction and reopen. Compare normalized nodes, edges, reverse lookups, paths, impact, unresolved and diff against a clean build at each step. Require strict warning handling and invalidate affected old caches. |
| Atomicity | Inject failure before and after staging, flush, install and head replacement. Include disk full, invalid checksums, missing objects, permission failure, abrupt shutdown, cancellation, changed inputs and competing init/scan/watch. A reader can observe only an old or a new complete pair. |
| Retention and hooks | Race a pinned reader, slow consumer and GC. Exercise transitive bases, vectors, abandoned transactions, changed preview, consumer failure and replay. No self-hook or second projection. No extra delivery on an ordinary no-op. |
| Clean cutover and trust | Test clean checkout and existing state, ambiguous roots, overrides, links, read-only files, missing helpers, interrupted init and rerun. A sentinel hook in an old store must never run. Validate checkout confinement and no changes to source or old stores. |
| Client parity | Check one catalog, absence of retired names, all 17 query operations, direct Rust, CLI, UI, gateway, Pitlord and Archivist flows. Exercise explicit artifacts and read-only sessions. From a fresh install, init, edit, scan and query successfully with the standalone Lexicon executable absent. |
| Distribution | Exercise [workflow](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/scripts/workflow.py), [packaging](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/lexicon/tools/package_release.py), [distribution sync](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/scripts/sync_distribution.py), [installer](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/scripts/install.py), shell and PowerShell bootstrap, platform bundles and packaged helper health. Require real MSBuild project loading on Windows. Update the [documentation CI](https://github.com/Lokee86/warlock-toolchain/blob/8bfcbf6dd773bd81e79579bb7b737d9dfd88da55/.github/workflows/documentation-standard.yml) trusted tool pin only after a compatible published bundle exists. |
| Cost and latency | Compare current end-to-end scan plus graph update with the proposed path on the same checkout and pinned Hermes corpus. Record cold init, no-op, one edit, structural change, watch, rebuild, peak memory, bytes written, fallback frequency, frontend and graph build counts. Separate CLI, MCP and library overhead. Explain regressions before removing old paths. |

## Related docs

- [Architecture and invariants](lexicon-arcana-refactor.md) and [audit](lexicon-arcana-audit.md)
- [Current usage manual](../reference/warlock-manual.md) and [self-review](../development/warlock-self-review.md)
- [Road to v1.0](v1-roadmap.md)

## Notes

Set the release window, cold rebuild space requirements and measured performance budgets before cutover. No Homunculus implementation is required for this refactor.
