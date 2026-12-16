use rustpython_parser::ast;

use super::super::facts::Facts;
use super::super::model::SourceFile;
use super::super::source::{byte_location, generated, span};
use super::handler_identity;

pub fn emit_file(file: &SourceFile, facts: &mut Facts) {
    let Some(suite) = &file.suite else { return };
    if generated(&file.source) {
        return;
    }
    walk_suite(file, suite, None, facts);
}

fn walk_suite(
    file: &SourceFile,
    suite: &ast::Suite,
    inherited_if_suffix: Option<&[ast::Stmt]>,
    facts: &mut Facts,
) {
    for (index, statement) in suite.iter().enumerate() {
        let local_suffix = &suite[index + 1..];
        let downstream = if local_suffix.is_empty() {
            inherited_if_suffix.unwrap_or(&[])
        } else {
            local_suffix
        };

        match statement {
            ast::Stmt::FunctionDef(value) => walk_suite(file, &value.body, None, facts),
            ast::Stmt::AsyncFunctionDef(value) => walk_suite(file, &value.body, None, facts),
            ast::Stmt::ClassDef(value) => walk_suite(file, &value.body, None, facts),
            ast::Stmt::If(value) => {
                walk_suite(file, &value.body, Some(downstream), facts);
                walk_suite(file, &value.orelse, Some(downstream), facts);
            }
            ast::Stmt::For(value) => {
                walk_suite(file, &value.body, None, facts);
                walk_suite(file, &value.orelse, None, facts);
            }
            ast::Stmt::AsyncFor(value) => {
                walk_suite(file, &value.body, None, facts);
                walk_suite(file, &value.orelse, None, facts);
            }
            ast::Stmt::While(value) => {
                walk_suite(file, &value.body, None, facts);
                walk_suite(file, &value.orelse, None, facts);
            }
            ast::Stmt::With(value) => walk_suite(file, &value.body, None, facts),
            ast::Stmt::AsyncWith(value) => walk_suite(file, &value.body, None, facts),
            ast::Stmt::Try(value) => {
                emit_empty_handler_flows(file, &value.handlers, downstream, facts);
                walk_suite(file, &value.body, None, facts);
                for handler in &value.handlers {
                    let ast::ExceptHandler::ExceptHandler(handler) = handler;
                    walk_suite(file, &handler.body, None, facts);
                }
                walk_suite(file, &value.orelse, None, facts);
                walk_suite(file, &value.finalbody, None, facts);
            }
            ast::Stmt::TryStar(value) => {
                emit_empty_handler_flows(file, &value.handlers, downstream, facts);
                walk_suite(file, &value.body, None, facts);
                for handler in &value.handlers {
                    let ast::ExceptHandler::ExceptHandler(handler) = handler;
                    walk_suite(file, &handler.body, None, facts);
                }
                walk_suite(file, &value.orelse, None, facts);
                walk_suite(file, &value.finalbody, None, facts);
            }
            ast::Stmt::Match(value) => {
                for case in &value.cases {
                    walk_suite(file, &case.body, None, facts);
                }
            }
            _ => {}
        }
    }
}

fn emit_empty_handler_flows(
    file: &SourceFile,
    handlers: &[ast::ExceptHandler],
    downstream: &[ast::Stmt],
    facts: &mut Facts,
) {
    for handler in handlers {
        let ast::ExceptHandler::ExceptHandler(handler) = handler;
        if handler.body.is_empty()
            || !handler
                .body
                .iter()
                .all(|statement| matches!(statement, ast::Stmt::Pass(_)))
        {
            continue;
        }
        let (handler_identity, line, column) = handler_identity(file, handler);
        let (flow, evidence_line, evidence_column, record_span) =
            if has_explanatory_comment(file, handler) {
                ("intentional-suppression", line, column, span(handler, file))
            } else if let Some((flow, evidence)) = classify(downstream) {
                let (line, column) = byte_location(evidence, file);
                (flow, line, column, span(evidence, file))
            } else {
                continue;
            };
        let handler_id = crate::node_id("python", "protocol", &handler_identity);
        let identity = format!("{handler_identity}/flow-{flow}:{evidence_line}:{evidence_column}");
        let id = facts.add_node(
            "protocol",
            &format!("error-flow:{flow}"),
            &file.relative,
            &identity,
            Some(&identity),
            record_span.clone(),
            None,
            None,
        );
        facts.add_edge(&handler_id, &id, "contains", record_span, None);
    }
}

fn has_explanatory_comment(file: &SourceFile, handler: &ast::ExceptHandlerExceptHandler) -> bool {
    use rustpython_parser::ast::Ranged;
    // Skip the exception expression, which can contain '#' in a string literal.
    let start = handler
        .type_
        .as_ref()
        .map_or(handler.range.start(), |ty| ty.end())
        .to_usize();
    let end = handler.range.end().to_usize();
    let tail = &file.source[end..];
    let snippet = &file.source[start..end + tail.find('\n').unwrap_or(tail.len())];
    snippet
        .lines()
        .filter_map(|line| line.split_once('#'))
        .any(|(_, comment)| {
            let text = comment.trim().to_ascii_lowercase();
            if let Some(directive) = text.strip_prefix("pitlord:") {
                let mut words = directive.split_whitespace();
                return words.next() == Some("ignore")
                    && matches!(words.next(), None | Some("swallowed-error"));
            }
            [
                "intentionally ignored",
                "deliberately ignored",
                "safe to ignore",
            ]
            .iter()
            .any(|phrase| {
                text.strip_prefix(phrase).is_some_and(|rest| {
                    rest.is_empty() || rest.starts_with([' ', '.', ',', ':', '-', '!'])
                })
            })
        })
}

fn classify(statements: &[ast::Stmt]) -> Option<(&'static str, &ast::Stmt)> {
    let first = statements.first()?;
    match first {
        ast::Stmt::Raise(_) => Some(("enclosing-propagation", first)),
        ast::Stmt::Return(_) | ast::Stmt::Try(_) | ast::Stmt::TryStar(_) => {
            Some(("fallback", first))
        }
        ast::Stmt::Assign(_) | ast::Stmt::AnnAssign(_) | ast::Stmt::AugAssign(_)
            if statements
                .get(1)
                .is_some_and(|next| matches!(next, ast::Stmt::Return(_))) =>
        {
            Some(("fallback", first))
        }
        _ => Some(("continuation", first)),
    }
}
