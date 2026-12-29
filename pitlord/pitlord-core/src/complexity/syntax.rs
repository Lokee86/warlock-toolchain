use super::ComplexityMeasurement;
use super::decisions::decisions;
use crate::graph::Span;
use std::collections::BTreeMap;
use tree_sitter::{Node, Parser, Point, Tree};

fn parse(source: &str, ext: &str, recorded: Option<&str>) -> Option<Tree> {
    let grammar = lexicon::languages::source(ext, recorded).grammar(source)?;
    let mut parser = Parser::new();
    parser.set_language(&language(grammar)).ok()?;
    parser.parse(source, None)
}

fn language(grammar: lexicon::languages::Grammar) -> tree_sitter::Language {
    use lexicon::languages::Grammar;
    match grammar {
        Grammar::Rust => tree_sitter_rust::LANGUAGE,
        Grammar::Python => tree_sitter_python::LANGUAGE,
        Grammar::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
        Grammar::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
        Grammar::JavaScript => tree_sitter_javascript::LANGUAGE,
        Grammar::Go => tree_sitter_go::LANGUAGE,
        Grammar::Ruby => tree_sitter_ruby::LANGUAGE,
        Grammar::C => tree_sitter_c::LANGUAGE,
        Grammar::Cpp => tree_sitter_cpp::LANGUAGE,
        Grammar::CSharp => tree_sitter_c_sharp::LANGUAGE,
        Grammar::Java => tree_sitter_java::LANGUAGE,
        Grammar::Kotlin => tree_sitter_kotlin_ng::LANGUAGE,
        Grammar::GdScript => tree_sitter_gdscript::LANGUAGE,
        Grammar::Blood => tree_sitter_blood::LANGUAGE,
    }
    .into()
}

// Lexicon uses Unicode scalar columns for several native adapters, UTF-16
// for TypeScript and Roslyn, and byte columns for Ruby, Go and Blood.
fn graph_point(mut point: Point, byte: usize, source: &str, ext: &str) -> Point {
    let prefix = &source[byte - point.column..byte];
    point.column = match ext {
        "rs" | "py" | "pyi" | "kt" | "kts" | "java" => prefix.chars().count(),
        "ts" | "tsx" | "js" | "jsx" | "cjs" | "mjs" | "cts" | "mts" | "cs" => {
            prefix.encode_utf16().count()
        }
        _ => point.column,
    };
    point
}

fn callable(node: Node<'_>, ext: &str) -> bool {
    if !node.is_named() {
        return false;
    }
    if ext == "rb" && matches!(node.kind(), "block" | "do_block") {
        // The body of a -> lambda already belongs to the lambda.
        return !node
            .parent()
            .is_some_and(|parent| parent.kind() == "lambda");
    }
    matches!(
        node.kind(),
        "function_item"
            | "closure_expression"
            | "function_definition"
            | "lambda"
            | "function_declaration"
            | "function_expression"
            | "method_definition"
            | "generator_function"
            | "generator_function_declaration"
            | "arrow_function"
            | "method_declaration"
            | "func_literal"
            | "method"
            | "singleton_method"
            | "lambda_expression"
            | "constructor_declaration"
            | "compact_constructor_declaration"
            | "local_function_statement"
            | "anonymous_method_expression"
            | "anonymous_function"
            | "lambda_literal"
            | "secondary_constructor"
            | "constructor_definition"
            | "fn_item"
            | "closure"
            | "test_item"
    )
}

struct Scope {
    bytes: std::ops::Range<usize>,
    start: Point,
    end: Point,
    parent: Option<usize>,
    decisions: usize,
    name: Option<String>,
    measured: Option<usize>,
}

/// Parse once per file. Assign each branch to its innermost callable, even
/// when the graph does not expose the inner declaration as a separate node.
#[derive(Default)]
pub(super) struct Syntax {
    scopes: Vec<Scope>,
    free: usize,
}

