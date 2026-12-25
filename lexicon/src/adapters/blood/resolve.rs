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
        Item::Trait(decl) | Item::Service(decl) => {
            declare_trait_or_service(facts, index, decl, matches!(item, Item::Service(_)), package, ns, file, file_id)
        }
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
        member_node(facts, index, "field", &canon, &qn, field, file, &id);
    }
    for variant in &decl.variants {
        let variant_id = member_node(facts, index, "constant", &canon, &qn, variant, file, &id);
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
        member_node(facts, index, "constant", &canon, &qn, konst, file, &id);
    }
    for member in &decl.lets {
        member_node(facts, index, "field", &canon, &qn, member, file, &id);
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
        member_node(facts, index, "field", &canon, &qn, member, file, &id);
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

fn declare_test(facts: &mut Facts, decl: &TestDecl, package: &str, ns: &str, file: &str, file_id: &str) {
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
                .entry(trait_canonical)
                .or_default()
                .push(type_canonical.clone());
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
                    _ => "external-symbol",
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
                    "external-symbol"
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
                                index
                                    .providers
                                    .entry(symbol.canonical.clone())
                                    .or_default()
                                    .push(layer_canonical.clone());
                            }
                            outcome => facts.add_unresolved(
                                &layer_id,
                                "implements",
                                &service.text,
                                if matches!(outcome, Outcome::Ambiguous) {
                                    "ambiguous-target"
                                } else {
                                    "external-symbol"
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
    match index.symbol(package, ns, &type_ref.text) {
        Outcome::Unique(symbol) => {
            facts.add_edge(source, &symbol.id(), "references", span, Some(file));
        }
        outcome => {
            // `Enum.Variant` / `Type.member` references where the leaf is a
            // declared member of the resolved owner.
            let segments: Vec<String> = type_ref
                .text
                .split('.')
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            if segments.len() > 1
                && let MemberResolution::Resolved(ids) = index.member_path(package, ns, &segments)
            {
                for id in ids {
                    facts.add_edge(source, &id, "references", span.clone(), Some(file));
                }
                return;
            }
            facts.add_unresolved(
                source,
                "references",
                &type_ref.text,
                if matches!(outcome, Outcome::Ambiguous) {
                    "ambiguous-target"
                } else {
                    "external-symbol"
                },
                span,
                Some(file),
                Some(type_ref.text.clone()),
                Some(ns.to_string()),
            );
        }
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
            push_method_scopes(scopes, decl.methods, owner_canonical.clone(), "method");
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
            push_method_scopes(scopes, decl.methods, owner_canonical.clone(), "method");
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
) {
    for method in methods {
        scopes.push(Scope {
            node_id: stable_id(kind, &format!("{owner_canonical}::{}", method.name)),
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
        let (type_canonical, dyn_trait) = param
            .type_ref
            .as_ref()
            .map(|t| resolve_type(index, file, scope, &t.text))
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
        locals.insert(
            param.name.clone(),
            LocalInfo {
                id,
                type_canonical,
                dyn_trait,
            },
        );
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
        if let Some(existing) = locals.get_mut(&local.name) {
            existing.type_canonical = None;
            existing.dyn_trait = false;
            continue;
        }
        let (type_canonical, dyn_trait) = local
            .type_ref
            .as_ref()
            .map(|t| resolve_type(index, file, scope, &t.text))
            .unwrap_or_default();
        // `let s = Soup.parse(..)` — no annotation, but the callee's
        // declared return type pins the binding's type.
        let type_canonical = type_canonical.or_else(|| {
            local
                .init_call
                .as_deref()
                .and_then(|path| infer_call_return(index, file, locals, path))
        });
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
        locals.insert(
            local.name.clone(),
            LocalInfo {
                id,
                type_canonical,
                dyn_trait,
            },
        );
        if let Some(type_ref) = &local.type_ref {
            emit_reference(index, file, scope, facts, type_ref);
        }
    }
}

pub(crate) struct LocalInfo {
    pub(crate) id: String,
    pub(crate) type_canonical: Option<String>,
    /// True when the declared type is `dyn Trait` — receiver calls dispatch to
    /// every known local implementor.
    pub(crate) dyn_trait: bool,
}

/// Resolves an unannotated `let` initializer callee to its declared return
/// type's canonical, e.g. `let s = Soup.parse(..)` → `Soup`. Conservative:
/// only unique, locally-declared callees with resolvable return types count.
fn infer_call_return(
    index: &Index,
    file: &FileScope,
    locals: &BTreeMap<String, LocalInfo>,
    path: &[String],
) -> Option<String> {
    let mut ids: Vec<String> = Vec::new();
    match path {
        [name] => {
            if let Outcome::Unique(symbol) = index.symbol(&file.package, &file.namespace, name)
                && symbol.kind == "function"
            {
                ids.push(symbol.id());
            }
        }
        _ => {
            // `x.m(..)` on a previously typed local.
            if path.len() == 2
                && let Some(type_canonical) = locals
                    .get(&path[0])
                    .and_then(|local| local.type_canonical.as_ref())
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
            // `ns.sub.f(..)` — all but the last segment form a namespace.
            if ids.is_empty() {
                let (last, prefix) = path.split_last()?;
                if let Outcome::Unique(symbol) =
                    index.symbol(&file.package, &prefix.join("."), last)
                    && symbol.kind == "function"
                {
                    ids.push(symbol.id());
                }
            }
        }
    }
    for id in ids {
        if let Some((text, package, ns)) = index.returns.get(&id)
            && let Outcome::Unique(symbol) = index.symbol(package, ns, text)
        {
            return Some(symbol.canonical.clone());
        }
    }
    None
}

/// `Self`, `dyn T`, `view T`, or a dotted type path → (canonical, is_dyn).
fn resolve_type(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    text: &str,
) -> (Option<String>, bool) {
    let text = text.trim();
    if text == "Self" {
        return (scope.self_type.clone(), false);
    }
    let (stripped, is_dyn) = if let Some(inner) = text.strip_prefix("dyn ") {
        (inner.trim(), true)
    } else if let Some(inner) = text.strip_prefix("view ") {
        (inner.trim(), false)
    } else {
        (text, false)
    };
    match index.symbol(&file.package, &file.namespace, stripped) {
        Outcome::Unique(symbol) => (Some(symbol.canonical.clone()), is_dyn),
        _ => (None, false),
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
    match index.symbol(&file.package, &file.namespace, &type_ref.text) {
        Outcome::Unique(symbol) => {
            facts.add_edge(
                &scope.node_id,
                &symbol.id(),
                "references",
                span,
                Some(&file.relative),
            );
        }
        outcome => {
            // `Enum.Variant` / `Type.member` references where the leaf is a
            // declared member of the resolved owner.
            let segments: Vec<String> = type_ref
                .text
                .split('.')
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .collect();
            if segments.len() > 1
                && let MemberResolution::Resolved(ids) =
                    index.member_path(&file.package, &file.namespace, &segments)
            {
                for id in ids {
                    facts.add_edge(
                        &scope.node_id,
                        &id,
                        "references",
                        span.clone(),
                        Some(&file.relative),
                    );
                }
                return;
            }
            facts.add_unresolved(
                &scope.node_id,
                "references",
                &type_ref.text,
                if matches!(outcome, Outcome::Ambiguous) {
                    "ambiguous-target"
                } else {
                    "external-symbol"
                },
                span,
                Some(&file.relative),
                Some(type_ref.text.clone()),
                Some(file.namespace.clone()),
            );
        }
    }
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
            "external-symbol",
            span,
            Some(&file.relative),
            Some(variant.text.clone()),
            Some(file.namespace.clone()),
        ),
        _ => facts.add_unresolved(
            &scope.node_id,
            "references",
            &variant.text,
            "ambiguous-variant",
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
                "dynamic-call",
                span,
                owner,
                None,
                Some(file.namespace.clone()),
            );
        }
        Callee::Path { segments } => {
            if segments.len() == 1 {
                let name = &segments[0];
                if name == "self" || name == "Self" {
                    return;
                }
                if locals.contains_key(name) {
                    facts.add_unresolved(
                        &scope.node_id,
                        "calls",
                        &call.text,
                        "closure-call",
                        span,
                        owner,
                        Some(name.clone()),
                        Some(file.namespace.clone()),
                    );
                    return;
                }
                match index.symbol(&file.package, &file.namespace, name) {
                    Outcome::Unique(symbol) if symbol.kind == "function" => {
                        facts.add_edge(&scope.node_id, &symbol.id(), "calls", span, owner);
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
                        Some(name.clone()),
                        Some(file.namespace.clone()),
                    ),
                    Outcome::Missing => facts.add_unresolved(
                        &scope.node_id,
                        "calls",
                        &call.text,
                        "external-symbol",
                        span,
                        owner,
                        Some(name.clone()),
                        Some(file.namespace.clone()),
                    ),
                }
                return;
            }
            // Qualified call `ns.f(...)`.
            match index.symbol(&file.package, &file.namespace, &segments.join(".")) {
                Outcome::Unique(symbol) if symbol.kind == "function" => {
                    facts.add_edge(&scope.node_id, &symbol.id(), "calls", span, owner);
                }
                Outcome::Unique(symbol) => {
                    facts.add_edge(&scope.node_id, &symbol.id(), "references", span, owner);
                }
                outcome => facts.add_unresolved(
                    &scope.node_id,
                    "calls",
                    &call.text,
                    if matches!(outcome, Outcome::Ambiguous) {
                        "ambiguous-target"
                    } else {
                        "external-symbol"
                    },
                    span,
                    owner,
                    segments.last().cloned(),
                    segments.split_last().map(|(_, p)| p.join(".")),
                ),
            }
        }
        Callee::Member { receiver, method } => {
            resolve_member_call(
                index, file, scope, locals, facts, call, receiver, method, span,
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
            "dynamic-call",
            span,
            owner,
            Some(method.to_string()),
            Some(file.namespace.clone()),
        );
        return;
    }
    if receiver.len() == 1 && receiver[0] == "Self" {
        if let Some(self_type) = &scope.self_type {
            emit_method_dispatch(
                index, file, scope, facts, call, self_type, method, span, false,
            );
        } else {
            facts.add_unresolved(
                &scope.node_id,
                "calls",
                &call.text,
                "external-symbol",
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
            index, file, scope, locals, facts, call, &receiver[0], method, span,
        );
        return;
    }
    // Multi-segment receiver: `ns.Type.m(...)` or `ns1.ns2.f(...)`.
    resolve_qualified_receiver(index, file, scope, facts, call, receiver, method, span);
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
        match &local.type_canonical {
            Some(type_canonical) => emit_method_dispatch(
                index,
                file,
                scope,
                facts,
                call,
                type_canonical,
                method,
                span,
                local.dyn_trait,
            ),
            None => facts.add_unresolved(
                &scope.node_id,
                "calls",
                &call.text,
                "untyped-receiver",
                span,
                owner,
                Some(method.to_string()),
                Some(file.namespace.clone()),
            ),
        }
        return;
    }
    // 2) `PortProbe.Taken(...)`: `name.method` may be one declared dotted
    // name (e.g. `layer PortProbe.Taken`) rather than member dispatch.
    if let Outcome::Unique(symbol) =
        index.symbol(&file.package, &file.namespace, &format!("{name}.{method}"))
        && matches!(symbol.kind, "module" | "type" | "interface" | "trait")
    {
        facts.add_edge(&scope.node_id, &symbol.id(), "calls", span, owner);
        return;
    }
    // 3) Static `Type.method(...)`, `Service.op(...)`, `layer.op(...)`.
    match index.symbol(&file.package, &file.namespace, name) {
        Outcome::Unique(symbol) => dispatch_named_receiver(
            index, file, scope, facts, call, symbol, method, span,
        ),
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
                        facts.add_edge(&scope.node_id, &symbol.id(), "calls", span, owner);
                    }
                    _ => facts.add_unresolved(
                        &scope.node_id,
                        "calls",
                        &call.text,
                        "external-symbol",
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
                "external-symbol",
                span,
                owner,
                Some(method.to_string()),
                Some(file.namespace.clone()),
            );
        }
    }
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
            "untyped-receiver",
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
    facts: &mut Facts,
    call: &CallSite,
    receiver: &[String],
    method: &str,
    span: Option<crate::SourceSpan>,
) {
    let owner = Some(file.relative.as_str());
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
                "external-symbol",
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
                    facts.add_edge(&scope.node_id, &symbol.id(), "calls", span, owner);
                }
                _ => facts.add_unresolved(
                    &scope.node_id,
                    "calls",
                    &call.text,
                    "external-symbol",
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
        emit_dyn_dispatch(index, file, scope, facts, call, type_canonical, method, span);
        return;
    }
    let direct = index.methods_on(type_canonical, method);
    match direct.len() {
        1 => {
            facts.add_edge(&scope.node_id, &direct[0], "calls", span, owner);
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
        _ => emit_indirect_dispatch(index, file, scope, facts, call, type_canonical, method, span),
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
        _ => {
            match index.fields_on(type_canonical, method).as_slice() {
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
                [single] => facts.add_edge(&scope.node_id, single, "calls", span, owner),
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
            }
        }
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
    facts.add_unresolved(
        &scope.node_id,
        "calls",
        &call.text,
        if has_derive {
            "derive-generated"
        } else {
            "unknown-method"
        },
        span,
        Some(&file.relative),
        Some(method.to_string()),
        Some(file.namespace.clone()),
    );
}
