# CLI Diagnostics and Exit Classes

Parent index: [Reference](INDEX.md)

## Purpose

Define the shared machine-readable diagnostic envelope (`warlock.diagnostic.v1`) and standardized CLI exit classes across `lexicon`, `arcana`, and `pitlord`.

## Exit classes

| Exit code | `exit_class` | Meaning | Applies to |
| --- | --- | --- | --- |
| `0` | `ok` | Command succeeded cleanly with no blocking findings or errors. | `lexicon`, `arcana`, `pitlord` |
| `1` | `findings` / `operational_error` | In `pitlord`: policy violations, scan findings, or diff regressions. In `lexicon` and `arcana`: general operational/runtime failure (e.g. ambiguous lookup). | `lexicon`, `arcana`, `pitlord` |
| `2` | `usage_error` | Unknown command/flag, missing required argument, invalid flag value, or malformed input. | `lexicon`, `arcana`, `pitlord` |
| `3` | `state_error` | Missing/uninitialized/corrupt repository state, snapshot, manifest, graph, or policy schema error. | `lexicon`, `arcana`, `pitlord` |
| `4` | `lock_conflict` | Repository or store lock currently held by another process. | `lexicon`, `arcana` |
| `5` | `external_error` | External adapter, compiler/runtime helper, Arcana subprocess, or embedding endpoint failure. | `lexicon`, `arcana`, `pitlord` |
| `6` | `timeout` | Operation exceeded its configured timeout budget. | `lexicon`, `arcana`, `pitlord` |
| `7` | `io_error` | Filesystem or I/O failure (e.g. permission denied, path not found). | `lexicon`, `arcana`, `pitlord` |

## Machine-readable error envelope (`warlock.diagnostic.v1`)

Human-readable stderr output remains the default when JSON output is not requested.

Machine-readable JSON diagnostics are emitted to `stderr` (one JSON object per line) whenever either:

- the invocation passes `--json`, `-json`, `--format json`, or `--format=json`; or
- the environment variable `WARLOCK_DIAGNOSTIC_FORMAT=json` is set.

### Schema

```json
{
  "schema": "warlock.diagnostic.v1",
  "tool": "lexicon",
  "command": "export",
  "code": "LEXICON_USAGE_ERROR",
  "exit_class": "usage_error",
  "exit_code": 2,
  "message": "export requires --output"
}
```

### Fields

- `schema`: always `"warlock.diagnostic.v1"`.
- `tool`: `"lexicon"`, `"arcana"`, or `"pitlord"`.
- `command`: subcommand name when present (omitted if no command was supplied).
- `code`: stable `<TOOL>_<EXIT_CLASS>` uppercase identifier (e.g. `LEXICON_STATE_ERROR`, `ARCANA_LOCK_CONFLICT`, `PITLORD_TIMEOUT`).
- `exit_class`: lowercase class name from the table above.
- `exit_code`: integer process exit code matching `exit_class`.
- `message`: human-readable diagnostic detail.

## Protocol boundary note

`arcana protocol` continues to speak `arcana.query.v1` on `stdin`/`stdout`. `warlock.diagnostic.v1` applies only to CLI-level failure output on `stderr` and process exit codes.
