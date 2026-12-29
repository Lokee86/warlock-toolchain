# Use Lexicon through Arcana

Parent index: [Lexicon documentation](README.md)

## Purpose

Find the repository commands that exercise Lexicon adapters.

## Overview

Install the shared Warlock bundle and run `arcana init --repo PATH` to build an index and graph. Use `arcana languages` for routing and capability information and `arcana doctor --repo PATH` for frontend diagnostics. [Arcana operator guide](../../arcana/docs/HOWTO.md)

Run `arcana scan --repo PATH` after editing source and `arcana export --repo PATH --output DIR` to export verified facts-v1 streams. [Arcana application commands](../../arcana/docs/APPLICATION.md)

## Related docs

- [Library API](../../docs/reference/lexicon.md)
- [Adapter troubleshooting](../adapters/README.md)
- [Bundle packaging](RELEASE_PACKAGING.md)

## Notes

Choose language filters and trusted helper overrides during Arcana initialization.
