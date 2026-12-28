# Arcana operator how-to

Parent index: [Arcana Documentation](README.md)

## Purpose

Initialize a checkout, refresh the index and graph together, then issue read-only queries against a known generation.

## Overview

Use matching binaries and adapter helpers. Stop any previous watch process before switching versions. Leave legacy generated files where they are. The new store starts empty.

## 1. Initialize and inspect

```sh
arcana init --repo . --json
arcana status --repo . --json
arcana doctor --repo .
```

`init` writes configuration and publishes the first complete generation. With custom helper locations, pass `--adapters DIRECTORY` to `init`. To limit analysis, pass `--languages rust,python`. Check the reported detected and enabled languages separately.

The default store is `.warlock/arcana/v2`. To place it outside the checkout, supply `--state BASE` before or after the command. Arcana adds `v2`. Explicit selection takes precedence over `ARCANA_STATE_DIR` and the checkout default. Relative paths resolve from the working directory. Use the same base on later commands. A configured store belongs to one checkout.

## 2. Query the published pair

```sh
arcana find --repo . --no-refresh main
arcana query --repo . --name main --reverse
arcana impact --repo . --name main --max-depth 3 --limit 30 --json
```

Substitute a name present in the checkout. `find` uses the fact index. `query` and `impact` use the effective graph, including overlays. `--no-refresh` keeps a direct lookup on existing state. Graph reads and status never refresh the repository.

In `status --json`, `snapshot_id` denotes the semantic snapshot and `generation` denotes the physical publication. `snapshot` is the graph directory. A numeric node ID is meaningful only for that generation. For a saved ID, use `arcana impact --repo . --generation G --node ID`, substituting both values from the same graph.

## 3. Use the protocol

Run `arcana protocol --repo .` and send one JSON object per line. The session holds one reader lease. Start another session to see a new publication.

```jsonl
{"id":"cap","op":"capabilities"}
{"id":"find","op":"search_nodes","query":"Gateway","limit":20}
{"id":"resolve","op":"resolve_symbol","name":"Gateway","limit":20}
{"id":"calls","op":"neighbors","node_id":42,"direction":"outgoing","relation":"calls","limit":100}
{"id":"impact","op":"impact","node_id":42,"max_depth":8,"limit":500}
{"id":"arch","op":"architecture_summary","path_prefix":"src","min_community_size":3,"limit":100}
```

Replace `42` with a node returned in this session. For an earlier retained publication use `--generation G`. For a standalone repository artifact use `--snapshot DIRECTORY` instead of checkout selectors. Raw `query --graph FILE --catalogue FILE` inspects only the supplied packed graph and catalogue, excluding overlays.

## 4. Refresh after edits

```sh
arcana scan --repo . --json
arcana watch --repo .
```

A watch event uses the same writer as scan. Choose one refresh source at a time. The result reports `existing`, `overlay` or `rebuild`. An unsupported change such as a different owned node set can cause one clean rebuild. Use `--fail-on-warnings` to reject compatibility warnings, even on reuse. Use `arcana rebuild --repo .` to force a clean graph.

## 5. Optional semantic vectors

With a configured embedding endpoint, run `arcana vectorize --repo .` and `arcana semantic-query --repo . --query "repository initialization"`. A new generation requires its own matching vector index. The [vector guide](vector-index.md) explains model identity, storage and cache reuse.

## Troubleshooting

| Symptom | Action |
| --- | --- |
| Missing state | Check `--repo` and `--state`, then initialize the intended checkout. |
| Stale inputs | Run one scan. Use `doctor` to identify unavailable helpers. |
| Scan failed before publication | The previous complete pair remains readable. Resolve the reported error and retry. |
| Interrupted publication | The next writer checks the journal against `CURRENT`. If the identities disagree, preserve the store for diagnosis and initialize a fresh external base. |
| Post-publication consumer failure | Inspect the reported generation. Retry the consumer against that publication. |
| Reclamation blocked | Close active readers or wait for consumers, then preview `arcana gc --repo . --dry-run` again. |

## Related docs

- [Commands and diagnostics](APPLICATION.md)
- [Publication lifecycle](ARCHITECTURE.md)
- [Language and fact contract](LEXICON_CONTRACT.md)

## Notes

A failure after publication can leave the new generation selected. Use the reported generation to retry a failed consumer. An unchanged scan skips delivery.
