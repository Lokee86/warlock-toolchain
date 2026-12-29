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
    pub uncertain: bool,
    pub positional: bool,
    pub shape: bool,
    pub keywords: HashSet<String>,
    pub unpacked_arguments: bool,
    pub line: u64,
}

fn grammar(path: &str, recorded: Option<&str>) -> Option<tree_sitter::Language> {
    use arcana::languages::{Grammar, source};
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    Some(match source(ext, recorded).grammar_candidates {
        [Grammar::Rust] => tree_sitter_rust::LANGUAGE.into(),
        [Grammar::Python] => tree_sitter_python::LANGUAGE.into(),
        [Grammar::Go] => tree_sitter_go::LANGUAGE.into(),
        [Grammar::CSharp] => tree_sitter_c_sharp::LANGUAGE.into(),
        [Grammar::JavaScript] => tree_sitter_javascript::LANGUAGE.into(),
        [Grammar::TypeScript] => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        [Grammar::Tsx] => tree_sitter_typescript::LANGUAGE_TSX.into(),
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

// Follow the value, not its spelling. A Go expression list is transparent
// only for a single value. In a longer list each item has its own slot.
fn result_expression(mut value: Node<'_>) -> Node<'_> {
    while let Some(parent) = value.parent() {
        match parent.kind() {
            "parenthesized_expression"
            | "await"
            | "await_expression"
            | "try_expression"
            | "as_expression"
            | "non_null_expression"
            | "satisfies_expression" => {}
            "expression_list"
                if parent
                    .named_children(&mut parent.walk())
                    .filter(|n| !n.is_extra())
                    .count()
                    == 1 => {}
            _ => break,
        }
        value = parent;
    }
    value
}

fn unpacks(parent: Node<'_>) -> bool {
    // Go var declarations repeat the name field. C# var (a,b) has
    // an unfielded tuple pattern as the declarator's first child.
    if parent.kind() == "var_spec" {
        return parent
            .children_by_field_name("name", &mut parent.walk())
            .nth(1)
            .is_some();
    }
    let target = parent
        .child_by_field_name("left")
        .or_else(|| parent.child_by_field_name("pattern"))
        .or_else(|| parent.child_by_field_name("name"))
        .or_else(|| {
            parent
                .named_child(0)
                .filter(|_| parent.kind() == "variable_declarator")
        });
    target.is_some_and(|n| {
        matches!(
            n.kind(),
            "tuple_pattern"
                | "pattern_list"
                | "list_pattern"
                | "array_pattern"
                | "tuple_expression"
        ) || (n.kind() == "expression_list" && n.named_child_count() > 1)
    })
}

fn inspect_result(call: Node<'_>, usage: &mut Usage) {
    let value = result_expression(call);
    let Some(parent) = value.parent() else {
        return;
    };
    usage.used = parent.kind() != "expression_statement";
    usage.shape = match parent.kind() {
        "return_statement" | "return_expression" | "block" | "arrow_expression_clause" => true,
        "arrow_function" | "lambda" | "lambda_expression" | "closure_expression" => {
            parent.child_by_field_name("body") == Some(value)
        }
        // fetch()[i] depends on result structure. data[fetch()] does not.
        "subscript" | "index_expression" | "element_access_expression" | "subscript_expression" => {
            parent.named_child(0) == Some(value)
        }
        "field_expression" => parent
            .child_by_field_name("field")
            .is_some_and(|n| n.kind() == "integer_literal"),
        _ => unpacks(parent),
    };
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

// A direct call in the same caller does not account for an indirect
// invocation through a local binding. Do not infer uses from the binding.
fn binds_function(n: Node<'_>, source: &[u8], name: &str) -> bool {
    let rhs = match n.kind() {
        "let_declaration" | "variable_declarator" => n.child_by_field_name("value"),
        "assignment" | "assignment_expression" => n.child_by_field_name("right"),
        _ => None,
    };
    rhs.is_some_and(|v| v.kind() == "identifier" && v.utf8_text(source) == Ok(name))
}

#[cfg(test)]
pub(crate) fn scan(source: &str, path: &str, name: &str) -> Vec<Usage> {
    grammar(path, None)
        .map(|grammar| scan_language(source, name, grammar))
        .unwrap_or_default()
}

fn scan_language(source: &str, name: &str, language: tree_sitter::Language) -> Vec<Usage> {
    let mut parser = Parser::new();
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
                uncertain: n.has_error(),
                ..Default::default()
            };
            inspect_args(n, source.as_bytes(), &mut usage);
            inspect_result(n, &mut usage);
            output.push(usage);
        } else if binds_function(n, source.as_bytes(), name) {
            output.push(Usage {
                line: n.start_position().row as u64 + 1,
                uncertain: true,
                ..Default::default()
            });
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
        let Some(language) = grammar(path, Some(&c.nodes[callers[0]].language)) else {
            continue;
        };
        let Ok(text) = source_text(repo, path) else {
            continue;
        };
        let sites = scan_language(&text, &c.nodes[seed].name, language);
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
    fn forwarded_and_unpacked_results_survive_syntax_wrappers() {
        for (file, source) in [
            (
                "m.py",
                "async def f():\n a,b = await fetch()\n return ((fetch()))\n",
            ),
            (
                "m.rs",
                "async fn f(){let (a,b) = fetch().await?; let x = fetch()?.0; fetch() }",
            ),
            (
                "m.go",
                "package m\nfunc f(){a,b:=fetch(); var x,y = fetch(); return fetch()}",
            ),
            (
                "m.cs",
                "class C {int F(){var (x,y)=fetch(); (a,b)=fetch(); return fetch()[0];}}",
            ),
            (
                "m.js",
                "async function f(){let [a,b] = await fetch(); return fetch()[0];}",
            ),
            ("m.ts", "const f = () => fetch() as T;"),
        ] {
            let sites = scan(source, file, "fetch");
            assert_eq!(sites.len(), source.matches("fetch()").count(), "{file}");
            assert!(sites.iter().all(|s| s.used && s.shape), "{file} {sites:?}");
        }
    }

    #[test]
    fn a_scalar_discard_or_nested_call_is_not_tuple_forwarding() {
        for (file, source, used) in [
            ("m.py", "(fetch())", false),
            ("m.py", "x = data[fetch()]", true),
            ("m.py", "def f():\n return wrap(fetch())\n", true),
            ("m.rs", "fn f(){let single = (fetch()?);}", true),
            ("m.go", "package m\nfunc f(){a,b:=fetch(),0}", true),
            ("m.js", "async function f(){await fetch();}", false),
        ] {
            let sites = scan(source, file, "fetch");
            assert_eq!(sites.len(), 1, "{source}");
            assert_eq!((sites[0].used, sites[0].shape), (used, false), "{source}");
        }
    }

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
