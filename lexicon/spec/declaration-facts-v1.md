# declaration-facts-v1

Version: 1

## Purpose

`declaration-facts-v1` defines a normalized, language-neutral declaration
surface that adapters may attach to node records. It captures the declared
shape of a symbol — visibility, declared type, signature, parameters, and
qualifying modifiers — so downstream consumers can reason about declarations
without re-parsing source text.

Declaration facts are additive: they live under
`NodeRecord.attributes["declaration"]` and do not change `facts-v1` record
fields, identities, or ordering. A node without a `declaration` attribute is
equivalent to a node whose declaration facts are unknown.

## Payload

The `declaration` attribute value is a JSON object. All fields are optional;
absent fields mean "not known" or "not applicable", never a default value.
Object keys serialize in lexicographic order and empty collections are
omitted.

| Field | Type | Meaning |
| --- | --- | --- |
| `visibility` | string | Normalized visibility: `public`, `private`, `crate`, `super`, `restricted`, `protected`, or `internal`. |
| `visibility_raw` | string | Exact source modifier text, e.g. `pub(crate)` or `pub`. |
| `declared_type` | string | Full native declared type string, e.g. `Option<String>`, `const char *`, `*string`. |
| `return_type` | string | Declared return type for callables. |
| `parameters` | array | Ordered `ParameterFact` objects (below). |
| `nullable` | boolean | Whether the declared type admits null/nil/`None`. |
| `optional` | boolean | Whether the declared type is an optionality wrapper (e.g. `Option<...>`). |
| `mutable` | boolean | Whether the binding is declared mutable. |
| `pointer_depth` | number | Number of pointer indirections in the declared type. |
| `modifiers` | array | Sorted, deduplicated modifier names, e.g. `["async", "unsafe"]`, `["const"]`. |

### ParameterFact

| Field | Type | Meaning |
| --- | --- | --- |
| `name` | string | Parameter or receiver name (required). |
| `declared_type` | string | Declared parameter type. |
| `default` | string | Declared default expression. |
| `mode` | string | Passing/receiver mode, e.g. `self`, `&self`, `&mut self`, `ref`, `out`, `in`, `variadic`. |
| `optional` | boolean | Whether the parameter may be omitted at call sites. |

## Producer rules

- `declared_type`, `visibility_raw`, `return_type`, and parameter
  `declared_type` preserve the source's native spelling after the adapter's
  normal whitespace normalization. They are not canonicalized across
  languages.
- `visibility` uses only the normalized vocabulary above. Languages without
  an explicit access model map their native rules onto the closest value
  (for example C `static` at file scope maps to `private`).
- `modifiers` entries are lowercase language keywords, sorted
  lexicographically and deduplicated.
- Adapters attach declaration facts only where the value is grounded in the
  declaration syntax; they never infer facts from usage.

## Compatibility

Readers that predate `declaration-facts-v1` ignore the attribute. Writers
must keep `facts-v1` records otherwise unchanged.
