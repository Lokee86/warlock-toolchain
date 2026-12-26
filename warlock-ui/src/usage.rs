//! Inspect actual call syntax only inside callers Arcana has already resolved.
//! Unknown syntax stays reviewable, never silently classified as unused.
use crate::{backend::source_text, catalog::Catalog};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};
use tree_sitter::{Node, Parser};

#[derive(Default, Debug, Clone)]
pub struct Usage {
    pub used: bool,
    pub positional: bool,
    pub shape: bool,
    pub keywords: HashSet<String>,
    pub unpacked_arguments: bool,
    pub line: u64,
}

fn grammar(path: &str) -> Option<tree_sitter::Language> {
    Some(match path.rsplit('.').next()? {
        "rs" => tree_sitter_rust::LANGUAGE.into(),
        "py" => tree_sitter_python::LANGUAGE.into(),
        "go" => tree_sitter_go::LANGUAGE.into(),
        "cs" => tree_sitter_c_sharp::LANGUAGE.into(),
        "js" | "jsx" | "mjs" | "cjs" => tree_sitter_javascript::LANGUAGE.into(),
        "ts" | "mts" | "cts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        _ => return None,
    })
}

fn inspect_args(call: Node<'_>, source: &[u8], usage: &mut Usage) {
    let Some(args) = call.child_by_field_name("arguments") else {
        return;
    };
    for arg in args.named_children(&mut args.walk()) {
        if matches!(arg.kind(), "dictionary_splat" | "spread_element") {
            usage.unpacked_arguments = true;
        }
        if let Some(key) = arg
            .child_by_field_name("name")
            .filter(|_| matches!(arg.kind(), "keyword_argument" | "argument"))
            && let Ok(name) = key.utf8_text(source)
        {
            usage.keywords.insert(name.to_owned());
        } else {
            usage.positional = true;
        }
    }
}

fn inspect_result(call: Node<'_>, source: &[u8], usage: &mut Usage) {
    let Some(parent) = call.parent() else {
        return;
    };
    if parent.kind() == "expression_statement" {
        return;
    }
    usage.used = true;
    let target = parent
        .child_by_field_name("left")
        .or_else(|| parent.child_by_field_name("pattern"))
        .or_else(|| parent.child_by_field_name("name"));
    let unpacked = target.is_some_and(|n| {
        matches!(
            n.kind(),
            "tuple_pattern"
                | "pattern_list"
                | "list_pattern"
                | "array_pattern"
                | "tuple_expression"
        ) || (n.kind() == "expression_list" && n.named_child_count() > 1)
    });
    let projected = matches!(
        parent.kind(),
        "subscript" | "index_expression" | "element_access_expression"
    ) || (parent.kind() == "field_expression"
        && parent
            .child_by_field_name("field")
            .is_some_and(|n| n.kind() == "integer_literal"));
    let go_tuple = parent.kind() == "expression_list"
        && parent
            .parent()
            .and_then(|p| p.child_by_field_name("left"))
            .is_some_and(|lhs| lhs.named_child_count() > 1);
    let prefix = source
        .get(parent.start_byte()..call.start_byte())
        .unwrap_or_default();
    usage.shape |= unpacked
        || projected
        || go_tuple
        || prefix.starts_with(b"return ")
        || parent.kind() == "block";
}

fn callee_matches(call: Node<'_>, source: &[u8], name: &str) -> bool {
    let Some(mut ident) = call.child_by_field_name("function") else {
        return false;
    };
    while let Some(child) = ident
        .child_by_field_name("field")
        .or_else(|| ident.child_by_field_name("name"))
        .or_else(|| ident.child_by_field_name("attribute"))
        .or_else(|| ident.child_by_field_name("property"))
        .or_else(|| ident.child_by_field_name("function"))
    {
        ident = child;
    }
    ident.utf8_text(source) == Ok(name)
}

pub(crate) fn scan(source: &str, path: &str, name: &str) -> Vec<Usage> {
    let mut parser = Parser::new();
    let Some(language) = grammar(path) else {
        return Vec::new();
    };
    if parser.set_language(&language).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(source, None) else {
        return Vec::new();
    };
    let mut output = Vec::new();
    let mut pending = vec![tree.root_node()];
    while let Some(n) = pending.pop() {
        if matches!(
            n.kind(),
            "call" | "call_expression" | "invocation_expression"
        ) && callee_matches(n, source.as_bytes(), name)
        {
            let mut usage = Usage {
                line: n.start_position().row as u64 + 1,
                ..Default::default()
            };
            inspect_args(n, source.as_bytes(), &mut usage);
            inspect_result(n, source.as_bytes(), &mut usage);
            output.push(usage);
        }
        pending.extend(n.named_children(&mut n.walk()));
    }
    output
}

