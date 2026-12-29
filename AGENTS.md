# AGENTS.md

Warlock includes Arcana, the Lexicon language library, Pitlord, Archivist and the Warlock MCP server. Grimoire’s discovery runtime remains retired.

## Read first

- `README.md`
- `docs/INDEX.md`
- `docs/architecture/system-overview.md`
- `docs/architecture/components.md`
- `docs/architecture/analysis-stack.md`
- `docs/documentation-policy.md`
- `docs/documentation-procedure.md`
- `docs/development/documentation-coverage.md`
- `docs/development/behavioral-contract-matrix.md`
- `docs/development/warlock-self-review.md`

For component work:

- `lexicon/docs/README.md`
- `arcana/docs/README.md`

## Review changes with Warlock

- Before editing, use Arcana to find the owner, resolve the symbol and inspect impact, including callers and tests. Check unresolved edges against the source. Re-resolve node IDs when the generation changes.
- Follow [Warlock self-review](docs/development/warlock-self-review.md) to build the bundle and refresh the graph. When using MCP, check `warlock_status` before querying.
- Before submitting, run `python scripts/self_review.py --base origin/main` with a current build. Inspect the report, update affected docs and run focused tests. Report evidence, remaining advisories and any checks you could not run. Keep generated graphs, tools and reports out of Git.

## Ownership rules

- Lexicon owns language detection, adapters, frontend protocols and language-specific evidence. Keep repository state and publication out of the library.
- Arcana owns fact normalization, index and graph storage, traversal, impact, overlays, compaction, watch, recovery and consumer delivery. A single managed writer publishes one generation.
- Pitlord owns architecture checks, complexity, semantic findings and regression comparisons.
- Archivist owns Markdown governance and graph-backed code maps.
- Warlock Operations and the MCP server expose the tools to clients. Keep orchestration outside individual analyzers.
- Ordinary source reads, search, IDE, and Git remain first-class evidence surfaces.
- Do not recreate Grimoire's retired umbrella discovery, MCP, stable-handle, session, document-index, or repository-state layer inside Lexicon or Arcana.
- Keep component behavior in its owning component and preserve deterministic publication, ordering, and explicit degradation behavior.
- Exclude generated targets, caches, tool state, and worktrees from repository-wide scans.

## Historical material

Historical Grimoire ADRs, benchmark results, reports, and reference pages may retain retired names and behavior when needed to explain prior evidence. They are not current product contracts. Current implementation claims must resolve to a current component, shared release tooling or an explicit downstream consumer.

## Documentation discipline

Documentation is part of the implementation. Update the owning component or shared product documentation in the same change. Update `docs/development/documentation-coverage.md` when a command, component, stateful flow, release surface, or machine-readable contract changes. Update `docs/development/behavioral-contract-matrix.md` when a durable invariant or protecting test changes. Keep current behavior separate from planning, research, historical records, and limitations.

Do not report documentation as complete or current unless the configured shared, Lexicon, and Arcana checks pass and known gaps are disclosed.

## Completion report

```text
Documentation impact:
- Inspected:
- Updated:
- Not affected:
- Compliance check:
- Known documentation gaps:
```
