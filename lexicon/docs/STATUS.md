# Lexicon current status

Parent index: [Lexicon documentation](README.md)

## Purpose

Record the implemented library surface and its limits.

## Overview

Lexicon ships language routing, artifact inspection, native analysis and explicit helper protocols. [Supported adapters](../README.md#supported-adapters)

Rust, Python, Go, Blood, Java, Kotlin, Ruby, GDScript, LotusScript, C and C++ have native adapter entry points. Rust and Go can call compiler tooling. JavaScript, TypeScript and Svelte share the TypeScript frontend. C# uses Roslyn. Generic analysis reports conservative structure for registered fallback languages. The [Blood adapter](../adapters/blood/README.md) preserves explicit `workspace.blood` member package boundaries, including members without local `package.blood` manifests, at repository root and nested workspace paths. It keeps local and external dependency origins distinct for string and structured `Dep` entries and preserves unsupported forms as unresolved evidence. Each adapter documents the dependency and semantic evidence it can produce. [Adapter index](../adapters/README.md)

Arcana owns managed analysis, persistence, readers, publication and consumers. Use Arcana's diagnostics for installed helper and repository state. [Arcana status](../../arcana/docs/STATUS.md)

## Related docs

- [Architecture](ARCHITECTURE.md)
- [Semantic acceptance requirements](SEMANTIC_ACCEPTANCE.md)
- [Go validation evidence](GO_ADAPTER_VALIDATION.md)
- [Semantic corpus validation](SEMANTIC_CORPUS_VALIDATION.md)

## Notes

Coverage varies by language and analysis setup. Dynamic behavior can remain unresolved. Dated measurements record known inputs and tool versions.

- On Windows, the C# adapter places child processes in a kill-on-close job object so failed MSBuild named-pipe launches terminate stranded Roslyn `BuildHost` workers on exit.
- Rust local module `depends-on` edges connect the importing file to the implementation file that owns the target module; importing an inline module declared in the same file emits no file self-dependency.
- Go semantic helper `0.17.3` applies Go's `Test` naming rule in `*_test.go` files so lowercase helpers such as `Testhelper` remain functions.
