//! tree-sitter CST → compact IR extraction for Blood sources.
//!
//! Runs inside parse workers; the `Tree` is dropped by the caller right after.

use tree_sitter::{Node, Tree};

use super::model::*;

pub(crate) fn extract(text: &str, tree: &Tree, relative: &str) -> (String, bool, Vec<Item>) {
    let cursor = Extract { text };
    let root = tree.root_node();
    let has_error = root.has_error();
    let mut namespace = String::new();
    let mut items = Vec::new();
    let mut walk = root.walk();
    for child in root.named_children(&mut walk) {
        if child.kind() == "namespace_item" {
            namespace = cursor.name_path(child).join(".");
            continue;
        }
        if let Some(item) = cursor.item(child, relative) {
            items.push(item);
        }
    }
    (namespace, has_error, items)
}

struct Extract<'a> {
    text: &'a str,
}

impl Extract<'_> {
    fn node_text(&self, node: Node) -> String {
        node.utf8_text(self.text.as_bytes())
            .unwrap_or("")
            .to_string()
    }

    fn span(&self, node: Node) -> Span {
        Span {
            start_line: node.start_position().row + 1,
            start_column: node.start_position().column,
            end_line: node.end_position().row + 1,
            end_column: node.end_position().column,
        }
    }

    fn type_ref(&self, node: Node) -> TypeRef {
        TypeRef {
            text: normalize_ws(&self.node_text(node)),
            span: self.span(node),
        }
    }

    /// Named `identifier`/`raw_identifier` children of a `_bare_path`-backed
    /// `name` field, e.g. `["Point", "helper"]` for `fn Point.helper`.
    fn name_segments(&self, node: Node) -> Vec<String> {
        let mut cursor = node.walk();
        node.children_by_field_name("name", &mut cursor)
            .filter(|child| child.is_named())
            .map(|child| self.node_text(child))
            .collect()
    }

    /// Identifiers directly under a node (used for `namespace_item` and
    /// `brace_list` contents).
    fn name_path(&self, node: Node) -> Vec<String> {
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .filter(|child| matches!(child.kind(), "identifier" | "raw_identifier"))
            .map(|child| self.node_text(child))
            .collect()
    }

    fn field<'tree>(&self, node: Node<'tree>, name: &str) -> Option<Node<'tree>> {
        node.child_by_field_name(name)
            .filter(|child| !child.is_missing())
    }

    /// `brace_list` entries are hidden `_bare_path` nodes: their name segments
    /// flatten into siblings, so `sql.Db, std.sys.Fs` arrives as
    /// `sql Db std sys Fs` separated by unnamed `.`/`,` tokens. Regroup
    /// segments into dotted paths so each entry is one `TypeRef`.
    fn brace_list_refs(&self, node: Option<Node>) -> Vec<TypeRef> {
        let Some(list) = node else {
            return Vec::new();
        };
        let mut refs = Vec::new();
        let mut segments: Vec<String> = Vec::new();
        let mut span: Option<Span> = None;
        let mut cursor = list.walk();
        for child in list.children(&mut cursor) {
            if child.is_named() {
                if matches!(child.kind(), "identifier" | "raw_identifier") {
                    if segments.is_empty() {
                        span = Some(self.span(child));
                    }
                    segments.push(self.node_text(child));
                }
            } else if self.node_text(child) == "," && !segments.is_empty() {
                refs.push(TypeRef {
                    text: segments.join("."),
                    span: span.take().unwrap_or_else(|| self.span(list)),
                });
                segments.clear();
            }
        }
        if !segments.is_empty() {
            refs.push(TypeRef {
                text: segments.join("."),
                span: span.unwrap_or_else(|| self.span(list)),
            });
        }
        refs
    }

    fn attributes(&self, node: Node) -> (Vec<String>, Vec<String>) {
        // Returns (all attribute names, derive argument names).
        let mut names = Vec::new();
        let mut derives = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != "attribute" {
                continue;
            }
            let attr_name = self.name_path(child).first().cloned().unwrap_or_default();
            let mut inner = child.walk();
            for argument in child
                .named_children(&mut inner)
                .filter(|c| c.kind() == "attribute_argument")
            {
                if attr_name == "derive" {
                    derives.push(self.node_text(argument).replace([' ', '\n'], ""));
                }
            }
            names.push(attr_name);
        }
        (names, derives)
    }

    fn item(&self, node: Node, relative: &str) -> Option<Item> {
        match node.kind() {
            "struct_item" | "enum_item" | "type_item" => Some(Item::Type(self.type_decl(node))),
            "trait_item" => Some(Item::Trait(self.container(node))),
            "impl_item" => Some(self.impl_decl(node)),
            "fn_item" => Some(Item::Function(self.fn_decl(node))),
            "service_item" => Some(Item::Service(self.container(node))),
            "layer_item" => Some(self.layer_decl(node)),
            "bundle_item" => Some(Item::Bundle(self.bundle_decl(node))),
            "const_item" => Some(Item::Const(self.const_decl(node))),
            "test_item" => Some(Item::Test(self.test_decl(node))),
            _ => {
                // Partial items from error recovery still surface.
                if node.is_error() || node.has_error() {
                    let _ = relative;
                }
                None
            }
        }
    }

    fn type_decl(&self, node: Node) -> TypeDecl {
        let blood_kind = match node.kind() {
            "enum_item" => "enum",
            "type_item" => "type-alias",
            _ => "struct",
        };
        let name = self.name_segments(node).join(".");
        let (_, derives) = self.attributes(node);
        let mut fields = Vec::new();
        let mut variants = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "field" => fields.push(self.member(child)),
                "variant" => variants.push(self.member(child)),
                _ => {}
            }
        }
        // Variants may nest field blocks; keep those fields as variant payload.
        let alias = self.field(node, "value").map(|value| self.type_ref(value));
        TypeDecl {
            name,
            blood_kind,
            fields,
            variants,
            derives,
            alias,
            span: self.span(node),
        }
    }

    fn member(&self, node: Node) -> MemberDecl {
        let name = self
            .field(node, "name")
            .map(|name| self.node_text(name))
            .or_else(|| self.name_segments(node).last().cloned())
            .unwrap_or_default();
        let type_ref = self.field(node, "type").map(|value| self.type_ref(value));
        MemberDecl {
            name,
            type_ref,
            init_call: None,
            iter_source: None,
            iter_call: None,
            alias_source: None,
            container: None,
            coalesce: false,
            span: self.span(node),
        }
    }

    /// `trait` / `service` bodies.
    fn container(&self, node: Node) -> ContainerDecl {
        let name = self.name_segments(node).join(".");
        let shareable =
            node.kind() == "service_item" && self.node_text(node).starts_with("shareable");
        let mut methods = Vec::new();
        let mut consts = Vec::new();
        let mut lets = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "fn_item" => methods.push(self.fn_decl(child)),
                "const_item" => consts.push(self.member(child)),
                "let_member" => lets.push(self.member(child)),
                _ => {}
            }
        }
        ContainerDecl {
            name,
            methods,
            consts,
            lets,
            shareable,
            span: self.span(node),
        }
    }

    fn impl_decl(&self, node: Node) -> Item {
        let trait_ref = self
            .field(node, "trait")
            .map(|value| self.type_ref(value))
            .unwrap_or(TypeRef {
                text: String::new(),
                span: self.span(node),
            });
        let type_ref = self
            .field(node, "type")
            .map(|value| self.type_ref(value))
            .unwrap_or(TypeRef {
                text: String::new(),
                span: self.span(node),
            });
        let mut methods = Vec::new();
        let mut consts = Vec::new();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "fn_item" => methods.push(self.fn_decl(child)),
                "const_item" => consts.push(self.member(child)),
                _ => {}
            }
        }
        Item::Impl(ImplDecl {
            trait_ref,
            type_ref,
            methods,
            consts,
            span: self.span(node),
        })
    }

    fn layer_decl(&self, node: Node) -> Item {
        let name = self.name_segments(node).join(".");
        let mut services = Vec::new();
        let mut bundle = Vec::new();
        let mut params = Vec::new();
        let mut methods = Vec::new();
        let mut lets = Vec::new();
        let mut needs = Vec::new();
        let mut fails = Vec::new();
        {
            let mut cursor = node.walk();
            for service in node.children_by_field_name("service", &mut cursor) {
                services.push(self.type_ref(service));
            }
        }
        if let Some(bundle_list) = self.field(node, "bundle") {
            bundle = self.brace_list_refs(Some(bundle_list));
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "fn_item" => methods.push(self.fn_decl(child)),
                "let_member" => lets.push(self.member(child)),
                "needs_clause" => {
                    needs = self.brace_list_refs(child.named_child(0));
                }
                "fails_clause" => {
                    fails = self.clause_refs(child);
                }
                "parameters" => {
                    let mut inner = child.walk();
                    for parameter in child
                        .named_children(&mut inner)
                        .filter(|p| p.kind() == "parameter")
                    {
                        params.push(self.member(parameter));
                    }
                }
                _ => {}
            }
        }
        Item::Layer(LayerDecl {
            name,
            params,
            services,
            bundle,
            methods,
            lets,
            needs,
            fails,
            span: self.span(node),
        })
    }

    fn bundle_decl(&self, node: Node) -> BundleDecl {
        let name = self.name_segments(node).join(".");
        let items = self
            .field(node, "items")
            .map(|list| self.brace_list_refs(Some(list)))
            .unwrap_or_default();
        BundleDecl {
            name,
            items,
            span: self.span(node),
        }
    }

    fn const_decl(&self, node: Node) -> ConstDecl {
        let name = self.name_segments(node).join(".");
        let type_ref = self.field(node, "type").map(|value| self.type_ref(value));
        let mut evidence = Evidence::default();
        if let Some(value) = self.field(node, "value") {
            self.expr(value, &mut evidence);
        }
        ConstDecl {
            name,
            type_ref,
            evidence,
            span: self.span(node),
        }
    }

    fn test_decl(&self, node: Node) -> TestDecl {
        let name = self
            .field(node, "name")
            .map(|value| unquote(&self.node_text(value)))
            .unwrap_or_default();
        let blood_kind: &'static str = if self.node_text(node).starts_with("prop") {
            "prop"
        } else {
            "test"
        };
        let mut evidence = Evidence::default();
        let mut provides = Vec::new();
        let body = self.field(node, "body");
        let guard = self.field(node, "guard");
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                // `_provide_list` entries land as plain expr children after the
                // `provide` keyword and before the body block.
                "primary"
                | "path"
                | "member_expr"
                | "construct_expr"
                | "generic_call_expr"
                | "applied_member_expr"
                | "call_expr" => {
                    if Some(child) == body || Some(child) == guard {
                        continue;
                    }
                    provides.push(self.type_ref(child));
                }
                _ => {}
            }
        }
        if let Some(body) = self.field(node, "body") {
            self.block(body, &mut evidence);
        }
        TestDecl {
            name,
            blood_kind,
            provides,
            evidence,
            span: self.span(node),
        }
    }

    fn clause_refs(&self, clause: Node) -> Vec<TypeRef> {
        // `fails_clause` allows a bare `path` form; `needs` always brace_list.
        let mut cursor = clause.walk();
        clause
            .named_children(&mut cursor)
            .flat_map(|child| match child.kind() {
                "brace_list" => self.brace_list_refs(Some(child)),
                "path" | "type_path" => vec![self.type_ref(child)],
                _ => Vec::new(),
            })
            .collect()
    }

    fn fn_decl(&self, node: Node) -> FnDecl {
        let segments = self.name_segments(node);
        let (receiver_prefix, name) = if segments.len() > 1 {
            // The span covers the prefix segments up to the last `.`+name.
            let name = segments.last().cloned().unwrap_or_default();
            let prefix_text = segments[..segments.len() - 1].join(".");
            (
                Some(TypeRef {
                    text: prefix_text,
                    span: self.span(node),
                }),
                name,
            )
        } else {
            (None, segments.first().cloned().unwrap_or_default())
        };
        let mut params = Vec::new();
        if let Some(parameters) = self.field(node, "parameters") {
            let mut cursor = parameters.walk();
            for parameter in parameters
                .named_children(&mut cursor)
                .filter(|child| child.kind() == "parameter")
            {
                params.push(self.member(parameter));
            }
        }
        let return_type = self.field(node, "return").map(|value| self.type_ref(value));
        let mut needs = Vec::new();
        let mut fails = Vec::new();
        let mut evidence = Evidence::default();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "needs_clause" => needs = self.clause_refs(child),
                "fails_clause" => fails = self.clause_refs(child),
                "where_clause" | "requires_clause" | "ensures_clause" | "from_clause" => {
                    self.expr(child, &mut evidence);
                }
                "block" => {
                    self.block(child, &mut evidence);
                }
                _ => {
                    // `=` expression bodies land as a bare expr child.
                    if !matches!(
                        child.kind(),
                        "identifier"
                            | "raw_identifier"
                            | "parameters"
                            | "attribute"
                            | "pin"
                            | "visibility"
                            | "type_parameters"
                            | "type_path"
                            | "scalar_type"
                            | "self_type"
                            | "view_type"
                            | "dyn_type"
                            | "closure_type"
                            | "single_closure_type"
                            | "pipe_closure_type"
                            | "fn_type"
                            | "tuple_type"
                            | "slice_type"
                            | "array_type"
                            | "dollar_hole"
                    ) {
                        self.expr(child, &mut evidence);
                    }
                }
            }
        }
        let (_, derives) = self.attributes(node);
        FnDecl {
            name,
            receiver_prefix,
            params,
            return_type,
            needs,
            fails,
            derives,
            evidence,
            span: self.span(node),
        }
    }

    fn block(&self, block: Node, evidence: &mut Evidence) {
        let children: Vec<Node> = {
            let mut cursor = block.walk();
            block.named_children(&mut cursor).collect()
        };
        for (index, child) in children.iter().enumerate() {
            let before = evidence.handlers.len();
            match child.kind() {
                "block_params" => self.block_params(*child, evidence),
                _ => self.expr(*child, evidence),
            }
            // `semantic-facts-v1` statement pairing: the statement following a
            // handler-bearing one classifies the handled errors' disposition.
            if let Some(next) = children.get(index + 1) {
                self.attach_handler_flow(*child, *next, evidence, before);
            }
        }
    }

    fn block_params(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        for param in node.named_children(&mut cursor) {
            if matches!(param.kind(), "identifier" | "raw_identifier") {
                evidence.locals.push(MemberDecl {
                    name: self.node_text(param),
                    type_ref: self.field(param, "type").map(|t| self.type_ref(t)),
                    init_call: None,
                    iter_source: None,
                    iter_call: None,
                    alias_source: None,
                    container: None,
                    coalesce: false,
                    span: self.span(param),
                });
            }
        }
    }

    /// Attaches `error-flow:*` evidence to handlers recorded on `current`'s
    /// own arms (nested handlers belong to their own blocks' pairings).
    fn attach_handler_flow(
        &self,
        current: Node,
        next: Node,
        evidence: &mut Evidence,
        before: usize,
    ) {
        let Some(flow) = super::semantic::flow_after(next, self.text) else {
            return;
        };
        let inner = if current.kind() == "statement" {
            current.named_child(0).unwrap_or(current)
        } else {
            current
        };
        if !matches!(
            inner.kind(),
            "try_expr" | "catch_expr" | "match_expr" | "let_statement"
        ) {
            return;
        }
        let mut cursor = inner.walk();
        let mut starts = Vec::new();
        for child in inner.named_children(&mut cursor) {
            if matches!(child.kind(), "catch_arm" | "match_arm") {
                let span = self.span(child);
                starts.push((span.start_line, span.start_column));
            }
        }
        if let Some(otherwise) = self.field(inner, "otherwise") {
            let span = self.span(otherwise);
            starts.push((span.start_line, span.start_column));
        }
        if starts.is_empty() {
            return;
        }
        let evidence_span = self.span(next);
        for handler in &mut evidence.handlers[before..] {
            if handler.actions.is_empty()
                && starts.contains(&(handler.span.start_line, handler.span.start_column))
            {
                handler.flows.push((flow, evidence_span));
            }
        }
    }

    fn let_statement(&self, node: Node, evidence: &mut Evidence) {
        let pattern = self.field(node, "pattern");
        let type_ann = self.field(node, "type").map(|t| self.type_ref(t));
        if let Some(pattern) = pattern
            && let Some(segments) = self.path_segments(pattern)
            && segments.len() == 1
            && segments[0] != "_"
        {
            let inferred = type_ann.clone().or_else(|| {
                self.field(node, "value")
                    .and_then(|value| self.construct_head(value))
            });
            let sources = self.init_sources(node, inferred.is_some());
            evidence.locals.push(MemberDecl {
                name: segments[0].clone(),
                type_ref: inferred,
                init_call: sources.init_call,
                iter_source: sources.iter_source,
                iter_call: None,
                alias_source: sources.alias_source,
                container: None,
                coalesce: sources.coalesce,
                span: self.span(pattern),
            });
            if let Some(value) = self.field(node, "value") {
                self.expr(value, evidence);
            }
            if let Some(otherwise) = self.field(node, "otherwise") {
                evidence
                    .handlers
                    .push(super::semantic::handler(node, Some(otherwise), self.text));
                self.block(otherwise, evidence);
            }
            return;
        }
        // Destructuring or missing pattern: bind each pattern identifier as a
        // local — `.Some(t)`/`Ok(r)`/`Err(e)` arms draw the container's type
        // argument when the bound value's type is statically known.
        if let Some(pattern) = pattern {
            let scrutinee = self
                .field(node, "value")
                .and_then(|value| self.scrutinee_of_expr(value));
            self.bind_pattern(pattern, evidence, scrutinee.as_ref());
        }
        if let Some(value) = self.field(node, "value") {
            self.expr(value, evidence);
        }
        if let Some(otherwise) = self.field(node, "otherwise") {
            evidence
                .handlers
                .push(super::semantic::handler(node, Some(otherwise), self.text));
            self.block(otherwise, evidence);
        }
    }

    /// Initializer evidence for a plain `let x = <expr>`: the callee path
    /// (`let s = Soup.parse(..)`), an indexed container (`let e = items[i]`),
    /// or an alias path (`let y = x.f`) — plus whether the value is an
    /// `a ?? b` coalesce whose `Option<T>` unwraps at resolution time.
    /// `let x = a ?? b` lets `a` drive inference; `let x = try { .. } catch
    /// { .. }` lets the try block's tail drive it.
    fn init_sources(&self, node: Node, annotated: bool) -> InitSources {
        let value = self.field(node, "value");
        let coalesce_left = value.and_then(|v| self.coalesce_left(v));
        let init_value = coalesce_left
            .or(value)
            .map(|v| self.try_body_tail(v).unwrap_or(v));
        let init_call = if annotated {
            None
        } else {
            init_value.and_then(|value| self.call_path(value))
        };
        let iter_source = if annotated || init_call.is_some() {
            None
        } else {
            init_value.and_then(|value| self.index_source(value))
        };
        let alias_source = if annotated || init_call.is_some() || iter_source.is_some() {
            None
        } else {
            init_value.and_then(|value| self.member_chain_receiver(value))
        };
        InitSources {
            init_call,
            iter_source,
            alias_source,
            coalesce: coalesce_left.is_some(),
        }
    }

    /// The `Option`/`Result`/`fails` container a destructured binding draws
    /// its type from — a scrutinee path (`opt`, `self.opt`), a call
    /// (`f(..)`), a `try` result (`try f(..)` → `Result<T>`), or the
    /// enclosing `fails` clause for `catch` bindings.
    fn scrutinee_of_expr(&self, node: Node) -> Option<Scrutinee> {
        let mut node = node;
        let mut try_wrap = false;
        loop {
            match node.kind() {
                "primary" | "paren_expr" | "question_expr" => {
                    node = node.named_child(0)?;
                }
                // `(expr)` parses as a one-element `tuple_expr`.
                "tuple_expr" if node.named_child_count() == 1 => {
                    node = node.named_child(0)?;
                }
                "try_result_expr" => {
                    try_wrap = true;
                    node = self.field(node, "operand")?;
                }
                _ => break,
            }
        }
        if let Some(path) = self.call_path(node) {
            return Some(Scrutinee::Value {
                source: path,
                call: true,
                try_wrap,
            });
        }
        self.member_chain_receiver(node)
            .map(|source| Scrutinee::Value {
                source,
                call: false,
                try_wrap,
            })
    }

    /// `(receiver path, method)` of a `for` iterable call —
    /// `for e in m.values_view()` → `(["m"], "values_view")`.
    fn iterable_call(&self, node: Node) -> Option<(Vec<String>, String)> {
        let mut node = node;
        loop {
            match node.kind() {
                "primary" | "paren_expr" | "question_expr" | "unary_expr" => {
                    node = node.named_child(0)?;
                }
                "tuple_expr" if node.named_child_count() == 1 => {
                    node = node.named_child(0)?;
                }
                _ => break,
            }
        }
        if !matches!(node.kind(), "call_expr" | "generic_call_expr") {
            return None;
        }
        self.field(node, "function")
            .and_then(|function| self.member_chain(function))
    }

    /// Indexed container of `let x = coll[i]` (`coll`, `self.items`).
    fn index_source(&self, node: Node) -> Option<Vec<String>> {
        let mut node = node;
        loop {
            match node.kind() {
                "primary" | "paren_expr" | "question_expr" => {
                    node = node.named_child(0)?;
                }
                "tuple_expr" if node.named_child_count() == 1 => {
                    node = node.named_child(0)?;
                }
                _ => break,
            }
        }
        if node.kind() == "index_expr" {
            return self
                .field(node, "object")
                .and_then(|object| self.member_chain_receiver(object));
        }
        None
    }

    /// `a ?? b` (`binary_expr` with a `??` operator) — the left operand,
    /// whose `Option` payload the `let` binding draws.
    fn coalesce_left<'a>(&self, node: Node<'a>) -> Option<Node<'a>> {
        if node.kind() != "binary_expr" {
            return None;
        }
        let mut cursor = node.walk();
        let is_coalesce = node
            .children(&mut cursor)
            .any(|child| !child.is_named() && self.node_text(child) == "??");
        if is_coalesce {
            self.field(node, "left")
        } else {
            None
        }
    }

    /// `try { a; b? } catch { .. }` — the try block's tail expression,
    /// whose type the `let` binding draws when inference succeeds.
    fn try_body_tail<'a>(&self, node: Node<'a>) -> Option<Node<'a>> {
        if node.kind() != "try_expr" {
            return None;
        }
        let body = self.field(node, "body")?;
        let mut cursor = body.walk();
        let tail = body.named_children(&mut cursor).last()?;
        // Block children are `statement` wrappers around the real expr.
        if tail.kind() == "statement" {
            let mut inner = tail.walk();
            tail.named_children(&mut inner).next()
        } else {
            Some(tail)
        }
    }

    /// Identifiers bound by destructuring patterns (`let (a, b)`,
    /// `let .Some(v)`, `match` arm heads, `x is Pattern`) become locals.
    /// `scrutinee` describes the matched value so `.Some(v)`/`Ok(r)`/`Err(e)`
    /// bindings can draw the container's type argument at resolution time.
    /// Constructor heads still emit type/variant references and non-binding
    /// subexpressions still emit their usual evidence.
    fn bind_pattern(&self, node: Node, evidence: &mut Evidence, scrutinee: Option<&Scrutinee>) {
        match node.kind() {
            "primary" | "tuple_expr" => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    self.bind_pattern(child, evidence, scrutinee);
                }
            }
            "argument" => {
                if let Some(value) = self.field(node, "value") {
                    self.bind_pattern(value, evidence, scrutinee);
                }
            }
            "path" => self.pattern_path(node, evidence, scrutinee),
            "implicit_variant" => {
                let variant = node
                    .named_child(0)
                    .map(|n| self.node_text(n))
                    .unwrap_or_default();
                if !variant.is_empty() {
                    evidence.implicit_variants.push(TypeRef {
                        text: variant,
                        span: self.span(node),
                    });
                }
            }
            "call_expr" | "generic_call_expr" => self.pattern_call(node, evidence, scrutinee),
            "construct_expr" => self.pattern_construct(node, evidence),
            "binary_expr" => {
                // Or-patterns `.A | .B`.
                if let Some(left) = self.field(node, "left") {
                    self.bind_pattern(left, evidence, scrutinee);
                }
                if let Some(right) = self.field(node, "right") {
                    self.bind_pattern(right, evidence, scrutinee);
                }
            }
            _ => self.expr(node, evidence),
        }
    }

    /// A `path` in binding position: lowercase single segments bind locals,
    /// uppercase ones and qualified paths are variant/type references.
    fn pattern_path(&self, node: Node, evidence: &mut Evidence, scrutinee: Option<&Scrutinee>) {
        if let Some(segments) = self.path_segments(node) {
            if segments.len() == 1 {
                let name = &segments[0];
                if name == "_" {
                    // Wildcard discards bind nothing.
                } else if name.chars().next().is_some_and(|c| c.is_lowercase()) {
                    evidence.locals.push(MemberDecl {
                        name: name.clone(),
                        type_ref: None,
                        init_call: None,
                        iter_source: None,
                        iter_call: None,
                        alias_source: None,
                        container: scrutinee.map(|s| s.container("")),
                        coalesce: false,
                        span: self.span(node),
                    });
                } else {
                    // Uppercase single segments are bare variant/type
                    // references, not bindings (`match r { Closed => }`).
                    evidence.implicit_variants.push(TypeRef {
                        text: segments.join("."),
                        span: self.span(node),
                    });
                }
            } else {
                evidence.type_refs.push(TypeRef {
                    text: segments.join("."),
                    span: self.span(node),
                });
            }
        }
    }

    /// Pattern call `.Some(v)` / `Point(x, y)`: the callee is the constructor,
    /// each argument is a sub-pattern. A directly-bound ident (`Ok(r)`)
    /// records the container so its type can draw the variant's type argument.
    fn pattern_call(&self, node: Node, evidence: &mut Evidence, scrutinee: Option<&Scrutinee>) {
        let mut variant = String::new();
        if let Some(function) = self.field(node, "function") {
            variant = self.pattern_variant(function);
            self.pattern_head(function, evidence);
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() != "argument" {
                continue;
            }
            match self.bound_ident(child) {
                Some(name) => evidence.locals.push(MemberDecl {
                    name,
                    type_ref: None,
                    init_call: None,
                    iter_source: None,
                    iter_call: None,
                    alias_source: None,
                    container: scrutinee.map(|s| s.container(&variant)),
                    coalesce: false,
                    span: self.span(child),
                }),
                // Nested patterns (`Ok((a, b))`) stay untyped — the payload's
                // shape is not statically known.
                None => self.bind_pattern(child, evidence, None),
            }
        }
    }

    /// The constructor name a call-pattern applies (`Ok`, `.Some`,
    /// `sql.BatchOut.Exec` → `Exec`); empty when not statically named.
    fn pattern_variant(&self, node: Node) -> String {
        match node.kind() {
            "primary" | "paren_expr" | "question_expr" => {
                let mut cursor = node.walk();
                node.named_children(&mut cursor)
                    .next()
                    .map(|inner| self.pattern_variant(inner))
                    .unwrap_or_default()
            }
            "implicit_variant" => node
                .named_child(0)
                .map(|n| self.node_text(n))
                .unwrap_or_default(),
            "member_expr" | "applied_member_expr" => self
                .member_chain(node)
                .map(|(_, property)| property)
                .unwrap_or_default(),
            _ => self
                .path_segments(node)
                .and_then(|segments| segments.last().cloned())
                .unwrap_or_default(),
        }
    }

    /// `argument(path)` where the pattern is a single lowercase binding name.
    fn bound_ident(&self, node: Node) -> Option<String> {
        let value = if node.kind() == "argument" {
            self.field(node, "value")?
        } else {
            node
        };
        let segments = self.path_segments(value)?;
        (segments.len() == 1
            && segments[0] != "_"
            && segments[0].chars().next().is_some_and(|c| c.is_lowercase()))
        .then(|| segments[0].clone())
    }

    /// `.Data { count }` / `Wrapper { inner: i }`: the head is the constructor,
    /// initializers bind their value (or their field name in shorthand form).
    fn pattern_construct(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "field_initializer" {
                match self.field(child, "value") {
                    // Field binds draw the payload's field type, not the
                    // variant's type argument — no container.
                    Some(value) => self.bind_pattern(value, evidence, None),
                    None => {
                        if let Some(name) = self.field(child, "name") {
                            let text = self.node_text(name);
                            if text != "_" {
                                evidence.locals.push(MemberDecl {
                                    name: text,
                                    type_ref: None,
                                    init_call: None,
                                    iter_source: None,
                                    iter_call: None,
                                    alias_source: None,
                                    container: None,
                                    coalesce: false,
                                    span: self.span(name),
                                });
                            }
                        }
                    }
                }
            } else {
                self.pattern_head(child, evidence);
            }
        }
    }

    /// Constructor head of a `call_expr`/`construct_expr` pattern — emits a
    /// type or variant reference rather than a binding.
    fn pattern_head(&self, node: Node, evidence: &mut Evidence) {
        match node.kind() {
            "primary" => {
                let mut cursor = node.walk();
                if let Some(inner) = node.named_children(&mut cursor).next() {
                    self.pattern_head(inner, evidence);
                }
            }
            "implicit_variant" => self.bind_pattern(node, evidence, None),
            "path" => {
                if let Some(segments) = self.path_segments(node) {
                    if segments.len() == 1 {
                        evidence.implicit_variants.push(TypeRef {
                            text: segments.join("."),
                            span: self.span(node),
                        });
                    } else {
                        evidence.type_refs.push(TypeRef {
                            text: segments.join("."),
                            span: self.span(node),
                        });
                    }
                }
            }
            "member_expr" | "applied_member_expr" => {
                if let Some((mut receiver, property)) = self.member_chain(node) {
                    receiver.push(property);
                    evidence.type_refs.push(TypeRef {
                        text: receiver.join("."),
                        span: self.span(node),
                    });
                } else {
                    self.expr(node, evidence);
                }
            }
            _ => self.expr(node, evidence),
        }
    }

    /// A `path` node's segment texts (`a.b.c` → `["a","b","c"]`).
    fn path_segments(&self, node: Node) -> Option<Vec<String>> {
        let path = match node.kind() {
            "path" => node,
            "primary" => {
                let mut cursor = node.walk();
                let inner = node.named_children(&mut cursor).next()?;
                if inner.kind() != "path" {
                    return None;
                }
                inner
            }
            _ => return None,
        };
        let mut cursor = path.walk();
        let segments: Vec<String> = path
            .named_children(&mut cursor)
            .filter(|child| child.kind() == "path_segment")
            .filter_map(|segment| segment.named_child(0))
            .map(|name| self.node_text(name))
            .collect();
        (!segments.is_empty()).then_some(segments)
    }

    /// Callee path of a `let` initializer call (`Type.method(..)`, `ns.f(..)`,
    /// `x.m(..)`), used at resolution time to infer the binding type from the
    /// callee's declared return type.
    fn call_path(&self, node: Node) -> Option<Vec<String>> {
        match node.kind() {
            "primary" | "question_expr" | "paren_expr" => {
                let mut cursor = node.walk();
                let inner = node.named_children(&mut cursor).next()?;
                self.call_path(inner)
            }
            "call_expr" | "generic_call_expr" => {
                let function = self.field(node, "function")?;
                if let Some(segments) = self.path_segments(function) {
                    return Some(segments);
                }
                self.member_chain(function).map(|(mut receiver, property)| {
                    receiver.push(property);
                    receiver
                })
            }
            _ => None,
        }
    }

    /// Head type path of `Point { ... }` constructs (None for `.Variant { }`).
    fn construct_head(&self, node: Node) -> Option<TypeRef> {
        if node.kind() == "primary" || node.kind() == "question_expr" {
            let mut cursor = node.walk();
            let inner = node.named_children(&mut cursor).next()?;
            return self.construct_head(inner);
        }
        if node.kind() != "construct_expr" {
            return None;
        }
        let mut cursor = node.walk();
        let head = node.named_children(&mut cursor).next()?;
        self.path_segments(head).map(|segments| TypeRef {
            text: segments.join("."),
            span: self.span(head),
        })
    }

    fn member_access(&self, node: Node, evidence: &mut Evidence, write: bool) {
        // `x.f` / `x.f.g` — path with multiple segments.
        if let Some(segments) = self.path_segments(node) {
            evidence.accesses.push(Access {
                write,
                segments,
                text: self.node_text(node),
                span: self.span(node),
            });
        }
    }

    /// Flattens `member_expr` / `applied_member_expr` chains into
    /// (receiver segments, final property name).
    fn member_chain(&self, node: Node) -> Option<(Vec<String>, String)> {
        match node.kind() {
            "member_expr" | "applied_member_expr" => {
                let object = self.field(node, "object")?;
                let property = self
                    .field(node, "property")
                    .map(|value| self.node_text(value))?;
                let mut receiver = self.member_chain_receiver(object)?;
                Some((std::mem::take(&mut receiver), property))
            }
            _ => None,
        }
    }

    fn member_chain_receiver(&self, node: Node) -> Option<Vec<String>> {
        match node.kind() {
            "member_expr" | "applied_member_expr" => {
                let object = self.field(node, "object")?;
                let property = self
                    .field(node, "property")
                    .map(|value| self.node_text(value))?;
                let mut prefix = self.member_chain_receiver(object)?;
                prefix.push(property);
                Some(prefix)
            }
            "self" => Some(vec!["self".to_string()]),
            "self_type" => Some(vec!["Self".to_string()]),
            // Wrapper expressions (`move x`, `(x)`, `x?`, `try f(..)`): the
            // receiver path is the operand's. `(x)` parses as a one-element
            // `tuple_expr`.
            "unary_expr" | "question_expr" | "paren_expr" | "try_result_expr" => {
                let mut cursor = node.walk();
                node.named_children(&mut cursor)
                    .next()
                    .and_then(|inner| self.member_chain_receiver(inner))
            }
            "tuple_expr" if node.named_child_count() == 1 => {
                self.member_chain_receiver(node.named_child(0)?)
            }
            "primary" => self.primary_receiver(node),
            _ => self.path_segments(node),
        }
    }

    /// `primary` receiver — `self`, `Self`, or the wrapped path's segments.
    fn primary_receiver(&self, node: Node) -> Option<Vec<String>> {
        let mut cursor = node.walk();
        match node.named_children(&mut cursor).next() {
            Some(inner) if inner.kind() == "self" => Some(vec!["self".to_string()]),
            Some(inner) if inner.kind() == "self_type" => Some(vec!["Self".to_string()]),
            _ => self.path_segments(node),
        }
    }

    fn type_arguments(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "type_path"
                | "scalar_type"
                | "self_type"
                | "view_type"
                | "dyn_type"
                | "tuple_type"
                | "slice_type"
                | "array_type"
                | "fn_type"
                | "closure_type"
                | "single_closure_type"
                | "pipe_closure_type" => {
                    self.type_expr(child, evidence);
                }
                _ => self.expr(child, evidence),
            }
        }
    }

    /// Collects type paths mentioned inside a `_type` node.
    fn type_expr(&self, node: Node, evidence: &mut Evidence) {
        match node.kind() {
            "type_path" => {
                let mut cursor = node.walk();
                let mut segments = Vec::new();
                for segment in node.named_children(&mut cursor) {
                    if segment.kind() != "type_segment" {
                        continue;
                    }
                    if let Some(name) = segment.named_child(0) {
                        segments.push(self.node_text(name));
                    }
                    let mut inner = segment.walk();
                    for nested in segment.named_children(&mut inner) {
                        if nested.kind() == "type_arguments" {
                            self.type_arguments(nested, evidence);
                        }
                    }
                }
                if !segments.is_empty() {
                    evidence.type_refs.push(TypeRef {
                        text: segments.join("."),
                        span: self.span(node),
                    });
                }
            }
            "scalar_type" | "self_type" | "number" | "dollar_hole" => {}
            _ => {
                let mut cursor = node.walk();
                for child in node.named_children(&mut cursor) {
                    if child.is_named() {
                        self.type_expr(child, evidence);
                    }
                }
            }
        }
    }

    fn call(&self, node: Node, evidence: &mut Evidence) {
        let span = self.span(node);
        let text = self.node_text(node);
        let function = self.field(node, "function");
        let callee = match function {
            Some(function) => match function.kind() {
                "member_expr" | "applied_member_expr" => self
                    .member_chain(function)
                    .map(|(receiver, method)| Callee::Member { receiver, method })
                    .unwrap_or(Callee::Dynamic),
                "primary" => self
                    .path_segments(function)
                    .map(|segments| Callee::Path { segments })
                    .unwrap_or(Callee::Dynamic),
                "self" => Callee::Path {
                    segments: vec!["self".to_string()],
                },
                "self_type" => Callee::Member {
                    receiver: vec!["Self".to_string()],
                    method: String::new(),
                },
                _ => {
                    // Computed callee: still walk it for nested evidence.
                    self.expr(function, evidence);
                    Callee::Dynamic
                }
            },
            None => Callee::Dynamic,
        };
        evidence.calls.push(CallSite {
            callee,
            text,
            span,
            consumed: super::semantic::consumed_use(node, self.text),
        });
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "argument" => {
                    if let Some(value) = self.field(child, "value") {
                        self.expr(value, evidence);
                    }
                    let mut inner = child.walk();
                    for nested in child.named_children(&mut inner) {
                        if nested.kind() == "spread" {
                            self.expr(nested, evidence);
                        }
                    }
                }
                "type_arguments" => self.type_arguments(child, evidence),
                _ => {
                    // The callee subexpression itself is not walked as a path
                    // read, but nested constructs inside it still count.
                    if function.is_some_and(|f| f == child) {
                        continue;
                    }
                    self.expr(child, evidence);
                }
            }
        }
    }

    fn expr(&self, node: Node, evidence: &mut Evidence) {
        match node.kind() {
            "let_statement" => self.let_statement(node, evidence),
            "match_expr" => self.match_expr(node, evidence),
            "try_expr" => self.try_expr(node, evidence),
            "catch_expr" => self.catch_expr(node, evidence),
            "match_arm" | "catch_arm" => self.match_arm(node, evidence, None),
            "binary_expr" => self.binary_expr(node, evidence),
            "statement"
            | "map_entry"
            | "argument"
            | "spread"
            | "loop_state"
            | "map_literal"
            | "interpolation_expression" => self.statement_like(node, evidence),
            "block" => self.block(node, evidence),
            "for_expr" => self.for_expr(node, evidence),
            "comprehension" => self.visit_children(node, evidence),
            "attribute" | "doc_comment" | "line_comment" => {}
            _ => self.expr_value(node, evidence),
        }
    }

    fn expr_value(&self, node: Node, evidence: &mut Evidence) {
        match node.kind() {
            "call_expr" | "generic_call_expr" => self.call(node, evidence),
            "call_block_expr" => self.call_block_expr(node, evidence),
            "member_expr" | "applied_member_expr" => self.member_expr(node, evidence),
            "primary" => self.primary_expr(node, evidence),
            "path" => self.path_expr(node, evidence),
            "construct_expr" => self.construct_expr(node, evidence),
            "provide_expr" => self.provide_expr(node, evidence),
            "implicit_variant" => self.implicit_variant_expr(node, evidence),
            "try_result_expr" => {
                // `try expr` (non-block form): proven-fallible `Result`
                // construction — a `semantic-facts-v1` outcome operation.
                self.visit_children(node, evidence);
                evidence.outcomes.push(OutcomeSite {
                    span: self.span(node),
                    consumed: super::semantic::consumed_use(node, self.text),
                });
            }
            "closure" => self.closure_expr(node, evidence),
            "assignment_expr" => self.assignment_expr(node, evidence),
            "cast_expr" => self.cast_expr(node, evidence),
            _ => self.visit_children(node, evidence),
        }
    }

    /// `match value { arms }` — the subject's type feeds `.Ok(r)`/`.Some(v)`
    /// arm bindings via the arm's container evidence.
    fn match_expr(&self, node: Node, evidence: &mut Evidence) {
        let scrutinee = self
            .field(node, "value")
            .and_then(|value| self.scrutinee_of_expr(value));
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "match_arm" {
                self.match_arm(child, evidence, scrutinee.as_ref());
            } else {
                self.expr(child, evidence);
            }
        }
    }

    /// `try { .. } catch { arms }` — catch bindings draw the enclosing
    /// function's `fails` clause type (`Err(e)`, bare `e`).
    fn try_expr(&self, node: Node, evidence: &mut Evidence) {
        let has_catch = self.catch_arms(node, evidence);
        // `try` is a proven-fallible `semantic-facts-v1` outcome operation.
        evidence.outcomes.push(OutcomeSite {
            span: self.span(node),
            consumed: has_catch || super::semantic::consumed_use(node, self.text),
        });
    }

    fn catch_expr(&self, node: Node, evidence: &mut Evidence) {
        self.catch_arms(node, evidence);
    }

    /// Visits `try`/`catch` bodies and arms, binding catch patterns against
    /// the `fails` type and recording `error-handler:blood` observations.
    /// Returns whether any catch arms were present.
    fn catch_arms(&self, node: Node, evidence: &mut Evidence) -> bool {
        let fails = Scrutinee::Fails;
        let mut has_catch = false;
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "catch_arm" {
                has_catch = true;
                self.match_arm(child, evidence, Some(&fails));
                evidence.handlers.push(super::semantic::handler(
                    child,
                    self.field(child, "value"),
                    self.text,
                ));
            } else {
                self.expr(child, evidence);
            }
        }
        has_catch
    }

    fn match_arm(&self, node: Node, evidence: &mut Evidence, scrutinee: Option<&Scrutinee>) {
        if let Some(pattern) = self.field(node, "pattern") {
            self.bind_pattern(pattern, evidence, scrutinee);
            if node.kind() == "match_arm" && super::semantic::is_err_pattern(pattern, self.text) {
                evidence.handlers.push(super::semantic::handler(
                    node,
                    self.field(node, "value"),
                    self.text,
                ));
            }
        }
        if let Some(guard) = self.field(node, "guard") {
            self.expr(guard, evidence);
        }
        if let Some(value) = self.field(node, "value") {
            self.expr(value, evidence);
        }
    }

    fn binary_expr(&self, node: Node, evidence: &mut Evidence) {
        // `x is Pattern` / `x isnt Pattern` bind identifiers on the
        // right-hand side; every other operator stays an expression.
        let mut cursor = node.walk();
        let is_pattern = node.children(&mut cursor).any(|child| {
            !child.is_named() && matches!(self.node_text(child).as_str(), "is" | "isnt")
        });
        if is_pattern {
            let scrutinee = self
                .field(node, "left")
                .and_then(|left| self.scrutinee_of_expr(left));
            if let Some(left) = self.field(node, "left") {
                self.expr(left, evidence);
            }
            if let Some(right) = self.field(node, "right") {
                self.bind_pattern(right, evidence, scrutinee.as_ref());
            }
        } else {
            self.visit_children(node, evidence);
        }
    }

    fn statement_like(&self, node: Node, evidence: &mut Evidence) {
        // `loop_state` binds a name.
        if node.kind() == "loop_state" {
            if let Some(name) = self.field(node, "name") {
                evidence.locals.push(MemberDecl {
                    name: self.node_text(name),
                    type_ref: self.field(node, "type").map(|t| self.type_ref(t)),
                    init_call: None,
                    iter_source: None,
                    iter_call: None,
                    alias_source: None,
                    container: None,
                    coalesce: false,
                    span: self.span(name),
                });
            }
            if let Some(value) = self.field(node, "value") {
                self.expr(value, evidence);
            }
            return;
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            self.expr(child, evidence);
        }
    }

    fn call_block_expr(&self, node: Node, evidence: &mut Evidence) {
        if let Some(function) = self.field(node, "function") {
            self.call(function, evidence);
        }
        if let Some(body) = self.field(node, "body") {
            self.block(body, evidence);
        }
    }

    fn member_expr(&self, node: Node, evidence: &mut Evidence) {
        // Non-callee member access: `f<T>.m` value or `a.b` callee prefix
        // walked independently.
        if node.kind() == "applied_member_expr" {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                if child.kind() == "type_arguments" {
                    self.type_arguments(child, evidence);
                }
            }
        }
        if let Some((mut receiver, property)) = self.member_chain(node) {
            receiver.push(property);
            evidence.accesses.push(Access {
                write: false,
                segments: receiver,
                text: self.node_text(node),
                span: self.span(node),
            });
            // Still visit the receiver object for nested calls.
            if let Some(object) = self.field(node, "object") {
                self.expr(object, evidence);
            }
        } else {
            self.visit_children(node, evidence);
        }
    }

    fn primary_expr(&self, node: Node, evidence: &mut Evidence) {
        if let Some(segments) = self.path_segments(node) {
            evidence.accesses.push(Access {
                write: false,
                segments,
                text: self.node_text(node),
                span: self.span(node),
            });
        } else {
            self.visit_children(node, evidence);
        }
    }

    fn path_expr(&self, node: Node, evidence: &mut Evidence) {
        if let Some(segments) = self.path_segments(node) {
            evidence.accesses.push(Access {
                write: false,
                segments,
                text: self.node_text(node),
                span: self.span(node),
            });
        }
    }

    fn construct_expr(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        let mut children = node.named_children(&mut cursor);
        if let Some(head) = children.next() {
            self.construct_head_expr(head, evidence);
        }
        for child in children {
            if child.kind() == "field_initializer" {
                if let Some(value) = self.field(child, "value") {
                    self.expr(value, evidence);
                } else {
                    // Shorthand `Point { x }` reads `x`.
                    self.member_access(child, evidence, false);
                }
            } else {
                self.expr(child, evidence);
            }
        }
    }

    fn construct_head_expr(&self, head: Node, evidence: &mut Evidence) {
        match head.kind() {
            "path" | "member_expr" | "applied_member_expr" | "applied_head" => {
                let text = if head.kind() == "applied_head" {
                    head.named_child(0)
                        .map(|h| self.node_text(h))
                        .unwrap_or_default()
                } else if head.kind() == "path" {
                    self.path_segments(head)
                        .map(|s| s.join("."))
                        .unwrap_or_default()
                } else {
                    self.member_chain(head)
                        .map(|(mut recv, prop)| {
                            recv.push(prop);
                            recv.join(".")
                        })
                        .unwrap_or_default()
                };
                if !text.is_empty() {
                    evidence.type_refs.push(TypeRef {
                        text,
                        span: self.span(head),
                    });
                }
                if head.kind() == "applied_head" {
                    let mut inner = head.walk();
                    for nested in head.named_children(&mut inner) {
                        if nested.kind() == "type_arguments" {
                            self.type_arguments(nested, evidence);
                        }
                    }
                }
            }
            "implicit_variant" => {
                let variant = head
                    .named_child(0)
                    .map(|n| self.node_text(n))
                    .unwrap_or_default();
                if !variant.is_empty() {
                    evidence.implicit_variants.push(TypeRef {
                        text: variant,
                        span: self.span(head),
                    });
                }
            }
            _ => self.expr(head, evidence),
        }
    }

    fn provide_expr(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "block" => self.block(child, evidence),
                "primary" | "path" | "member_expr" => {
                    if let Some(segments) = self.path_segments(child).or_else(|| {
                        self.member_chain(child).map(|(mut r, p)| {
                            r.push(p);
                            r
                        })
                    }) {
                        evidence.provides.push(TypeRef {
                            text: segments.join("."),
                            span: self.span(child),
                        });
                    }
                }
                _ => self.expr(child, evidence),
            }
        }
    }

    fn implicit_variant_expr(&self, node: Node, evidence: &mut Evidence) {
        let variant = node
            .named_child(0)
            .map(|n| self.node_text(n))
            .unwrap_or_default();
        if !variant.is_empty() {
            evidence.implicit_variants.push(TypeRef {
                text: variant,
                span: self.span(node),
            });
        }
    }

    fn closure_expr(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            match child.kind() {
                "closure_parameter" => {
                    let name = self
                        .field(child, "name")
                        .map(|n| self.node_text(n))
                        .unwrap_or_default();
                    evidence.locals.push(MemberDecl {
                        name,
                        type_ref: self.field(child, "type").map(|t| self.type_ref(t)),
                        init_call: None,
                        iter_source: None,
                        iter_call: None,
                        alias_source: None,
                        container: None,
                        coalesce: false,
                        span: self.span(child),
                    });
                }
                _ => self.expr(child, evidence),
            }
        }
    }

    fn assignment_expr(&self, node: Node, evidence: &mut Evidence) {
        if let Some(left) = self.field(node, "left") {
            match left.kind() {
                "primary" | "path" | "member_expr" => {
                    if let Some(segments) = self.path_segments(left).or_else(|| {
                        self.member_chain(left).map(|(mut r, p)| {
                            r.push(p);
                            r
                        })
                    }) {
                        evidence.accesses.push(Access {
                            write: true,
                            segments,
                            text: self.node_text(left),
                            span: self.span(left),
                        });
                    } else {
                        self.expr(left, evidence);
                    }
                }
                "index_expr" | "construct_expr" => self.expr(left, evidence),
                _ => self.expr(left, evidence),
            }
        }
        if let Some(right) = self.field(node, "right") {
            self.expr(right, evidence);
        }
    }

    fn cast_expr(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if is_type_kind(child.kind()) {
                self.type_expr(child, evidence);
            } else {
                self.expr(child, evidence);
            }
        }
    }

    fn for_expr(&self, node: Node, evidence: &mut Evidence) {
        let pattern = self.field(node, "pattern");
        let single = pattern
            .and_then(|pattern| self.path_segments(pattern))
            .filter(|segments| segments.len() == 1);
        match (pattern, single) {
            (Some(pattern), Some(segments)) => {
                if segments[0] != "_" {
                    // `for e in self.edges` — the iterable path lets the
                    // resolver pin the element binding's type.
                    let iter_source = self
                        .field(node, "iterable")
                        .and_then(|iterable| self.member_chain_receiver(iterable));
                    // `for e in m.values_view()` — receiver + method of an
                    // iterable call.
                    let iter_call = if iter_source.is_none() {
                        self.field(node, "iterable")
                            .and_then(|iterable| self.iterable_call(iterable))
                    } else {
                        None
                    };
                    evidence.locals.push(MemberDecl {
                        name: segments[0].clone(),
                        type_ref: self.field(node, "type").map(|t| self.type_ref(t)),
                        init_call: None,
                        iter_source,
                        iter_call,
                        alias_source: None,
                        container: None,
                        coalesce: false,
                        span: self.span(pattern),
                    });
                }
            }
            (Some(pattern), None) => self.bind_pattern(pattern, evidence, None),
            (None, _) => {}
        }
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if Some(child) != pattern {
                if is_type_kind(child.kind()) {
                    self.type_expr(child, evidence);
                } else {
                    self.expr(child, evidence);
                }
            }
        }
    }

    fn visit_children(&self, node: Node, evidence: &mut Evidence) {
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if is_type_kind(child.kind()) {
                self.type_expr(child, evidence);
            } else {
                self.expr(child, evidence);
            }
        }
    }
}

