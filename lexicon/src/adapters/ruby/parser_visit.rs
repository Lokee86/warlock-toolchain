fn multiline_literal_part(node: Node<'_>) -> bool {
    let Some(parent) = node.parent() else { return false };
    // Percent arrays split their contents into individual words or symbols.
    let owner = if matches!(parent.kind(), "bare_string" | "bare_symbol") {
        parent.parent().unwrap_or(parent)
    } else {
        parent
    };
    owner.start_position().row != owner.end_position().row
}

fn interpolation_body(node: Node<'_>, text: &str) -> Option<std::ops::Range<usize>> {
    if text.starts_with("#{") && text.ends_with('}') {
        Some(node.start_byte() + 2..node.end_byte() - 1)
    } else if text.starts_with("#@") || text.starts_with("#$") {
        Some(node.start_byte() + 1..node.end_byte())
    } else {
        None
    }
}

struct RubySource<'a> {
    bytes: &'a [u8],
    path: &'a str,
    file: &'a str,
}

fn visit(
    node: Node<'_>,
    source: &RubySource<'_>,
    scope: Vec<String>,
    out: &mut Vec<FactRecord>,
    lines: &mut SemanticLines,
    pending_superclasses: &mut Vec<PendingSuperclass>,
) {
    let RubySource { bytes, path, file } = *source;
    let kind = node.kind();
    let text = node.utf8_text(bytes).unwrap_or("");
    if kind == "do_block" && node.start_position().row < node.end_position().row {
        lines.blocks.entry(node.start_position().row).or_default().push(node.end_position().row);
    } else if (kind == "string_content" && multiline_literal_part(node)
        && !node.parent().is_some_and(|parent| parent.kind() == "regex"))
        || (kind == "comment" && text.contains('\n'))
    {
        // Literal text can resemble a scope closer or a method definition.
        // Interpolation is a separate subtree and remains executable.
        lines.multiline_content.push(node.byte_range());
    } else if matches!(
        kind, "while" | "until" | "for" | "if" | "unless" | "case" | "case_match" | "begin"
    ) && node.start_position().row < node.end_position().row
    {
        // Loops can nest the terminator beneath a do node.
        let end = node.end_byte();
        if let Some(start) = end.checked_sub(3)
            && let Some(token) = node.descendant_for_byte_range(start, end)
            && token.kind() == "end" && !token.is_missing()
        {
            lines.control_ends.insert(start);
        }
    } else if kind == "interpolation"
        && node.parent().is_some_and(|parent| !matches!(parent.kind(), "heredoc_body" | "regex"))
        && multiline_literal_part(node)
        && let Some(body) = interpolation_body(node, text)
    {
        // Keep executable code visible when the masked literal leaves "#"
        // as the first non-whitespace character on an interpolation row.
        lines.multiline_content.push(node.start_byte()..body.start);
        lines.multiline_content.push(body.end..node.end_byte());
        lines.interpolation_separators.push(node.start_byte());
    } else if kind == "heredoc_body"
        && !node.named_children(&mut node.walk()).any(|child| {
            child.kind() == "heredoc_end" && !child.is_missing() && !child.byte_range().is_empty()
        })
    {
        // Recovery after a nested heredoc can put real statements in a
        // second body with an empty terminator. Keep these rows visible.
        out.push(FactRecord::Unresolved(UnresolvedRecord {
            attributes: None,
            candidate_name: None,
            candidate_namespace: None,
            expression: path.into(),
            owner: None,
            reason: "incomplete-analysis".into(),
            relation: "contains".into(),
            source: file.into(),
            span: Some(node_span(node, path)),
        }));
    } else if kind == "heredoc_body"
        || (kind == "regex" && node.start_position().row != node.end_position().row)
    {
        // Mask delimiters and regex options too. Keep interpolation bodies
        // visible and separate adjacent expressions on a row.
        let mut start = node.start_byte();
        let mut cursor = node.walk();
        for child in node.named_children(&mut cursor) {
            if child.kind() == "interpolation"
                && let Ok(code) = child.utf8_text(bytes)
                && let Some(body) = interpolation_body(child, code)
            {
                lines.multiline_content.push(start..body.start);
                lines.interpolation_separators.push(child.start_byte());
                start = body.end;
            }
        }
        lines.multiline_content.push(start..node.end_byte());
    }
    let mut next = scope.clone();
    if matches!(kind, "module" | "class") {
        if let Some(name) = node
            .child_by_field_name("name")
            .and_then(|n| n.utf8_text(bytes).ok())
        {
            let name = if let Some(absolute) = name.strip_prefix("::") {
                next.truncate(1);
                absolute
            } else {
                name
            };
            let q = if next.len() > 1 {
                format!("{}::{}", next[1..].join("::"), name)
            } else {
                name.to_owned()
            };
            let nk = if kind == "class" { "type" } else { "module" };
            let id = node_id("ruby", nk, &q);
            if !out.iter().any(|r| matches!(r, FactRecord::Node(n) if n.id == id)) {
                out.push(FactRecord::Node(NodeRecord {
                    attributes: None,
                    content_id: None,
                    id: id.clone(),
                    kind: nk.into(),
                    name: name.into(),
                    owner: None,
                    path: path.into(),
                    qualified_name: q.clone(),
                    span: Some(node_span(node, path)),
                }));
            }
            if !out.iter().any(|r| matches!(r, FactRecord::Edge(e)
                if e.source == file && e.target == id && e.relation == "defines"))
            {
                out.push(FactRecord::Edge(EdgeRecord {
                    attributes: None,
                    owner: None,
                    relation: "defines".into(),
                    source: file.into(),
                    target: id.clone(),
                    span: Some(node_span(node, path)),
                }));
            }
            if kind == "class" {
                if let Some(base) = node.child_by_field_name("superclass") {
                    if let Ok(base) = base.utf8_text(bytes) {
                        let base = base.trim().trim_start_matches('<').trim();
                        if !base.is_empty() {
                            pending_superclasses.push(PendingSuperclass {
                                source: id.clone(),
                                scope: scope.clone(),
                                base: base.to_owned(),
                                span: node_span(base_node(base, node), path),
                            });
                        }
                    }
                }
            }
            next.push(name.into());
        }
    }
    if kind == "method" || kind == "singleton_method" {
        if let Some(name) = node
            .child_by_field_name("name")
            .and_then(|n| n.utf8_text(bytes).ok())
        {
            let q = format!("{}#{}", scope[1..].join("::"), name);
            let id = node_id("ruby", "method", &q);
            if !out.iter().any(|r| matches!(r, FactRecord::Node(n) if n.id == id)) {
                out.push(FactRecord::Node(NodeRecord {
                    attributes: None,
                    content_id: None,
                    id: id.clone(),
                    kind: "method".into(),
                    name: name.into(),
                    owner: None,
                    path: path.into(),
                    qualified_name: q,
                    span: Some(node_span(node, path)),
                }));
            }
            if !out.iter().any(|r| matches!(r, FactRecord::Edge(e)
                if e.source == file && e.target == id && e.relation == "defines"))
            {
                out.push(FactRecord::Edge(EdgeRecord {
                    attributes: None,
                    owner: None,
                    relation: "defines".into(),
                    source: file.into(),
                    target: id,
                    span: Some(node_span(node, path)),
                }));
            }
        }
    }
    if kind == "call" && let Some(method) = import_method(node, bytes) {
        if let Some(target) = static_import(node, bytes) {
            if method == "require_relative" {
                lines.relative_imports.push(target.to_owned());
            }
            let import_id = node_id("ruby", "import", &format!("{path}:{target}"));
            out.push(FactRecord::Node(NodeRecord {
                attributes: Some(json!({"target": target})),
                content_id: None,
                id: import_id.clone(),
                kind: "import".into(),
                name: target.into(),
                owner: None,
                path: path.into(),
                qualified_name: format!("import:{path}:{target}"),
                span: Some(node_span(node, path)),
            }));
            out.push(FactRecord::Edge(EdgeRecord {
                attributes: None,
                owner: None,
                relation: "imports".into(),
                source: file.into(),
                target: import_id,
                span: Some(node_span(node, path)),
            }));
        } else {
            out.push(FactRecord::Unresolved(UnresolvedRecord {
                attributes: None,
                candidate_name: None,
                candidate_namespace: None,
                expression: text.into(),
                owner: None,
                reason: "dynamic-target".into(),
                relation: "imports".into(),
                source: file.into(),
                span: Some(node_span(node, path)),
            }));
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        visit(
            child,
            source,
            next.clone(),
            out,
            lines,
            pending_superclasses,
        );
    }
}

fn import_method<'a>(node: Node<'_>, bytes: &'a [u8]) -> Option<&'a str> {
    let method = node.child_by_field_name("method")?.utf8_text(bytes).ok()?;
    if let Some(receiver) = node.child_by_field_name("receiver")
        && !matches!(receiver.utf8_text(bytes).ok()?, "Kernel" | "::Kernel")
    {
        return None;
    }
    matches!(method, "require" | "require_relative").then_some(method)
}

fn static_import<'a>(node: Node<'_>, bytes: &'a [u8]) -> Option<&'a str> {
    let args = node.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    let mut values = args.named_children(&mut cursor).filter(|n| n.kind() != "comment");
    let arg = values.next()?;
    if values.next().is_some() || arg.kind() != "string" || arg.has_error() {
        return None;
    }
    let literal = arg.utf8_text(bytes).ok()?;
    let quote = literal.chars().next()?;
    if !matches!(quote, '\'' | '"') || arg.named_children(&mut arg.walk()).any(|n| n.kind() != "string_content") {
        return None;
    }
    literal.strip_prefix(quote)?.strip_suffix(quote).filter(|s| !s.is_empty())
}
