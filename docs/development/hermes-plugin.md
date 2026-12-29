# Hermes Warlock Plugin

Parent index: [Development](INDEX.md)

## Purpose

Package the Warlock operations and workflow skills for stock Hermes and pin the source for community catalogue review.

## Overview

The [portable plugin](../../integrations/hermes/plugin.json) registers five skills and a stdio MCP connection. Its dependency-free launcher passes the active profile's checkout, data directory, and optional preset and embedding settings to the official server pinned in [launch.py](../../integrations/hermes/launch.py). It checks the bundle marker and the executable version before starting the server. The [package manual](../../integrations/hermes/README.md) covers installation and workflow examples.

Source toolset `0.3.0` has 66 operations. Arcana owns 43 for indexing, lookup, consumer management and graph queries. Pitlord has 12 and Archivist nine. Status and help complete the catalog. Arcana publishes one generation for index and graph.

Check `warlock_status` and `warlock_help` against the connected server. The release pin and source catalog can differ even when their totals match. The server owns schemas, snapshot checks, execution and form approval. `warlock_help` serves the manual, exact tool schemas and skill guides.

## Catalogue submission

After the release sync PR merges, the [Hermes workflow](../../.github/workflows/hermes-plugin.yml) tests the merged source on all four platforms and attaches `warlock.yaml` as the `hermes-catalog-entry` artifact. The catalogue job runs only on Warlock's `main` branch. Run the workflow manually on `main` to retry it.

For automated submission, configure `HERMES_CATALOG_TOKEN` as an Actions secret for the maintainer identity. It needs permission to push a new branch in the existing `Lokee86/hermes-agent` fork and to open a PR in `NousResearch/hermes-agent`. Warlock's built-in repository token cannot do this. Only the submission step receives the credential. Without it, download the artifact and submit the file manually.

The [submission script](../../scripts/submit_hermes_catalog.py) skips versions already listed or superseded and checks for an existing PR from `catalog/warlock-<plugin-version>`, including closed PRs. It never force-pushes. Inspect a conflicting branch or closed PR before retrying. A catalogue update reaches users after upstream review and merge. Keep the installed bundle matched to the currently installed launcher until then.

For a manual submission, publish the reviewed Warlock commit and generate an entry from its full SHA. The generator reads the plugin version and Warlock pin from that commit. Keep the user-facing disclosure in sync with the enabled operations.

```sh
python scripts/hermes_catalog_entry.py <full-published-warlock-commit-sha> > warlock.yaml
```

Put that file at `plugin-catalog/warlock.yaml` in a PR to `NousResearch/hermes-agent`. Use the package manual's state and approval disclosures and include validation results in the PR description. The entry uses community tier and points to `integrations/hermes`. [Hermes catalogue admission rules](https://hermesagent.com/docs/developer-guide/plugins/catalog-submission)

## Verification

Use the Hermes 1.0.0 interpreter with its MCP extra. Set `WARLOCK_TEST_BUNDLE` to the verified extracted archive from [the release pin](../../packaging/hermes/release.json) for the test host. Set `WARLOCK_TEST_HERMES=1` to include package discovery and form approval in a disposable Hermes profile.

```sh
hermes plugins validate integrations/hermes --install-deps
python -m unittest discover -s tests -p test_hermes_warlock.py -v
```

The released-bundle suite checks pin rejection, the catalog and five skills, approved and declined index writes, aligned snapshots, policy reports, artifact export, and Archivist search, moves and undo. Stock Hermes also verifies search results from the published server’s MCP text response. The CI matrix checks release hashes and runs the same suite on Windows and Linux x86-64, Apple Silicon, and Intel Mac.

To test the source catalog independently, set `WARLOCK_TEST_SOURCE_BUNDLE` to an absolute path to the local bundle built from this checkout and run the same unittest command. The suite stages a temporary launcher with a strict workspace version pin. It checks all names, the toolset version, sandbox denial, approval and one-generation lookup and graph queries. The release marker, published hashes and installed launcher remain unchanged.

## Code map

| Boundary | Implementation | Verification |
| --- | --- | --- |
| Portable MCP startup and version pin | [Launcher](../../integrations/hermes/launch.py), [MCP manifest](../../integrations/hermes/mcp.json) | [Released-bundle smoke suite](../../tests/test_hermes_warlock.py) |
| Catalogue source pin | [Entry generator](../../scripts/hermes_catalog_entry.py) | Hermes catalogue validator |
| Platform coverage | [Hermes plugin workflow](../../.github/workflows/hermes-plugin.yml) | [Release workflow](release-workflow.md) |

## Related docs

- [Package manual](../../integrations/hermes/README.md)
- [Warlock MCP reference](../reference/warlock-mcp.md)
- [Warlock tool manual](../../warlock-operations/MANUAL.md)

## Notes

Catalogue updates require a new PR with the reviewed source SHA. The [post-release sync](release-workflow.md#post-release-distribution-sync) updates the launcher, plugin version, tests and CI archive hashes together.
