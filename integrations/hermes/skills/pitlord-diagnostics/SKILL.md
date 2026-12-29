---
name: pitlord-diagnostics
description: Run Pitlord architecture and semantic diagnosis and explain existing policy findings.
---

# Pitlord Diagnostics

Call `warlock_status` first. Use the workflows below with toolset `0.3.0` or a live catalog containing the named tools. For other versions, follow `warlock_help` with topic `tools` and the connected server's schemas.

Inspect architecture communities with `warlock_pitlord_inspect` and scope `warlock_pitlord_scan` to the relevant path and analyzers. Architecture and semantic analyzers are the default. Clippy can execute project build scripts and needs approval.

Run `warlock_pitlord_check` with the project's existing rules and baseline. Use `warlock_pitlord_diff` to compare before and after. A gate failure is a valid report. Explain introduced, resolved, and persistent findings using their rule, path, and evidence. Request a report artifact for a large result.
