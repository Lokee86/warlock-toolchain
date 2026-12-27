# Planning

- [Cerberus](cerberus.md) — apply agent-supplied edits and run the requested verification in one call.
- [Lexicon as a library and Arcana as one analysis tool](lexicon-arcana-refactor.md) — target ownership and a single publication for facts and graph.
  - [Refactor audit](lexicon-arcana-audit.md) — source inventory, overlapping language logic, reproduced bugs and regression evidence.
  - [Cutover and acceptance](arcana-migration.md) — client changes, fresh initialization and release gates.
- [Road to v1.0.0](v1-roadmap.md) — concrete checklist, milestone plan, and exit gates for Warlock Toolchain `v1.0.0`.
- [Semantic Facts v1 Multi-Language Parity Specification](semantic-facts-parity-spec.md) — normative specification and acceptance gates for Go, C#, Java, Kotlin, and Ruby (`semantic-facts-v1`) parity.
- [Roadmap](roadmap.md) — unimplemented work and current priority order.
- [Authoritative Frontend Re-port](authoritative-frontend-re-port.md) — migrate language parsing/compiler semantics onto authoritative frontends, with compiler performance as a first-class objective.
- [Lexicon Incremental Scan Performance](lexicon-incremental-scan-performance.md) — Phase 5 measurements on pinned Hermes (7,114 Python files) with `source-state-v1` and interstack delta refresh.
- [Lexicon Interstack Incremental Refresh](lexicon-interstack-delta-refresh.md) — exact-generation contribution provenance, verified no-op reuse, scoped constant/HTTP-provider re-resolution, and GC proof pruning. Production acceptance remains open.

Planning pages are not implementation contracts. Completed behavior must move into architecture or reference documentation.