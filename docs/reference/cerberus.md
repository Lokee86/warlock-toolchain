# Cerberus

Parent index: [Reference](INDEX.md)

## Purpose

Apply a batch of text edits and run the check you would otherwise run next. Each request returns one JSON result. The caller supplies all code and chooses verification. No repository index, generator, language detector or test discovery is involved.

## Overview

Cerberus is experimental. The standard release bundle and default MCP server exclude it. From the repository root, build the standalone CLI with `cargo build --locked -p cerberus`. Run `target/debug/cerberus` directly or put its directory on `PATH`.

On Windows, run Cerberus from a separate target directory when editing Cerberus itself. For example, build it with `cargo build --locked --target-dir target/dogfood -p cerberus` so `cargo test` can replace the regular debug executable.

For an experimental MCP host, build both binaries together in a separate output directory. This keeps the default server intact and places the macOS launcher beside the experimental server.

```sh
cargo build --locked --target-dir target/experimental -p cerberus -p warlock-mcp --features warlock-mcp/cerberus
```

Configure the sandboxed host to launch `target/experimental/debug/warlock-mcp` with the usual repository and data directory arguments plus `--cerberus-inherit-sandbox`. Native integrations enable the `cerberus` feature on `warlock-operations`.

From a source build, use `cerberus apply --repo .` or `warlock cerberus apply --repo .`. Both read a single UTF-8 JSON request from stdin. For example, inside a scratch checkout with an existing `src/range.rs`, save the following request outside the checkout and pass it with `cerberus apply --repo . < request.json`.

```json
{
  "edits": [{"path": "src/range.rs", "old": "n <= end", "new": "n < end"}],
  "checks": [{"argv": ["cargo", "test", "--lib", "range::tests::excludes_end"]}]
}
```

Every replacement matches the original file exactly once. Include enough context to make it unique. An empty `new` removes text. Use `create` for a missing file. Missing parents are created when applying the edit. Pass checkout-relative paths. Use one spelling for each file and directory throughout a batch. Cerberus checks for case and Unicode normalization variants without changing the paths it writes. Cerberus rejects unsafe paths, overlaps and ambiguous matches before writing.

For a quick check of the bytes written, use this alternative request.

```json
{"edits":[{"path":"note.txt","create":"ready\n"}],"verify_write":true}
```

Choose exactly one verification mode. `verify_write` works for any file extension and runs no commands. Otherwise `checks` runs in order, stopping at the first failure. Each `argv` contains a program and separate arguments. Optional `cwd` selects a working directory relative to the checkout. On Linux, `./check.sh` runs from that pinned directory. Bare command names use `PATH`. Checks see all the edits, receive closed stdin and have five minutes each by default. The CLI accepts up to 128 edits, 32 checks and 8 MiB of request data.

## Access and approvals

The CLI runs with your existing permissions. Review input before using it. Commands can execute arbitrary code, read environment variables, modify other files and access the network within those permissions. Child output may contain sensitive data.

Native hosts use `warlock_cerberus_apply` through the [Operations library](../../warlock-operations/MANUAL.md). [Warlock MCP](warlock-mcp.md#what-you-authorize) uses the same request. Both disable edits by default. **Only enable Cerberus when the host already enforces the caller's restrictions on the process and its descendants.** A native host sets `Configuration::cerberus_inherit_sandbox`. An MCP host adds `--cerberus-inherit-sandbox` to the server launch arguments. This option attests to confinement. It creates no sandbox and cannot transfer permissions from a remote client.

The host must approve the specific edits, commands and working directories. A declined review, or staleness detected before writes begin, leaves the batch unapplied. Staleness detected during a multi-file write can leave partial writes; inspect `write` and `outcomes` before retrying. Choosing Cancel in the approval prompt returns `cancelled` with `write: none`. Declining returns `approval_required`. If the client cancels the entire MCP request, the transport drops the reply. Inspect the affected paths before retrying. Use a live checkout grant for revocation. A successful synchronous call needs no follow-up poll.

On Linux, checks require an available `/proc/self/fd` to pin their working directory. Windows pins path components through process launch. On macOS, checks use a trusted Cerberus launcher from the host's bundle or executable directory; embedded hosts may supply an absolute trusted launcher path through `Configuration::cerberus_launcher`. The launcher must reside outside the checkout. On other Unix systems, a concurrent directory replacement between validation and launch can redirect a check; use an enclosing sandbox to enforce the caller's filesystem restrictions.

For standalone macOS MCP tests, run `cargo build -p cerberus --bin cerberus` before `cargo test -p warlock-mcp --features cerberus --test stdio`. The repository test workflow builds this launcher before the MCP suite.

## Reading a result

| CLI exit | Verification | Meaning |
| --- | --- | --- |
| 0 | `written` | Cerberus confirmed the requested bytes. |
| 0 | `passed` | Every requested command exited zero. The runner may have selected zero tests. |
| 1 | `failed` | A command exited nonzero or the bytes did not match. Read the bounded diagnostic. |
| 2 | `not_run` or `error` | An operational problem prevented completion. Inspect the error and the write outcome. |

Check `write` before retrying. `none` means no file was applied. `applied` means Cerberus wrote the batch, even if checks then failed. `partial` reports affected paths in `outcomes`. A disk failure can interrupt a multi-file batch. Cerberus does not reset files or reverse command side effects. After an interruption without a receipt, inspect the affected paths before submitting changes again.

For test-first work, submit the test and its command. Confirm the expected failure, then submit only the implementation and run the command again. A launch error or missing tool gives no evidence about the behavior under test.

## Code map

| Responsibility | Source | Coverage |
| --- | --- | --- |
| Request, review and application | [Library](../../cerberus/src/lib.rs), [paths](../../cerberus/src/checkout.rs), [input](../../cerberus/src/request.rs) | [Edit fixtures](../../cerberus/tests/apply.rs) |
| Execution and CLI | [Checks](../../cerberus/src/checks.rs), [stdin and exits](../../cerberus/src/main.rs) | [Command fixtures](../../cerberus/tests/commands.rs) |
| Host grant and approval | [Workspace](../../warlock-operations/src/workspace.rs), [stdio](../../warlock-mcp/src/main.rs) | [Native tests](../../warlock-operations/tests/cerberus.rs), [transport parity](../../warlock-mcp/tests/parity/mod.rs) |

## Related docs

[Installation](installation.md) · [MCP setup](warlock-mcp.md) · [Benchmark findings](../development/homunculus-cerberus-benchmarks.md)

## Notes

The experimental source build is outside the stable release scope through 1.0.
