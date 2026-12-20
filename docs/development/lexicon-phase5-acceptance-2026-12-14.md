# Lexicon Phase 5 — Incremental and Interstack Refresh Measurements (2026-12-14)

Parent index: [Development Documentation](INDEX.md)

## Purpose

Record partial Phase 5 results on the pinned Hermes commit `7798df0a83721df7ff44b9ba023d56b85b351d1e` after implementing `InterstackProof` v3 scoped delta re-resolution and GC proof pruning on top of `source-state-v1`.

## Overview

The unchanged scan and the single-file edit both met the Phase 5 targets on the full checkout. A single edit checked one interstack object. Changes to Python's shared facts still required a full interstack scan.

### Environment

- Binary: `target/release/lexicon.exe` (Rust release build, Windows 11, 16 CPUs)
- Pinned source revision: `7798df0a83721df7ff44b9ba023d56b85b351d1e`
- Harness: `lexicon/evaluation/performance/incremental_phase5_run.py` (`--export`, steps `init_full,unchanged,edit_once,edit_twice,edit_ten,add_file,remove_file,rename_file`; `dirty_mirror` omitted because `.lexicon/repo/` was retired by `source-state-v1`)

## 544-file `hermes_cli/` regression subtree

Raw evidence: `lexicon/evaluation/performance/incremental-phase5-hermes-cli-interstack-2026-12-14.json`

| Step | Wall time | Peak RSS | `interstack.total` | Interstack reused | Objects checked |
| --- | ---: | ---: | ---: | ---: | ---: |
| `init_full` | 5.287 s | 602.0 MiB | 889.7 ms | 0 | 545 |
| `unchanged` | 0.109 s | 2.1 MiB | — | — | — |
| `edit_once` | 0.307 s | 21.1 MiB | 12.7 ms | 1 | 1 |
| `edit_twice` | 0.306 s | 21.1 MiB | 13.5 ms | 1 | 1 |
| `edit_ten` | 5.336 s | 595.1 MiB | 43.4 ms | 1 | 10 |
| `add_file` | 3.638 s | 588.9 MiB | 709.9 ms | 0 | 546 |
| `remove_file` | 3.329 s | 588.9 MiB | 742.9 ms | 0 | 545 |
| `rename_file` | 3.630 s | 588.1 MiB | 740.7 ms | 0 | 545 |

The earlier debug build measured **12.531 s** for `edit_once` (6.008 s in interstack). This release build measured **0.307 s**. The build profiles differ, so these results cannot isolate the effect of the implementation changes.

## Full 7,114-file pinned Hermes checkout

Raw evidence: `lexicon/evaluation/performance/incremental-phase5-hermes-full-2026-12-14.json`

- `scan.adapter.python.full`: **20.136 s** (3,725,452 emitted Python facts)
- `init_full` and `unchanged` exported identical canonical fact SHA-256 `87c6715f5a3645b564f378e6601bbe62c94b3f026353b9ef459125208fa90cc6`

| Step | Wall time | Peak RSS | `interstack.total` | Reused | Interstack objs | Dep query fact reads |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `init_full` | 54.957 s | 4,854.2 MiB | 7,192.8 ms | 0 | 7,117 | — |
| `unchanged` | 0.206 s | 16.8 MiB | — | — | — | — |
| `edit_once` | 1.210 s | 82.9 MiB | 33.0 ms | 1 | 1 | 0 |
| `edit_twice` | 1.211 s | 83.3 MiB | 33.8 ms | 1 | 1 | 0 |
| `edit_ten` | 30.256 s | 4,865.0 MiB | 56.3 ms | 1 | 12 | 0 |
| `add_file` | 29.479 s | 4,863.4 MiB | 5,050.8 ms | 0 | 7,118 | 0 |
| `remove_file` | 30.537 s | 4,861.3 MiB | 4,949.6 ms | 0 | 7,117 | — |
| `rename_file` | 32.041 s | 4,864.1 MiB | 6,747.0 ms | 0 | 7,117 | 0 |

### Gate summary

**Production acceptance remains open.** These runs lack a paired ten-file baseline, a complete comparison of edited facts against full scans on the pinned checkout, a paired peak RSS assessment, and the `recover` and `post_recovery_unchanged` steps. The fixtures below check specific semantics. They cannot establish full-checkout parity.

- `unchanged` ≤ 5 s: **PASS** (0.206 s, exact fact digest match)
- `edit_once` ≤ 10 s and ≤ 20% of full adapter (20.136 s): **PASS** (1.210 s = 6.0% of full adapter, 0 unrelated dependency fact-object reads, 1 interstack object checked)
- `add_file` / `remove_file` / `rename_file`: conservative fail-closed when Python `shared_object_id` changes; all complete cleanly in ~29–32 s.
- Semantic oracle: `lexicon/tests/interstack_delta_oracle.rs` verifies exact full-vs-incremental interstack `shared_object_id` and record parity across unchanged, non-signaling/signaling EOF comments, global constant propagation, HTTP provider propagation, callable span shifts, add/remove/rename, corrupt proof fail-closed, and GC proof pruning.

## Notes

These measurements apply to the recorded Windows build and pinned checkout. They predate the proof checksum and source inventory checks added in review. Refresh now walks eligible file metadata before reuse, so the no-walk target and revised timings still need verification. The time for ten edits and structural changes is outside the single-edit gate. The regression tests compare incremental results with a fresh full scan independently of those timings.

## Related docs

- [Incremental scan performance](../planning/lexicon-incremental-scan-performance.md)
- [Interstack incremental refresh](../planning/lexicon-interstack-delta-refresh.md)
- [Lexicon state and commands](../reference/lexicon.md)
