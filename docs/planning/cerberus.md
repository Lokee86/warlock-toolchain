# Cerberus — apply edits and verify them in one call

Parent index: [Planning](INDEX.md) · [Benchmark evidence](../development/homunculus-cerberus-benchmarks.md)

## Purpose

Let an agent submit a change and the check it would otherwise run next. Cerberus applies the change, runs that check against the edited checkout and returns enough information to stop or make a correction. A successful call should cost the agent one tool invocation and one short result, even for a multi-file change.

## Overview

**Planned for Warlock.** This page specifies the first version. Operation names, field spellings and the edit format are proposals. No Cerberus command or catalog entry ships with this plan.

The caller writes the code and chooses what evidence is sufficient. Cerberus validates every edit before writing, keeps applied edits when verification fails and operates within the caller’s existing permissions. It never selects tests, generates source or requires test-first development.

The [matched trials](../development/homunculus-cerberus-benchmarks.md#matched-tasks) compared manual work with writing and verifying in one call. The [transport trials](../development/homunculus-cerberus-benchmarks.md#native-and-mcp) exercised both native and synchronous MCP. Those trials used prepared checks. The later prototype let the agent supply commands. Token savings will vary with the task and host.

## One operation

Expose one Rust operation through the existing [Warlock Operations catalog](../../warlock-operations/src/catalog.json) as `warlock_cerberus_apply`. A native host calls it directly. The existing stdio MCP server exposes the same operation synchronously. A standalone `cerberus apply --repo .` reads the same request as JSON from stdin for people and scripts.

- **Cerberus** owns edit validation, file changes, check ordering and the result. Keep the library independent of the CLI and host transports.
- **Warlock Operations** binds the checkout, prepares the approval review and supplies the authorized execution context. MCP relays consent, cancellation and the result. The CLI uses the invoking user's authority and existing sandbox.
- **The agent** can use source, Git, Lexicon or Arcana to choose a check before calling. Cerberus needs no index, language adapters, test catalog, repository configuration or prior setup. It can ship independently of the [analysis refactor](lexicon-arcana-refactor.md). Homunculus remains a separate generator.

Return one final result. The host may show elapsed time, phase and current check without waking the model. No job ID, polling protocol, automatic retry or second call to fetch a successful result. A host can still impose its own timeout.

## Request

For example, an agent fixing an exclusive upper bound can change one expression and run the existing regression test.

```json
{
  "edits": [
    {"path": "src/range.rs", "old": "start <= n && n <= end", "new": "start <= n && n < end"}
  ],
  "checks": [
    {"argv": ["cargo", "test", "--lib", "range::tests::excludes_end"]}
  ]
}
```

Require a nonempty `edits` list and exactly one of `checks` or `verify_write: true`. The [catalog validator](../../warlock-operations/src/catalog.rs) checks the outer field types. Cerberus validates the nested edits, checks and exclusive choice before approval on every interface. Reject unknown fields, both choices, neither choice, `false` and empty check lists. Never downgrade a command to a write check.

### Edits

Use checkout-relative paths and literal UTF-8 text. A small change should require only enough context to identify it. The caller need not supply the whole file, a snapshot ID or a checksum.

- `{"path":"…","create":"…"}` creates a file and any missing parents. An existing target is a conflict.
- `{"path":"…","old":"…","new":"…"}` replaces one unique occurrence in an existing file. An empty `new` removes that text. Allow an empty `old` only for an empty file. Match all edits against the original contents, reject overlaps and preserve untouched bytes and file permissions.

Validate the entire batch, including conflicts across paths, before changing any target. Reject missing or ambiguous matches, duplicate creates, conflicting file and directory targets, unsafe aliases, binary targets and paths outside the checkout. Apply the same containment rules to working directories. Handle traversal, symlinks, junctions and platform-specific aliases at use time too. Never edit Git metadata or Warlock’s private state.

### Verification

Supply `checks` in execution order. Each check has a nonempty `argv` array of strings and an optional checkout-relative `cwd` defaulting to the checkout root. Validate every command and working directory against the proposed tree before writing. Execute arguments directly with closed stdin. Do not concatenate shell text, silently add flags, install dependencies, change runners or fall back to another command.

Choose `"verify_write": true` to confirm the requested bytes landed. This works for any extension. It runs no command and makes no claim about behavior. Command mode goes straight to the selected checks after a successful write. It adds no separate verification pass over the files.

```json
{
  "edits": [{"path": "docs/usage.md", "create": "# Usage\n"}],
  "verify_write": true
}
```

For a new feature, the agent can submit code and tests together. For test-first work, it can add the test and run it, inspect the expected failure, then submit only the implementation and run the same command. The failing test stays on disk. An unexpected pass or a missing executable gives different evidence. There is no recursive requirement to write a test for the test.

## Execution and failure handling

1. **Prepare.** Resolve all targets, compute the proposed changes in memory and check the full request against host limits and permissions. Use the [existing approval flow](../reference/warlock-mcp.md#approvals-and-outputs). Show the checkout, actual changes, verification mode, exact argument vectors and working directories. Treat running a test as executing repository code with possible side effects.
2. **Authorize.** Bind the decision to that checkout, those edits and those commands. A checkout grant alone cannot authorize running a program. Use the host’s execution policy for filesystem, process, environment and network access. An MCP server may have more access than its client. If the host cannot enforce the caller’s restrictions, reject the request before writing. A declined, expired or unavailable approval leaves the checkout unchanged.
3. **Apply.** Recheck the live grant, cancellation, paths and reviewed contents immediately before applying. Reject a stale review without overwriting intervening work. Write only the requested changes. Stop on an I/O failure and skip verification. Preflight prevents invalid batches from partially applying. A disk failure during a multi-file write can still leave some changes in place. Report exactly which targets were written, untouched or uncertain. Never reset the checkout.
4. **Verify.** For a write check, compare the saved bytes to the prepared result. For commands, recheck authorization before each launch and run in order against the edited checkout. Stop at the first nonzero exit, launch error, timeout, revocation or cancellation. Stop running child processes under host control and report any uncertainty about cleanup. Leave applied edits in place, including on failure. Checks may themselves modify files.
5. **Return.** Report the write and verification outcomes separately. The agent submits only corrections against the current tree. Never replay an applied change automatically. If a disconnect loses the result, inspect affected paths before retrying.

## Result

On the successful Rust example, a sufficient response is

```json
{"write":"applied","files":1,"verification":"passed","checks_run":1,"checks_total":1}
```

If the assertion fails, keep the change and identify the failing command by its one-based position.

```json
{
  "write": "applied", "files": 1, "verification": "failed",
  "checks_run": 1, "checks_total": 1, "check": 1, "exit_code": 101,
  "diagnostic": "src/range.rs:42: assertion failed: !contains(10)",
  "truncated": false
}
```

`write` records what Cerberus applied. Use `none`, `partial` or `applied`. `files` counts distinct files written. A partial or uncertain application must carry per-path outcomes. A successful write check reports `verification: written` with zero commands. Only completed command lists with every exit code zero earn `passed`. A runner may exit zero after selecting zero tests. Never infer coverage, a test count or overall correctness from an exit code.

Use `failed` for a nonzero command exit or a write mismatch, `not_run` when verification was skipped, and `error` for an interrupted or unavailable check. Include a stable cause and phase on errors. Count commands that started, identify the failing or blocked check and distinguish skipped checks from successes. Keep write state visible even in a bounded [host result](../../warlock-operations/src/lib.rs) or an MCP error.

Keep success free of source, diffs and command logs. On failure, retain a bounded diagnostic with the path, location and error when available. Mark truncation. Treat tool output as untrusted data and apply host redaction rules. A completed failing check is a normal tool result. Invalid requests, denied access and execution errors use the host error channel. The CLI exits zero only for `passed` or `written`, and distinguishes failed checks from operational errors.

## Acceptance criteria

Verify observable effects in a disposable checkout with an independent reader and command recorder. Reuse [native workflow tests](../../warlock-operations/tests/workflow.rs) and [MCP parity tests](../../warlock-mcp/tests/parity/mod.rs) when wiring the operation.

| Scenario | Required observation |
| --- | --- |
| Fresh checkout, no Warlock state | A single call edits multiple files. The first command sees every new byte. A successful call returns one compact result without polling. |
| Invalid last edit or check, ambiguous match, escaping path, stale review or denied execution | No target or parent created, no existing bytes changed and no process started. Check path substitution between review and dispatch. |
| I/O failure after the first write | No checks run. The result identifies the applied subset and any uncertainty. Unrelated user changes survive. |
| Explicit write check on code and Markdown | Exact bytes are confirmed. No command launches. A forced mismatch fails. Supplying both verification choices or omitting both is rejected. |
| Failing test followed by a fix | The first failure is visible, subsequent checks are skipped and the test stays in place. A second call changes only the implementation and passes the same test. |
| Missing runner, timeout, cancellation or lost grant | No false pass, fallback or automatic retry. Verify process cleanup and distinguish cancellation before and after applying edits. |
| Large output, spaces and shell metacharacters | Arguments arrive literally. Truncation preserves the outcome, failure location when available and applied paths on partial failure. |
| Native, MCP and CLI | Equivalent authorized requests produce the same bytes, command order and outcomes. A more privileged server cannot bypass client restrictions. |

## Related docs

- [Benchmark decision review](../development/homunculus-cerberus-benchmarks.md#decision-review) records the questions left open after the original experiments.
- [Warlock operator manual](../../warlock-operations/MANUAL.md) describes checkout grants and approvals.
- [Tool ownership](../architecture/components.md) and [transport contracts](../development/behavioral-contract-matrix.md) describe the current integration boundaries.

## Notes

Adding an editor and a command runner changes [what connecting to Warlock authorizes](../reference/warlock-mcp.md#what-you-authorize). Update the access disclosures, catalog, import policy, distribution, manuals and protecting tests together before release. Keep the original benchmark fixtures and scores as historical evidence.
