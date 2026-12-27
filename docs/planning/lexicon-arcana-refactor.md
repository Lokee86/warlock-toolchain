# Lexicon as a library and Arcana as one analysis tool

Parent index: [Planning](INDEX.md) · [Refactor audit](lexicon-arcana-audit.md) · [Cutover and acceptance](arcana-migration.md)

## Purpose

Make Lexicon the reusable language adapter crate. Move the rest of today's Lexicon into a multi-crate Arcana. **One successful Arcana scan makes both symbol lookup and graph queries ready.** Users, agents, hooks and the UI never need to run `arcana sync`.

## Overview

This is a target design. The product boundary, removal of the second command and clean pre-1.0 cutover are decided. Ship one catalog and initialize new state from source. Crate layout, command spellings and on-disk names below are design proposals. Current releases still follow the [existing analysis stack](../architecture/analysis-stack.md).

For a developer editing a Rust function, the entire workflow becomes

```text
arcana init --repo .
# edit the function
arcana scan --repo .
arcana find <symbol> --repo .
arcana impact --name <symbol> --repo .
```

The commands illustrate intent. See the [cutover plan](arcana-migration.md) for caller and output changes. Initialization includes the first scan. A watch event takes the same path as a scan. A graph failure leaves the last usable pair of facts and graph available, and reports the failed refresh. An optional consumer failing after publication leaves the new pair available.

## Ownership and dependency direction

```text
warlock-mcp --> warlock-operations --> arcana --> arcana-graph
warlock-cli / UI / Rust clients --------^  |
                                           +--> arcana-index --> lexicon
                                                                    ^
Pitlord language rules ---------------------------------------------+
Future Cerberus and Homunculus discovery ---------------------------+
```

Arrows show calls. The Arcana binary and Operations call the library directly. Warlock CLI and UI can continue to launch the packaged Arcana binary once per operation. No product shells out to the old Lexicon CLI to finish analysis. Existing frontend helpers remain valid subprocess boundaries. Preserve a small public library surface even where several packages implement it.

| Package | Owns after extraction | Boundary |
| --- | --- | --- |
| `lexicon` at `lexicon/` | Language registry, adapters, inspection, identities, normalized facts and validation, frontend contracts | Accept explicit inputs. Return evidence, uncertainty and diagnostics. No repository head, graph, watcher or task execution. |
| `arcana-index` under `arcana/` | Repository discovery, scope, incremental planning, adapter scheduling, interstack resolution, fact encoding and verified streaming reads, lookup and export | Prepare an immutable index or open a pinned index. No publication authority. |
| `arcana-graph` under `arcana/` | Fact-to-graph projection, repository store, overlays, compaction, traversal, protocol, vectors and standalone artifacts | Build from one explicit input, or read one pinned graph. No repository refresh decisions. |
| `arcana` at `arcana/` | Public library and CLI, config, state selection, writer lock, recovery, publication, watch, consumers, status and GC | Only owner of managed repository lifecycle. Expose direct read APIs. Keep the binary thin. |

Retain the existing `lexicon` package and extract its repository engine. This keeps the adapters, fixtures, build inputs and package identity together. Retire `lexicon-cli` after moving its handlers. Keep Arcana's graph store and repository model together because they refer to one another. Split `arcana/src/lexicon` by responsibility. Delete the duplicate snapshot reader once the index supplies its verified streaming path.

### One reader for index data

- `arcana-index` owns canonical manifest bytes, snapshot hashing, object codecs, size limits, checksums and ownership validation. Its prepared handle pins an exact manifest, object root, version, semantic ID and changed paths. Never choose a head from inside a decoder.
- Reuse Arcana's selected-record visitor for the full or changed subset. Preserve the two bounded passes over nodes and then relations. Authenticate the referenced objects before accepting their records. Direct lookup and graph projection share decoding. Avoid a JSONL round trip or a second in-memory copy of all facts.
- `arcana-graph` owns the receiving builder, graph-local IDs, edge mapping, unresolved entries, omissions and compatibility diagnostics. The facade feeds verified views into the builder. Keep the join in the facade so neither lower crate depends on its sibling. Standalone graph import uses the same projection rules.

