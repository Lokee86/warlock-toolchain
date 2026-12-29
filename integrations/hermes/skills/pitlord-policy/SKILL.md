---
name: pitlord-policy
description: Create, validate, and test Pitlord policies and reviewed baselines.
---

# Pitlord Policy

Call `warlock_status` first. Use the workflows below with toolset `0.3.0` or a live catalog containing the named tools. For other versions, follow `warlock_help` with topic `tools` and the connected server's schemas.

Read `warlock_pitlord_schema` before drafting areas, ownership, dependency, cycle, path, or content rules. Validate the candidate and check representative snapshots. Use area analysis to decide scope.

Preview a baseline with `warlock_pitlord_baseline` and review what it would suppress. Use `warlock_pitlord_save` for the reviewed candidate and destination after approval. For a replacement, include the observed SHA-256 of the current document.
