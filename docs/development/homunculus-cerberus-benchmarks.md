# Homunculus and Cerberus benchmark findings

Parent index: [Development](INDEX.md)

## Purpose

Record what Codex saved when a tool wrote the agent’s code, generated boilerplate or ran repository checks. The [decision review](#decision-review) separates the agreed direction from open design questions.

## Overview

**Write-and-verify captured most of the savings.** On nine tasks, synchronous MCP write-and-verify used 23.6% fewer tokens than manual work. Adding generation raised that to 31.7%. Generation helped most when it took project configuration and wiring off the agent’s plate. The original 39.9% result came from one Rust task.

**The interface matters, but the size of the effect depends on the host.** The generation workflow lost to the writer through the shell and won through synchronous MCP. A separate Cerberus test found that the apparent advantage of a native function over MCP nearly disappeared with a five-second change in when the task started.

## Research status

Prototype results and design discussion, 27 December 2026. These measurements describe experimental tools. They make no claims about released Warlock commands or guarantees for other agents.

## Question

How much work does generation save beyond writing and verifying agent-supplied changes? How do verification, shell polling and the choice of a native function or synchronous Model Context Protocol (MCP) call affect the outcome?

## Method

**Manual** means Codex edited files and invoked checks itself. **W+V** means Codex supplied the complete edits, and the tool wrote them and ran the checks. This is the Cerberus prototype, including early runs under the Homunculus name. **G+V** added generation of predictable parts. **G only** acknowledged the write without running project checks. Codex still supplied task-specific logic and tests where required.

Raw tokens include all input, including cached input, plus output once. Reasoning is already in output. Savings equal (reference total − candidate total) / reference total. Negative savings mean higher use. Responses include tool requests and final answers. Totals include errors, retries and failed grades. They measure traffic. Pricing depends on the mix of cached input, fresh input and output.

## Corpus or inputs

The main comparison covers nine tasks in Rust, TypeScript, JavaScript and Python across five repositories and a Rust workspace fixture. It includes new projects, schema-derived interfaces and six module rebuilds. [Earlier experiments](#earlier-experiments) used separate cohorts to study the stock generators, command discovery and verification.

The local reports contain **347 distinct coding sessions**. The benchmark environment used Windows, Codex CLI 0.169.0, `gpt-6.3-astra` and medium reasoning.

| New sessions counted once | Count |
|---|---:|
| Stock generators, guided trials, metered repeats | 50 + 10 + 24 |
| Wrapper, discovery, new workflow trials | 81 + 21 + 9 |
| Field trial with loader repeats, missing shell comparisons | 40 + 16 |
| Synchronous MCP writer and generator, then generation alone | 32 + 16 |
| Cerberus native and MCP | 48 |

Run IDs were reconciled across the published ledgers. The workflow report reuses 15 discovery sessions. The shell report carries all 40 field sessions and includes 32 of them in its matched totals. Subsequent studies reuse the manual baseline and previously measured arms. Registration probes, saved-input replays, verifier tests and log audits add no coding sessions. Pooling savings across all reports would count shared work repeatedly and mix different experiments.

## Results

[Matched tasks](#matched-tasks) · [Verification](#verification) · [Native and MCP](#native-and-mcp) · [Earlier experiments](#earlier-experiments) · [Quality checks](#quality-checks) · [Decision review](#decision-review) · [Retained artifacts](#retained-artifacts)

## Matched tasks

These are totals for the same 16 task and repetition combinations. The manual sessions appear once. The shell comparison reused earlier results and filled missing methods. The two verified MCP methods ran together. Generation alone ran later. Each submission received a separate grade outside the agent session.

| Method | Raw tokens | Saved vs manual | Output | Responses | Session time, s | Accepted |
|---|---:|---:|---:|---:|---:|---:|
| Manual | 1,602,078 | — | 17,251 | 89 | 725.802 | 16/16 |
| Shell · W+V | 1,244,953 | 22.3% | 14,801 | 71 | 594.686 | 16/16 |
| Shell · G+V | 1,386,592 | 13.5% | 14,142 | 81 | 642.185 | 16/16 |
| MCP · W+V | 1,223,417 | 23.6% | 14,180 | 64 | 614.307 | 15/16 |
| MCP · G+V | 1,094,388 | 31.7% | 10,440 | 58 | 514.349 | 16/16 |
| MCP · G only | 1,071,182 | 33.1% | 10,584 | 57 | 514.106 | 16/16 |

Raw tokens include all input, including cached input, plus output once. Reasoning is already in output. Savings equal (reference total − candidate total) / reference total. Negative savings mean higher use. Responses include tool requests and final answers. Totals include errors, retries and failed grades. They measure traffic. Pricing depends on the mix of cached input, fresh input and output.

### What generation added

The last column compares MCP G+V with MCP W+V. Token counts are sums over the listed pairs. TS means TypeScript and JS means JavaScript.

| Task | Pairs | Manual | Shell W+V | Shell G+V | MCP W+V | MCP G+V | MCP G only | Added savings |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Rust · Nx intervals | 2 | 186,442 | 134,818 | 171,087 | 148,125 | 108,790 | 108,531 | 26.6% |
| Rust · Nx library + CLI | 2 | 259,481 | 197,729 | 178,836 | 152,515 | 110,799 | 109,976 | 27.4% |
| TS · ctx interfaces | 2 | 124,459 | 153,240 | 133,814 | 114,590 | 107,393 | 107,231 | 6.3% |
| Rust · Reliquary scoring | 2 | 304,242 | 199,107 | 199,935 | 236,666 | 174,361 | 175,396 | 26.3% |
| Rust · Reliquary time filters | 2 | 182,878 | 130,281 | 148,364 | 115,165 | 114,906 | 114,535 | 0.2% |
| Python · Markdown | 2 | 250,632 | 171,434 | 211,172 | 150,266 | 190,585 | 150,087 | −26.8% |
| JS · job registration | 2 | 132,068 | 130,817 | 142,719 | 156,067 | 154,113 | 153,715 | 1.3% |
| TS · Warlock clusters | 1 | 80,861 | 63,405 | 137,371 | 93,362 | 56,489 | 75,273 | 39.5% |
| TS · Warlock links | 1 | 81,015 | 64,122 | 63,294 | 56,661 | 76,952 | 76,438 | −35.8% |

**Synchronous MCP.** The writer saved 378,661 tokens against manual. Generation saved another 129,029, or **10.5% of the writer’s total** and 8.1 percentage points against manual. The writer therefore accounts for 74.6% of the observed manual-to-G+V difference. Generation won 13/16 pairs and 7/9 task totals. Median pair savings were 6.3%. Dropping one task at a time left 6.8% to 15.8% savings.

| Where generation helped | Pairs | MCP W+V | MCP G+V | Saved |
|---|---:|---:|---:|---:|
| Fresh Rust projects with Nx | 4 | 300,640 | 219,589 | 27.0% |
| Existing repositories | 12 | 922,777 | 874,799 | 5.2% |

The four Nx comparisons supplied 81,051 of the 129,029 saved tokens. Nx created project layout, manifests and wiring. The ctx adapter expanded JSON Schemas into interfaces. Six module rebuilds used experimental declaration emitters around agent-written logic. Preparing these adapters, fixtures and checks was outside the measurement.

**Where the tokens went.** Input fell by 125,289 tokens and output by 3,740. Input accounted for **97.1%** of the saving. The agent skipped some workspace lookups and made six fewer model requests. Opening inputs ranged from 17,546 to 17,850 tokens. Using opening lengths to estimate repeated context explains about 84% of the input difference. The counters cannot identify the exact repeated text. In the seven pairs with equal response counts, generation saved 2.3% overall.

**Shell.** Generation used **11.4% more** than writing, a gap of 141,639 tokens. Nine generator sessions and five writer sessions continued after a pass. Standalone rechecks explained 29,038 tokens of the gap (20.5%). Including a read before formatting raises that to 46,233 (32.6%). Removing standalone rechecks from both totals still leaves generation 9.3% higher.

The complete difference was 113,453 tokens after a pass, 94,308 across five polling responses, and 20,461 for a concurrent source read, offset by 86,583 saved elsewhere. Some post-pass work improved code or tested new behavior. Synchronous MCP, a different submission format and an explicit instruction to trust a pass arrived together. These runs cannot isolate the effect of MCP alone.

## Verification

Skipping verification saved **23,206 raw tokens (2.12%)** against MCP G+V. It won 10/16 pairs. Median savings were 0.15%. The 14 pairs with equal response counts saved only 634 of 921,568 tokens (0.07%). Excluding the single verified retry put generation alone 1.86% higher. Dropping one task at a time moved savings from −1.91% to +4.05%.

| Time in seconds | Pairs | G+V tool | G only tool | G+V session | G only session |
|---|---:|---:|---:|---:|---:|
| Existing repositories | 12 | 57.185 | 11.958 | 385.393 | 356.651 |
| Fresh Nx projects | 4 | 38.402 | 52.972 | 128.956 | 157.455 |
| **All tasks** | **16** | **95.587** | **64.930** | **514.349** | **514.106** |

Omitting checks cut tool time by **32.1%**. Complete sessions saved **0.243 seconds in total (0.05%)**. The unchecked Nx batch hit two stalls before the first project file appeared. The verified batch hit one. Replaying the same eight saved inputs through both engines without Codex favored skipping checks in 7/8 pairs. Median tool time fell from 4.77 to 2.07 seconds and total time from 43.145 to 31.368 seconds. Four additional instrumented repeats agreed. The cause of the startup stalls remains unknown.

**What the pass covered.** All 32 verified MCP sessions stopped after a pass. Thirty-one passed on the first call. One writer submission passed six repository tests but counted headings inside fenced code. An independent test caught it. On the same Python task the verified generator caught a different link-parsing defect. Correction took 40,032 tokens across two responses. Replaying that broken submission through unchecked generation produced a successful write and two failing tests. All 16 fresh unchecked submissions passed later grading.

## Native and MCP

This separate Cerberus experiment compared a **direct Codex function** with a synchronous stdio MCP call to the same writer and checks. The native function was registered with the app server. It did not launch a shell command. The earlier shell trials answer a different question. Each row below used fresh sessions. Arrows run from MCP to native.

| Setup | Pairs | MCP tokens | Native tokens | Native saved | Native wins | Responses | Session time, s |
|---|---:|---:|---:|---:|---:|---:|---:|
| Cerberus alone, immediate | 16 | 1,222,918 | 980,452 | 19.83% | 15/16 | 64 → 60 | 586.062 → 528.534 |
| Warlock loaded, immediate | 4 | 282,455 | 238,683 | 15.50% | 4/4 | 15 → 15 | 125.027 → 107.796 |
| Warlock loaded, after 5 s | 4 | 285,274 | 285,003 | 0.09% | 3/4 | 15 → 15 | 107.885 → 105.532 |

**48/48 submissions passed independent grading.** Each made one Cerberus call. Neither interface required polling or follow-up tool actions after success. Four TypeScript grades required a working Vitest loader before tests could start. The submitted files stayed sealed and unchanged.

In isolation, 241,611 of 242,466 saved tokens were input. Native saved 13.8% even in the 12 pairs with equal response counts. Execution inside the writer and checks took 63.640 seconds via MCP and 65.112 seconds via native.

The Warlock trial loaded 67 operations and used one task in each tested language. Repeating those four pairs with reversed order and the first prompt delayed by five seconds reduced the apparent native gain to **271 tokens**. The delay is excluded from session times. Native opening input grew by 3,079 tokens on each task. Across 15 responses that accounts for 46,185 of the 46,320 additional tokens by arithmetic.

Twelve probes that called no tools reproduced the shift. Native opening input rose from 14,381 to 17,460, MCP stayed at 17,430, and a host with neither tool rose from 14,335 to 17,142. The effect began before the writer ran. These tests establish neither the host’s internal cause nor a recurring native advantage in long-running sessions.

## Earlier experiments

### Stock generators in Rust

Each stock task ran five times per method. The final row is a separate exact-command trial. All 60 submissions passed the original primary checks. The later Pitlord test revealed a gap in that rubric.

| Task | Pairs | Manual raw | Assisted raw | Raw saved | Output saved | Time saved |
|---|---:|---:|---:|---:|---:|---:|
| Nx · Cargo-only library | 5 | 283,152 | 588,037 | −107.7% | −62.6% | −47.1% |
| Nx · workspace library | 5 | 359,945 | 550,778 | −53.0% | −45.2% | −40.6% |
| Nx · library + CLI | 5 | 467,745 | 782,847 | −67.4% | −42.9% | −29.7% |
| **Nx subtotal** | 15 | 1,110,842 | 1,921,662 | −73.0% | −48.0% | −37.4% |
| Typify · Pitlord baseline | 5 | 506,984 | 855,699 | −68.8% | 13.1% | 1.0% |
| Typify · 47-field report | 5 | 676,401 | 764,413 | −13.0% | 21.3% | 13.9% |
| **Typify subtotal** | 10 | 1,183,385 | 1,620,112 | −36.9% | 17.6% | 8.0% |
| **All stock runs** | 25 | 2,294,227 | 3,541,774 | −54.4% | 0.3% | −7.7% |
| Nx · exact commands, separate | 5 | 484,015 | 640,783 | −32.4% | −22.9% | −17.3% |

Nx finished faster in 0/15 pairs. Typify finished faster in 6/10. Stock generators saved just 88 output tokens across all 25 pairs while adding 1,247,547 raw tokens.

A separate metered repeat tracked 165 model responses in 24 sessions. All passed the primary checks.

| Repeat | Pairs | Manual raw | Assisted raw | Raw saved | Extra raw per job |
|---|---:|---:|---:|---:|---:|
| Nx | 6 | 479,306 | 841,569 | −75.6% | 60,377 |
| Typify | 4 | 577,167 | 607,080 | −5.2% | 7,478 |
| Nx · guided | 2 | 192,314 | 229,739 | −19.5% | 18,712.5 |

Of 392,176 extra tokens in the ten unguided pairs, 95.9% were cached inputs. Nx setup, lookup, rejected flags and previews accounted for 37,325 extra tokens per job. Typify inspection added 43,190 per job, partly offset by less work elsewhere.

### Wrapper, discovery and the first 40% result

The wrapper bundled generator invocation, project-specific fixes and checks. The following values are means per session across five tasks, three repetitions each.

| Method | Raw tokens | Output | Responses | Seconds | Passed |
|---|---:|---:|---:|---:|---:|
| Manual | 98,064 | 1,289 | 5.7 | 54.7 | 15/15 |
| Stock generator | 148,685 | 1,282 | 8.2 | 62.3 | 15/15 |
| Wrapper with full log | 100,651 | 536 | 5.7 | 36.0 | 15/15 |
| Wrapper with short result | 102,490 | 594 | 6.1 | 41.4 | 15/15 |
| Short result, instructed to use wrapper first | 78,677 | 422 | 4.9 | 30.7 | 15/15 |

Shortening logs alone increased traffic 1.8%. Starting with the wrapper saved **19.8% against manual** and **47.1% against stock**. It beat manual in 10/15 pairs. The gains came from the schema tasks. Mean raw tokens fell from 129,599 to 67,662 on Typify tasks and rose from 77,041 to 86,020 on Nx tasks. A thinner Typify wrapper averaged 140,136 tokens in six additional passing sessions.

A separate discovery trial ran a linked Rust library and CLI three times per method. All 21 submissions passed. Manual averaged 101,977 raw tokens.

| Guidance | Nx mean raw | Wrapper mean raw | Sessions using help per method | Responses per method over 3 runs |
|---|---:|---:|---:|---:|
| Name only | 195,572 | 136,504 | 3/3 | 31 Nx, 24 wrapper |
| Usage syntax | 102,352 | 119,286 | 0/3 | 19 each |
| Exact commands | 102,730 | 105,131 | 0/3 | 19 each |

Guidance eliminated help lookups. Both guided methods still took 19 responses against 17 manually. Nine fresh sessions then tested supplying source at the start of the same task.

| Workflow | Mean raw | Mean output | Mean responses | Mean seconds | Passed |
|---|---:|---:|---:|---:|---:|
| Manual | 89,869 | 873 | 5.3 | 40.7 | 3/3 |
| Scaffold only | 94,332 | 674 | 5.7 | 43.1 | 3/3 |
| Agent supplies source, tool wires projects and verifies | 54,035 | 448 | 3.3 | 29.5 | 3/3 |

**39.9% saved against manual**, winning all three pairs. Uncached input plus output rose 43.4%, from 7,280 to 10,437 per job, with different starting cache hits. No cache adjustment or dollar conversion was applied.

### First multi-language trial

Two comparisons each across nine tasks in five repositories and one Rust fixture. Six tasks rebuilt removed modules of 47–112 implementation lines. This trial mixed three different tools. Only six pairs involved generation.

| Method | Pairs | Manual raw | Tool raw | Raw saved | Output saved | Tool checks passed |
|---|---:|---:|---:|---:|---:|---:|
| Rust Nx + Cargo | 4 | 445,923 | 349,923 | 21.5% | 18.8% | 4/4 |
| Agent-written module + repository checks | 12 | 1,387,077 | 1,166,305 | 15.9% | 8.4% | 8/12 |
| JSON Schema to TypeScript | 2 | 124,459 | 133,814 | −7.5% | 18.4% | 2/2 |
| **Original trial** | **18** | **1,957,459** | **1,650,042** | **15.7%** | **11.5%** | **14/18** |
| Separate Warlock loader repeats | 2 | 161,876 | 127,527 | 21.2% | 10.1% | 2/2 |

The original trial won 13/18 pairs and 7/9 task totals. Median savings were 14.1%. Only two pairs reached 40%. Removing both left 8.8% savings. Responses fell from 108 to 96 and session time from 865.6 to 766.2 seconds. All 36 submissions passed independent grading after any agent repairs.

The default Vitest loader failed before tests in all eight original Warlock sessions. Package clustering used 35.5% more tokens and document links saved 20.0%. With the compatible loader they saved 21.6% and 20.9%. All four repeat submissions passed. The matched comparison above replaces four affected pairs with those two corrected pairs. This explains the change from 18 to 16.

## Quality checks

| Evidence | Result | Limit |
|---|---|---|
| Nx 22.7.12 and @monodon/rust 3.0.0 | 7/7 direct targets passed. All 20 project.json files matched the generated configuration semantically. | The plugin rejected the edition flag in all 15 unguided stock runs. Project wiring and behavior still required work. |
| Untouched cargo-typify 0.11.0 | Baseline passed 63/64 primary cases and rejected 2/4 extra invalid shapes. Report passed 241/241 and rejected 11/27 extra invalid shapes. | A conditional in a separate Pitlord policy schema was unsupported. |
| Pitlord as real consumer | Accepted 7/7 manual submissions and 0/7 Typify-assisted submissions on populated baselines. Changing 1.0 to integer 1 restored 7/7. | The original rubric allowed either number. The adapted wrapper study later achieved 18/18 compatible baseline submissions. |
| Injected defects in generated Rust models | Timed verifier caught 6/12. Independent grader caught 12/12. Expanded verifier caught 12/12 on the same cases. | The final score measures regression coverage on known defects. |
| Rust library API checks | All ten libraries compiled. An external consumer accepted three controls and rejected all seven defective variants. | Compilation alone missed every injected API defect in this set. |
| Lexicon across 14 languages | 11 adapters returned 141 fact streams from 143 cases and probes. Two inputs surfaced adapter errors. | Base examples gave 10 field nodes, two variables and two missing named members. A leading `@generated` marker removed the semantic capability node in nine cases. |

The adapter audit covered Rust, Python, C, C++, C#, Go, Java, Kotlin, JavaScript, TypeScript, Svelte, Ruby, GDScript and LotusScript. Only Rust, Python, JavaScript and TypeScript had live coding benchmarks. Lexicon can confirm some declarations. The consumer tests supply separate evidence about usability.

**External comparison.** The earlier OpenRewrite study reported 34.7M billable tokens with a flawed recipe against 6.7M manually. The follow-up reported 18.89M with fixes against 113.10M manually across four repositories. Tooling changed and one manual task repeated work. These figures use a separate billing metric and stay outside the local totals. [Original study](https://github.com/jonico/yoda-reloaded#results) · [Follow-up](https://github.com/jonico/yoda-reloaded/blob/main/results/recipe-fixes-and-verification.md)

## Interpretation

Write-and-verify provided the largest share of the measured reduction. Generation helped most on tasks where it removed a project lookup or wiring step. The verification experiment measured a large difference inside the tool and almost no change across complete sessions. The transport experiment shows why startup timing matters when comparing agent interfaces.

## Limitations

The prompts specified the tool to use. Task boundaries and checks were prepared in advance. Each task in the main comparison had one or two repetitions. The trials did not measure recipe maintenance, automatic check selection or other agent hosts. The independent grades apply to the submitted versions and the checks available for each task.

## Decision review

These decisions describe the intended direction after the experiments. Implementation and specifications remain open.

### Agreed direction

**Two independent Rust tools in the existing Warlock Toolchain.** Homunculus generates predictable boilerplate. Cerberus applies agent-supplied edits and runs focused repository checks. Either tool can be useful alone. A task can use both. A successful write establishes that files were produced. A passing check establishes only what that check exercised.

**Homunculus.** Share recipe intent across languages and isolate language-specific syntax and project conventions in emitters. Keep reusable operations small enough to avoid a template collection for every framework. Rust comes first so Warlock can use it on itself. All 14 language surfaces remain the coverage goal. Nx and Typify tested the concept. Production dependencies and the extent of any Nx port remain undecided.

**Cerberus.** Ordinary edits need no generation recipe. The agent supplies the change. Cerberus writes it, runs the selected checks and returns a concise result or actionable failure. The aim is to let the agent stop after an adequate pass without a routine second read of every file.

**Access.** Both tools can offer a human CLI. Prefer synchronous MCP for Homunculus in external agent hosts. Cerberus can also be a standard native tool. Aim for one invocation and one final result. Long calls need progress visibility without routine model polling. The host controls timeouts and when the model resumes.

**Scope.** Lexicon may supply supporting declaration evidence. Neither tool assumes its adapters emit source or certify behavior. Retrieval-augmented generation and a separate context agent are out of scope. Cross-language translation remains a separate idea.

### Still open before specifications

| Decision | Recommendation for discussion |
|---|---|
| When should generation invoke checks? | Keep generation independently callable. Offer a combined path for changes containing agent-written logic. Reserve a pass for checks that ran. |
| How should Cerberus find sufficient checks? | Prefer trusted repository checks and expose missing coverage. The experiments supplied check commands explicitly. |
| How should long operations report progress? | Prefer host-visible progress. Decide how to handle stalls, cancellation and clients without progress support. |
| What comes first within Rust? | Cerberus has the broader evidence. A Rust workspace library with optional CLI wiring is the strongest first Homunculus candidate. Product order and recipe scope remain open. |

The tools can share Warlock’s existing operations and MCP infrastructure. The benchmarks do not require separate servers, a particular protocol schema or a runtime change.

## Retained artifacts

The [compressed archive of all 347 sessions](../../evaluation/results/homunculus-cerberus-2026-12-27/Homunculus-Cerberus-sessions.tar.xz) contains the original report, run ledgers, traces, submitted files and grading evidence. The raw traces include local paths and Codex thread identifiers.

Start with `index.csv` to find a run, its trace and its final grade. Use `SHA256SUMS` to verify extracted files.

The archive’s SHA-256 is `12911da141d779dd341abec9f032d89bad094ec922272565426ef449263dc141`. The following paths are relative to its `reports/` directory.

| Evidence | Files in the archive |
|---|---|
| Matched comparisons and post-pass audit | `homunculus-generation-study/triplets.csv`, `homunculus-review-audit/FINDINGS.md`, `homunculus-mcp-study/pairs.csv`, `homunculus-mcp-study/INPUT_AUDIT.md`, `homunculus-mcp-generation-only/pairs.csv` |
| Verification and timing | `homunculus-mcp-generation-only/FINDINGS.md`, `homunculus-mcp-generation-only/NX_TIMING.md`, `homunculus-mcp-study/FINDINGS.md` |
| Cerberus transport | `cerberus-native-vs-mcp/FINDINGS.md`, `cerberus-native-vs-mcp/pairs.csv`, `cerberus-native-vs-mcp/registration.csv` |
| Rust generator trials | `rust-generator-benchmark/REPORT.md`, `rust-generator-attribution/FINDINGS.md` |
| Wrapper and workflow | `homunculus-prototype/FINDINGS.md`, `homunculus-discovery/FINDINGS.md`, `homunculus-workflow/FINDINGS.md` |
| Field trial and TypeScript investigation | `homunculus-field-study/FINDINGS.md`, `homunculus-generation-study/FINDINGS.md` |
| Recipe and language checks | `rust-generator-attribution/FINDINGS.md`, `homunculus-prototype/FINDINGS.md`, `Lexicon-Homunculus-audit.md` |

## Related docs

- [Testing and benchmarks](testing-and-benchmarks.md#benchmark-results)
- [Agent benchmark findings](agent-benchmark-findings.md)

## Notes

The archive preserves the original grades for the two discovery protocol reviews and four TypeScript loader retries alongside the evidence for their final disposition.