For example, a change to one Rust call runs the Rust adapter through the index planner. After interstack invalidation the coordinator feeds changed owners and their verified relations into the graph builder. The graph includes prior unchanged owners. On commit, `find` reads the new index and `impact` traverses the matching graph. Neither reanalyzes the file.

## The Lexicon boundary

Keep `languages`, `adapters`, `facts`, `identity` and inspection together. Reuse the `LanguageAdapter` contract, `AdapterHost`, explicit requests, overrides, generic fallback and capability reporting. An embedding tool can ask which adapters might own a file, inspect supplied content or invoke a selected frontend without creating `.warlock`. Full analysis may still need an installed helper, compiler or project inputs. A simple path lookup must work without them.

- Return **candidates** for ambiguous paths such as `.h`. Preserve distinct routing, display language, dialect and grammar. TypeScript can own JavaScript and Svelte analysis without renaming those files in the UI. Prefer recorded per-file evidence to inference. Preserve unknown as unknown.
- Put aliases, supported extensions, language-specific manifest parsing, package boundaries, test indicators and their provenance beside the adapters. Expose existing evidence first. Where evidence is missing or ambiguous, report that explicitly. Distinguish observed declarations, inferred conventions and executable plans. A test-looking file proves neither an installed runner nor the correct command.
- Keep adapter-specific parsing and dependency semantics local. Share identical semantics such as static JVM dependency parsing where fixtures prove equivalence. Share default exclusions only where meaning agrees. The caller owns traversal, explicit includes, state roots and tool-specific exclusions.
- Move the data and pure validation parts of `storage/analysis.rs` into Lexicon. Keep storage encodings, owner groups for persistence, sharding, materialization and storage errors in the index. Use free functions or a local extension trait for the moved storage operations. Rust inherent implementations must stay with their types, including inspection on `AdapterHost`.
- Split `config/adapter.rs` and shared helpers by their callers. Inject configuration/version inputs into fingerprints. Preserve hash domains, byte ordering, normalization, schema checks and deterministic sorting. Keep internal fast maps and timings private. Translate validation and adapter errors at the Arcana boundary. Avoid exporting storage internals to make the split compile.
- Preserve the C# and TypeScript `facts-v1` frontend seams and the internal Go observation protocol. Keep build-time embedded assets and relative helper paths valid. The [audit](lexicon-arcana-audit.md) distinguishes active adapters from parity fixtures.

### Other tools

Pitlord can reuse routing and grammar selection without inheriting index state. Pitlord keeps scoring, policy, baselines and diagnostics. Archivist keeps document obligations and coverage decisions. UI keeps rendering, syntax highlighting and filtering. Pass selected language through the graph/catalog path. If absent, label the result as inferred or unknown.

A future Cerberus can ask Lexicon for package and test evidence, select a command under its own trust policy, write changes and run verification. A future Homunculus can consult that same evidence for layout and dialect, then use its own recipes and emitters. Neither tool needs an Arcana scan to recognize a project. Use Arcana only for repository relationships. This refactor adds no runner, generator, recipes, translation layer or agent orchestration.

## One publication per repository

Distinguish the semantic snapshot `S`, the graph built from `S` and a physical generation `G`. Keep the existing `lexicon:snapshot:v1` hash domain and its trailing zero byte, canonical fact IDs and schema names. A graph format upgrade or compaction can change `G` without changing `S`. Graph-local numeric IDs are valid only in the pinned graph. Never hash a manifest through a pointer back to itself.

Proposed managed layout below the resolved Arcana state root (default `.warlock/arcana`) follows. Always start this format from a fresh build. Keep existing state untouched.

```text
v2/
  CURRENT                         # sole live pointer to G and manifest digest
  PENDING                         # recoverable transaction record
  objects/                        # immutable, content-addressed facts and proofs
  generations/<G>/
    manifest.json                 # S, index and graph roots, formats and digests
    index/                        # manifest, lookup and source-state metadata
    graph/                        # repository.manifest, lexicon.snapshot and data
```

Record input/configuration fingerprints, schema and graph builder versions, source freshness, compatibility warnings, base/overlay dependencies and checksums. References must be confined to the authorized store. A generation is immutable once published. The two subdirectories have no independently writable `CURRENT`. Readers keep the same pinned generation throughout a request.

