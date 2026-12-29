# Lexicon in the Warlock bundle

Parent index: [Lexicon documentation](README.md)

## Purpose

Describe where the library and helper runtimes ship.

## Overview

The shared release workflow builds the Arcana executable with Lexicon linked as a Rust library. The shipped `adapters/` directory contains the private Go helper, the TypeScript runtime and C# runtime assets. Keep the Roslyn `BuildHost-*` directories beside the C# executable. CI checks MSBuild project loading and reference resolution with the packaged helper. Install the matching bundle to preserve helper protocol versions. [Release workflow](../../docs/development/release-workflow.md)

Run `python scripts/workflow.py build --jobs 4` for a local bundle and pass any extracted distribution to `python arcana/tools/smoke_operations.py --distribution PATH`.

## Code map

`scripts/workflow.py` builds the bundle and selects helper runtime inputs. `arcana/tools/smoke_operations.py` exercises an extracted bundle against a temporary repository.

## Related docs

- [Adapter runtime requirements](../adapters/README.md)
- [Development verification](DEVELOPMENT.md)

## Notes

Typed Go analysis also needs a usable local Go toolchain.
