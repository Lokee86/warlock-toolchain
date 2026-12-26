# Stability and Compatibility Policy

This document defines the stability tiers and semantic-versioning (`SemVer`) promises for **Warlock Toolchain** (`warlock`, `lexicon`, `arcana`, `pitlord`, `scribe`, and `warlock-mcp`).

## Versioning model

- **Pre-1.0 (`0.x.y`, current):** Minor releases (`0.6.0`, `0.7.0`, ...) may refine CLI flags, add languages/analyzers, or tighten contracts, with migration notes when behavior changes. Patch releases (`0.x.z`) are bug-fix and security updates only.
- **1.0.0 and later (`1.x.y`):** Public v1 contracts follow strict SemVer — additive, backward-compatible evolution across `1.x`, with breaking changes reserved for `2.0.0` and preceded by a deprecation window.

## Stability tiers

| Surface | Contract / Artifact | Current status (v0.6.x) | v1.0.0 guarantee |
| --- | --- | --- | --- |
| **Lexicon normalized facts** | `facts-v1` JSONL & binary object v2 (`lexicon/spec/`) | Stable, schema-versioned | Additive fields only within `v1`; deterministic identities & ordering preserved |
| **Lexicon semantic protocol facts** | `semantic-facts-v1` (`lexicon/spec/semantic-facts-v1.md`) | Opt-in capability across 9 languages (Rust, Python, TypeScript/JavaScript, Blood, Go, C#, Java, Kotlin, and Ruby — error-handling only) | Fail-closed capability gating; additive capability/action kinds only |
| **Arcana query protocol** | `arcana.query.v1` JSON-lines stdio protocol | Stable, capability-negotiated | Additive operations and response fields only; existing op semantics preserved |
| **Pitlord diagnostics & policy** | `warlock.diagnostic.v1`, policy & baseline schemas (`pitlord schema`) | Versioned JSON schemas | Schema-validated; additive rules/fields without breaking existing baselines |
| **Archivist governance & undo** | `scribe` CLI, frontmatter/codemap policies, hash-guarded undo ledger | Stable | Atomic hash-guarded writes and rollback guarantees preserved |
| **Warlock MCP server** | `warlock-mcp` stdio JSON-RPC tool catalog (67 tools); `warlock.doctor.v1` and `warlock.mcp-init.v1` onboarding CLI schemas | Active, approval-gated | Tool names, required arguments, and structured response shapes remain backward-compatible; onboarding schema fields evolve additively |
| **Unified `warlock` CLI** | `warlock` front-door commands (`init`, `sync`, `status`, `doctor`, `review`, `watch`, `find`, `impact`, `query`, `ui`) and `lexicon`/`arcana`/`pitlord`/`scribe`/`mcp` pass-throughs; `warlock.sync.v1`, `warlock.status.v1`, and `warlock.review.v1` JSON schemas | Stable | Command names, `--repo`/`--bundle`/`--json` flags, exit-code classes, and pass-through argument/exit-code fidelity preserved; schema fields evolve additively |
| **Repository state directory** | `.warlock/{lexicon,arcana,pitlord,archivist}/` | Consolidated layout (legacy `.lexicon`/`.arcana` migration supported) | Format versioned; incompatible storage upgrades require explicit rebuild/migration diagnostics |
| **Internal Rust crates & private helpers** | `lexicon`, `arcana`, `pitlord-*`, `archivist-*`, `warlock-operations`, `go-semantic` | Internal workspace APIs | Not covered by public SemVer; external consumers should use CLIs, `arcana.query.v1`, or `warlock-mcp` |
| **External-adapter boundary** | `csharp` (Roslyn) and `typescript` (Node/TS) `facts-v1` + `semantic-facts-v1` subprocess seams | Frozen for `1.x` | Additive-only schema evolution; no breaking wire changes in `1.x` |

The `go-semantic` protocol `v3` (`lexicon/src/adapters/go/`) remains an internal workspace observation-helper seam and is not part of the frozen external-adapter boundary.

## Fail-closed guarantees

Across all stability tiers, Warlock tools enforce four invariants:

1. **No silent guessing:** Unprovable semantic relationships remain explicit `unresolved` records using Arcana's canonical reason vocabulary.
2. **No silent degradation:** Missing semantic capabilities (`semantic-facts-v1`), corrupt state, or competing state directories fail closed with actionable diagnostics.
3. **Repository safety:** Analysis never mutates repository source files; mutating operations (`scribe mv`/`sync`, `pitlord save`, `lexicon gc --apply`) require explicit invocation or MCP operator approval.
4. **Determinism:** Identical source inputs produce byte-identical canonical facts, identities, and graph snapshots across worker counts and platforms.

## Related documentation

- [Road to v1.0.0](docs/planning/v1-roadmap.md)
- [Warlock Toolchain Usage Manual](docs/reference/warlock-manual.md)
- [Behavioral Contract Matrix](docs/development/behavioral-contract-matrix.md)
- [State Layout and Migration](docs/reference/state-and-migration.md)
