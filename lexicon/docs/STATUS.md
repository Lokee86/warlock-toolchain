# Lexicon current status

Parent index: [Lexicon documentation](README.md)

## Purpose

Record the implemented library surface and its limits.

## Overview

Lexicon ships language routing, artifact inspection, native analysis and explicit helper protocols. [Supported adapters](../README.md#supported-adapters)

Rust, Python, Go, Blood, Java, Kotlin, Ruby, GDScript, LotusScript, C and C++ have native adapter entry points. Rust and Go can call compiler tooling. JavaScript, TypeScript and Svelte share the TypeScript frontend. C# uses Roslyn. Generic analysis reports conservative structure for registered fallback languages. The [Blood adapter](../adapters/blood/README.md) preserves explicit `workspace.blood` member package boundaries, including members without local `package.blood` manifests, at repository root and nested workspace paths. Each adapter documents the dependency and semantic evidence it can produce. [Adapter index](../adapters/README.md)

Arcana owns managed analysis, persistence, readers, publication and consumers. Use Arcana's diagnostics for installed helper and repository state. [Arcana status](../../arcana/docs/STATUS.md)

## Related docs

- [Architecture](ARCHITECTURE.md)
- [Semantic acceptance requirements](SEMANTIC_ACCEPTANCE.md)
- [Go validation evidence](GO_ADAPTER_VALIDATION.md)
- [Semantic corpus validation](SEMANTIC_CORPUS_VALIDATION.md)

## Notes

Coverage varies by language and analysis setup. Dynamic behavior can remain unresolved. Dated measurements record known inputs and tool versions.
