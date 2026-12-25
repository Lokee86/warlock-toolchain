# tree-sitter-blood (vendored)

Tree-sitter grammar for the [Blood](https://github.com/anomalyco/tree-sitter-blood)
language, vendored for the Lexicon `blood` language adapter.

## Provenance

- Upstream: <https://github.com/anomalyco/tree-sitter-blood>
- Branch: `main`
- Pinned revision: `53868306130cb4039580b2d12bf9d57684f93ab8`
  (see `UPSTREAM_REV`; "Sync tree-sitter grammar for v0.1.0 and add MIT LICENSE")
- License: MIT (`LICENSE`, copyright upstream authors)
- Generated parser ABI: 15 (requires `tree-sitter` runtime >= 0.25)

## Layout

- `src/parser.c`, `src/scanner.c`, `src/tree_sitter/` — generated parser and
  external scanner copied verbatim from upstream `src/`.
- `grammar.js`, `node-types.json` — upstream grammar definition and node-type
  metadata, kept for reference and for `NODE_TYPES`.
- `src/lib.rs`, `build.rs`, `Cargo.toml` — Lexicon-maintained Rust binding and
  build glue (Apache-2.0, like the rest of this repository).

## Updating

1. Check out the new upstream revision and copy `src/parser.c`, `src/scanner.c`,
   `src/tree_sitter/*`, `grammar.js`, `src/node-types.json`, and `LICENSE`.
2. Update `UPSTREAM_REV` and this README with the new pinned commit SHA.
3. Verify the ABI version in `parser.c` (`LANGUAGE_VERSION`) remains compatible
   with the `tree-sitter` runtime version used by `lexicon`.
