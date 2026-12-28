---
name: lexicon-arcana
description: Use Arcana and its Lexicon language adapters to find definitions, trace callers and assess impact in an authorized checkout.
---

# Arcana repository analysis

## Start from the selected checkout

Inspect `arcana status --repo . --json` or `warlock_status`. For a new store, initialize once with `arcana init --repo .` or approve `warlock_arcana_init`. A successful publication makes both the index and graph available. Check `arcana doctor --repo .` for adapter or configuration errors.

If the saved analysis is stale and you have approval to run helpers and registered consumers, use `arcana scan --repo .` or `warlock_arcana_scan`. A failed consumer can be retried against its generation. Never edit generated state. Rebuild only to request a clean analysis.

## Answer a specific question

```sh
arcana find dispatch --repo . --limit 10 --no-refresh
arcana show dispatch --repo . --no-refresh
arcana calls dispatch --repo . --no-refresh
arcana refs dispatch --repo . --no-refresh
arcana protocol --repo .
```

Use the first four commands for bounded index reads. Pass a retained semantic ID to `--snapshot` for historical facts. The protocol command reads one JSON request per line. Resolve names first. Graph node IDs are local to the selected generation. Re-resolve after publication. For MCP, supply `snapshot` with the returned generation when using graph node IDs.

Start from the narrowest useful operation. Common request shapes are:

```json
{"id":1,"op":"search_nodes","query":"text","limit":12}
{"id":2,"op":"resolve_symbol","name":"ExactName","limit":12}
{"id":3,"op":"resolve_file","path":"relative/path.ext","limit":20}
{"id":4,"op":"neighbors","node_id":123,"direction":"incoming","limit":20}
{"id":5,"op":"neighbors","node_id":123,"direction":"outgoing","limit":20}
{"id":6,"op":"impact","node_id":123,"max_depth":3,"limit":40}
{"id":7,"op":"paths","from_node_id":123,"to_node_id":456,"max_depth":5,"limit":20}
{"id":8,"op":"shortest_call_chain","from_node_id":123,"to_node_id":456,"max_depth":8}
{"id":9,"op":"architecture_summary","path_prefix":"src/","limit":20}
{"id":10,"op":"unresolved","path":"relative/path.ext","limit":20}
```

Use `capabilities` when integrating an unfamiliar Arcana binary. Use relationship filters only when the task requires them.

## Investigation discipline

Follow these rules:

1. Ask one concrete repository question at a time.
2. Use direct lookups for semantic facts and graph queries for paths and impact.
3. Prefer bounded graph queries over broad graph dumps.
4. Inspect the identified source directly before making material implementation claims.
5. Use Git/history only when the question is actually historical.
6. Stop structured exploration once the requested conclusion and smallest relevant boundary are supported.
7. Do not broaden into adjacent consequences, hardening ideas, or alternate paths unless an unresolved fact prevents answering the requested question.

There is no Grimoire discovery layer, MCP surface, stable-handle session, or hidden replacement wrapper in this workflow.
