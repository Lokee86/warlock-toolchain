# Lexicon Blood adapter

The Blood adapter is a fully native Rust implementation in [`lexicon/src/adapters/blood/`](../../src/adapters/blood/). It uses the vendored C grammar in [`lexicon/tree-sitter-blood/`](../../tree-sitter-blood/) — the official [`anomalyco/tree-sitter-blood`](https://github.com/anomalyco/tree-sitter-blood) parser (MIT) pinned to commit `53868306130cb4039580b2d12bf9d57684f93ab8` — through the tree-sitter 0.25 `LanguageFn` ABI. No external toolchain, helper process, or Blood compiler is required, and analyzed code is never executed.

## Analysis model

Adapter version `0.1.0` discovers `.blood` sources, `workspace.blood` / `package.blood` manifests, and `package.lock` files under the repository ignore policy (`.blood/` compiler stores are always excluded) and emits:

- `repository`, `directory`, and `file` structure with `contains` edges;
- package `module` nodes (`blood_kind: "package"`, one per `package.blood` or `workspace.blood` member directory, `inferred: true` for packages without a local `package.blood` manifest, including workspace members and the implicit root).
- `depends-on` edges for strings and structured `Dep { name, source }` records in `deps` and `test_deps`. Bare names require a unique local match. When several packages share a name, use `.Path` to select one by package-relative path. `.Blood` and `.Git` sources always create external package nodes. Computed values, duplicate source fields and unsupported escapes produce unresolved evidence. Test dependencies retain their `test_deps` provenance.
- `namespace` nodes for `namespace a.b.c;` declarations;
- `type` nodes for `struct`, `enum`, and `type` alias items (`blood_kind`), `field` nodes, enum `constant` variant nodes, `trait` nodes, `interface` nodes for `service` items (`blood_kind: "service"`, `shareable`), `module` nodes for `layer`/`bundle` items, `constant` nodes, `test` nodes for `test`/`prop` items, `function` nodes, and `method` nodes for `impl`/`trait`/`service`/`layer` members and receiver-prefixed `fn Type.method` declarations;
- `implements` edges for `impl Trait for Type` and `layer Name: Service` bindings;
- `overrides` edges from `impl Trait for Type` method bodies to the resolved trait method declaration and from `layer` methods to unique matching service operations (inherent `impl` methods never emit `overrides`);
- `semantic-facts-v1` protocol evidence collected during the Pass-1 walk (no re-parse): one `semantic-capabilities:blood:control-flow,error-handling,calls,source-spans,outcome-obligations` node per non-generated file, `error-handler:blood` nodes with contained `error-action:{propagate,record,recover}` and `error-flow:{fallback,enclosing-propagation,intentional-suppression,continuation}` nodes for `try`/`catch` arms, `Err` match arms, and `let ... else` fallbacks, plus `outcome-operation:blood:fallible` nodes (with contained `outcome-action:consume` when the result is provably observed) for `try`/`try expr` expressions and definite calls to repository functions whose own `fails { }` clause proves fallibility;
- `references` edges for type annotations, `needs { Service }`, `fails { Error }`, `provide { Provider }`, construct heads, and `Enum.Variant`/qualified member paths;
- definite `calls` only when statically unambiguous: qualified `ns.fn(...)`, a unique in-namespace `fn(...)`, static `Type.method(...)`, `x.m(...)` where `x` has a proven parameter/local/`self` type with a unique method — including trait default methods reached through declared impls and locals inferred from `let x = Type.method(..)` declared return types — or constructor calls whose callee is itself a dotted declared name (`PortProbe.Taken(...)` for `layer PortProbe.Taken`, `Enum.Variant(...)` for enum variants);
- `possible-calls` when several concrete targets are defensible, such as `dyn Trait` dispatch across multiple local implementors or a service operation with multiple local providers;
- `reads`/`writes` for locals, proven field accesses, constants, and `assignment_expr` mutation — destructuring `let`/`for`, `match` arm, and `is` patterns bind their identifiers as locals;
- explicit `unresolved` records for untyped receivers, `@derive`-generated members (`generated-target`), external/stdlib targets, closure/dynamic calls, ambiguous names, and files whose syntax could not be fully parsed. The adapter never guesses an arbitrary same-named symbol.

Canonical identities are `lexicon:v1` node IDs over package- and namespace-qualified names plus normalized repository-relative paths (`pkg:<dir>` for packages). Absolute checkout paths never enter identities, so identical layouts produce byte-identical facts under any checkout root.

## Execution shape

Discovery is sorted and manifest files are parsed statically with the grammar's `manifest_item` production. Sources partition into contiguous size-balanced shards under the `workers`/`shards`/`merge_fan_in` request contract, parse on `std::thread::scope` workers, drop tree-sitter trees into a compact IR, and merge through bounded fan-in. Declaration indexing builds O(1) symbol/method/trait/provider tables; a parallel read-only resolution pass emits relationship facts that merge through deterministic keyed dedup, so output is identical across worker and shard configurations.

Incremental scans attach exact file `owner` to every replaceable record and rely on the host's ownership restriction; the scope planner expands a changed `.blood` file to its enclosing `package.blood` package (child `package.blood` directories remain separate packages).

## Conservative boundaries

Static analysis only. Unresolved evidence covers dynamic and closure calls, `dyn`/service dispatch beyond local providers, `@derive`-generated methods, unannotated receivers, shadowed bindings, ambiguous candidates, external/std symbols, and partially malformed sources. Implicit `.Variant` shorthand resolves only when the variant name is unique in the file's package and namespace.

## Tests

`lexicon/tests/blood_adapter.rs` covers host registration and fingerprint stability, discovery and `.blood/` exclusion, multi-package and plain-subfolder ownership, explicit workspace member boundaries without local manifests at repository root and nested workspace paths, string and structured `depends-on` evidence with distinct local and external origins, unsupported forms, stable IDs and byte-identical facts across checkout paths, `implements`/`overrides`/references/calls/possible-calls/reads/writes, `semantic-facts-v1` capabilities/handlers/outcome operations with generated-file omission, unresolved honesty, malformed-source resilience, worker/shard determinism, and incremental equivalence with a full rebuild.
