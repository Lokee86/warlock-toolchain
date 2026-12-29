# Lexicon tooling scripts

This directory contains facts-v1 validation, reporting and runtime-evidence tools.

## Purpose

The scripts support development and release verification. They are not part of the adapter facts contract or the snapshot consumer API.

## Direct files

| File | Responsibility |
| --- | --- |
| `validate_jsonl.py` | Validate facts-v1 JSONL structure, identities, ownership, references, and canonical ordering |
| `semantic_report.py` | Summarize emitted node, relation, unresolved, and ownership counts |
| `semantic_depth.py` | Report deterministic C-family semantic-depth metrics and compare source-target-relation tuples |
| `call_resolution_metrics.py` | Aggregate C-family call sites by source path and span, preserving definite and possible resolution semantics |
| `reconcile_runtime.py` | Validate runtime-evidence streams and classify observations against a static facts stream |
| `test_reconcile_runtime.py` | Regression tests for runtime-evidence reconciliation |
| `test_semantic_report.py` | Regression tests for semantic reporting |

## Common commands

Validate and summarize an adapter stream:

```text
python tools/validate_jsonl.py /path/to/facts.jsonl
python tools/semantic_report.py /path/to/facts.jsonl
python tools/semantic_depth.py /path/to/c-family-facts.jsonl
python tools/semantic_depth.py LEFT.jsonl RIGHT.jsonl
python tools/call_resolution_metrics.py /path/to/c-family-facts.jsonl
```

`semantic_depth.py` remains adapter-independent: it reads facts-v1 records and reports occurrence and unique source-target-pair counts for relations, callable evidence, macro-body and macro-mediated calls, resolution-evidence labels, macro expansion depth, recursion, argument flow, declarations, and unresolved reasons. The one-file form is intended for C-family calibration and validation output; the two-file form compares shared, left-only, and right-only edge tuples using node paths and qualified names instead of fact IDs.

`call_resolution_metrics.py` parses facts-v1 records without depending on an adapter implementation; it is intended for C and C++ adapter output. It counts unique call sites, not raw call edges. The stable JSON object contains `call_sites` (`total`, `definite_only`, `possible_only`, `definite_plus_possible`, and `unresolved_only`), `unresolved_reason_counts`, `possible_target_fanout` (site count and nearest-rank `p50`, `p75`, `p90`, `p95`, and `p99` percentiles), and `highest_fanout_call_sites`. Highest-fanout output defaults to 10 sites and can be bounded with `--limit N`; use `--output PATH` to write the JSON file.

Run script regressions from the repository root:

```sh
python -m unittest discover -s lexicon/tools -p "test_*.py"
```

## Repository operations

Use [Arcana smokes](../../arcana/tools/README.md) for publication, watch and operator verification. [Shared release workflow](../../docs/development/release-workflow.md)
