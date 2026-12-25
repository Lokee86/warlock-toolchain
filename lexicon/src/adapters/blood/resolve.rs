//! Static resolution for Blood: O(1) lookup indexes over declared items plus
//! deterministic parallel emission of `implements`, `references`, `calls`,
//! `possible-calls`, `reads`/`writes`, and honest `unresolved` evidence.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::PathBuf;
use std::thread;

use anyhow::{Result, anyhow};
use serde_json::Value;

use super::discovery::Discovery;
use super::facts::{Facts, source_span, stable_id};
use super::model::*;

#[derive(Debug, Clone)]
pub(crate) struct Symbol {
    pub(crate) canonical: String,
    pub(crate) kind: &'static str,
}

impl Symbol {
    pub(crate) fn id(&self) -> String {
        stable_id(self.kind, &self.canonical)
    }
}

/// Frozen lookup tables built once before resolution passes run.
#[derive(Debug, Default)]
pub(crate) struct Index {
    /// `(package, namespace, name)` → declared symbols (all top-level kinds).
    pub(crate) symbols: BTreeMap<(String, String, String), Vec<Symbol>>,
    /// `(namespace, name)` → symbols across all packages (workspace-global).
    pub(crate) symbols_by_qn: BTreeMap<(String, String), Vec<Symbol>>,
    /// `(owner canonical, member name)` → method node ids.
    pub(crate) methods: BTreeMap<(String, String), Vec<String>>,
    /// `(owner canonical, member name)` → field/variant/let-member/const ids.
    pub(crate) fields: BTreeMap<(String, String), Vec<String>>,
    /// `(package, namespace, variant name)` → enum variant constant ids.
    pub(crate) variants: BTreeMap<(String, String, String), Vec<String>>,
    /// `(trait canonical, method name)` → trait declaration method ids.
    pub(crate) trait_methods: BTreeMap<(String, String), Vec<String>>,
    /// `type canonical` → implemented trait canonicals.
    pub(crate) impls: BTreeMap<String, Vec<String>>,
    /// `trait canonical` → implementing type canonicals.
    pub(crate) implementors: BTreeMap<String, Vec<String>>,
    /// `service canonical` → provider layer canonicals.
    pub(crate) providers: BTreeMap<String, Vec<String>>,
    /// `type canonical` → `@derive` names.
    pub(crate) derives: BTreeMap<String, Vec<String>>,
    /// `(package, namespace)` → namespace node id.
    pub(crate) namespaces: BTreeMap<(String, String), String>,
    /// Callable node id → `(return type text, declaring package, declaring
    /// namespace)`; drives `let x = call()` binding-type inference.
    pub(crate) returns: BTreeMap<String, (String, String, String)>,
    /// `(owner canonical, member name)` → `(type text, declaring package,
    /// declaring namespace)`; drives `for e in x.field` element inference.
    pub(crate) field_types: BTreeMap<(String, String), (String, String, String)>,
    /// `canonical` → node kind; resolves `Self` references to the enclosing
    /// type node id.
    pub(crate) by_canonical: BTreeMap<String, &'static str>,
    /// Node ids of callables declared with a non-empty `fails { }` clause —
    /// proven-fallible targets for `outcome-operation:blood:fallible`.
    pub(crate) fallible: BTreeSet<String>,
}

#[derive(Clone, Copy)]
pub(crate) enum Outcome<'a> {
    Unique(&'a Symbol),
    Missing,
    Ambiguous,
}

pub(crate) enum MemberResolution {
    Resolved(Vec<String>),
    Missing,
    Ambiguous,
}

impl Index {
    /// Looks up a symbol by path text. Single-segment names resolve inside the
    /// referencing file's namespace; qualified paths resolve absolutely.
    /// Declarations may themselves carry dotted names (e.g.
    /// `layer PortProbe.Taken`), which match the whole text before the text is
    /// split into a namespace prefix and a leaf name.
    pub(crate) fn symbol(&self, package: &str, namespace: &str, text: &str) -> Outcome<'_> {
        if text.contains('.') {
            match self.named(package, namespace, text) {
                Outcome::Missing => {}
                outcome => return outcome,
            }
            match self.global(namespace, text) {
                Outcome::Missing => {}
                outcome => return outcome,
            }
        }
        let segments: Vec<&str> = text.split('.').filter(|part| !part.is_empty()).collect();
        let Some((name, prefix)) = segments.split_last() else {
            return Outcome::Missing;
        };
        let ns_owned;
        let ns = if prefix.is_empty() {
            namespace
        } else {
            ns_owned = prefix.join(".");
            ns_owned.as_str()
        };
        match self.named(package, ns, name) {
            Outcome::Missing => self.global(ns, name),
            outcome => outcome,
        }
    }

    fn named(&self, package: &str, namespace: &str, name: &str) -> Outcome<'_> {
        let Some(candidates) =
            self.symbols
                .get(&(package.to_string(), namespace.to_string(), name.to_string()))
        else {
            return Outcome::Missing;
        };
        match candidates.as_slice() {
            [] => Outcome::Missing,
            [single] => Outcome::Unique(single),
            _ => Outcome::Ambiguous,
        }
    }

    /// Workspace-global match: a unique symbol with the same qualified name in
    /// another local package (e.g. a dependency member).
    fn global(&self, namespace: &str, name: &str) -> Outcome<'_> {
        let Some(candidates) = self
            .symbols_by_qn
            .get(&(namespace.to_string(), name.to_string()))
        else {
            return Outcome::Missing;
        };
        let mut canonicals = BTreeSet::new();
        for symbol in candidates {
            canonicals.insert(&symbol.canonical);
        }
        match canonicals.len() {
            0 => Outcome::Missing,
            1 => candidates
                .first()
                .map(Outcome::Unique)
                .unwrap_or(Outcome::Missing),
            _ => Outcome::Ambiguous,
        }
    }

    /// `T.member` / `ns.T.member` paths: resolve the owner prefix to a
    /// type-like symbol, then look up `member` among its members and methods.
    pub(crate) fn member_path(
        &self,
        package: &str,
        namespace: &str,
        segments: &[String],
    ) -> MemberResolution {
        if segments.len() < 2 {
            return MemberResolution::Missing;
        }
        let member = segments.last().unwrap();
        let owner_text = segments[..segments.len() - 1].join(".");
        match self.symbol(package, namespace, &owner_text) {
            Outcome::Unique(owner) => {
                let mut ids = self
                    .fields
                    .get(&(owner.canonical.clone(), member.clone()))
                    .cloned()
                    .unwrap_or_default();
                ids.extend(
                    self.methods
                        .get(&(owner.canonical.clone(), member.clone()))
                        .cloned()
                        .unwrap_or_default(),
                );
                match ids.len() {
                    0 => match self.symbol(package, namespace, &segments.join(".")) {
                        Outcome::Unique(symbol) => MemberResolution::Resolved(vec![symbol.id()]),
                        Outcome::Ambiguous => MemberResolution::Ambiguous,
                        Outcome::Missing => MemberResolution::Missing,
                    },
                    _ => MemberResolution::Resolved(ids),
                }
            }
            Outcome::Ambiguous => MemberResolution::Ambiguous,
            Outcome::Missing => MemberResolution::Missing,
        }
    }

    pub(crate) fn methods_on(&self, owner_canonical: &str, name: &str) -> Vec<String> {
        self.methods
            .get(&(owner_canonical.to_string(), name.to_string()))
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn fields_on(&self, owner_canonical: &str, name: &str) -> Vec<String> {
        self.fields
            .get(&(owner_canonical.to_string(), name.to_string()))
            .cloned()
            .unwrap_or_default()
    }

    fn trait_methods_on(&self, trait_canonical: &str, name: &str) -> Vec<String> {
        self.trait_methods
            .get(&(trait_canonical.to_string(), name.to_string()))
            .cloned()
            .unwrap_or_default()
    }
}

pub(crate) fn qualified(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_string()
    } else {
        format!("{namespace}.{name}")
    }
}

fn canonical(package: &str, qualified_name: &str) -> String {
    if package == "." {
        qualified_name.to_string()
    } else {
        format!("{package}::{qualified_name}")
    }
}

fn package_canonical(discovery: &Discovery, relative: &str) -> String {
    discovery
        .package_of
        .get(relative)
        .map(|index| discovery.packages[*index].canonical.clone())
        .unwrap_or_else(|| "pkg:.".to_string())
}

// ---------------------------------------------------------------------------
// Builtin classification — rust-adapter parity: scalars, prelude types, and
// stdlib paths never produce `external-symbol` noise.
// ---------------------------------------------------------------------------

/// Grammar `scalar_type` members plus `u128`/`i128`.
fn is_scalar(text: &str) -> bool {
    matches!(
        text,
        "bool"
            | "str"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "u128"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "i128"
            | "f16"
            | "f32"
            | "f64"
    )
}

/// Blood prelude names (`Option`, `Vec`, `Some`, ...).
fn is_prelude(text: &str) -> bool {
    matches!(
        text,
        "Option" | "Result" | "Vec" | "Map" | "Set" | "Some" | "None" | "Ok" | "Err" | "Ordering"
    )
}

/// Scalar or prelude name — never a resolvable local symbol.
pub(crate) fn is_builtin_name(text: &str) -> bool {
    is_scalar(text) || is_prelude(text)
}

/// Prelude enum variants usable in `.Variant` shorthand (`Ordering.Less`).
fn is_prelude_variant(text: &str) -> bool {
    matches!(text, "Less" | "Equal" | "Greater")
}

/// `std.sys.Clock` — the `std` root always resolves into the stdlib.
pub(crate) fn is_std_rooted(text: &str) -> bool {
    text == "std" || text.starts_with("std.")
}

/// Methods a typed receiver may inherit from the prelude. On a typed
/// receiver with no declared match they classify as `builtin-target`
/// (rust `builtin_method` parity).
fn builtin_method(name: &str) -> bool {
    matches!(
        name,
        "clone"
            | "cmp"
            | "collect"
            | "contains"
            | "count"
            | "eq"
            | "hash"
            | "into"
            | "iter"
            | "map"
            | "take"
            | "to_owned"
            | "to_string"
            | "len"
            | "is_empty"
            | "push"
            | "get"
            | "byte"
            | "ok"
            | "err"
            | "unwrap"
            | "expect"
            | "to_i64"
            | "to_f64"
    )
}

