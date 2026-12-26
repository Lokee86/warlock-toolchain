# Third-Party Notices

Grimoire release bundles include the Lodestone native library from the separately maintained `Lokee86/lodestone` repository.

Lodestone is distributed under the Apache License 2.0. Release archives containing the Lodestone native library include the complete license text at `licenses/lodestone-Apache-2.0.txt`.

Other Go, Rust, Python, JavaScript, TypeScript, Java, Kotlin, C#, and system dependencies remain governed by their own license terms. Package-manager metadata and dependency distributions retain their applicable notices and license files.

Lexicon vendors the `tree-sitter-blood` grammar (generated C parser and scanner)
from `anomalyco/tree-sitter-blood`, pinned at commit
`53868306130cb4039580b2d12bf9d57684f93ab8` (see `lexicon/tree-sitter-blood/UPSTREAM_REV`).
It is distributed under the MIT License; the complete license text is retained at
`lexicon/tree-sitter-blood/LICENSE`.

The optional native GUI embeds [Cinzel](https://github.com/NDISCOVER/Cinzel),
copyright 2020 The Cinzel Project Authors. It is distributed under the
[SIL Open Font License 1.1](warlock-ui/assets/Cinzel-OFL.txt). Include that
notice and license when redistributing the GUI.
