# Arcana reference

Parent index: [Reference](INDEX.md)

## Purpose

Arcana analyzes a repository and publishes its index and graph together. Lexicon supplies language adapters and semantic facts. Arcana owns repository state, publication, and queries. See the [operator how-to](../../arcana/docs/HOWTO.md) and [application reference](../../arcana/docs/APPLICATION.md) for full command and state semantics.

## Overview

Run the managed commands in a trusted checkout. Direct symbol lookup, multi-hop graph traversal and downstream checks share a publication. Choose a standalone graph explicitly for imported facts.

## Normal operator path

```text
arcana init --repo /path/to/repository
arcana scan --repo /path/to/repository
arcana status --repo /path/to/repository
arcana doctor --repo /path/to/repository
```

`init` configures and publishes; `scan` refreshes incrementally; `rebuild` forces a clean projection. `watch` invokes the same writer on changes. Commands `find`, `show`, `refs`, `calls`, and `grep` query indexed evidence. `query`, `impact`, and `protocol` query the graph. Run `arcana` for the command list.

Each successful publication identifies a semantic snapshot and a physical generation. The default state base is `.warlock/arcana`; Arcana stores managed state under its `v2` directory. `--state` or `ARCANA_STATE_DIR` selects another base. Keep generated state out of version control. Readers pin a generation for the duration of an operation. A failed publication leaves the previously selected generation available.

Arcana enables only the `process-wrap` features it uses (`std`, `job-object`, `kill-on-drop`, and `process-group`) so managed child processes keep job-object cleanup and process-group termination without optional terminal/session features.

An unchanged scan reuses the verified generation. If a replacement delta changes the owned node set, including file scope nodes without an owner path, Arcana reports `changed-node-set` and builds a complete graph. Input corruption and I/O errors remain failures.

## Query protocol

The machine boundary is `arcana.query.v1`. Start a session against a verified graph snapshot:

```text
arcana protocol --snapshot <graph-directory>
```

Send one JSON object per line, beginning with `{"id":"cap","op":"capabilities"}`. Operations include `search_nodes`, `resolve_symbol`, `resolve_file`, `neighbors`, `paths`, `reachability`, `impact`, `stats`, and `diff`. Protocol queries include overlays. Direct `arcana query` against an explicitly supplied packed graph and catalogue sees only the packed base.

## Optional semantic vectors

`arcana vectorize` builds an optional generation-specific embedding index. `arcana semantic-query --query "profile persistence"` searches it. Semantic matches are entry points; graph relationships remain deterministic.

## Code map

[Arcana architecture](../../arcana/docs/ARCHITECTURE.md) describes the facade, index engine, graph engine, ownership and verification. [Lexicon contract](../../arcana/docs/LEXICON_CONTRACT.md) describes the adapter boundary. For diagnostics, run `arcana status` and `arcana doctor`; use `arcana rebuild` when a clean publication is needed.

## Related docs

- [State and upgrades](state-and-migration.md)
- [Language adapters](lexicon.md)
- [Managed publication and reader pins](../architecture/analysis-stack.md)
- [Arcana operations](../../arcana/docs/HOWTO.md)

## Notes

An ordinary read of a pinned generation cannot publish edits. Use `arcana scan` after changing sources and resolve symbols again on the new generation.