/// Unambiguously-stdlib method names: even an untyped receiver calling one
/// classifies as `builtin-target` (rust `builtin_unknown_method` parity).
fn builtin_unknown_method(name: &str) -> bool {
    matches!(
        name,
        "as_nanos"
            | "contains"
            | "iter"
            | "starts_with"
            | "ends_with"
            | "trim"
            | "try_exists"
            | "write_all"
            | "len"
            | "is_empty"
            | "clone"
            | "push"
            | "byte"
            | "get"
            | "to_i64"
            | "ok"
    )
}

/// Names generated by `@derive`-style machinery even without an attribute —
/// classify as `generated-target` (rust `generated_unknown_method` parity).
fn generated_unknown_method(name: &str) -> bool {
    matches!(name, "cmp" | "into" | "then" | "then_with" | "to_string")
}

/// `Vec<Edge>` → (`Vec`, `["Edge"]`); `[T]`/`[T; N]` → (`"["`, `[T]`);
/// `(A, B)` → (`"("`, `[A, B]`); `fn ...`/`|..|` types → (`"fn"`, `[]`).
/// Other texts pass through with no arguments.
fn split_type_head(text: &str) -> (&str, Vec<String>) {
    let text = text.trim();
    if text.starts_with('[') && text.ends_with(']') {
        let inner = text[1..text.len() - 1]
            .split(';')
            .next()
            .unwrap_or_default();
        return ("[", inner_args(inner));
    }
    if text.starts_with('(') && text.ends_with(')') {
        return ("(", inner_args(&text[1..text.len() - 1]));
    }
    if text.starts_with("fn") || text.starts_with('|') {
        return ("fn", Vec::new());
    }
    match text.find('<') {
        Some(start) if text.ends_with('>') => (
            text[..start].trim(),
            inner_args(&text[start + 1..text.len() - 1]),
        ),
        _ => (text, Vec::new()),
    }
}

/// Splits `K, Vec<V>` on commas outside nested angle/paren/bracket groups.
fn inner_args(inner: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (index, ch) in inner.char_indices() {
        match ch {
            '<' | '(' | '[' => depth += 1,
            '>' | ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                let part = inner[start..index].trim();
                if !part.is_empty() {
                    args.push(part.to_string());
                }
                start = index + 1;
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        args.push(tail.to_string());
    }
    args
}

/// Resolved head of an annotated or inferred type text.
#[derive(Default, Clone)]
pub(crate) struct TypeResolution {
    /// Canonical identity when the head resolves to a declared local symbol.
    pub(crate) canonical: Option<String>,
    /// Head is a scalar, prelude type, container literal, or stdlib path —
    /// receivers classify as `builtin-target`, never `untyped-receiver`.
    pub(crate) builtin: bool,
    /// Head was annotated but is defined outside the indexed sources.
    pub(crate) external: bool,
    /// Resolved type arguments (`Result<T, E>` → `[T, E]`) — pattern
    /// bindings like `.Ok(r)` draw the container's argument.
    pub(crate) args: Vec<TypeResolution>,
    /// Element type for `for e in x` over `Vec<T>`/`Set<T>`/`[T]`.
    pub(crate) iterable_element: Option<Box<TypeResolution>>,
    /// `dyn Trait` marker.
    pub(crate) dyn_trait: bool,
    /// The receiver path walked a declared type to an undeclared member —
    /// the leaf type is unprovable but the receiver is typed: callers emit
    /// `unknown-member`, never `untyped-receiver`.
    pub(crate) unknown_member: bool,
}

/// `Self`, `dyn T`, `view T`, generic/slice/tuple/compound heads → the
/// receiver-type resolution used for params, locals, and `for` elements.
fn resolve_type(
    index: &Index,
    package: &str,
    ns: &str,
    self_type: Option<&str>,
    text: &str,
) -> TypeResolution {
    let text = text.trim();
    if text == "Self" {
        return TypeResolution {
            canonical: self_type.map(str::to_owned),
            ..TypeResolution::default()
        };
    }
    let (body, dyn_trait) = match text.split_once(' ') {
        Some(("dyn", rest)) => (rest.trim(), true),
        _ => (text, false),
    };
    let body = body.strip_prefix("view ").map_or(body, str::trim);
    let (head, arg_texts) = split_type_head(body);
    let args: Vec<TypeResolution> = arg_texts
        .iter()
        .map(|arg| resolve_type(index, package, ns, self_type, arg))
        .collect();
    let iterable_element = match head {
        "Vec" | "Set" | "[" => args.first().cloned().map(Box::new),
        _ => None,
    };
    let mut resolved = TypeResolution {
        args,
        iterable_element,
        dyn_trait,
        ..TypeResolution::default()
    };
    if is_scalar(head)
        || is_prelude(head)
        || is_std_rooted(head)
        || matches!(head, "[" | "(" | "fn")
    {
        resolved.builtin = true;
        return resolved;
    }
    match index.symbol(package, ns, head) {
        Outcome::Unique(symbol) => resolved.canonical = Some(symbol.canonical.clone()),
        Outcome::Missing => resolved.external = true,
        Outcome::Ambiguous => {}
    }
    resolved
}

// ---------------------------------------------------------------------------
// Declaration passes: node emission + index construction.
// ---------------------------------------------------------------------------

struct PendingImpl<'a> {
    decl: &'a ImplDecl,
    package: String,
    namespace: &'a str,
    file: &'a str,
    file_id: String,
}

struct PendingMethod<'a> {
    decl: &'a FnDecl,
    package: String,
    namespace: &'a str,
    file: &'a str,
    file_id: String,
}

/// Pass 1 + 2: declare nodes and build the frozen index.
pub(crate) fn declare(
    facts: &mut Facts,
    discovery: &Discovery,
    sources: &BTreeMap<PathBuf, ParsedFile>,
) -> Index {
    let mut index = Index::default();
    let mut pending_impls = Vec::new();
    let mut pending_methods = Vec::new();

    for file in sources.values() {
        let package = package_canonical(discovery, &file.relative);
        let ns = file.namespace.as_str();
        let file_id = stable_id("file", &file.relative);
        if !file.namespace.is_empty() {
            let ns_canonical = canonical(&package, &file.namespace);
            let ns_id = facts.add_node(
                "namespace",
                &ns_canonical,
                &file.namespace,
                &file.relative,
                &file.namespace,
                Some(&file.relative),
                None,
                None,
                Default::default(),
            );
            index
                .namespaces
                .insert((package.clone(), file.namespace.clone()), ns_id.clone());
            facts.add_edge(&file_id, &ns_id, "defines", None, Some(&file.relative));
        }
        for item in &file.items {
            declare_item(
                facts,
                &mut index,
                &mut pending_impls,
                &mut pending_methods,
                item,
                &package,
                ns,
                &file.relative,
                &file_id,
            );
        }
    }

    // Pass 2: impl blocks and receiver-prefix methods attach once every type
    // symbol is indexed.
    for pending in pending_impls {
        attach_impl(
            facts,
            &mut index,
            pending.decl,
            &pending.package,
            pending.namespace,
            pending.file,
            &pending.file_id,
        );
    }
    for pending in pending_methods {
        attach_method(
            facts,
            &mut index,
            pending.decl,
            &pending.package,
            pending.namespace,
            pending.file,
            &pending.file_id,
        );
    }
    index
}

fn push_symbol(
    index: &mut Index,
    package: &str,
    namespace: &str,
    name: &str,
    canonical: String,
    kind: &'static str,
) {
    let symbol = Symbol { canonical, kind };
    index.by_canonical.insert(symbol.canonical.clone(), kind);
    index
        .symbols
        .entry((package.to_string(), namespace.to_string(), name.to_string()))
        .or_default()
        .push(symbol.clone());
    index
        .symbols_by_qn
        .entry((namespace.to_string(), name.to_string()))
        .or_default()
        .push(symbol);
}

#[allow(clippy::too_many_arguments)]
fn declare_item<'a>(
    facts: &mut Facts,
    index: &mut Index,
    pending_impls: &mut Vec<PendingImpl<'a>>,
    pending_methods: &mut Vec<PendingMethod<'a>>,
    item: &'a Item,
    package: &str,
    ns: &'a str,
    file: &'a str,
    file_id: &str,
) {
    match item {
        Item::Type(decl) => declare_type(facts, index, decl, package, ns, file, file_id),
        Item::Trait(decl) | Item::Service(decl) => declare_trait_or_service(
            facts,
            index,
            decl,
            matches!(item, Item::Service(_)),
            package,
            ns,
            file,
            file_id,
        ),
        Item::Impl(decl) => pending_impls.push(PendingImpl {
            decl,
            package: package.to_string(),
            namespace: ns,
            file,
            file_id: file_id.to_string(),
        }),
        Item::Function(decl) => {
            if decl.receiver_prefix.is_some() {
                pending_methods.push(PendingMethod {
                    decl,
                    package: package.to_string(),
                    namespace: ns,
                    file,
                    file_id: file_id.to_string(),
                });
            } else {
                declare_function(facts, index, decl, package, ns, file, file_id);
            }
        }
        Item::Layer(decl) => declare_layer(facts, index, decl, package, ns, file, file_id),
        Item::Bundle(decl) => declare_bundle(facts, index, decl, package, ns, file, file_id),
        Item::Const(decl) => declare_const(facts, index, decl, package, ns, file, file_id),
        Item::Test(decl) => declare_test(facts, decl, package, ns, file, file_id),
    }
}

#[allow(clippy::too_many_arguments)]
fn declare_type(
    facts: &mut Facts,
    index: &mut Index,
    decl: &TypeDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let qn = qualified(ns, &decl.name);
    let canon = canonical(package, &qn);
    let mut attributes = BTreeMap::new();
    attributes.insert("blood_kind".into(), Value::String(decl.blood_kind.into()));
    if !decl.derives.is_empty() {
        attributes.insert(
            "derives".into(),
            Value::Array(decl.derives.iter().cloned().map(Value::String).collect()),
        );
    }
    let id = facts.add_node(
        "type",
        &canon,
        &decl.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(decl.span, file)),
        attributes,
    );
    push_symbol(index, package, ns, &decl.name, canon.clone(), "type");
    if !decl.derives.is_empty() {
        index
            .derives
            .entry(canon.clone())
            .or_default()
            .extend(decl.derives.clone());
    }
    let span = Some(source_span(decl.span, file));
    facts.add_edge(file_id, &id, "contains", span.clone(), Some(file));
    facts.add_edge(file_id, &id, "defines", span, Some(file));
    for field in &decl.fields {
        member_node(
            facts, index, "field", &canon, &qn, field, package, ns, file, &id,
        );
    }
    for variant in &decl.variants {
        let variant_id = member_node(
            facts, index, "constant", &canon, &qn, variant, package, ns, file, &id,
        );
        index
            .variants
            .entry((package.to_string(), ns.to_string(), variant.name.clone()))
            .or_default()
            .push(variant_id);
    }
}