impl Syntax {
    pub(super) fn new(source: &str, ext: &str, recorded: Option<&str>) -> Option<Self> {
        let tree = parse(source, ext, recorded)?;
        let ext = &*ext.to_ascii_lowercase();
        let mut syntax = Self::default();
        let mut cursor = tree.walk();
        let mut current = None;
        loop {
            let node = cursor.node();
            if node.is_named() {
                current = syntax.enter(node, source, current, ext);
            }
            if cursor.goto_first_child() {
                continue;
            }
            loop {
                if callable(cursor.node(), ext) {
                    current = current.and_then(|i| syntax.scopes[i].parent);
                }
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    return Some(syntax);
                }
            }
        }
    }

    fn enter(
        &mut self,
        node: Node<'_>,
        source: &str,
        current: Option<usize>,
        ext: &str,
    ) -> Option<usize> {
        if callable(node, ext) {
            self.scopes.push(Scope {
                bytes: node.byte_range(),
                start: graph_point(node.start_position(), node.start_byte(), source, ext),
                end: graph_point(node.end_position(), node.end_byte(), source, ext),
                parent: current,
                decisions: 0,
                name: node
                    .child_by_field_name("name")
                    .map(|name| source[name.byte_range()].to_owned()),
                measured: None,
            });
            return Some(self.scopes.len() - 1);
        }
        let points = decisions(node, source, ext);
        if let Some(i) = current {
            self.scopes[i].decisions += points;
        } else {
            self.free += points;
        }
        current
    }

    pub(super) fn score(&self) -> usize {
        1 + self.free
            + self
                .scopes
                .iter()
                .filter(|s| s.parent.is_none())
                .map(|s| s.decisions)
                .sum::<usize>()
    }

    pub(super) fn score_span(&mut self, span: &Span, index: usize) -> Option<usize> {
        let start = span.start_line.saturating_sub(1) as usize;
        let end = span.end_line.max(span.start_line).saturating_sub(1) as usize;
        let col = span.start_column.saturating_sub(1) as usize;
        let first = self.scopes.partition_point(|s| s.start.row < start);
        // The graph span may also cover a doc comment, attributes or a
        // variable assignment. Use both ends to distinguish inline lambdas.
        let scope = self.scopes[first..]
            .iter_mut()
            .take_while(|s| s.start.row <= end)
            .min_by_key(|s| {
                (
                    s.start.row.abs_diff(start) + s.end.row.abs_diff(end),
                    s.start.column.abs_diff(col),
                    s.end
                        .column
                        .abs_diff(span.end_column.saturating_sub(1) as usize),
                )
            })?;
        scope.measured = Some(index);
        Some(1 + scope.decisions)
    }

    /// A language adapter can omit local functions. Keep those independently
    /// enforceable, but only underneath an indexed owner, never twice.
    pub(super) fn append_nested(mut self, source: &str, results: &mut Vec<ComplexityMeasurement>) {
        let mut ordinals = BTreeMap::new();
        for i in 0..self.scopes.len() {
            let scope = &self.scopes[i];
            if scope.measured.is_some() {
                continue;
            }
            let Some(parent) = scope.parent.and_then(|p| self.scopes[p].measured) else {
                continue;
            };
            let owner = &results[parent];
            // A positional ID could hand an unrelated sibling a saved ceiling
            // after a move or deletion. Only identical bodies share an ordinal.
            let name = scope.name.as_deref().unwrap_or("<anonymous>");
            let digest = crate::sha256_hex(&source.as_bytes()[scope.bytes.clone()]);
            let ordinal = ordinals.entry((parent, digest.clone())).or_insert(0);
            *ordinal += 1;
            let mut unique = format!("{name}@{}", &digest[..16]);
            if *ordinal > 1 {
                unique.push_str(&format!("#{ordinal}"));
            }
            let measurement = ComplexityMeasurement {
                path: owner.path.clone(),
                symbol: format!("{}::{unique}", owner.symbol),
                qualified_name: format!("{}::{unique}", owner.qualified_name),
                start_line: scope.start.row as u32 + 1,
                end_line: scope.end.row as u32 + 1,
                complexity: 1 + scope.decisions,
                decision_points: scope.decisions,
            };
            self.scopes[i].measured = Some(results.len());
            results.push(measurement);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{language, parse};
    use lexicon::languages::Grammar;

    #[test]
    fn use_c_family_header_evidence_when_selecting_parser() {
        // An empty namespace can be syntactically valid under both grammars.
        // Check parser identity directly instead of relying on syntax errors.
        for (text, label, expected) in [
            ("namespace n {}", "c", Grammar::C),
            ("int fn(void);", "cpp", Grammar::Cpp),
        ] {
            let tree = parse(text, "h", Some(label)).unwrap();
            assert_eq!(*tree.language(), language(expected));
        }
        for (source, expected) in [
            ("int fn(void);", Grammar::C),
            ("namespace n { struct A {}; }", Grammar::Cpp),
        ] {
            let tree = parse(source, "h", None).unwrap();
            assert_eq!(*tree.language(), language(expected));
            assert!(
                !tree.root_node().has_error(),
                "{}",
                tree.root_node().to_sexp()
            );
        }
    }
}
