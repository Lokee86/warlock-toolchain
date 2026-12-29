# CLI Diagnostics and Exit Classes

Parent index: [Reference](INDEX.md)

## Purpose

Define the shared machine-readable diagnostic envelope (`warlock.diagnostic.v1`) and standardized CLI exit classes across `arcana` and `pitlord`.

## Overview

Use the process exit code to decide whether a retry or a change to the invocation is appropriate. Set `WARLOCK_DIAGNOSTIC_FORMAT=json` to read a structured error from stderr without changing successful command output. For example, running `arcana export` without `--output` returns exit code 2 and the usage error shown below.

## Exit classes

| Exit code | `exit_class` | Meaning | Applies to |
| --- | --- | --- | --- |
| `0` | `ok` | Command succeeded cleanly with no blocking findings or errors. | `arcana`, `pitlord` |
| `1` | `findings` / `operational_error` | Pitlord reports a blocking result, including unmet expectations. Arcana reports a general operational failure including missing or ambiguous node selectors, regardless of selector text. | `arcana`, `pitlord` |
| `2` | `usage_error` | Unknown command/flag, missing required argument, invalid flag value, or malformed command arguments. | `arcana`, `pitlord` |
| `3` | `state_error` | Uninitialized or corrupt repository state, snapshot, manifest, graph, malformed Arcana facts file or policy schema error. An unreadable or missing Arcana manifest file is I/O error 7. | `arcana`, `pitlord` |
| `4` | `lock_conflict` | Repository or store lock currently held by another process. | `arcana` |
| `5` | `external_error` | External adapter, compiler/runtime helper, Arcana subprocess, or embedding endpoint failure. | `arcana`, `pitlord` |
| `6` | `timeout` | Operation exceeded its configured timeout budget. | `arcana`, `pitlord` |
| `7` | `io_error` | Filesystem or I/O failure (e.g. permission denied, path not found). | `arcana`, `pitlord` |

## Machine-readable error envelope (`warlock.diagnostic.v1`)

Human-readable stderr output is the default. Each CLI owns its error mapping. Arcana classifies some errors by message and falls back to `operational_error` for unrecognized failures.

CLI failures produce one JSON object on `stderr` when either condition applies.

- The invocation passes `--json`, `-json`, `--format json`, or `--format=json`.
- The environment variable `WARLOCK_DIAGNOSTIC_FORMAT=json` is set.

With a JSON output flag, `-v` and `-vv` hold trace lines until the command succeeds. A failure leaves the diagnostic alone on stderr. Setting `WARLOCK_DIAGNOSTIC_FORMAT=json` suppresses human-readable traces even on success.

Leave profiling disabled when parsing stderr. Check `arcana status --repo . --json` for the current publication and freshness. A quiet watcher does not prove that its latest scan succeeded.

Pitlord uses the last `--format` value unless the environment override or a separate `--json` flag selects JSON. Lookup accepts explicit boolean forms such as `--json=true`. Values consumed by options such as `--repo` and `--policy` do not select the diagnostic format.

Output flags still follow each command’s argument rules. Use the environment variable for commands that do not accept JSON flags. Pitlord exit 1 uses the command's normal report without a diagnostic envelope. `check` returns 1 if any diagnostic remains after baseline filtering, even a warning. It also returns 1 if an expectation from `--homunculus-manifest` is unmet. `scan` returns 1 for guard findings and `docs` for documentation findings. `diff` returns 1 only for introduced findings and 0 for resolved findings alone. `calibrate --fail-on-mismatch` and `verify-mutation` return 1 on a mismatch.

### Schema

```json
{
  "schema": "warlock.diagnostic.v1",
  "tool": "arcana",
  "command": "export",
  "code": "ARCANA_USAGE_ERROR",
  "exit_class": "usage_error",
  "exit_code": 2,
  "message": "export requires --output"
}
```

### Fields

- `schema`: always `"warlock.diagnostic.v1"`.
- `tool`: `"arcana"` or `"pitlord"`.
- `command`: subcommand name when present (omitted for missing commands and leading flags).
- `code`: stable `<TOOL>_<EXIT_CLASS>` uppercase identifier (e.g. `ARCANA_STATE_ERROR`, `ARCANA_LOCK_CONFLICT`, `PITLORD_TIMEOUT`).
- `exit_class`: lowercase class name from the table above.
- `exit_code`: integer process exit code matching `exit_class`.
- `message`: human-readable diagnostic detail.

## Notes

`arcana protocol` continues to speak `arcana.query.v1` on `stdin`/`stdout`. `warlock.diagnostic.v1` applies only to CLI-level failure output on `stderr` and process exit codes.

## Related docs

- [Lexicon adapters](lexicon.md)
- [Arcana commands](arcana.md)
- [Reference index](INDEX.md)