#[allow(clippy::too_many_arguments)]
fn declare_trait_or_service(
    facts: &mut Facts,
    index: &mut Index,
    decl: &ContainerDecl,
    is_service: bool,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let (kind, blood_kind) = if is_service {
        ("interface", "service")
    } else {
        ("trait", "trait")
    };
    let qn = qualified(ns, &decl.name);
    let canon = canonical(package, &qn);
    let mut attributes = BTreeMap::new();
    attributes.insert("blood_kind".into(), Value::String(blood_kind.into()));
    if decl.shareable {
        attributes.insert("shareable".into(), Value::Bool(true));
    }
    let id = facts.add_node(
        kind,
        &canon,
        &decl.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(decl.span, file)),
        attributes,
    );
    push_symbol(index, package, ns, &decl.name, canon.clone(), kind);
    let span = Some(source_span(decl.span, file));
    facts.add_edge(file_id, &id, "contains", span.clone(), Some(file));
    facts.add_edge(file_id, &id, "defines", span, Some(file));
    for method in &decl.methods {
        let method_id = method_node(
            facts,
            index,
            method,
            &canon,
            &qn,
            file,
            &id,
            (!is_service).then_some(canon.as_str()),
        );
        if let Some(return_type) = &method.return_type {
            index.returns.insert(
                method_id,
                (
                    return_type.text.clone(),
                    package.to_string(),
                    ns.to_string(),
                ),
            );
        }
    }
    for konst in &decl.consts {
        member_node(
            facts, index, "constant", &canon, &qn, konst, package, ns, file, &id,
        );
    }
    for member in &decl.lets {
        member_node(
            facts, index, "field", &canon, &qn, member, package, ns, file, &id,
        );
    }
}

fn declare_function(
    facts: &mut Facts,
    index: &mut Index,
    decl: &FnDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let qn = qualified(ns, &decl.name);
    let canon = canonical(package, &qn);
    let id = facts.add_node(
        "function",
        &canon,
        &decl.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(decl.span, file)),
        Default::default(),
    );
    push_symbol(index, package, ns, &decl.name, canon, "function");
    if !decl.fails.is_empty() {
        index.fallible.insert(id.clone());
    }
    let span = Some(source_span(decl.span, file));
    facts.add_edge(file_id, &id, "contains", span.clone(), Some(file));
    facts.add_edge(file_id, &id, "defines", span, Some(file));
    if let Some(return_type) = &decl.return_type {
        index.returns.insert(
            id,
            (
                return_type.text.clone(),
                package.to_string(),
                ns.to_string(),
            ),
        );
    }
}

fn declare_layer(
    facts: &mut Facts,
    index: &mut Index,
    decl: &LayerDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let qn = qualified(ns, &decl.name);
    let canon = canonical(package, &qn);
    let mut attributes = BTreeMap::new();
    attributes.insert("blood_kind".into(), Value::String("layer".into()));
    let id = facts.add_node(
        "module",
        &canon,
        &decl.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(decl.span, file)),
        attributes,
    );
    push_symbol(index, package, ns, &decl.name, canon.clone(), "module");
    let span = Some(source_span(decl.span, file));
    facts.add_edge(file_id, &id, "contains", span.clone(), Some(file));
    facts.add_edge(file_id, &id, "defines", span, Some(file));
    for method in &decl.methods {
        let method_id = method_node(facts, index, method, &canon, &qn, file, &id, None);
        if let Some(return_type) = &method.return_type {
            index.returns.insert(
                method_id,
                (
                    return_type.text.clone(),
                    package.to_string(),
                    ns.to_string(),
                ),
            );
        }
    }
    for member in &decl.lets {
        member_node(
            facts, index, "field", &canon, &qn, member, package, ns, file, &id,
        );
    }
}

fn declare_bundle(
    facts: &mut Facts,
    index: &mut Index,
    decl: &BundleDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let qn = qualified(ns, &decl.name);
    let canon = canonical(package, &qn);
    let mut attributes = BTreeMap::new();
    attributes.insert("blood_kind".into(), Value::String("bundle".into()));
    let id = facts.add_node(
        "module",
        &canon,
        &decl.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(decl.span, file)),
        attributes,
    );
    push_symbol(index, package, ns, &decl.name, canon.clone(), "module");
    let span = Some(source_span(decl.span, file));
    facts.add_edge(file_id, &id, "contains", span.clone(), Some(file));
    facts.add_edge(file_id, &id, "defines", span, Some(file));
}

fn declare_const(
    facts: &mut Facts,
    index: &mut Index,
    decl: &ConstDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let qn = qualified(ns, &decl.name);
    let canon = canonical(package, &qn);
    let id = facts.add_node(
        "constant",
        &canon,
        &decl.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(decl.span, file)),
        Default::default(),
    );
    push_symbol(index, package, ns, &decl.name, canon, "constant");
    let span = Some(source_span(decl.span, file));
    facts.add_edge(file_id, &id, "contains", span.clone(), Some(file));
    facts.add_edge(file_id, &id, "defines", span, Some(file));
}

fn declare_test(
    facts: &mut Facts,
    decl: &TestDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let qn = format!("{}.{}", qualified(ns, "test"), decl.name);
    let canon = canonical(package, &qn);
    let mut attributes = BTreeMap::new();
    attributes.insert("blood_kind".into(), Value::String(decl.blood_kind.into()));
    let id = facts.add_node(
        "test",
        &canon,
        &decl.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(decl.span, file)),
        attributes,
    );
    let span = Some(source_span(decl.span, file));
    facts.add_edge(file_id, &id, "contains", span.clone(), Some(file));
    facts.add_edge(file_id, &id, "defines", span, Some(file));
}

#[allow(clippy::too_many_arguments)]
fn member_node(
    facts: &mut Facts,
    index: &mut Index,
    kind: &'static str,
    owner_canonical: &str,
    owner_qn: &str,
    member: &MemberDecl,
    package: &str,
    ns: &str,
    file: &str,
    owner_id: &str,
) -> String {
    let qn = format!("{owner_qn}.{}", member.name);
    let canon = format!("{owner_canonical}::{}", member.name);
    let id = facts.add_node(
        kind,
        &canon,
        &member.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(member.span, file)),
        Default::default(),
    );
    index
        .fields
        .entry((owner_canonical.to_string(), member.name.clone()))
        .or_default()
        .push(id.clone());
    if let Some(type_ref) = &member.type_ref {
        index.field_types.insert(
            (owner_canonical.to_string(), member.name.clone()),
            (type_ref.text.clone(), package.to_string(), ns.to_string()),
        );
    }
    facts.add_edge(
        owner_id,
        &id,
        "defines",
        Some(source_span(member.span, file)),
        Some(file),
    );
    facts.add_edge(
        owner_id,
        &id,
        "contains",
        Some(source_span(member.span, file)),
        Some(file),
    );
    id
}

#[allow(clippy::too_many_arguments)]
fn method_node(
    facts: &mut Facts,
    index: &mut Index,
    method: &FnDecl,
    owner_canonical: &str,
    owner_qn: &str,
    file: &str,
    owner_id: &str,
    trait_canonical: Option<&str>,
) -> String {
    let qn = format!("{owner_qn}.{}", method.name);
    let canon = format!("{owner_canonical}::{}", method.name);
    let id = facts.add_node(
        "method",
        &canon,
        &method.name,
        file,
        &qn,
        Some(file),
        None,
        Some(source_span(method.span, file)),
        Default::default(),
    );
    index
        .methods
        .entry((owner_canonical.to_string(), method.name.clone()))
        .or_default()
        .push(id.clone());
    if !method.fails.is_empty() {
        index.fallible.insert(id.clone());
    }
    if let Some(trait_canonical) = trait_canonical {
        index
            .trait_methods
            .entry((trait_canonical.to_string(), method.name.clone()))
            .or_default()
            .push(id.clone());
    }
    facts.add_edge(
        owner_id,
        &id,
        "defines",
        Some(source_span(method.span, file)),
        Some(file),
    );
    facts.add_edge(
        owner_id,
        &id,
        "contains",
        Some(source_span(method.span, file)),
        Some(file),
    );
    id
}

fn attach_impl(
    facts: &mut Facts,
    index: &mut Index,
    decl: &ImplDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let span = |node: Span| Some(source_span(node, file));
    let type_outcome = index.symbol(package, ns, &decl.type_ref.text);
    let trait_outcome = index.symbol(package, ns, &decl.trait_ref.text);
    let (type_canonical, type_qn, type_id) = match type_outcome {
        Outcome::Unique(symbol) => (
            symbol.canonical.clone(),
            symbol
                .canonical
                .strip_prefix(&format!("{package}::"))
                .unwrap_or(&symbol.canonical)
                .to_string(),
            symbol.id(),
        ),
        _ => {
            let qn = qualified(ns, &decl.type_ref.text);
            let canon = canonical(package, &qn);
            // Synthetic anchor so methods still have a home; the gap is visible
            // through the unresolved record below.
            let id = facts.add_node(
                "type",
                &canon,
                &decl.type_ref.text,
                file,
                &qn,
                Some(file),
                None,
                span(decl.type_ref.span),
                Default::default(),
            );
            (canon, qn, id)
        }
    };
    let mut implemented_trait = None;
    match trait_outcome {
        Outcome::Unique(trait_symbol) if matches!(type_outcome, Outcome::Unique(_)) => {
            let trait_id = trait_symbol.id();
            let trait_canonical = trait_symbol.canonical.clone();
            facts.add_edge(
                &type_id,
                &trait_id,
                "implements",
                span(decl.span),
                Some(file),
            );
            index
                .impls
                .entry(type_canonical.clone())
                .or_default()
                .push(trait_canonical.clone());
            index
                .implementors
                .entry(trait_canonical.clone())
                .or_default()
                .push(type_canonical.clone());
            implemented_trait = Some(trait_canonical);
        }
        _ => {
            let (text, missing_outcome, ref_span) = match trait_outcome {
                Outcome::Unique(_) => (&decl.type_ref, type_outcome, decl.type_ref.span),
                _ => (&decl.trait_ref, trait_outcome, decl.trait_ref.span),
            };
            facts.add_unresolved(
                file_id,
                "implements",
                &format!("impl {} for {}", decl.trait_ref.text, decl.type_ref.text),
                match missing_outcome {
                    Outcome::Ambiguous => "ambiguous-target",
                    _ => "external-target",
                },
                span(ref_span),
                Some(file),
                Some(text.text.clone()),
                Some(ns.to_string()),
            );
        }
    }
    for method in &decl.methods {
        let method_id = method_node(
            facts,
            index,
            method,
            &type_canonical,
            &type_qn,
            file,
            &type_id,
            None,
        );
        // `impl Trait for Type` — the impl method overrides the trait's
        // declared method of the same name.
        if let Some(trait_canonical) = &implemented_trait {
            for contract_id in index.trait_methods_on(trait_canonical, &method.name) {
                facts.add_edge(
                    &method_id,
                    &contract_id,
                    "overrides",
                    span(method.span),
                    Some(file),
                );
            }
        }
        if let Some(return_type) = &method.return_type {
            index.returns.insert(
                method_id,
                (
                    return_type.text.clone(),
                    package.to_string(),
                    ns.to_string(),
                ),
            );
        }
    }
    for konst in &decl.consts {
        member_node(
            facts,
            index,
            "constant",
            &type_canonical,
            &type_qn,
            konst,
            package,
            ns,
            file,
            &type_id,
        );
    }
}

