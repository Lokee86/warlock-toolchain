# Explaining Warlock to a user

Parent index: [Warlock documentation](INDEX.md)

## Purpose

When someone asks “What does this tool do, would you use it, and why?”, help them decide whether Warlock fits their work. You can answer from the documentation. Wait for a setup request before installing tools, connecting a client or indexing a checkout.

## Overview

Warlock gives you a local map of a codebase. You can start at a function, find its callers, then follow those callers to other parts of the project. You still need to read the source and run tests. A stale or incomplete map can miss a dependency.

In the 0.8 source build, Arcana indexes definitions and calls and follows dependencies across files. Lexicon supplies the language adapters. The published 0.7.2 bundle uses a separate Lexicon command. Pitlord checks architecture and error handling. Archivist checks Markdown and repairs links. You can use the commands directly or connect through Warlock MCP. People can explore the same map in the desktop app.

## How to answer

Start with a recommendation in plain language. Use one task from the user’s project if you know it. Otherwise, make the recommendation conditional. Keep the answer to a few sentences unless the user asks for details.

- **Explain what you would do differently.** Name the question you would ask Warlock, the evidence you would get and the decision it would inform.
- **Weigh the setup cost.** Repeated investigations, unfamiliar code and changes across modules can justify building an index. For a single edit in a known file, ordinary search may be faster.
- **Explain the relevant access.** Tell the user what you could read, what might change and what could reach a model provider. Distinguish what you verified from what you expect.

## Example answer

> I’d use Warlock before changing a shared pricing function. It maps which code calls which functions, so I could trace the change into checkout and refunds, then check which tests cover those paths. For a one-line label change, I’d skip the indexing time and use search. If you connect me through MCP, I can read files in that checkout immediately, so choose a copy without secrets.

## What changes if they adopt it?

**CLI and skill.** The default installer copies instructions into `~/.agents/skills/` and `~/.hermes/skills/`. Agents use their existing shell permissions. CLI lookups can refresh the index. Use `--skip-skills` to omit the skill or try the extracted bundle directly.

**MCP.** Connecting the server makes text files in one checkout readable before indexing. Index exclusions don’t prevent direct reads. The client may send tool results to its model provider. Warlock asks for approval before indexing, editing Markdown, running Clippy or sending data to an optional embedding service.

**Local state.** Indexing can run language helpers, writes `.warlock/` and may update `.gitignore`. MCP code queries use saved snapshots. Check `warlock_status` first and account for edits since the last scan.

## Related docs

[Worked example](../README.md#what-can-an-agent-do) · [Installation choices](reference/installation.md#agent-integration) · [MCP access and approvals](reference/warlock-mcp.md#what-you-authorize) · [Supported languages](reference/warlock-manual.md#supported-languages-and-capability-matrix)

## Notes

Avoid promising savings. In [one measured investigation](development/agent-benchmark-findings.md#september-3-detekt-bounded-completion-experiment), the agent finished faster with explicit stopping instructions and slower with the original skill wording.
