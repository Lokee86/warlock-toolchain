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

The [C# adapter](../../lexicon/adapters/csharp/README.md#project-loading) excludes Warlock state and installed bundles during discovery. Packaged MSBuild analysis needs the Roslyn `BuildHost-*` directories beside the executable. CI runs the packaged adapter on restored projects and checks cross-project references.

The library preserves unresolved evidence and possible edges. Rust path dependencies target importable library targets. Rust call analysis can emit possible calls from callers to known-method callback targets. Kotlin Maven dependency scanning skips declarations within XML comments and CDATA. Ruby accepts single- and double-quoted `gem` calls in a `Gemfile`, ignores comment lines, and classifies gems in `group :test` as test dependencies. The [Rust adapter](../../lexicon/adapters/rust/README.md) and [dependency semantics](../../lexicon/docs/DEPENDENCY_SEMANTICS.md) describe supported evidence.

The [Python adapter](../../lexicon/src/adapters/python/scope.rs) uses RustPython to identify import statements, including multiline and relative imports. It follows local imports and package initializers and keeps competing module suffixes available to the resolver. A partial scan must preserve an ambiguous import when neither candidate has priority.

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
