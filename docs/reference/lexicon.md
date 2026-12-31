# Lexicon library reference

Parent index: [Reference](INDEX.md)

## Purpose

Describe language evidence and the Lexicon APIs available to Rust callers.

## Overview

Lexicon supplies language routing, optional compiler frontends, facts-v1 and artifact inspection. Arcana owns the repository lifecycle and query surface. [Arcana reference](arcana.md)

```rust
use lexicon::{AdapterHost, AdapterRequest};

let candidates = lexicon::languages::for_path("src/main.rs");
let host = AdapterHost::new("/trusted/bundle/adapters");
let analysis = host.analyze(&AdapterRequest {
    language: "rust".into(),
    repository: "/path/to/checkout".into(),
    ..Default::default()
})?;
```

`for_path` can return several candidates and needs no checkout or runtime. The request names the selected language. The host checks the fact schema and adapter contract. Adapters may access source and project files and invoke an installed compiler or helper. Run managed analysis through Arcana when you need reproducible capture and publication.

## Frontend evidence

The [C# adapter](../../lexicon/adapters/csharp/README.md#project-loading) excludes Warlock state and installed bundles during discovery. Packaged MSBuild analysis needs the Roslyn `BuildHost-*` directories beside the executable. CI runs the packaged adapter on restored projects and checks cross-project references. On Windows, a denied Roslyn host pipe fails explicit MSBuild mode promptly without leaving a worker behind, and automatic mode keeps the MSBuild fallback diagnostic.

The [Blood adapter](../../lexicon/adapters/blood/README.md) preserves explicit `workspace.blood` member package boundaries, including members without local `package.blood` manifests, at repository root and nested workspace paths. It reads literal and structured `Dep` entries. A `.Path` source selects a package by relative path. Explicit `.Blood` and `.Git` sources stay external even when a workspace package shares the name.

The library preserves unresolved evidence and possible edges. Rust path dependencies target importable library targets. Same-named Cargo targets within one package retain distinct crate identities bound to their own source roots; packages with the same package and target names in one scan share a crate identity. Local module dependencies connect implementation files while preserving declaration evidence, and Rust call analysis can emit possible calls from callers to known-method callback targets. Kotlin Maven dependency scanning skips declarations within XML comments and CDATA. Ruby accepts single- and double-quoted `gem` calls in a `Gemfile`, ignores comment lines, and classifies gems in `group :test` as test dependencies. The [Rust adapter](../../lexicon/adapters/rust/README.md) and [dependency semantics](../../lexicon/docs/DEPENDENCY_SEMANTICS.md) describe supported evidence. The standalone Rust adapter (`lexicon/adapters/rust`) disables default Cargo features on `proc-macro2`, `quote`, and `syn`; `proc-macro2` keeps `span-locations` and `syn` keeps `full`, `parsing`, `printing`, `visit`, and `clone-impls` for source parsing.

The [Python adapter](../../lexicon/src/adapters/python/scope.rs) uses RustPython to identify import statements, including multiline and relative imports. It follows local imports and package initializers and keeps competing module suffixes available to the resolver. A partial scan must preserve an ambiguous import when neither candidate has priority.

During a single-file incremental scan, [Arcana](../../arcana/index/src/scan/python_reuse.rs) can reuse the built-in Python adapter's prior records for an append. The old bytes must match the authenticated source digest, the new bytes must match the scan, and both inputs must parse to identical syntax trees including ranges. Directory facts and generated-source status must still agree. Reuse updates the file content identity and topology signature. Other edits and custom adapters take the ordinary analysis path.

## Code map

| Surface | Source |
| --- | --- |
| Public library API | [`lexicon/src/lib.rs`](../../lexicon/src/lib.rs) |
| Request and host | [`lexicon/src/adapters/model.rs`](../../lexicon/src/adapters/model.rs), [`lexicon/src/adapters/host.rs`](../../lexicon/src/adapters/host.rs) |
| Routed language and artifact metadata | [`lexicon/src/languages.rs`](../../lexicon/src/languages.rs), [`lexicon/src/inspect.rs`](../../lexicon/src/inspect.rs) |
| Fact types and identities | [`lexicon/src/facts/`](../../lexicon/src/facts/), [`lexicon/src/identity.rs`](../../lexicon/src/identity.rs) |

## Related docs

- [Lexicon documentation](../../lexicon/docs/README.md)
- [Adapter authoring](../../lexicon/docs/ADAPTER_AUTHORING.md)
- [Fact contracts](../../lexicon/spec/README.md)
- [Arcana operator guide](../../arcana/docs/HOWTO.md)

## Notes

Use a matching bundle for external helper frontends. Use the [adapter index](../../lexicon/adapters/README.md) for runtime requirements and language-specific limits.
