use std::collections::{HashMap, HashSet};

use rustpython_parser::ast;

use super::super::facts::Facts;
use super::super::model::{CallInfo, ImportInfo};
use crate::SourceSpan;

pub fn emit(calls: &[CallInfo], facts: &mut Facts) {
    let async_ids = facts
        .functions
        .values()
        .filter(|info| info.is_async)
        .map(|info| info.node_id.clone())
        .collect::<HashSet<_>>();

    let proven_spans = if async_ids.is_empty() {
        HashSet::new()
    } else {
        facts
            .edges
            .iter()
            .map(|entry| &entry.0)
            .filter(|edge| edge.relation == "calls" && async_ids.contains(&edge.target))
            .filter_map(|edge| edge.span.as_ref())
            .map(span_key)
            .collect::<HashSet<_>>()
    };

    let task_imports = collect_asyncio_imports(&facts.imports);

    for call in calls {
        if !call.outcome_eligible {
            continue;
        }
        let Some(record_span) = call.span.clone() else {
            continue;
        };
        let is_async_call = proven_spans.contains(&span_key(&record_span))
            || is_task_spawning_call(call, &task_imports);
        if !is_async_call {
            continue;
        }

        let line = record_span.start_line;
        let column = record_span.start_column.saturating_sub(1);
        let identity = format!(
            "@semantic/outcome-operation/python/{}:{line}:{column}",
            record_span.path
        );
        let operation = facts.add_node(
            "protocol",
            "outcome-operation:python:async",
            &record_span.path,
            &identity,
            Some(&identity),
            Some(record_span.clone()),
            None,
            None,
        );
        if call.bare_expression {
            continue;
        }
        let action_identity = format!("{identity}/consume:{line}:{column}");
        let action = facts.add_node(
            "protocol",
            "outcome-action:consume",
            &record_span.path,
            &action_identity,
            Some(&action_identity),
            Some(record_span.clone()),
            None,
            None,
        );
        facts.add_edge(&operation, &action, "contains", Some(record_span), None);
    }
}

#[derive(Default)]
struct AsyncioImports {
    /// Module-name -> local names bound to the `asyncio` module (`import asyncio [as ...]`).
    module_aliases: HashMap<String, HashSet<String>>,
    /// Module-name -> local names bound directly to `asyncio.create_task` or `asyncio.ensure_future`.
    function_aliases: HashMap<String, HashSet<String>>,
}

fn collect_asyncio_imports(imports: &[ImportInfo]) -> AsyncioImports {
    let mut result = AsyncioImports::default();
    for import in imports {
        if import.relative_level > 0 || import.target_module != "asyncio" {
            continue;
        }
        match import.target_name.as_deref() {
            None => {
                let local = import
                    .binding
                    .as_deref()
                    .unwrap_or("asyncio")
                    .to_owned();
                result
                    .module_aliases
                    .entry(import.module_name.clone())
                    .or_default()
                    .insert(local);
            }
            Some("create_task" | "ensure_future") => {
                let local = import
                    .binding
                    .as_deref()
                    .or(import.target_name.as_deref())
                    .unwrap_or("create_task")
                    .to_owned();
                result
                    .function_aliases
                    .entry(import.module_name.clone())
                    .or_default()
                    .insert(local);
            }
            _ => {}
        }
    }
    result
}

fn is_task_spawning_call(call: &CallInfo, imports: &AsyncioImports) -> bool {
    match &call.callee {
        ast::Expr::Name(name) => imports
            .function_aliases
            .get(&call.module_name)
            .is_some_and(|names| names.contains(name.id.as_str())),
        ast::Expr::Attribute(attr) => {
            let method = attr.attr.as_str();
            if !matches!(method, "create_task" | "ensure_future") {
                return false;
            }
            match attr.value.as_ref() {
                ast::Expr::Name(receiver) => {
                    receiver.id.as_str() == "asyncio"
                        || imports
                            .module_aliases
                            .get(&call.module_name)
                            .is_some_and(|aliases| aliases.contains(receiver.id.as_str()))
                }
                ast::Expr::Call(inner) if method == "create_task" => {
                    matches!(
                        inner.func.as_ref(),
                        ast::Expr::Attribute(loop_attr)
                            if matches!(
                                loop_attr.attr.as_str(),
                                "get_running_loop" | "get_event_loop"
                            )
                    )
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn span_key(span: &SourceSpan) -> (String, u64, u64, u64, u64) {
    (
        span.path.clone(),
        span.start_line,
        span.start_column,
        span.end_line,
        span.end_column,
    )
}
