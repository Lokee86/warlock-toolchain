# Lexicon development and verification

Parent index: [Lexicon documentation](README.md)

## Purpose

Build and verify the language library and its helper integrations.

## Overview

Use the workspace Rust toolchain and a local checkout. Go typed analysis needs a Go toolchain. TypeScript and C# helpers require the runtimes listed in their adapter documentation. The shared workflow builds the release bundle. [Release prerequisites](../../docs/development/release-workflow.md)

## Focused Rust verification

When adapter changes affect CLI flags, keep [Arcana command help](../../arcana/src/commands/help.rs) synchronized. The Arcana command tests check that help cannot register a consumer and that literal arguments such as `--arg --help` reach the consumer unchanged.

```sh
cargo test --locked -p lexicon
cargo test --locked -p lexicon --test ruby_adapter
cargo test --locked -p arcana-index
```

Run the owning test target when changing language behavior. Keep adapter fixtures free of managed state. Use the index tests for storage and deterministic incremental scope and `arcana/tests/managed_*.rs` for publication behavior.

## Repository smokes

```sh
python scripts/workflow.py build --jobs 4
python arcana/tools/smoke_app.py
python arcana/tools/smoke_operations.py
```

The scripts expect the shared `build/` directory by default. Pass `--distribution PATH` for another extracted bundle.

## Incremental interstack refresh

Interstack invalidation and proof handling belong to `arcana-index`. Run `cargo test --locked -p arcana --test managed_interstack_delta_oracle` for a comparison with clean analysis.

## Documentation checks

```sh
python scripts/check_docs.py
python .standards/docs_policy/check.py --repo . --config docs-standard.lexicon.json
```

Use the [repository self-review](../../docs/development/warlock-self-review.md) before submitting changes.

## Code map

`lexicon/tests/` contains language fixtures and regression assertions. `arcana/tools/` contains the repository smokes. `scripts/workflow.py` builds and verifies release bundles.

## Related docs

- [Adapter authoring guide](ADAPTER_AUTHORING.md)
- [Semantic acceptance](SEMANTIC_ACCEPTANCE.md)
- [Release packaging](RELEASE_PACKAGING.md)

## Notes

Corpus runs and historical migration fixtures remain under [evaluation](../evaluation/README.md).
