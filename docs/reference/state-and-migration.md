# State Layout and Migration Policy

Parent index: [Reference](INDEX.md)

## Purpose

Define the default repository state layout under `.warlock/`, per-tool override mechanisms, OS hidden-directory behavior, and compatibility/migration guarantees across `lexicon`, `arcana`, and `pitlord`.

## Default repository state layout

All Warlock toolchain state defaults under a single hidden `.warlock/` directory at the repository root:

```text
<repo>/
  .warlock/
    lexicon/        # Lexicon immutable snapshots, CAS objects, topology index, source-state-v1, interstack proofs
    arcana/         # Arcana compiled graph snapshots, overlays, and optional vector state
```

### Hidden directory behavior

- **macOS and Linux:** `.warlock/` is dot-prefixed and hidden natively.
- **Windows:** when `lexicon` or `arcana` creates `.warlock/` for the first time, it marks `.warlock` with the Windows hidden attribute (`attrib +h`).

### Per-tool overrides (single-CLI installations)

Users installing or running a single tool independently can override its state directory:

| Tool | Override | Default (new repo) | Legacy fallback (existing repo) |
| --- | --- | --- | --- |
| `lexicon` | `LEXICON_STATE_DIR` | `<repo>/.warlock/lexicon` | `<repo>/.lexicon` |
| `arcana` | `--state <dir>` or `ARCANA_STATE_DIR` | `<repo>/.warlock/arcana` | `<repo>/.arcana` |
| `arcana` (Lexicon input) | `--lexicon <dir>` or `LEXICON_STATE_DIR` | `<repo>/.warlock/lexicon` | `<repo>/.lexicon` |
| `pitlord` | `--snapshot <dir>` or `ARCANA_STATE_DIR` | `<repo>/.warlock/arcana` | `<repo>/.arcana` |

Resolution order when no explicit flag or environment override is set:
1. `<repo>/.warlock/<tool>` if it exists;
2. Legacy `<repo>/.<tool>` if it already exists;
3. Otherwise `<repo>/.warlock/<tool>` (created on first write).

## Adapter discovery order (`lexicon`)

When locating external language adapters (`go-semantic`, Roslyn `csharp`, `typescript`), `lexicon` checks in order:
1. `--adapters <dir>` (if explicitly passed, missing dir fails closed)
2. `LEXICON_ADAPTERS` environment variable
3. Adjacent to the executable: `<exe_dir>/adapters`, `<exe_dir>/../adapters`, `<exe_dir>/../../lexicon/adapters`
4. Repository / working directory: `adapters/`, `lexicon/adapters/`
5. Platform user data directory: `%LOCALAPPDATA%\warlock\adapters` (Windows) or `$XDG_DATA_HOME/warlock/adapters` / `~/.local/share/warlock/adapters` (macOS/Linux)

Built-in Rust adapters (Python, Rust, Java, Kotlin, GDScript, Ruby, C/C++) operate without requiring an external adapter directory.

## Migration and compatibility rules

1. **Backward readability:**
   - Lexicon reads legacy JSON, binary v1, and binary v2 CAS fact objects transparently; new publications write binary v2.
   - Legacy `.lexicon/` and `.arcana/` repositories remain readable and scannable in place until manually moved or rebuilt under `.warlock/`.
   - Legacy topology indexes and older `interstack-proofs/` versions fail closed to a one-time verified refresh without corrupting `CURRENT`.
2. **Forward compatibility (fail closed):**
   - An older binary encountering an unknown newer schema version in `.warlock/lexicon/` or `.warlock/arcana/` must fail closed (`state_error`, exit code `3`) without modifying `CURRENT` or existing objects.
3. **Retired state:**
   - `.grimoire/` is strictly historical/migration-only; no active tool reads, writes, or invents state there.
   - Pre-`source-state-v1` `.lexicon/repo/` Git mirrors are no longer used by `lexicon scan`; safe to delete once a `source-state-v1` scan completes.
4. **Clean re-initialization:**
   - All generated state under `.warlock/` is disposable and reproducible from source via `lexicon init` / `lexicon rebuild` and `arcana sync`.
