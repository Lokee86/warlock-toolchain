# Lexicon Rust adapter

This directory contains a self-contained Rust CLI (with its own `[workspace]` table and `Cargo.lock`, intentionally isolated from the root Warlock Cargo workspace) that emits deterministic Lexicon facts v1 JSONL for Cargo repositories and workspaces.

## Usage

From this directory:

```text
cargo run -- --repo /path/to/repository --output /path/to/facts.jsonl
```

The adapter uses `cargo_metadata` for workspace and target discovery and `syn` for source parsing. `--repo` may point to a larger repository without a root `Cargo.toml`; the adapter discovers nested Cargo packages and workspaces while excluding generated, dependency, cache, worktree, and Warlock state directories.

The scanner excludes Git/worktree metadata, generated output, dependency trees, caches, and all Warlock tool-state directories.

## Analysis model

Adapter version 0.5.0 emits:

- repository, directory, file, crate/module, type, trait, function, method, import, and macro facts;
- inline and external module ownership;
- local imports, grouped imports, aliases, globs, and re-export bindings when their targets are statically unique;
- inherent and trait implementation relationships;
- `extends`-equivalent implementation ownership through `implements`, plus `overrides` from trait implementation methods to trait contract methods;
- free-function, associated-function, method, constructor-like, UFCS, and local macro call edges;
- receiver and return-value propagation through bindings, fields, parameters, and local expressions;
- callable propagation through function values, closures, callback parameters, tuples, and fields;
- definite `calls` edges and conservative `possible-calls` edges for generic or multi-target trait dispatch and for callables passed to known higher-order methods such as iterator and option/result combinators;
- explicit builtin, external, dynamic, missing, ambiguous, and unsupported classifications where a definite local target cannot be proven;
- semantic fact contract v1 error-handler facts plus conservative `outcome-obligations` derived from definite resolved calls to repository call targets whose declared return type is `Result`; bare discarded calls remain unconsumed while assigned, propagated, nested, or explicitly discarded results receive `outcome-action:consume`.

Canonical identities are based on Cargo package/target/module-qualified names and normalized repository-relative paths. Within one package, the library target (including `cdylib` and `staticlib` targets) keeps the base `package::target` identity; additional targets with the same name use a deterministic `@kind` suffix, so same-named library and binary targets bind to their own source roots. Packages with the same package and target names in one scan share a crate identity. Path dependency edges still resolve only to importable library and proc-macro targets. Absolute checkout paths are never used in node identities or emitted paths.

Trait declarations are contracts and are never emitted as runtime call targets. A single proven concrete implementation emits `calls`; multiple concrete implementations or unconstrained generic/trait-object candidates emit `possible-calls`. Inherited/default trait methods resolve only through indexed repository-local implementations.

Semantic propagation uses a bounded fixed-point pass over the parsed function set. Passes reuse parsed function bodies rather than cloning complete ASTs, and `ValueSet` propagation detects in-place growth without cloning the prior value. Name and re-export resolution likewise walks only relevant qualified-name prefixes. These are scalability invariants: changing them can multiply whole-repository Rust analysis cost without changing emitted semantics.

## Calls in macro arguments

This section covers the native adapter in `lexicon/src/adapters/rust/`, used by `arcana init --languages rust` and subsequent scans. The standalone `syn` adapter invoked by `cargo run` above records only the outer macro.

The native adapter reparses a macro's delimited argument list at its original source location. Short expressions such as `vec![f()]` and `assert_eq!(f(), 1)` work even at the beginning of a file. In expression-shaped input such as `assert_eq!(helper::<u8>(), 1)` or `vec![sub::build()]` it records resolved path calls, including calls inside nested arguments. A known local function binding takes precedence over a same-named module function. Local patterns in blocks, loops and match arms shadow outer names. Function declarations contribute no calls to the enclosing function, and a closure body's calls belong to the closure node rather than its owner; a callable passed to a known higher-order method (for example `map`, `filter`, `any`, `fold`, or `unwrap_or_else`) instead emits a `possible-calls` edge from the enclosing function, preserving the uncertainty that the callback may not run.

For each function the argument pass permits up to 256 parses and 1 MiB of cumulative argument bytes, including nested reparses. Traversal stops at 64 syntax levels. Each function has separate limits of 4,096 candidates for macro arguments and 4,096 for imports in ordinary blocks. A named import or callable lookup inside a macro costs at least one macro candidate. For bare names the adapter counts potential short-name matches before resolving them, so it can stop conservatively in repositories with many identical names. On exhaustion it marks the first skipped lookup and each subsequent eligible macro invocation in that function. Skipped regions produce an `incomplete-analysis` unresolved call with a source span. A deeply nested pattern can prevent resolving later bare names in its block. Independent shallow calls remain available. A wildcard import or an import chain exceeding 64 steps also produces this marker. The walker keeps explicit calls such as `crate::helper()` and skips lookups that might depend on the wildcard. Named imports in enclosing blocks and inside arguments apply to qualified paths and other imports in either order. An inner import hides an outer local, and a local hides imports in the same block. Mutable aliases declared inside arguments are left unresolved because they may be reassigned. Bare aliases can rename other local imports. Assigning a function path to a local preserves that binding. For a call initializer, the adapter resolves the imported function before inferring its return value. Ordinary block imports apply during both return inference and call recording, even in functions without macros. A later block can still resolve an import after the macro limit is reached. If a conditional import makes a name uncertain, the analyzer withholds the call instead of guessing an outer target. Incomplete ordinary blocks report one `incomplete-analysis` marker at the block span even when the block has no macros. Raw and plain names share local bindings, including when copying a callback into another variable. The resolver preserves the spelling of the indexed target. Absolute imports starting with `::` cannot resolve through local aliases. Disabled items and statements gated by `#[cfg(any())]` are ignored. Unknown build conditions may suppress a resolution. A module or named-field struct alone cannot hide a same-named function. Local value imports, constants and statics shadow outer values. An unknown callable target can omit an edge. The adapter skips token-only macros such as `stringify!` and `cfg!` at any nesting level. It cannot infer how an arbitrary macro expands. Calls in custom macro syntax can be missed or counted even when expansion discards them. This pass only records resolved identifier and path calls, and does not model method dispatch or general data flow inside macros.

