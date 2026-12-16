use std::collections::{HashMap, HashSet};

use rustpython_parser::ast;

use super::super::facts::Facts;
use super::super::model::CallInfo;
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

    let mut imports = HashMap::new();
    for import in &facts.imports {
        if let Some(name) = &import.binding {
            let key = (import.owner_id.clone(), name.clone());
            if import.relative_level == 0 && import.target_module == "asyncio" {
                imports.insert(key, import.target_name.clone());
            } else {
                imports.remove(&key);
            }
        }
    }
    if async_ids.is_empty() && imports.is_empty() {
        return;
    }

    for call in calls {
        if !call.outcome_eligible {
            continue;
        }
        let Some(record_span) = call.span.clone() else {
            continue;
        };
        let is_async_call = proven_spans.contains(&span_key(&record_span))
            || (!imports.is_empty() && is_task_spawning_call(call, &imports, facts));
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

type AsyncioImports = HashMap<(String, String), Option<String>>;

fn is_task_spawning_call(call: &CallInfo, imports: &AsyncioImports, facts: &Facts) -> bool {
    let binding = |name: &str| {
        let mut scope = call.scope_id.as_str();
        loop {
            let key = (scope.to_owned(), name.to_owned());
            if facts.data_symbols.contains_key(&key) {
                return None;
            }
            if let Some((target, _)) = facts.scope_bindings.get(&key) {
                // A repository-local module is not evidence of a stdlib task.
                return target.is_none().then(|| imports.get(&key)).flatten();
            }
            scope = facts.scope_parents.get(scope)?;
        }
    };
    let matches_function = |func: &ast::Expr, names: &[&str]| match func {
        ast::Expr::Name(name) => matches!(
            binding(name.id.as_str()), Some(Some(imported)) if names.contains(&imported.as_str())
        ),
        ast::Expr::Attribute(attr) if names.contains(&attr.attr.as_str()) => matches!(
            attr.value.as_ref(),
            ast::Expr::Name(name) if matches!(binding(name.id.as_str()), Some(None))
        ),
        _ => false,
    };
    if matches_function(&call.callee, &["create_task", "ensure_future"]) {
        return true;
    }
    matches!(&call.callee, ast::Expr::Attribute(attr)
        if attr.attr.as_str() == "create_task"
            && matches!(attr.value.as_ref(), ast::Expr::Call(inner)
                if matches_function(&inner.func, &["get_running_loop", "get_event_loop"])))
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