pub type Evidence = HashMap<usize, Vec<Usage>>;
// Arcana can index the same call under a closure and its enclosing function.
// Prefer the innermost matching caller. An empty entry means all its sites are
// owned by inner scopes, while an absent entry means we lack syntax evidence.
fn assign_sites(c: &Catalog, callers: &[usize], sites: &[Usage], result: &mut Evidence) {
    let scopes: Vec<_> = callers
        .iter()
        .filter_map(|&i| {
            let n = &c.nodes[i];
            Some((i, n.line?..=n.end_line?))
        })
        .collect();
    for site in sites {
        let mut matches = Vec::new();
        for (i, span) in &scopes {
            if span.contains(&site.line) {
                result.entry(*i).or_default();
                matches.push((*i, span.end() - span.start()));
            }
        }
        if let Some(&(_, size)) = matches.iter().min_by_key(|(_, size)| size) {
            for (id, _) in matches.into_iter().filter(|(_, len)| *len == size) {
                result.entry(id).or_default().push(site.clone());
            }
        }
    }
}

pub fn evidence(repo: &Path, c: &Catalog, seed: usize) -> Evidence {
    let mut by_file: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for &edge in &c.incoming[seed] {
        if !c.edges[edge].is_call() {
            continue;
        }
        let caller = c.edges[edge].source;
        by_file
            .entry(&c.nodes[caller].path)
            .or_default()
            .push(caller);
    }
    let mut result = Evidence::new();
    // Limit disk work on very widely used symbols. Remaining edges are marked uncertain.
    for (path, callers) in by_file.into_iter().take(64) {
        if grammar(path).is_none() {
            continue;
        }
        let Ok(text) = source_text(repo, path) else {
            continue;
        };
        let sites = scan(&text, path, &c.nodes[seed].name);
        let mut callers = callers;
        callers.sort_unstable();
        callers.dedup();
        assign_sites(c, &callers, &sites, &mut result);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_caller_owns_only_its_own_sites() {
        let graph = crate::model::test_graph(&serde_json::json!({"nodes":[
            {"node_id":1,"span":{"start_line":1,"end_line":6}},
            {"node_id":2,"span":{"start_line":2,"end_line":4}}
        ]}));
        let sites = scan(
            "fn outer(){\n let f=|| {\n   read()\n };\n read();\n}",
            "main.rs",
            "read",
        );
        let mut evidence = Evidence::new();
        assign_sites(&graph.catalog, &[0, 1], &sites, &mut evidence);
        assert_eq!(evidence[&0].len(), 1);
        assert_eq!(evidence[&0][0].line, 5);
        assert!(!evidence[&0][0].used);
        assert_eq!(evidence[&1][0].line, 3);
        assert!(evidence[&1][0].shape);
        let mut nested_only = Evidence::new();
        assign_sites(&graph.catalog, &[0, 1], &evidence[&1], &mut nested_only);
        assert!(nested_only[&0].is_empty());
    }

    #[test]
    fn separates_positional_keyword_discard_and_unpacking() {
        let mut sites = scan(
            "def caller():\n    f(1)\n    x = f(a=1)\n    x, y = f(**kw)\n    # f(a=1)\n",
            "demo.py",
            "f",
        );
        sites.sort_by_key(|s| s.line);
        assert_eq!(sites.len(), 3);
        assert!(!sites[0].used && sites[0].keywords.is_empty());
        assert!(sites[1].used && sites[1].keywords.contains("a") && !sites[1].shape);
        assert!(sites[2].shape && sites[2].unpacked_arguments);
    }
    #[test]
    fn rust_destructuring_requires_arity_review_but_discard_does_not() {
        let mut sites = scan(
            "fn main(){\n crate::read();\n let (a,b) = read();\n let x=read();\n}",
            "main.rs",
            "read",
        );
        sites.sort_by_key(|s| s.line);
        assert_eq!(
            sites.iter().map(|s| (s.used, s.shape)).collect::<Vec<_>>(),
            [(false, false), (true, true), (true, false)]
        );
    }
}
