# Lexicon

Lexicon is Warlock's Rust library for language routing, semantic adapters and facts-v1. Arcana uses Lexicon for semantic evidence and publishes the repository index and graph together. [Arcana operator guide](../arcana/docs/HOWTO.md)

## Supported adapters

| Language surface | Implementation | Semantic frontend | Scope |
| --- | --- | --- | --- |
| Blood | Native Rust | Blood parser and semantic evidence | Workspaces, packages, capabilities, services, calls and dataflow |
| C / C++ | Native Rust | Official Tree-sitter C and C++ grammars | Mixed repositories, headers, declarations, includes, inheritance, calls, and conservative dataflow |
| Go | Native Rust + Go helper | Rust discovery/policy + `adapters/go-semantic/` (`go/parser`, `go/types`, packages, SSA, VTA) | Multi-module repositories, typed calls, interfaces, dataflow, dependencies |
| GDScript | Native Rust | Dedicated parser and bounded type-flow model | Godot projects, inheritance, callbacks, autoloads, local dispatch |
| Java | Native Rust | Dedicated pure-Rust lexer, parser, and semantic resolver | Packages, imports, inheritance/overrides, JLS overload resolution, `var`/field/static-import calls, zero JDK required |
| Kotlin | Native Rust | Dedicated structural and bounded semantic resolver | Packages, imports, inheritance/extensions, Gradle/Maven dependencies, runtime calls |
| LotusScript | Native Rust | Dedicated parser, ODP/DXL extractor, and import-scoped script-library resolver | Classes and `Type` members, visibility, inheritance, typed calls, conservative reads/writes, ODP agents, and unresolved runtime targets |
| Python | Native Rust | RustPython AST parser and semantic resolver | Imports, inheritance, protocols, higher-order flow, dataflow |
| Ruby | Native Rust | Tree-sitter Ruby parser and semantic resolver | Reopened types, mixins, blocks, Rails-aware bounded flow |
| Rust | Native Rust | Tree-sitter Rust and Cargo metadata | Workspaces, traits, implementations, callbacks, dependencies |
| JavaScript / TypeScript / Svelte | External TypeScript | TypeScript compiler API and offset-preserving Svelte frontend | Typed and untyped JS/TS, JSX, CommonJS, Svelte script blocks |
| C# | External C# | Roslyn compiler APIs with optional MSBuild project loading | Solutions, projects, types, overrides, calls, dataflow |
| Other curated source extensions | Native Rust | Conservative generic fallback | File/module facts, high-confidence declarations, static import evidence |

Adapter-specific behavior and limits are indexed in [adapters/README.md](adapters/README.md).

## Library use

Use `lexicon::languages::for_path` to identify candidate analysis languages. Use `AdapterHost` with an explicit `AdapterRequest` to analyze a checkout or `inspect_artifact` to inspect supplied content. Path routing requires no helper. Full analysis may require a compiler or packaged frontend. [Library reference](../docs/reference/lexicon.md)

## Development

```sh
cargo test --locked -p lexicon
```

Run the relevant frontend fixtures when changing helper behavior. Use the shared bundle for end-to-end repository verification. [Development and verification](docs/DEVELOPMENT.md)

## Documentation

[Lexicon documentation](docs/README.md) · [Adapter authoring](docs/ADAPTER_AUTHORING.md) · [Fact contracts](spec/README.md) · [Contributor workflow](CONTRIBUTING.md)

## License

[Apache License 2.0](LICENSE) · [Repository licensing](../LICENSING.md)
