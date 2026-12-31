# Lexicon dependency semantics

Parent index: [Lexicon Documentation](README.md)

## Purpose

This document defines Lexicon's normalized `depends-on` semantics and the evidence accepted from each language adapter and manifest format.

## Overview

Adapters emit conservative static dependency facts from source and declarative manifests. Dynamic construction, unresolved aliases, and runtime-only behavior remain unproven rather than being guessed.

All adapters emit dependency targets as facts-v1 `module` nodes. Synthetic targets use the canonical identity:

```text
dependency:<ecosystem>:<normalized-target>
```

Their paths are deterministic `@dependencies/<ecosystem>/...` paths unless the target is a repository-local path. Manifest or module nodes emit `depends-on` edges. Existing `imports` edges remain unchanged; a local `depends-on` edge is added only when the local target resolves uniquely to a scanned module/file.

Dependency edge attributes are deterministic and always use these scalar fields:

- `category`: `runtime`, `development`, `test`, `build`, `peer`, `optional`, `plugin`, `autoload`, or `local`;
- `constraint`: the literal declared version/range, or an empty string;
- `source`: the normalized manifest section or literal loader/source text;
- `optional`, `dev`, `build`, `peer`, and `path`: boolean classification flags.

The parsers read manifest text or JSON/TOML data only. They never execute manifests, resolve packages by installing them, or evaluate dynamic expressions. Adapters generally omit non-literal and URL/VCS entries unless their rules below specify an edge or unresolved evidence. Blood records static `.Git` dependencies as external edges and preserves computed forms as unresolved evidence. Ordering follows facts-v1 node/edge ordering and all repeated runs are byte-identical.

## Adapter coverage

- C/C++: quoted and system include directives, with repository-local headers resolved conservatively by relative path, exact path, or unique basename. Compiler package and linker dependencies are not inferred.
- Go: `go.mod` `require` entries, including blocks, `replace` entries, and repository-local Go imports.
- Python: literal `[project].dependencies`, `[project.optional-dependencies]`, `requirements*.txt` fallback, editable local requirements, and repository-local Python imports.
- Ruby: literal `Gemfile` `gem` calls (single- or double-quoted), `group :development|:test|:build|:optional|:peer` scoping, literal gemspec `add_(development_|runtime_)?dependency` calls, `require_relative`, and `load`/`require` remain conservative for non-local targets. `#` comments are stripped before classification.
- TypeScript/JavaScript/Svelte: `package.json` runtime/dev/peer/optional sections, `file:`/`link:` paths, relative imports, and unique `tsconfig`/`jsconfig` path-mapped imports.
- GDScript/Godot: enabled editor plugins, autoload entries, explicit `res://` resource/script paths in `project.godot`, and literal local `preload`/`load` references.
- Blood reads strings and structured `Dep { name, source }` records from `deps` and `test_deps` in `package.blood` without executing the manifest. Bare names select a unique workspace package. An absent name creates an external module. Multiple matches produce `ambiguous-target`. `.Path { path }` selects a scanned package by package-relative path. `.Blood` and `.Git` always target external `dependency:blood:<name>` modules. The parser decodes literal escapes before path lookup. Dynamic entries, repeated source fields, unsupported escapes and unknown sources produce unresolved `depends-on` evidence with reason `unsupported-form`. A valid relative path without a scanned package produces `missing-target`.
- Rust: Cargo normal/development/build/target/path dependencies through Cargo metadata, plus resolved local Rust module imports. Local path dependencies target only the dependency package's importable library/proc-macro targets; bin, test, bench, and example targets stay indexed but are not dependency endpoints. Same-named targets within one Cargo package keep separate crate identities bound to their own source roots; packages with the same package and target names in one scan share a crate identity. Local module imports keep declaration evidence in `imports` and emit file-level `depends-on` edges from the importing file to the resolved implementation file, including grouped, direct, aliased, inline, and `#[path]` modules; declaration nodes retain their declaring paths and identities.
- Kotlin: literal `pom.xml` `<dependencies>` entries and Gradle Kotlin/Groovy dependency declarations. Maven `dependencyManagement`, `profiles`, `plugin`, and `parent` sections are excluded, and XML comments and CDATA sections are treated as non-markup content — a dependency declared inside them is not indexed.

Unsupported forms include dynamic manifest construction, dependency execution, unresolved package-manager aliases, non-literal Ruby dependency calls, computed Godot paths, and unresolved Rust/Cargo metadata entries. These are not treated as proven dependency edges.

## Code map

| Language or boundary | Primary implementation | Related tests |
| --- | --- | --- |
| Go dependencies | Rust `src/adapters/go/dependencies.rs`; typed package loading in `adapters/go-semantic/` | Native Go adapter dependency/oracle tests |
| GDScript dependencies | `src/adapters/gdscript/dependencies.rs`, `project_config.rs` | `tests/gdscript_adapter.rs` |
| Java dependencies | `src/adapters/java/dependencies.rs` | `tests/java_adapter.rs` |
| Kotlin dependencies | `src/adapters/kotlin/dependencies.rs` | `tests/kotlin_adapter.rs` |
| Python dependencies | `src/adapters/python/` (oracle: `adapters/python/lexicon_python/dependencies.py`) | `tests/python_adapter.rs` |
| Blood dependencies | `src/adapters/blood/discovery.rs`, `manifest.rs` | `tests/blood_adapter.rs` |
| Ruby dependencies | `src/adapters/ruby/` (oracle: `adapters/ruby/dependencies.rb`) | `tests/ruby_adapter.rs` |
| Rust dependencies | `src/adapters/rust/discovery.rs`, `imports.rs`, `paths.rs` | `tests/rust_adapter.rs` |
| JavaScript/TypeScript/Svelte dependencies | `adapters/typescript/src/dependencies.ts`, `ast-imports.ts`, `svelte.ts` | TypeScript adapter tests |
| Incremental dependency use | `arcana/index/src/storage/dependency*.rs`, `arcana/index/src/scan/planner*.rs`, `arcana/index/src/scope.rs` | `arcana/index/tests/dependency_*.rs`, `arcana/index/tests/scan_planning.rs`, `arcana/tests/managed_scope_execution.rs` |

Dependency emitters describe evidence available to Lexicon's incremental planner. They do not claim runtime-complete dynamic dependency recovery.

## Related docs

- [Lexicon architecture](ARCHITECTURE.md)
- [Semantic acceptance gates](SEMANTIC_ACCEPTANCE.md)
- [Adapter documentation](../adapters/README.md)
- [Current status](STATUS.md)

## Notes

Dependency facts support retrieval and incremental planning but do not claim runtime-complete dependency recovery.
