# Arcana acceptance benchmark

`scripts/arcana_acceptance_benchmark.py` compares packaged pre-unification Lexicon plus Arcana with unified Arcana. Install Python 3.12 or later, `psutil`, and Git. Supply two complete bundles containing `bin/arcana` and `adapters/` (or binaries and `adapters/` at the bundle root); the old bundle also needs `bin/lexicon`. Adapters and helper runtimes must already work on the host. Both bundles should be release builds prepared independently before measurement.

```powershell
python scripts/arcana_acceptance_benchmark.py `
  --corpus C:\!bin\workspace\hermes-agent `
  --revision 7798df0a83721df7ff44b9ba023d56b85b351d1e `
  --edit hermes_cli/main.py `
  --old-bundle C:\path\to\old-bundle `
  --new-bundle C:\path\to\new-bundle `
  --find main --lookup-samples 5 `
  --timeout 900 > acceptance.json
```

Choose `--edit` as an existing Python file in the pinned commit; the example path must be checked for the selected corpus. The revision above is the Hermes commit recorded in [Phase 5 acceptance](../docs/development/lexicon-phase5-acceptance-2026-12-14.md). The script archives that full commit into separate temporary repositories and makes deterministic fixture commits with isolated Git configuration. It rejects existing Arcana or Lexicon state in the archive. It records and compares fixture HEAD, Git tree, full archived-file digest and edited-file digests. The corpus worktree is untouched. Cleanup happens outside the timings. A Windows sharing violation gets up to five retries over 3.1 seconds. Persistent failures still fail the run. The archive can differ from the source commit tree when Git export attributes apply; the recorded fixture tree describes what was measured. Use `--order new-old` on alternating runs to reduce fixed order bias.

Each side measures cold initialization, unchanged scan, one comment edit, addition of a Python module, rebuild, and watch-triggered edit. Old cold initialization reports indexing and graph registration separately; sum those elapsed times for end-to-end cold comparison. Old scans and watch use the registered Arcana consumer. A preliminary edit must produce a new publication and a watch or reconciliation notice before the timed edit. Timing ends after a later notice and a stable head whose identity-checked semantic manifest contains the timed file digest and whose graph snapshot marker names that manifest. This validates the publication linkage and source content, not every graph byte. Timing includes polling and verification overhead. RSS and writes cover the whole watcher lifetime, including readiness. Startup, readiness, and the timed edit each have a timeout. Process-tree termination is best effort.

JSON records binary paths and SHA-256 hashes, a Python adapter directory digest and per-file hashes when present, the harness Python executable hash, corpus revision, fixture provenance, per-phase wall time, sampled process-tree RSS and sampling completeness, raw command output, available Lexicon performance stages and adapter modes. The harness interpreter is not necessarily the interpreter used by an adapter. Unified JSON reports expose mode, fallback, and changed count. Persistent state size measures space occupied after each phase. `observed_write_bytes` sums the last OS write counters observed for the command and its sampled children. Counters may include non-file I/O and miss short-lived children or final writes. Missing counters yield `null`. Compare identical machines, runtime environments, languages, adapter bundles and idle conditions; retain raw output and repeat paired runs in both orders before drawing conclusions. Cold means fresh analysis state, not a cold operating-system file cache. RSS completeness does not establish write-counter completeness.

Optional `--find TERM` runs an initial `find --no-refresh --json` and repeated lookups on each side after watch. Check `lookup_ids_equal` before comparing the median repeated CLI latency. Pick a term present in both checkouts. Each measurement includes process startup. A missing result or changed order within a run fails the experiment.

This harness does not measure physical IO bytes, every short-lived child, frontend or graph build counts unless emitted in performance output, or separate library/MCP overhead. For read-only MCP lookup timing, run `scripts/mcp_find_benchmark.py` on an indexed repository. Match snapshots and results before comparing timings. The script records process startup and initialization, tool listing and status separately. The first lookup (`first_ms`) follows status, which can read the index and graph. Include setup times when comparing a new client’s first request. It does not establish semantic equivalence, resource budgets, fallback frequency across a representative workload, or an acceptance result by itself. The old watcher can publish the untimed readiness edit during startup. The timed edit always requires a subsequent watch or reconciliation notice and a new published file digest. Polling and proof validation affect watch timing. Sampling can miss short peaks. No baseline or performance claim is produced until runs complete and regressions are investigated.

Run helper tests without a benchmark:

```text
python -m unittest scripts.test_arcana_acceptance_benchmark
```
