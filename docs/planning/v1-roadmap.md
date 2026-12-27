# Road to Warlock Toolchain v1.0.0

Parent index: [Planning](INDEX.md)

## Purpose

Define the concrete checklist, milestone sequence, and release exit gates required to promote Warlock Toolchain from `v0.7.0` to a SemVer-stable `v1.0.0` GA release.

## Overview

Warlock Toolchain `v0.7.0` already ships deterministic multi-language analysis (`lexicon`), packed graph storage and queries (`arcana`), architecture policy/complexity/semantic scanning (`pitlord`), Markdown governance (`scribe`), and a 67-tool approval-gated MCP server (`warlock-mcp`). Reaching `v1.0.0` is about locking the public contracts, eliminating cross-tool CLI friction, expanding semantic-facts parity across Tier-1 languages, smoothing first-run onboarding and distribution, and bringing user-facing documentation and adoption surfaces to Engineering Standards quality.

This document is a planning roadmap, not an implementation claim. Completed items move to [Current Architecture](../architecture/INDEX.md), [Reference](../reference/INDEX.md), and [Documentation Coverage](../development/documentation-coverage.md).

## Workstreams and checklist

### 1. Contract freeze and CLI consistency (pre-1.0 breaking-change window)

- Plan the [Lexicon and Arcana refactor](lexicon-arcana-refactor.md) before the interface freeze. Complete the [clean cutover](arcana-migration.md) in a pre-1.0 minor release. Update first-party clients together and publish rebuild instructions.
- Standardize CLI ergonomics across the five proposed command-line binaries (`arcana`, `pitlord`, `scribe`, `warlock-mcp`, `warlock`) and check the optional UI separately.
  - Support `--repo <PATH>` consistently, including `arcana scan` and `arcana status`.
  - Provide `--json` shorthand alongside `--format json|text|sarif`.
  - Align `version`, `--version` and structured `warlock.diagnostic.v1` exit codes.
- Publish and enforce [STABILITY.md](../../STABILITY.md) covering SemVer guarantees for `facts-v1`, `semantic-facts-v1`, `arcana.query.v1`, `warlock.diagnostic.v1`, `.warlock/` state layout, and `warlock-mcp` tool schemas.
- Freeze the external-adapter boundary (either migrating `csharp` and `typescript` to the `go-semantic` observation-helper model or formally freezing their `facts-v1` subprocess seam for `1.x`). **Implemented:** `STABILITY.md` formally freezes the `csharp` (Roslyn) and `typescript` (Node/TS) `facts-v1` + `semantic-facts-v1` subprocess seams for `1.x` (additive-only schema evolution); `go-semantic` protocol `v3` stays an internal seam.

### 2. Semantic parity and incremental performance

- Extend `semantic-facts-v1` (error handlers + fallible/async outcome obligations) from Rust, Python, TypeScript/JavaScript, and Blood to **Go, C#, Java, Kotlin, and Ruby (error-handling only)** per [Semantic Facts v1 Multi-Language Parity Specification](semantic-facts-parity-spec.md), bringing Pitlord semantic coverage to 9 languages without failing closed. **Implemented:** Java/Kotlin/Ruby native, Go protocol v3, and C# Roslyn slices all landed; Go and C# helpers compile and pass their suites under pinned SDKs (CI confirmation still pending).
- Eliminate full-language rebuild fallbacks on file additions, deletions, and renames for package/crate-scoped adapters so watch-mode and coding-agent edit loops remain sub-second at scale. **Implemented:** all six scoped structural adapters (`python`, `rust`, `blood`, `go`, `typescript`, `javascript`) handle A/D/R incrementally with shared-fact path-invalidation merging (`lexicon/tests/incremental_structural.rs` asserts exact full-scan parity, including real-adapter Go and Node/TS end-to-end coverage); Go uses same-package sibling expansion and forward-target re-emission, `go`/`typescript`/`javascript` use transitive forward context, orphaned shared `directory` nodes are pruned, and additions matching unresolved candidates still fail closed.
- Maintain a single authoritative adapter capability matrix across all supported languages and run reproducible scale benchmarks (cold, incremental, peak RSS) on release candidates. **Implemented:** `scripts/benchmark_scale.py` measures cold and incremental M/A/R/D phases with peak RSS and asserts zero full fallbacks.

### 3. Onboarding, distribution, and operational reliability