### Writer protocol

1. Resolve the authorized repository and state roots. Take one repository writer lock shared by init, scan, watch, rebuild, compaction and deletion. Recover interrupted work before selecting a base. Record the prior head and a unique staged candidate.
2. Capture source and configuration inputs. Use the current incremental planner, language fingerprints and interstack proofs. Build facts at most once for this attempt. Revalidate changed inputs before commit. A detected race aborts or retries from fresh inputs. Never mark newer edits covered by an older capture.
3. Validate the candidate index and pass **its exact manifest** to the graph builder. A no-op requires both halves to be complete, compatible and proven reusable. Identical facts may reuse a validated graph if build policy and format agree. Changed source metadata still needs a durable update. A forced rebuild bypasses fast paths.
4. Apply a supported delta to the **effective prior graph**, including all prior overlays, removals, reverse edges and unresolved entries. Otherwise build a clean graph from the prepared facts. Allow one clean build on a classified unsupported delta, such as an owned-node-set change. Record the fallback. Propagate corrupt inputs, I/O, cancellation, resource errors and strict warning failures. Never mask them with a retry.
5. Validate index and graph identity, store integrity, overlay ancestry, versions and warning policy. Flush and install immutable data, then durably replace `CURRENT` atomically on supported platforms. This replacement commits the pair. Scans report the selected generation, semantic ID, mode, warnings and any fallback. Retire the transaction record. Keep the previous complete pair readable for existing readers.
6. Pin the committed generation for eligible consumers and release the writer lock before running them. Use a stable delivery key per registration and generation, record results and permit explicit retry. Consumers must tolerate replay after a crash. Never re-run analysis to deliver a hook. Skip duplicate delivery on a no-op. Eliminate built-in Arcana registration and recursive refresh.

A clean rebuild is the **test oracle** for incremental equivalence. Do not double-build on every scan. Invalidate graph reuse across the known faulty builder epoch. Initially disable any incremental path that cannot pass the [overlay regressions](lexicon-arcana-audit.md#incremental-graph-correctness).

### Reads, failures and retention

| Event | Required observable result |
| --- | --- |
| Read during publication | Resolve and pin one complete generation before opening files. Both queries in a combined operation see that generation. Long-lived handles keep it until released. |
| Absent, stale or damaged state | Distinguish uninitialized, changed inputs, invalid pair and unavailable frontend. Read-only calls return actionable status. Explicit historical reads never advance. Only callers already authorized to refresh can request the unified scan. |
| Failure or cancellation before replacement | Preserve the previous head or remain uninitialized. On recovery discard or quarantine unreferenced staging after checking ownership. Do not deliver hooks. |
| Crash or cancellation after replacement | Recognize the committed head, complete bookkeeping and report committed state. Never silently roll back a successful commit or claim nothing changed. |
| Ambiguous or corrupt journal/head | Validate both manifest and transaction identity. Fail closed with repair or rebuild guidance. Never choose the newest directory by timestamp. |
| Consumer failure | Report published generation and a separate consumer error. Retry the failed delivery against that generation. Respect existing failure exit policy. |
| GC and compaction | Protect current, retained, pending, reader and consumer pins plus transitive objects, proofs and overlay bases. Coordinate reader acquisition with reclamation across processes. Revalidate before deletion. Preview and apply must agree or refuse stale plans. |

A watch burst may coalesce edits. It must queue changes observed during a build and expose the last successful generation and latest failure. A watch status read never starts a writer. Optional vectors must match their pinned graph or report unavailable. Imported graph artifacts remain isolated and cannot change a repository head.

## Related docs

- [Audit and regression evidence](lexicon-arcana-audit.md)
- [Cutover, interfaces and acceptance gates](arcana-migration.md)
- [Roadmap](roadmap.md) and [stability policy](../../STABILITY.md)
- [Immutable generated state](../decisions/0003-immutable-generated-state.md) and [frontend observations](../decisions/0007-authoritative-frontends-emit-observations.md)

## Notes

Retain language coverage, direct library access, bounded graph queries and verified input semantics. Update all first-party clients together. No compatibility shims are planned. Keep existing behavior documented until each replacement ships. No implementation, release date, new executable or performance claim follows from this plan.