fn attach_method(
    facts: &mut Facts,
    index: &mut Index,
    decl: &FnDecl,
    package: &str,
    ns: &str,
    file: &str,
    file_id: &str,
) {
    let Some(prefix) = &decl.receiver_prefix else {
        return;
    };
    let span = |node: Span| Some(source_span(node, file));
    match index.symbol(package, ns, &prefix.text) {
        Outcome::Unique(symbol) => {
            let owner_canonical = symbol.canonical.clone();
            let owner_id = symbol.id();
            let type_qn = owner_canonical
                .strip_prefix(&format!("{package}::"))
                .unwrap_or(&owner_canonical)
                .to_string();
            let method_id = method_node(
                facts,
                index,
                decl,
                &owner_canonical,
                &type_qn,
                file,
                &owner_id,
                None,
            );
            if let Some(return_type) = &decl.return_type {
                index.returns.insert(
                    method_id,
                    (
                        return_type.text.clone(),
                        package.to_string(),
                        ns.to_string(),
                    ),
                );
            }
        }
        outcome => {
            let qn = qualified(ns, &format!("{}.{}", prefix.text, decl.name));
            let canon = canonical(package, &qn);
            let id = facts.add_node(
                "method",
                &canon,
                &decl.name,
                file,
                &qn,
                Some(file),
                None,
                span(decl.span),
                Default::default(),
            );
            facts.add_edge(file_id, &id, "contains", span(decl.span), Some(file));
            facts.add_edge(file_id, &id, "defines", span(decl.span), Some(file));
            facts.add_unresolved(
                &id,
                "defines",
                &format!("fn {}.{}", prefix.text, decl.name),
                if matches!(outcome, Outcome::Ambiguous) {
                    "ambiguous-target"
                } else {
                    "external-target"
                },
                span(prefix.span),
                Some(file),
                Some(prefix.text.clone()),
                Some(ns.to_string()),
            );
        }
    }
}

