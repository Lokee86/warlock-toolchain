//! Immutable IR extracted from parsed Blood sources.
//!
//! The parser drops the tree-sitter `Tree` as soon as this IR is built, so the
//! types here are the only evidence the resolver and emitter consume.

/// Source position span: 1-based lines, 0-based character columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) start_line: usize,
    pub(crate) start_column: usize,
    pub(crate) end_line: usize,
    pub(crate) end_column: usize,
}

/// A statically written Blood type path such as `demo.core.Point` or `Self`.
#[derive(Debug, Clone)]
pub(crate) struct TypeRef {
    pub(crate) text: String,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct ParsedFile {
    pub(crate) relative: String,
    pub(crate) content_id: String,
    /// `namespace a.b.c;` text; empty when the file declares none.
    pub(crate) namespace: String,
    pub(crate) has_error: bool,
    pub(crate) items: Vec<Item>,
}

#[derive(Debug)]
pub(crate) enum Item {
    Type(TypeDecl),
    Trait(ContainerDecl),
    Impl(ImplDecl),
    Function(FnDecl),
    Service(ContainerDecl),
    Layer(LayerDecl),
    Bundle(BundleDecl),
    Const(ConstDecl),
    Test(TestDecl),
}

#[derive(Debug)]
pub(crate) struct MemberDecl {
    pub(crate) name: String,
    pub(crate) type_ref: Option<TypeRef>,
    /// Callee path of a `let` initializer call (`let s = Soup.parse(..)` →
    /// `["Soup", "parse"]`), used to infer the binding type from the callee's
    /// declared return type at resolution time.
    pub(crate) init_call: Option<Vec<String>>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct TypeDecl {
    pub(crate) name: String,
    /// `"struct"`, `"enum"`, or `"type-alias"`.
    pub(crate) blood_kind: &'static str,
    pub(crate) fields: Vec<MemberDecl>,
    pub(crate) variants: Vec<MemberDecl>,
    /// Names passed to `@derive(...)` attributes.
    pub(crate) derives: Vec<String>,
    pub(crate) alias: Option<TypeRef>,
    pub(crate) span: Span,
}

/// `trait` or `service` body (services carry `blood_kind = "service"`).
#[derive(Debug)]
pub(crate) struct ContainerDecl {
    pub(crate) name: String,
    pub(crate) methods: Vec<FnDecl>,
    pub(crate) consts: Vec<MemberDecl>,
    /// `let` members inside service/layer bodies.
    pub(crate) lets: Vec<MemberDecl>,
    pub(crate) shareable: bool,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct ImplDecl {
    pub(crate) trait_ref: TypeRef,
    pub(crate) type_ref: TypeRef,
    pub(crate) methods: Vec<FnDecl>,
    pub(crate) consts: Vec<MemberDecl>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct LayerDecl {
    pub(crate) name: String,
    /// Services listed in `layer name: A, B { ... }`.
    pub(crate) services: Vec<TypeRef>,
    /// Entries of `layer name = { a, b };`.
    pub(crate) bundle: Vec<TypeRef>,
    pub(crate) methods: Vec<FnDecl>,
    pub(crate) lets: Vec<MemberDecl>,
    pub(crate) needs: Vec<TypeRef>,
    pub(crate) fails: Vec<TypeRef>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct BundleDecl {
    pub(crate) name: String,
    pub(crate) items: Vec<TypeRef>,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct ConstDecl {
    pub(crate) name: String,
    pub(crate) type_ref: Option<TypeRef>,
    pub(crate) evidence: Evidence,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct TestDecl {
    pub(crate) name: String,
    /// `"test"` or `"prop"`.
    pub(crate) blood_kind: &'static str,
    pub(crate) provides: Vec<TypeRef>,
    pub(crate) evidence: Evidence,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) struct FnDecl {
    /// Final segment of the declared name (`helper` in `fn Point.helper`).
    pub(crate) name: String,
    /// Receiver prefix (`Point` or `demo.core.Point`) for `fn Point.helper`.
    pub(crate) receiver_prefix: Option<TypeRef>,
    pub(crate) params: Vec<MemberDecl>,
    pub(crate) return_type: Option<TypeRef>,
    pub(crate) needs: Vec<TypeRef>,
    pub(crate) fails: Vec<TypeRef>,
    /// Names passed to `@derive(...)` attributes on this fn.
    pub(crate) derives: Vec<String>,
    pub(crate) evidence: Evidence,
    pub(crate) span: Span,
}

/// Evidence collected from a body-bearing item. Every record resolves against
/// the emitting node's owner file.
#[derive(Debug, Default)]
pub(crate) struct Evidence {
    pub(crate) calls: Vec<CallSite>,
    /// Type references discovered in bodies: let annotations, block parameters,
    /// closure parameters, cast targets, construct heads.
    pub(crate) type_refs: Vec<TypeRef>,
    /// `let` bindings in source order.
    pub(crate) locals: Vec<MemberDecl>,
    pub(crate) accesses: Vec<Access>,
    /// `provide { Provider }` entries.
    pub(crate) provides: Vec<TypeRef>,
    /// `.Variant` implicit enum references.
    pub(crate) implicit_variants: Vec<TypeRef>,
}

#[derive(Debug)]
pub(crate) struct CallSite {
    pub(crate) callee: Callee,
    pub(crate) text: String,
    pub(crate) span: Span,
}

#[derive(Debug)]
pub(crate) enum Callee {
    /// `f(...)` or `a.b.c(...)` where the callee is a plain path.
    Path { segments: Vec<String> },
    /// `recv.m(...)`: receiver path segments plus the method/property name.
    Member {
        receiver: Vec<String>,
        method: String,
    },
    /// Callee is a computed expression (closure result, index, call result).
    Dynamic,
}

#[derive(Debug)]
pub(crate) struct Access {
    pub(crate) write: bool,
    /// Dotted path segments (`x`, `x.count`, `ns.CONST`).
    pub(crate) segments: Vec<String>,
    pub(crate) text: String,
    pub(crate) span: Span,
}

/// Statically parsed `package.blood`.
#[derive(Debug, Default, Clone)]
pub(crate) struct PackageManifest {
    pub(crate) name: Option<String>,
    pub(crate) entry: Option<String>,
    pub(crate) deps: Vec<String>,
    pub(crate) test_deps: Vec<String>,
}

/// Statically parsed `workspace.blood`.
#[derive(Debug, Default)]
pub(crate) struct WorkspaceManifest {
    pub(crate) members: Vec<String>,
}