/// Type-inference evidence gathered from a `let` initializer.
struct InitSources {
    init_call: Option<Vec<String>>,
    iter_source: Option<Vec<String>>,
    alias_source: Option<Vec<String>>,
    coalesce: bool,
}

/// The matched/bound value behind a destructuring pattern — where a
/// `.Variant(x)` binding draws its type from at resolution time.
enum Scrutinee {
    /// A scrutinee path (`opt`, `self.opt`), a call (`f(..)`), or a `try`
    /// result (`try f(..)` → `Result<T>`).
    Value {
        source: Vec<String>,
        call: bool,
        try_wrap: bool,
    },
    /// `try { } catch` — the enclosing function's `fails` clause.
    Fails,
}

impl Scrutinee {
    /// Container evidence for a binding under variant `name` (`Ok`, `Err`,
    /// `Some`; `""` for a bare pattern binding).
    fn container(&self, name: &str) -> Container {
        match self {
            Scrutinee::Fails => Container::Fails {
                variant: name.to_string(),
            },
            Scrutinee::Value {
                source,
                call,
                try_wrap,
            } => Container::Variant {
                name: name.to_string(),
                source: source.clone(),
                call: *call,
                try_wrap: *try_wrap,
            },
        }
    }
}

fn is_type_kind(kind: &str) -> bool {
    matches!(
        kind,
        "type_path"
            | "scalar_type"
            | "self_type"
            | "view_type"
            | "dyn_type"
            | "closure_type"
            | "single_closure_type"
            | "pipe_closure_type"
            | "fn_type"
            | "tuple_type"
            | "slice_type"
            | "array_type"
            | "type_arguments"
            | "type_parameter"
            | "type_parameters"
    )
}

fn unquote(text: &str) -> String {
    text.trim_matches('"').to_string()
}

fn normalize_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