/// Registers layer→service `implements` and provider links, plus bundle/layer
/// item references. Runs after `declare`, before scopes are collected (it still
/// needs `ParsedFile.items`).
pub(crate) fn finalize_links(
    facts: &mut Facts,
    index: &mut Index,
    discovery: &Discovery,
    sources: &BTreeMap<PathBuf, ParsedFile>,
) {
    for file in sources.values() {
        let package = package_canonical(discovery, &file.relative);
        let ns = file.namespace.as_str();
        for item in &file.items {
            match item {
                Item::Layer(layer) => {
                    let layer_canonical = canonical(&package, &qualified(ns, &layer.name));
                    let layer_id = stable_id("module", &layer_canonical);
                    for service in &layer.services {
                        match index.symbol(&package, ns, &service.text) {
                            Outcome::Unique(symbol) => {
                                facts.add_edge(
                                    &layer_id,
                                    &symbol.id(),
                                    "implements",
                                    Some(source_span(service.span, &file.relative)),
                                    Some(&file.relative),
                                );
                                let service_canonical = symbol.canonical.clone();
                                index
                                    .providers
                                    .entry(service_canonical.clone())
                                    .or_default()
                                    .push(layer_canonical.clone());
                                // A layer method providing a service
                                // operation overrides that operation.
                                for method in &layer.methods {
                                    for op_id in index.methods_on(&service_canonical, &method.name)
                                    {
                                        for method_id in
                                            index.methods_on(&layer_canonical, &method.name)
                                        {
                                            facts.add_edge(
                                                &method_id,
                                                &op_id,
                                                "overrides",
                                                Some(source_span(method.span, &file.relative)),
                                                Some(&file.relative),
                                            );
                                        }
                                    }
                                }
                            }
                            outcome => facts.add_unresolved(
                                &layer_id,
                                "implements",
                                &service.text,
                                if matches!(outcome, Outcome::Ambiguous) {
                                    "ambiguous-target"
                                } else {
                                    "external-target"
                                },
                                Some(source_span(service.span, &file.relative)),
                                Some(&file.relative),
                                Some(service.text.clone()),
                                Some(ns.to_string()),
                            ),
                        }
                    }
                    for clause in [&layer.needs, &layer.fails] {
                        for type_ref in clause.iter() {
                            emit_reference_at(
                                index,
                                facts,
                                &layer_id,
                                &package,
                                ns,
                                &file.relative,
                                type_ref,
                            );
                        }
                    }
                    for entry in &layer.bundle {
                        emit_reference_at(
                            index,
                            facts,
                            &layer_id,
                            &package,
                            ns,
                            &file.relative,
                            entry,
                        );
                    }
                }
                Item::Bundle(bundle) => {
                    let bundle_canonical = canonical(&package, &qualified(ns, &bundle.name));
                    let bundle_id = stable_id("module", &bundle_canonical);
                    for entry in &bundle.items {
                        emit_reference_at(
                            index,
                            facts,
                            &bundle_id,
                            &package,
                            ns,
                            &file.relative,
                            entry,
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

fn emit_reference_at(
    index: &Index,
    facts: &mut Facts,
    source: &str,
    package: &str,
    ns: &str,
    file: &str,
    type_ref: &TypeRef,
) {
    let span = Some(source_span(type_ref.span, file));
    emit_type_reference(
        index,
        package,
        ns,
        None,
        source,
        facts,
        &type_ref.text,
        &span,
        file,
    );
}

/// Emits `references` evidence for one type text. Scalars, prelude heads,
/// stdlib paths, and opaque compound heads produce no record themselves but
/// still resolve their generic arguments; `Self` edges to the enclosing type.
#[allow(clippy::too_many_arguments)]
fn emit_type_reference(
    index: &Index,
    package: &str,
    ns: &str,
    self_type: Option<&str>,
    source: &str,
    facts: &mut Facts,
    text: &str,
    span: &Option<crate::SourceSpan>,
    owner: &str,
) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    if text == "Self" {
        if let Some((canon, kind)) =
            self_type.and_then(|canon| index.by_canonical.get(canon).map(|k| (canon, k)))
        {
            facts.add_edge(
                source,
                &stable_id(kind, canon),
                "references",
                span.clone(),
                Some(owner),
            );
        }
        return;
    }
    let body = text
        .strip_prefix("dyn ")
        .or_else(|| text.strip_prefix("view "))
        .unwrap_or(text)
        .trim();
    let (head, arg_texts) = split_type_head(body);
    let opaque = is_scalar(head)
        || is_prelude(head)
        || is_std_rooted(head)
        || matches!(head, "[" | "(" | "fn");
    match (opaque, index.symbol(package, ns, head)) {
        (true, _) => {}
        (false, Outcome::Unique(symbol)) => {
            facts.add_edge(
                source,
                &symbol.id(),
                "references",
                span.clone(),
                Some(owner),
            );
        }
        (false, outcome) => {
            // `Enum.Variant` / `Type.member` references where the leaf is a
            // declared member of the resolved owner.
            let segments: Vec<String> = head
                .split('.')
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            if segments.len() > 1
                && let MemberResolution::Resolved(ids) = index.member_path(package, ns, &segments)
            {
                for id in ids {
                    facts.add_edge(source, &id, "references", span.clone(), Some(owner));
                }
                return;
            }
            facts.add_unresolved(
                source,
                "references",
                text,
                if matches!(outcome, Outcome::Ambiguous) {
                    "ambiguous-target"
                } else {
                    "external-target"
                },
                span.clone(),
                Some(owner),
                Some(head.to_string()),
                Some(ns.to_string()),
            );
            return;
        }
    }
    for arg in &arg_texts {
        emit_type_reference(
            index, package, ns, self_type, source, facts, arg, span, owner,
        );
    }
}

// ---------------------------------------------------------------------------
// Resolution scopes + parallel resolution pass.
// ---------------------------------------------------------------------------

/// A body-bearing declaration whose evidence is emitted by a resolution pass.
pub(crate) struct Scope {
    pub(crate) node_id: String,
    /// Canonical identity of the `Self` type for methods.
    pub(crate) self_type: Option<String>,
    pub(crate) derives: Vec<String>,
    pub(crate) params: Vec<MemberDecl>,
    pub(crate) needs: Vec<TypeRef>,
    pub(crate) fails: Vec<TypeRef>,
    pub(crate) provides: Vec<TypeRef>,
    /// Annotations attached to the node itself (alias, const/field types).
    pub(crate) annotations: Vec<TypeRef>,
    pub(crate) evidence: Evidence,
}

pub(crate) struct FileScope {
    pub(crate) relative: String,
    pub(crate) package: String,
    pub(crate) namespace: String,
    pub(crate) file_id: String,
    pub(crate) has_error: bool,
    /// Deterministic machine-owned source marker (`semantic-facts-v1`
    /// suppression — generated files are not analyzed code).
    pub(crate) generated: bool,
    pub(crate) scopes: Vec<Scope>,
}

/// Collects per-file resolution scopes after declaration indexing. Consumes
/// `ParsedFile.items`; `finalize_links` must have already run.
pub(crate) fn collect_scopes(
    discovery: &Discovery,
    sources: &mut BTreeMap<PathBuf, ParsedFile>,
    index: &Index,
) -> Vec<FileScope> {
    let mut files = Vec::new();
    for file in sources.values_mut() {
        let package = package_canonical(discovery, &file.relative);
        let ns = file.namespace.clone();
        let file_id = stable_id("file", &file.relative);
        let mut scopes = Vec::new();
        for item in std::mem::take(&mut file.items) {
            collect_item_scopes(item, &mut scopes, &package, &ns, index);
        }
        files.push(FileScope {
            relative: file.relative.clone(),
            package,
            namespace: ns,
            file_id,
            has_error: file.has_error,
            generated: file.generated,
            scopes,
        });
    }
    files
}

fn collect_item_scopes(
    item: Item,
    scopes: &mut Vec<Scope>,
    package: &str,
    ns: &str,
    index: &Index,
) {
    match item {
        Item::Function(decl) => collect_function_scope(decl, scopes, package, ns, index),
        Item::Impl(decl) => collect_impl_scopes(decl, scopes, package, ns, index),
        Item::Trait(decl) | Item::Service(decl) => {
            let owner_canonical = canonical(package, &qualified(ns, &decl.name));
            let owner_qn = qualified(ns, &decl.name);
            push_method_scopes(scopes, decl.methods, owner_canonical.clone(), "method", &[]);
            for konst in decl.consts {
                let id = stable_id("constant", &format!("{owner_canonical}::{}", konst.name));
                push_annotation_scope(scopes, id, konst, &owner_qn);
            }
            for member in decl.lets {
                let id = stable_id("field", &format!("{owner_canonical}::{}", member.name));
                push_annotation_scope(scopes, id, member, &owner_qn);
            }
        }
        Item::Layer(decl) => {
            let owner_canonical = canonical(package, &qualified(ns, &decl.name));
            // Layer constructor params are visible inside every method.
            push_method_scopes(
                scopes,
                decl.methods,
                owner_canonical.clone(),
                "method",
                &decl.params,
            );
            for member in decl.lets {
                let id = stable_id("field", &format!("{owner_canonical}::{}", member.name));
                push_annotation_scope(scopes, id, member, &qualified(ns, &decl.name));
            }
        }
        Item::Const(decl) => {
            let mut annotations: Vec<TypeRef> = decl.type_ref.into_iter().collect();
            scopes.push(Scope {
                node_id: stable_id("constant", &canonical(package, &qualified(ns, &decl.name))),
                self_type: None,
                derives: Vec::new(),
                params: Vec::new(),
                needs: Vec::new(),
                fails: Vec::new(),
                provides: Vec::new(),
                annotations: std::mem::take(&mut annotations),
                evidence: decl.evidence,
            });
        }
        Item::Test(decl) => {
            let qn = format!("{}.{}", qualified(ns, "test"), decl.name);
            scopes.push(Scope {
                node_id: stable_id("test", &canonical(package, &qn)),
                self_type: None,
                derives: Vec::new(),
                params: Vec::new(),
                needs: Vec::new(),
                fails: Vec::new(),
                provides: decl.provides,
                annotations: Vec::new(),
                evidence: decl.evidence,
            });
        }
        Item::Type(decl) => {
            let canon = canonical(package, &qualified(ns, &decl.name));
            let mut annotations: Vec<TypeRef> = decl.alias.into_iter().collect();
            annotations.extend(decl.fields.iter().filter_map(|f| f.type_ref.clone()));
            annotations.extend(decl.variants.iter().filter_map(|v| v.type_ref.clone()));
            if !annotations.is_empty() {
                scopes.push(Scope {
                    node_id: stable_id("type", &canon),
                    self_type: Some(canon),
                    derives: decl.derives,
                    params: Vec::new(),
                    needs: Vec::new(),
                    fails: Vec::new(),
                    provides: Vec::new(),
                    annotations,
                    evidence: Evidence::default(),
                });
            }
        }
        Item::Bundle(_) => {}
    }
}

fn collect_function_scope(
    decl: FnDecl,
    scopes: &mut Vec<Scope>,
    package: &str,
    ns: &str,
    index: &Index,
) {
    let owner_canonical = decl.receiver_prefix.as_ref().and_then(|prefix| {
        match index.symbol(package, ns, &prefix.text) {
            Outcome::Unique(symbol) => Some(symbol.canonical.clone()),
            _ => None,
        }
    });
    let canon = match (&owner_canonical, &decl.receiver_prefix) {
        (Some(owner), _) => format!("{owner}::{}", decl.name),
        (None, Some(prefix)) => canonical(
            package,
            &qualified(ns, &format!("{}.{}", prefix.text, decl.name)),
        ),
        (None, None) => canonical(package, &qualified(ns, &decl.name)),
    };
    scopes.push(Scope {
        node_id: stable_id(
            if decl.receiver_prefix.is_some() {
                "method"
            } else {
                "function"
            },
            &canon,
        ),
        self_type: owner_canonical,
        derives: decl.derives,
        params: decl.params,
        needs: decl.needs,
        fails: decl.fails,
        provides: Vec::new(),
        annotations: decl.return_type.into_iter().collect(),
        evidence: decl.evidence,
    });
}

fn collect_impl_scopes(
    decl: ImplDecl,
    scopes: &mut Vec<Scope>,
    package: &str,
    ns: &str,
    index: &Index,
) {
    let owner_canonical = match index.symbol(package, ns, &decl.type_ref.text) {
        Outcome::Unique(symbol) => symbol.canonical.clone(),
        _ => canonical(package, &qualified(ns, &decl.type_ref.text)),
    };
    let type_qn = owner_canonical
        .strip_prefix(&format!("{package}::"))
        .unwrap_or(&owner_canonical)
        .to_string();
    for method in decl.methods {
        scopes.push(Scope {
            node_id: stable_id("method", &format!("{owner_canonical}::{}", method.name)),
            self_type: Some(owner_canonical.clone()),
            derives: method.derives,
            params: method.params,
            needs: method.needs,
            fails: method.fails,
            provides: Vec::new(),
            annotations: method.return_type.into_iter().collect(),
            evidence: method.evidence,
        });
    }
    for konst in decl.consts {
        let id = stable_id("constant", &format!("{owner_canonical}::{}", konst.name));
        push_annotation_scope(scopes, id, konst, &type_qn);
    }
}

fn push_method_scopes(
    scopes: &mut Vec<Scope>,
    methods: Vec<FnDecl>,
    owner_canonical: String,
    kind: &'static str,
    extra_params: &[MemberDecl],
) {
    for method in methods {
        scopes.push(Scope {
            node_id: stable_id(kind, &format!("{owner_canonical}::{}", method.name)),
            self_type: Some(owner_canonical.clone()),
            derives: method.derives,
            params: extra_params.iter().cloned().chain(method.params).collect(),
            needs: method.needs,
            fails: method.fails,
            provides: Vec::new(),
            annotations: method.return_type.into_iter().collect(),
            evidence: method.evidence,
        });
    }
}

fn push_annotation_scope(
    scopes: &mut Vec<Scope>,
    node_id: String,
    member: MemberDecl,
    _owner_qn: &str,
) {
    if let Some(type_ref) = member.type_ref {
        scopes.push(Scope {
            node_id,
            self_type: None,
            derives: Vec::new(),
            params: Vec::new(),
            needs: Vec::new(),
            fails: Vec::new(),
            provides: Vec::new(),
            annotations: vec![type_ref],
            evidence: Evidence::default(),
        });
    }
}

/// Pass 3: parallel read-only resolution over the frozen index; shard results
/// merge in deterministic key order through `Facts`.
pub(crate) fn resolve(
    index: &Index,
    files: &[FileScope],
    workers: usize,
    shards: usize,
) -> Result<Facts> {
    if files.is_empty() {
        return Ok(Facts::new());
    }
    let count = shards.max(1).min(files.len());
    let mut ranges = Vec::with_capacity(count);
    let mut start = 0usize;
    for shard in 0..count {
        let end = if shard == count - 1 {
            files.len()
        } else {
            start + (files.len() - start).div_ceil(count - shard)
        };
        ranges.push(start..end);
        start = end;
    }
    let worker_count = workers.max(1).min(ranges.len());
    let mut buckets: Vec<Vec<Range<usize>>> = (0..worker_count).map(|_| Vec::new()).collect();
    for (index, range) in ranges.iter().cloned().enumerate() {
        buckets[index % worker_count].push(range);
    }

    let fragments = if worker_count == 1 {
        vec![resolve_ranges(index, files, buckets.pop().unwrap())]
    } else {
        thread::scope(|scope| {
            let handles = buckets
                .into_iter()
                .map(|bucket| scope.spawn(move || resolve_ranges(index, files, bucket)))
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .map_err(|_| anyhow!("Blood resolve worker panicked"))
                })
                .collect::<Result<Vec<_>>>()
        })?
    };
    let mut merged = Facts::new();
    for fragment in fragments {
        merged.merge(fragment);
    }
    Ok(merged)
}

fn resolve_ranges(index: &Index, files: &[FileScope], ranges: Vec<Range<usize>>) -> Facts {
    let mut facts = Facts::new();
    for range in ranges {
        for file in &files[range] {
            resolve_file(index, file, &mut facts);
        }
    }
    facts
}

fn resolve_file(index: &Index, file: &FileScope, facts: &mut Facts) {
    if file.has_error {
        facts.add_unresolved(
            &file.file_id,
            "contains",
            "Blood syntax could not be fully parsed",
            "unsupported-form",
            None,
            Some(&file.relative),
            None,
            None,
        );
    }
    // `semantic-facts-v1` protocol surface: capabilities, error handlers,
    // and `try` outcome sites observed during extraction.
    super::semantic::emit_file(facts, file);
    for scope in &file.scopes {
        // Parameters and let bindings become local symbols. A repeated binding
        // name (shadowing) conservatively loses its static type.
        let mut locals: BTreeMap<String, LocalInfo> = BTreeMap::new();
        declare_params(index, file, scope, &mut locals, facts);
        declare_locals(index, file, scope, &mut locals, facts);

        for annotation in &scope.annotations {
            emit_reference(index, file, scope, facts, annotation);
        }
        for clause in [&scope.needs, &scope.fails] {
            for type_ref in clause.iter() {
                emit_reference(index, file, scope, facts, type_ref);
            }
        }
        for provided in &scope.provides {
            emit_reference(index, file, scope, facts, provided);
        }
        for type_ref in &scope.evidence.type_refs {
            emit_reference(index, file, scope, facts, type_ref);
        }
        for variant in &scope.evidence.implicit_variants {
            emit_variant_reference(index, file, scope, facts, variant);
        }
        for call in &scope.evidence.calls {
            emit_call(index, file, scope, &locals, facts, call);
        }
        for access in &scope.evidence.accesses {
            super::dataflow::emit_access(index, file, scope, &locals, facts, access);
        }
    }
}

fn declare_params(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &mut BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
) {
    for param in &scope.params {
        let resolution = param
            .type_ref
            .as_ref()
            .map(|t| {
                resolve_type(
                    index,
                    &file.package,
                    &file.namespace,
                    scope.self_type.as_deref(),
                    &t.text,
                )
            })
            .unwrap_or_default();
        let canon = format!("{}#param:{}", scope.node_id, param.name);
        let id = facts.add_node(
            "parameter",
            &canon,
            &param.name,
            &file.relative,
            &param.name,
            Some(&file.relative),
            None,
            Some(source_span(param.span, &file.relative)),
            Default::default(),
        );
        facts.add_edge(
            &scope.node_id,
            &id,
            "defines",
            Some(source_span(param.span, &file.relative)),
            Some(&file.relative),
        );
        locals.insert(param.name.clone(), LocalInfo { id, ty: resolution });
        if let Some(type_ref) = &param.type_ref {
            emit_reference(index, file, scope, facts, type_ref);
        }
    }
}

fn declare_locals(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &mut BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
) {
    for local in &scope.evidence.locals {
        let resolution = local_resolution(index, file, scope, locals, local);
        if let Some(existing) = locals.get_mut(&local.name) {
            // A re-`let`/`for` shadows the earlier binding — the later
            // declaration's resolution replaces it rather than wiping it.
            existing.ty = resolution;
            continue;
        }
        let canon = format!("{}#local:{}", scope.node_id, local.name);
        let id = facts.add_node(
            "variable",
            &canon,
            &local.name,
            &file.relative,
            &local.name,
            Some(&file.relative),
            None,
            Some(source_span(local.span, &file.relative)),
            Default::default(),
        );
        facts.add_edge(
            &scope.node_id,
            &id,
            "defines",
            Some(source_span(local.span, &file.relative)),
            Some(&file.relative),
        );
        facts.add_dataflow_edge(
            &scope.node_id,
            &id,
            "writes",
            Some(source_span(local.span, &file.relative)),
            Some(&file.relative),
        );
        locals.insert(local.name.clone(), LocalInfo { id, ty: resolution });
        if let Some(type_ref) = &local.type_ref {
            emit_reference(index, file, scope, facts, type_ref);
        }
    }
}

/// A local binding's resolved type: explicit annotation, else one-hop
/// inference from the initializer call's return type, the iterated/indexed
/// container's element type, or a pattern's container type argument.
fn local_resolution(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    local: &MemberDecl,
) -> TypeResolution {
    let mut resolution = local
        .type_ref
        .as_ref()
        .map(|t| {
            resolve_type(
                index,
                &file.package,
                &file.namespace,
                scope.self_type.as_deref(),
                &t.text,
            )
        })
        .unwrap_or_default();
    if resolution.canonical.is_none() && !resolution.builtin && !resolution.external {
        resolution = infer_local_type(index, file, scope, locals, local);
    }
    resolution
}

/// One-hop inference for an unannotated local: callee return type, iterated
/// or indexed element type, alias path type, or pattern container argument —
/// each statically provable, never guessed.
fn infer_local_type(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    local: &MemberDecl,
) -> TypeResolution {
    let mut resolution = TypeResolution::default();
    // `let s = Soup.parse(..)` — no annotation, but the callee's
    // declared return type pins the binding's type.
    if let Some(path) = local.init_call.as_deref()
        && let Some(inferred) = infer_call_return(index, file, locals, path)
            .or_else(|| builtin_call_return(index, scope, locals, path))
    {
        resolution = inferred;
    }
    // `for e in items` / `let e = items[i]` — the container's declared
    // element type pins the binding's type.
    if let Some(source) = local.iter_source.as_deref()
        && let Some(element) = iter_element_type(index, scope, locals, source)
    {
        resolution = element;
    }
    // `for e in m.values_view()` — the iterable call's element type.
    if let Some((recv, method)) = &local.iter_call {
        let mut path = recv.clone();
        path.push(method.clone());
        let ret = infer_call_return(index, file, locals, &path)
            .or_else(|| builtin_call_return(index, scope, locals, &path));
        if let Some(element) = ret.and_then(|r| r.iterable_element.map(|e| *e)) {
            resolution = element;
        }
    }
    // `let y = x` / `let y = x.f` — the binding takes the path's type.
    if let Some(source) = local.alias_source.as_deref()
        && let Some(alias) = resolve_path_type(index, scope, locals, source)
    {
        resolution = alias;
    }
    // `.Ok(r)`/`let .Some(v) = opt`/`catch { Err(e) }` — the container's
    // type argument pins the binding's type.
    if let Some(container) = local.container.as_ref()
        && let Some(element) = container_element(index, file, scope, locals, container)
    {
        resolution = element;
    }
    // `let x = a ?? b` — unwrap `a`'s `Option<T>` payload.
    if local.coalesce && resolution.args.len() == 1 {
        resolution = resolution.args.remove(0);
    }
    resolution
}

pub(crate) struct LocalInfo {
    pub(crate) id: String,
    pub(crate) ty: TypeResolution,
}

/// Resolves an unannotated `let` initializer callee to its declared return
/// type, e.g. `let s = Soup.parse(..)` → `Soup`. Conservative: only unique,
/// locally-declared callees with resolvable return types count.
fn infer_call_return(
    index: &Index,
    file: &FileScope,
    locals: &BTreeMap<String, LocalInfo>,
    path: &[String],
) -> Option<TypeResolution> {
    for id in call_target_ids(index, file, locals, path)? {
        if let Some((text, package, ns)) = index.returns.get(&id) {
            let resolved = resolve_type(index, package, ns, None, text);
            if resolved.canonical.is_some() || resolved.builtin {
                return Some(resolved);
            }
        }
    }
    // Constructor convention (`Type.new(..)`, `Bytes.with_capacity(..)`):
    // the prefix resolves as a type and the result is that type — covers
    // stdlib/external types whose methods are not indexed.
    if let Some(resolved) = ctor_call_return(index, file, path) {
        return Some(resolved);
    }
    // `std.*` calls — a stdlib callee's result is stdlib-typed.
    if is_std_rooted(&path.join(".")) {
        return Some(TypeResolution {
            builtin: true,
            ..TypeResolution::default()
        });
    }
    None
}

/// Unique candidate ids for a callee path: in-scope function, `x.m` on a
/// typed local, a `Type.m`/`ns.Type.m` member path, or `ns.sub.f` where all
/// but the last segment form a namespace.
fn call_target_ids(
    index: &Index,
    file: &FileScope,
    locals: &BTreeMap<String, LocalInfo>,
    path: &[String],
) -> Option<Vec<String>> {
    if let [name] = path {
        if let Outcome::Unique(symbol) = index.symbol(&file.package, &file.namespace, name)
            && symbol.kind == "function"
        {
            return Some(vec![symbol.id()]);
        }
        return Some(Vec::new());
    }
    let mut ids = Vec::new();
    // `x.m(..)` on a previously typed local.
    if path.len() == 2
        && let Some(type_canonical) = locals
            .get(&path[0])
            .and_then(|local| local.ty.canonical.as_ref())
    {
        ids = index.methods_on(type_canonical, &path[1]);
    }
    // `Type.m(..)` / `ns.Type.m(..)` / dotted declaration names.
    if ids.is_empty()
        && let MemberResolution::Resolved(found) =
            index.member_path(&file.package, &file.namespace, path)
    {
        ids = found;
    }
    if !ids.is_empty() {
        return Some(ids);
    }
    // `ns.sub.f(..)` — all but the last segment form a namespace.
    let (last, prefix) = path.split_last()?;
    if let Outcome::Unique(symbol) = index.symbol(&file.package, &prefix.join("."), last)
        && symbol.kind == "function"
    {
        return Some(vec![symbol.id()]);
    }
    Some(Vec::new())
}

/// `Type.new(..)`/`Type.default(..)`/`Type.with_capacity(..)` — the result
/// is the type the receiver resolves to.
fn ctor_call_return(index: &Index, file: &FileScope, path: &[String]) -> Option<TypeResolution> {
    if path.len() < 2
        || !matches!(
            path.last().map(String::as_str),
            Some("new" | "default" | "with_capacity")
        )
        || !path[path.len() - 2]
            .chars()
            .next()
            .is_some_and(char::is_uppercase)
    {
        return None;
    }
    let text = path[..path.len() - 1].join(".");
    let resolved = resolve_type(index, &file.package, &file.namespace, None, &text);
    (resolved.canonical.is_some() || resolved.builtin || resolved.external).then_some(resolved)
}

/// `for e in items` / `for e in x.items` / `let e = items[i]`: resolves the
/// iterable source's element type — one hop through a local or a statically
/// declared field chain, never guessed.
fn iter_element_type(
    index: &Index,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    source: &[String],
) -> Option<TypeResolution> {
    resolve_path_type(index, scope, locals, source)?
        .iterable_element
        .as_deref()
        .cloned()
}

/// `x` / `x.f` / `self.f.g`: the type of a local-rooted member path — one
/// hop through declared field types, never guessed.
fn resolve_path_type(
    index: &Index,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    path: &[String],
) -> Option<TypeResolution> {
    let (first, rest) = path.split_first()?;
    let mut ty = match first.as_str() {
        "self" | "Self" => TypeResolution {
            canonical: Some(scope.self_type.clone()?),
            ..TypeResolution::default()
        },
        name => locals.get(name)?.ty.clone(),
    };
    for segment in rest {
        let owner = match ty.canonical.clone() {
            Some(owner) => owner,
            // `str.f`/`sql.Row.f`: an opaque member on a stdlib/external
            // head — the leaf carries the receiver's own class.
            None => {
                return (ty.builtin || ty.external).then_some(TypeResolution {
                    builtin: ty.builtin,
                    external: ty.external,
                    ..TypeResolution::default()
                });
            }
        };
        match index.field_types.get(&(owner, segment.clone())) {
            Some((text, package, ns)) => ty = resolve_type(index, package, ns, None, text),
            None => {
                return Some(TypeResolution {
                    unknown_member: true,
                    ..TypeResolution::default()
                });
            }
        }
    }
    Some(ty)
}

/// `.Ok(r)`/`.Some(v)`/`Err(e)`/`catch` pattern binding: the container's
/// type argument — or, for `try`/catch, the operand's own or `fails` type.
fn container_element(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    container: &Container,
) -> Option<TypeResolution> {
    match container {
        Container::Fails { variant } => {
            if !matches!(variant.as_str(), "" | "Err") {
                return None;
            }
            fails_type(index, file, scope)
        }
        Container::Variant {
            name,
            source,
            call,
            try_wrap,
        } => {
            let base = if *call {
                infer_call_return(index, file, locals, source)
                    .or_else(|| builtin_call_return(index, scope, locals, source))?
            } else {
                resolve_path_type(index, scope, locals, source)?
            };
            match name.as_str() {
                // `try x` yields `Result<T>` — `.Ok(r)` binds `x`'s own type.
                "Ok" | "Some" if *try_wrap => Some(base),
                "Ok" | "Some" => base.args.first().cloned(),
                // `try x`'s `Err` payload is the enclosing `fails` type.
                "Err" if *try_wrap => fails_type(index, file, scope),
                "Err" => base.args.get(1).cloned(),
                _ => None,
            }
        }
    }
}

/// The enclosing function's `fails` clause type, when statically written.
fn fails_type(index: &Index, file: &FileScope, scope: &Scope) -> Option<TypeResolution> {
    let text = scope.fails.first()?;
    let resolved = resolve_type(
        index,
        &file.package,
        &file.namespace,
        scope.self_type.as_deref(),
        &text.text,
    );
    (resolved.canonical.is_some() || resolved.builtin || resolved.external).then_some(resolved)
}

/// `x.m(..)` where `x`'s builtin container type determines the return —
/// rust `common_method_return` parity (`Map.get_view` → `Option<V>`,
/// `values_view`/`keys_view`/`view_of`/`iter` → views of `V`/`K`/`T`,
/// `str.split`/`lines` → `[str]`, `clone` → the receiver type).
fn builtin_call_return(
    index: &Index,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    path: &[String],
) -> Option<TypeResolution> {
    let (method, receiver) = path.split_last()?;
    let receiver_type = resolve_path_type(index, scope, locals, receiver)?;
    if receiver_type.external {
        // `x.m()` on an externally-typed receiver yields an external value.
        return Some(TypeResolution {
            external: true,
            ..TypeResolution::default()
        });
    }
    if !receiver_type.builtin {
        return None;
    }
    builtin_method_return(&receiver_type, method)
}

/// Return type of a method on a builtin-typed receiver (`Map`, `Vec`, `Set`,
/// `str`, `std.*` objects) — type args propagate through view/lookup
/// methods; anything else yields a builtin-typed value.
fn builtin_method_return(receiver_type: &TypeResolution, method: &str) -> Option<TypeResolution> {
    let args = &receiver_type.args;
    let iterable = |element: TypeResolution| TypeResolution {
        builtin: true,
        iterable_element: Some(Box::new(element)),
        ..TypeResolution::default()
    };
    let scalar = || TypeResolution {
        builtin: true,
        ..TypeResolution::default()
    };
    match method {
        // `Map<K, V>` views — `get_view`/`lookup` return `Option<V>`.
        "get_view" | "lookup" if args.len() == 2 => Some(TypeResolution {
            builtin: true,
            args: vec![args[1].clone()],
            ..TypeResolution::default()
        }),
        "values_view" if args.len() == 2 => Some(iterable(args[1].clone())),
        "keys_view" if args.len() == 2 => Some(iterable(args[0].clone())),
        // `Vec<T>`/`Set<T>`/`[T]` views.
        "view_of" | "iter" if args.len() == 1 => Some(iterable(args[0].clone())),
        // `str` splits.
        "split" | "lines" if args.is_empty() => Some(iterable(scalar())),
        "clone" => Some(receiver_type.clone()),
        // Any other method on a builtin receiver yields a builtin-typed
        // value (`cur.field(..)` on `std.json.Cursor`, `st.len` on
        // `std.sys.Fs.Stat`, ...).
        _ => Some(scalar()),
    }
}

fn emit_reference(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    type_ref: &TypeRef,
) {
    let span = Some(source_span(type_ref.span, &file.relative));
    emit_type_reference(
        index,
        &file.package,
        &file.namespace,
        scope.self_type.as_deref(),
        &scope.node_id,
        facts,
        &type_ref.text,
        &span,
        &file.relative,
    );
}

fn emit_variant_reference(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    variant: &TypeRef,
) {
    let span = Some(source_span(variant.span, &file.relative));
    // `.Variant` shorthand: enum variants declared in the file's package and
    // namespace.
    let key = (
        file.package.clone(),
        file.namespace.clone(),
        variant.text.clone(),
    );
    let targets = index.variants.get(&key).cloned().unwrap_or_default();
    match targets.len() {
        1 => facts.add_edge(
            &scope.node_id,
            &targets[0],
            "references",
            span,
            Some(&file.relative),
        ),
        0 => facts.add_unresolved(
            &scope.node_id,
            "references",
            &variant.text,
            if is_prelude(&variant.text) || is_prelude_variant(&variant.text) {
                "builtin-target"
            } else {
                "external-target"
            },
            span,
            Some(&file.relative),
            Some(variant.text.clone()),
            Some(file.namespace.clone()),
        ),
        _ => facts.add_unresolved(
            &scope.node_id,
            "references",
            &variant.text,
            "ambiguous-target",
            span,
            Some(&file.relative),
            Some(variant.text.clone()),
            Some(file.namespace.clone()),
        ),
    }
}

fn emit_call(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    call: &CallSite,
) {
    let span = Some(source_span(call.span, &file.relative));
    let owner = Some(file.relative.as_str());
    match &call.callee {
        Callee::Dynamic => {
            facts.add_unresolved(
                &scope.node_id,
                "calls",
                &call.text,
                "dynamic-target",
                span,
                owner,
                None,
                Some(file.namespace.clone()),
            );
        }
        Callee::Path { segments } => {
            if segments.len() == 1 {
                emit_bare_call(index, file, scope, locals, facts, call, &segments[0], span);
            } else {
                emit_qualified_call(index, file, scope, facts, call, segments, span);
            }
        }
        Callee::Member { receiver, method } => {
            resolve_member_call(
                index, file, scope, locals, facts, call, receiver, method, span,
            );
        }
    }
}

/// Emits a definite `calls` edge, plus a `semantic-facts-v1`
/// `outcome-operation:blood:fallible` node when the target is proven fallible
/// by its own `fails { }` clause (unproven callees never get one).
fn emit_calls_edge(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    target: &str,
    span: Option<crate::SourceSpan>,
) {
    facts.add_edge(&scope.node_id, target, "calls", span, Some(&file.relative));
    if index.fallible.contains(target) {
        super::semantic::emit_outcome(facts, file, call.span, call.consumed);
    }
}

/// Bare-name call `f(...)`: `self`/`Self` skip, local-closure call, or a
/// symbol lookup emitting an edge or an unresolved record.
#[allow(clippy::too_many_arguments)]
fn emit_bare_call(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    call: &CallSite,
    name: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    if name == "self" || name == "Self" {
        return;
    }
    if locals.contains_key(name) {
        facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            "dynamic-target",
            span,
            owner,
            Some(name.to_string()),
            Some(file.namespace.clone()),
        );
        return;
    }
    match index.symbol(&file.package, &file.namespace, name) {
        Outcome::Unique(symbol) if symbol.kind == "function" => {
            emit_calls_edge(index, file, scope, facts, call, &symbol.id(), span);
        }
        Outcome::Unique(symbol) => {
            facts.add_edge(&scope.node_id, &symbol.id(), "references", span, owner);
        }
        Outcome::Ambiguous => facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            "ambiguous-target",
            span,
            owner,
            Some(name.to_string()),
            Some(file.namespace.clone()),
        ),
        Outcome::Missing => facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            if is_builtin_name(name) {
                "builtin-target"
            } else {
                "external-target"
            },
            span,
            owner,
            Some(name.to_string()),
            Some(file.namespace.clone()),
        ),
    }
}

/// Qualified call `ns.f(...)`: unique symbol lookup, else an honest
/// `ambiguous-target` / `builtin-target` / `external-symbol` record.
fn emit_qualified_call(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    segments: &[String],
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    match index.symbol(&file.package, &file.namespace, &segments.join(".")) {
        Outcome::Unique(symbol) if symbol.kind == "function" => {
            emit_calls_edge(index, file, scope, facts, call, &symbol.id(), span);
        }
        Outcome::Unique(symbol) => {
            facts.add_edge(&scope.node_id, &symbol.id(), "references", span, owner);
        }
        outcome => {
            let reason = if matches!(outcome, Outcome::Ambiguous) {
                "ambiguous-target"
            } else if is_std_rooted(&segments.join(".")) {
                "builtin-target"
            } else {
                "external-target"
            };
            facts.add_unresolved(
                &scope.node_id,
                "calls",
                &call.text,
                reason,
                span,
                owner,
                segments.last().cloned(),
                segments.split_last().map(|(_, p)| p.join(".")),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_member_call(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    call: &CallSite,
    receiver: &[String],
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    if receiver.is_empty() || method.is_empty() {
        facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            "dynamic-target",
            span,
            owner,
            Some(method.to_string()),
            Some(file.namespace.clone()),
        );
        return;
    }
    if receiver.len() == 1 && matches!(receiver[0].as_str(), "self" | "Self") {
        if let Some(self_type) = &scope.self_type {
            emit_method_dispatch(
                index, file, scope, facts, call, self_type, method, span, false,
            );
        } else {
            facts.add_unresolved(
                &scope.node_id,
                "calls",
                &call.text,
                "external-target",
                span,
                owner,
                Some(method.to_string()),
                Some(file.namespace.clone()),
            );
        }
        return;
    }
    if receiver.len() == 1 {
        resolve_single_receiver(
            index,
            file,
            scope,
            locals,
            facts,
            call,
            &receiver[0],
            method,
            span,
        );
        return;
    }
    // Multi-segment receiver: `ns.Type.m(...)`, `local.field.m(...)`, or
    // `ns1.ns2.f(...)`.
    resolve_qualified_receiver(
        index, file, scope, locals, facts, call, receiver, method, span,
    );
}

#[allow(clippy::too_many_arguments)]
fn resolve_single_receiver(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    call: &CallSite,
    name: &str,
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    // 1) Typed local/parameter receiver: `x.m(...)`.
    if let Some(local) = locals.get(name) {
        emit_local_receiver(index, file, scope, facts, call, local, method, span);
        return;
    }
    // 2) `PortProbe.Taken(...)`: `name.method` may be one declared dotted
    // name (e.g. `layer PortProbe.Taken`) rather than member dispatch.
    if let Outcome::Unique(symbol) =
        index.symbol(&file.package, &file.namespace, &format!("{name}.{method}"))
        && matches!(symbol.kind, "module" | "type" | "interface" | "trait")
    {
        emit_calls_edge(index, file, scope, facts, call, &symbol.id(), span);
        return;
    }
    // 3) Static `Type.method(...)`, `Service.op(...)`, `layer.op(...)`.
    match index.symbol(&file.package, &file.namespace, name) {
        Outcome::Unique(symbol) => {
            dispatch_named_receiver(index, file, scope, facts, call, symbol, method, span)
        }
        Outcome::Ambiguous => facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            "ambiguous-target",
            span,
            owner,
            Some(method.to_string()),
            Some(file.namespace.clone()),
        ),
        Outcome::Missing => {
            // `ns.func()` where the receiver is a namespace segment.
            if index
                .namespaces
                .contains_key(&(file.package.clone(), name.to_owned()))
            {
                match index.symbol(&file.package, name, method) {
                    Outcome::Unique(symbol) if symbol.kind == "function" => {
                        emit_calls_edge(index, file, scope, facts, call, &symbol.id(), span);
                    }
                    _ => facts.add_unresolved(
                        &scope.node_id,
                        "calls",
                        &call.text,
                        "external-target",
                        span,
                        owner,
                        Some(method.to_string()),
                        Some(file.namespace.clone()),
                    ),
                }
                return;
            }
            facts.add_unresolved(
                &scope.node_id,
                "calls",
                &call.text,
                if is_builtin_name(name) {
                    "builtin-target"
                } else {
                    "external-target"
                },
                span,
                owner,
                Some(method.to_string()),
                Some(file.namespace.clone()),
            );
        }
    }
}

/// `x.m(...)` where `x` is a local/parameter: method dispatch on the known
/// type, else an honest reason for the unresolved call.
#[allow(clippy::too_many_arguments)]
fn emit_local_receiver(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    local: &LocalInfo,
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    if let Some(type_canonical) = &local.ty.canonical {
        emit_method_dispatch(
            index,
            file,
            scope,
            facts,
            call,
            type_canonical,
            method,
            span,
            local.ty.dyn_trait,
        );
        return;
    }
    let reason = if local.ty.builtin {
        "builtin-target"
    } else if local.ty.external {
        "external-target"
    } else if local.ty.unknown_member {
        "missing-target"
    } else if builtin_unknown_method(method) {
        "builtin-target"
    } else if generated_unknown_method(method) {
        "generated-target"
    } else {
        "unresolved-symbol"
    };
    facts.add_unresolved(
        &scope.node_id,
        "calls",
        &call.text,
        reason,
        span,
        Some(file.relative.as_str()),
        Some(method.to_string()),
        Some(file.namespace.clone()),
    );
}

#[allow(clippy::too_many_arguments)]
fn dispatch_named_receiver(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    symbol: &Symbol,
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    match symbol.kind {
        "type" | "module" => emit_method_dispatch(
            index,
            file,
            scope,
            facts,
            call,
            &symbol.canonical,
            method,
            span,
            false,
        ),
        "trait" => emit_method_dispatch(
            index,
            file,
            scope,
            facts,
            call,
            &symbol.canonical,
            method,
            span,
            true,
        ),
        "interface" => emit_service_dispatch(
            index,
            file,
            scope,
            facts,
            call,
            &symbol.canonical,
            method,
            span,
        ),
        _ => facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            "unresolved-symbol",
            span,
            Some(file.relative.as_str()),
            Some(method.to_string()),
            Some(file.namespace.clone()),
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_qualified_receiver(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    call: &CallSite,
    receiver: &[String],
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    // `f.path.clone()` — receiver chain rooted in a typed local: the leaf
    // field's declared type drives the same classification as `x.m()`.
    if let Some(ty) = resolve_path_type(index, scope, locals, receiver) {
        if let Some(type_canonical) = &ty.canonical {
            emit_method_dispatch(
                index,
                file,
                scope,
                facts,
                call,
                type_canonical,
                method,
                span,
                ty.dyn_trait,
            );
            return;
        }
        let reason = if ty.builtin {
            "builtin-target"
        } else if ty.external {
            "external-target"
        } else if ty.unknown_member {
            "missing-target"
        } else {
            "unresolved-symbol"
        };
        facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            reason,
            span,
            owner,
            Some(method.to_string()),
            Some(file.namespace.clone()),
        );
        return;
    }
    let text = receiver.join(".");
    match index.symbol(&file.package, &file.namespace, &text) {
        Outcome::Unique(symbol) => match symbol.kind {
            "type" | "module" => emit_method_dispatch(
                index,
                file,
                scope,
                facts,
                call,
                &symbol.canonical,
                method,
                span,
                false,
            ),
            "trait" => emit_method_dispatch(
                index,
                file,
                scope,
                facts,
                call,
                &symbol.canonical,
                method,
                span,
                true,
            ),
            "interface" => emit_service_dispatch(
                index,
                file,
                scope,
                facts,
                call,
                &symbol.canonical,
                method,
                span,
            ),
            _ => facts.add_unresolved(
                &scope.node_id,
                "calls",
                &call.text,
                "external-target",
                span,
                owner,
                Some(method.to_string()),
                Some(file.namespace.clone()),
            ),
        },
        Outcome::Ambiguous => facts.add_unresolved(
            &scope.node_id,
            "calls",
            &call.text,
            "ambiguous-target",
            span,
            owner,
            Some(method.to_string()),
            Some(file.namespace.clone()),
        ),
        Outcome::Missing => {
            // The receiver may itself be a namespace: `demo.core.helper()`.
            match index.symbol(&file.package, &text, method) {
                Outcome::Unique(symbol) if symbol.kind == "function" => {
                    emit_calls_edge(index, file, scope, facts, call, &symbol.id(), span);
                }
                _ => facts.add_unresolved(
                    &scope.node_id,
                    "calls",
                    &call.text,
                    if is_std_rooted(&text) {
                        "builtin-target"
                    } else {
                        "external-target"
                    },
                    span,
                    owner,
                    Some(method.to_string()),
                    Some(file.namespace.clone()),
                ),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_method_dispatch(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    type_canonical: &str,
    method: &str,
    span: Option<crate::SourceSpan>,
    dyn_dispatch: bool,
) {
    let owner = Some(file.relative.as_str());
    if dyn_dispatch {
        emit_dyn_dispatch(
            index,
            file,
            scope,
            facts,
            call,
            type_canonical,
            method,
            span,
        );
        return;
    }
    let direct = index.methods_on(type_canonical, method);
    match direct.len() {
        1 => {
            emit_calls_edge(index, file, scope, facts, call, &direct[0], span);
        }
        n if n > 1 => {
            for target in direct {
                facts.add_edge(
                    &scope.node_id,
                    &target,
                    "possible-calls",
                    span.clone(),
                    owner,
                );
            }
        }
        _ => emit_indirect_dispatch(
            index,
            file,
            scope,
            facts,
            call,
            type_canonical,
            method,
            span,
        ),
    }
}

/// `dyn Trait` or `Trait.m(...)`: every known local implementor's method plus
/// the trait's own declaration are defensible targets.
#[allow(clippy::too_many_arguments)]
fn emit_dyn_dispatch(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    type_canonical: &str,
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    let mut targets: BTreeSet<String> = BTreeSet::new();
    for implementor in index
        .implementors
        .get(type_canonical)
        .cloned()
        .unwrap_or_default()
    {
        targets.extend(index.methods_on(&implementor, method));
    }
    targets.extend(index.trait_methods_on(type_canonical, method));
    match targets.len() {
        0 => unresolved_call(
            index,
            file,
            scope,
            facts,
            call,
            method,
            span,
            type_canonical,
        ),
        1 => facts.add_edge(
            &scope.node_id,
            targets.iter().next().unwrap(),
            "calls",
            span,
            owner,
        ),
        _ => {
            for target in targets {
                facts.add_edge(
                    &scope.node_id,
                    &target,
                    "possible-calls",
                    span.clone(),
                    owner,
                );
            }
        }
    }
}

/// No direct method on the type: trait default methods via declared impls,
/// then `Enum.Variant(...)` qualified variant construction.
#[allow(clippy::too_many_arguments)]
fn emit_indirect_dispatch(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    type_canonical: &str,
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    let mut targets: BTreeSet<String> = BTreeSet::new();
    if let Some(traits) = index.impls.get(type_canonical) {
        for trait_canonical in traits {
            targets.extend(index.trait_methods_on(trait_canonical, method));
        }
    }
    match targets.len() {
        1 => facts.add_edge(
            &scope.node_id,
            targets.iter().next().unwrap(),
            "calls",
            span,
            owner,
        ),
        n if n > 1 => {
            for target in targets {
                facts.add_edge(
                    &scope.node_id,
                    &target,
                    "possible-calls",
                    span.clone(),
                    owner,
                );
            }
        }
        _ => match index.fields_on(type_canonical, method).as_slice() {
            [] => unresolved_call(
                index,
                file,
                scope,
                facts,
                call,
                method,
                span,
                type_canonical,
            ),
            [single] => emit_calls_edge(index, file, scope, facts, call, single, span),
            many => {
                for target in many {
                    facts.add_edge(
                        &scope.node_id,
                        target,
                        "possible-calls",
                        span.clone(),
                        owner,
                    );
                }
            }
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_service_dispatch(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    service_canonical: &str,
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
    let mut targets: BTreeSet<String> = BTreeSet::new();
    for provider in index
        .providers
        .get(service_canonical)
        .cloned()
        .unwrap_or_default()
    {
        targets.extend(index.methods_on(&provider, method));
    }
    // The interface operation declaration is itself a defensible target.
    targets.extend(index.methods_on(service_canonical, method));
    match targets.len() {
        0 => unresolved_call(
            index,
            file,
            scope,
            facts,
            call,
            method,
            span,
            service_canonical,
        ),
        1 => facts.add_edge(
            &scope.node_id,
            targets.iter().next().unwrap(),
            "calls",
            span,
            owner,
        ),
        _ => {
            for target in targets {
                facts.add_edge(
                    &scope.node_id,
                    &target,
                    "possible-calls",
                    span.clone(),
                    owner,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn unresolved_call(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    call: &CallSite,
    method: &str,
    span: Option<crate::SourceSpan>,
    type_canonical: &str,
) {
    let has_derive = index
        .derives
        .get(type_canonical)
        .is_some_and(|derives| !derives.is_empty())
        || !scope.derives.is_empty();
    let reason = if has_derive {
        "generated-target"
    } else if builtin_method(method) {
        "builtin-target"
    } else if generated_unknown_method(method) {
        "generated-target"
    } else {
        "unknown-method"
    };
    facts.add_unresolved(
        &scope.node_id,
        "calls",
        &call.text,
        reason,
        span,
        Some(&file.relative),
        Some(method.to_string()),
        Some(file.namespace.clone()),
    );
}