## Error handlers

The [native adapter](../../src/adapters/rust/semantic_facts.rs) identifies an error handler by the kinds and named fields of its enclosing declarations, matched expression, pattern and occurrence among identical handlers. A line shift changes the reported location while preserving the handler identity.

An empty `Err(e) if e.kind() == std::io::ErrorKind::NotFound` arm counts as recovery for `remove_file`, `remove_dir` or `remove_dir_all` when the call names `std::fs` directly or through an unambiguous import. An inner import takes precedence over a hidden outer alias. For a standard metadata lookup or file read, the same guard also needs a separate unguarded error arm that returns an error. Calls through nonstandard modules and guards on another binding stay visible.

The adapter also recognizes a literal status, boolean or `None` fallback in a named binding or returned match, and a `recv_timeout` timeout paired with an explicit return on disconnection. A discarded match value or an empty catch-all supplies no such evidence. [Regression tests](../../tests/rust_adapter.rs) cover the supported forms and nearby counterexamples.

## Conservative boundaries

The adapter performs static analysis only. It does not expand procedural macros, execute build scripts, infer runtime plugin registration, or guess targets created through unsafe pointer manipulation, reflection-like registries, or unconstrained dynamic dispatch.

External crates remain `external-target` unless their source is part of the scanned workspace. Macro-generated declarations that are not visible to `syn` cannot be indexed directly.
Dynamic dispatch remains unresolved for procedural-macro-generated methods, build-script registration, reflection-like registries, unconstrained runtime trait objects, unsafe pointer mutation, and other runtime-generated implementations.

## Verification

```text
cargo fmt -- --check
cargo test
cargo clippy --all-targets -- -D warnings
```

The semantic fixture suite covers declarations, imports, traits, inherent methods, field aliases, constructor-like calls, UFCS, local macros, callbacks, generic trait dispatch, error-handler semantics, `Result` outcome obligations, canonical ordering, relative paths, unresolved classifications, and byte-identical repeat runs.

## Dependency semantics

Cargo normal dependencies, `[dev-dependencies]`, `[build-dependencies]`, target-conditioned dependency tables, and literal path dependencies emit deterministic `depends-on` facts. Dependency edges carry category, Cargo constraint, source, optional/dev/build/peer/path flags, and a target condition when present. External targets are facts-v1 `module` nodes with `dependency:rust:<normalized-target>` identity and `@dependencies/rust/...` paths; local path dependencies resolve to the dependency package's importable library/proc-macro targets — bin, test, bench, and example targets stay indexed but are not dependency endpoints. Resolved local `use` imports additionally emit local `depends-on` edges between the importing file and the resolved module's implementation file while preserving `imports` edges to module declarations. Declaration nodes keep their declaring file path and span (for example `src/parent/mod.rs` for `pub mod a;`), while inline modules map to their containing file and `#[path]` modules map to their attributed file, so file-level dependency analysis sees `b.rs -> a.rs` instead of collapsing through the parent declaration.

Malformed or dynamically generated Cargo metadata, procedural-macro-generated dependencies, runtime registration, and unresolved package contents are unsupported. The adapter uses Cargo metadata for manifest data but does not execute analyzed application code or build scripts.
## Dataflow facts

The adapter emits conservative `reads` and `writes` edges from functions and closures to repository-local parameters, locals, constants/statics, and resolved fields. Assignments write, compound assignments read and write, and initializer, argument, and return expressions contribute reads. Block shadowing is respected. Rust has no increment/decrement operators. Deref/alias analysis, unsafe mutation, external values, macro-generated bodies that are not parsed, and unresolved receiver fields are omitted rather than guessed.

## Code map

| Concern | Primary implementation | Related tests |
| --- | --- | --- |
| Entry and orchestration | `src/main.rs`, `cli.rs`, `orchestrator.rs` | `src/tests.rs` |
| Discovery, parsing, and extraction | `discovery.rs`, `parser.rs`, `extractor.rs`, `items.rs` | module tests and fixtures |
| Declarations and type resolution | `declarations.rs`, `semantic.rs`, `type_resolution.rs`, `resolve.rs` | module tests |
| Calls, relationships, and implementations | `call_*.rs`, `relationships.rs`, `implementations.rs` | module tests |
| Dataflow and dependencies | `dataflow.rs`, `flow.rs`, `dependencies.rs`, `imports.rs` | module tests and fixtures |
| Contract and output | `model.rs`, `contract.rs`, `emit.rs` | contract coverage in module tests |

Macro expansion and runtime dispatch remain conservative where source analysis cannot establish a unique target.