- Provide one-command installers (`install.sh`, `install.ps1`) that fetch the matching GitHub Release bundle, verify `SHA256SUMS.txt`, and run `install.py`, plus Homebrew and Windows package-manager manifests. **Implemented:** `install.sh`/`install.ps1` perform SHA-256-verified installs; `scripts/sync_distribution.py` renders `packaging/` Homebrew/Scoop/winget manifests and `release.yml` uploads `warlock-packaging-<version>.zip` per release.
- Add `warlock-mcp doctor` (binary resolution and version parity across all 5 executables, optional helper runtime checks with graceful degradation hints, `.warlock/` health) and `warlock-mcp init` (ready-to-paste client configs for Claude Code, Cursor, Codex, Devin, Hermes, and generic clients). **Implemented:** both subcommands ship in `warlock-mcp` (`warlock-mcp/src/doctor.rs`, `warlock-mcp/src/init.rs`, covered by `warlock-mcp/tests/cli_subcommands.rs`).
- Ship signed macOS (codesign + notarization) and Windows (Authenticode) binaries with GitHub build-provenance attestations. **Implemented (hooks):** `release.yml` attests build provenance for all bundles (`actions/attest-build-provenance`, verifiable via `gh attestation verify`) and includes conditional codesign/notarytool and Authenticode hooks that degrade to unsigned bundles when certificate secrets are unconfigured; provisioning live signing certificates remains pending.
- Eliminate known CI flakes (including the Linux `csharp_adapter` `ETXTBSY` race) and automate Hermes plugin digest updates on tag publish. **Implemented:** `scripts/sync_distribution.py --sync-hermes` re-pins `WARLOCK_VERSION` and optional plugin versions, and `release.yml` runs a `sync-distribution` job after each stable `publish` that regenerates the `packaging/` manifests from the published `SHA256SUMS.txt`, re-pins the Hermes integration, and opens a `chore/sync-distribution-<tag>` PR against `main` automatically (skipped for prerelease tags).

### 4. Engineering-standards documentation and adoption

- Retire stale pre-`0.2.0` Rust-migration warnings in active operational docs and enforce version/count consistency in `scripts/check_docs.py`.
- Maintain a comprehensive [Warlock Toolchain Usage Manual](../reference/warlock-manual.md) covering every CLI command, flag, exit code, `.warlock/` state artifact, the MCP catalog by family, Pitlord policy/analyzers, Archivist governance, and end-to-end playbooks.
- Keep [README.md](../../README.md) adoption-focused with a reproducible terminal demo `.gif`, clear quickstart, real benchmark numbers, and full language/capability visibility.

## Milestone plan

| Milestone | Theme | Primary deliverables | Exit gate |
| --- | --- | --- | --- |
| **v0.7.0** (implemented) | **CLI Consistency, Semantic Parity, Incremental Speed & Distribution** | Uniform `--repo` / `--json` / `version` ergonomics across all 5 binaries (`arcana sync --repo`, `arcana status`, `pitlord --json`); `STABILITY.md` contract freeze; `semantic-facts-v1` for Go, C#, Java, Kotlin, and Ruby (error-handling) per the [parity spec](semantic-facts-parity-spec.md); full-tier incremental add/delete/rename across all 6 scoped structural adapters with exact full-scan parity + `scripts/benchmark_scale.py`; `install.sh` / `install.ps1`, Homebrew/Scoop/winget manifests, `warlock-mcp doctor` / `init`; signing hooks & build-provenance attestations; tag-triggered `sync-distribution` Hermes/manifest bump PR | `pitlord scan --analyzers semantic` covers 9 languages; zero full fallbacks and sub-second incremental edits on 100k+ LOC corpora; uniform CLI flags; fresh install to working CLI + MCP in <60s; all doc policy & Archivist checks pass |
| **v1.0.0-rc1** | **Candidate UX & Signing** | Unified `warlock` front-door CLI (`warlock-cli` crate — **implemented**), optional native `iced` GUI (`warlock-ui` crate — **implemented**, `warlock ui` / `warlock-ui [--repo] [--bundle]` with a themed 3D Arcana Map shared by Architecture, Constellation and What if?, Territories, Symbols, Source, Pitlord, Archivist, Decisions and Status), live macOS/Windows signing certificates, release-candidate bundles on all 4 targets | Signed RC bundles verified on all 4 targets; candidate surfaces exercised end-to-end |
| **v1.0.0** | **General Availability** | 2-week RC soak on real repositories and coding agents, bug fixes only, final v1 contract lock | Zero P0/P1 regressions; signed 4-platform bundles + checksums + attestations published on GitHub Releases |

## Related docs

- [Planning Index](INDEX.md)
- [Roadmap](roadmap.md)
- [Stability and Compatibility Policy](../../STABILITY.md)
- [Warlock Toolchain Usage Manual](../reference/warlock-manual.md)
- [Release Workflow](../development/release-workflow.md)

## Notes

Update milestone status as each slice lands in `main`. Do not describe planned milestones as implemented in reference documentation.
