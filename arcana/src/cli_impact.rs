use serde_json::{Value, json};

use crate::cli::ImpactCommand;
use crate::cli_commands::CliCommandError;
use crate::protocol::ProtocolSnapshot;
use crate::repository::RelationKind;

pub fn run_impact(command: &ImpactCommand) -> Result<String, CliCommandError> {
    let (path, pin) = command.selection.open()?;
    let snapshot = match pin.as_ref() {
        Some(pin) => pin.protocol()?,
        None => ProtocolSnapshot::open(&path)?,
    };
    let node_id = match command.node {
        Some(node_id) => node_id,
        None => resolve_node(&snapshot, command)?,
    };
    let mut request = json!({
        "op": "impact",
        "node_id": node_id,
    });
    if !command.relations.is_empty() {
        request["relations"] = Value::from(
            command
                .relations
                .iter()
                .map(RelationKind::as_str)
                .collect::<Vec<_>>(),
        );
    }
    if let Some(max_depth) = command.max_depth {
        request["max_depth"] = Value::from(max_depth);
    }
    if let Some(limit) = command.limit {
        request["limit"] = Value::from(limit);
    }
    let mut result = execute(&snapshot, &request)?;
    if let Some(lease) = &pin {
        result["generation"] = Value::String(lease.generation.clone());
        result["snapshot_id"] = Value::String(lease.snapshot_id.clone());
    }
    if command.json {
        return Ok(result.to_string());
    }
    let mut text = format_text(&result);
    if let Some(pin) = &pin {
        text.push_str(&format!(
            "generation={} snapshot_id={}\n",
            pin.generation, pin.snapshot_id
        ));
    }
    Ok(text)
}

fn resolve_node(
    snapshot: &ProtocolSnapshot,
    command: &ImpactCommand,
) -> Result<u32, CliCommandError> {
    let name = command.name.as_deref().unwrap_or_default();
    let mut request = json!({
        "op": "resolve_symbol",
        "name": name,
    });
    if let Some(kind) = &command.kind {
        request["kind"] = Value::from(kind.as_str());
    }
    if let Some(path) = &command.path {
        request["path"] = Value::from(path.as_str());
    }
    let result = execute(snapshot, &request)?;
    let nodes = result
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let Some(first) = nodes.first() else {
        return Err(CliCommandError::Request(format!(
            "no node matches name {name:?} in the current snapshot"
        )));
    };
    first
        .get("node_id")
        .and_then(Value::as_u64)
        .map(|id| id as u32)
        .ok_or_else(|| {
            CliCommandError::Request("resolve_symbol returned a node without node_id".to_owned())
        })
}

fn execute(snapshot: &ProtocolSnapshot, request: &Value) -> Result<Value, CliCommandError> {
    let response = snapshot.handle_line(&request.to_string());
    if response.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(response.get("result").cloned().unwrap_or(Value::Null));
    }
    let message = response
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or("request failed");
    Err(CliCommandError::Request(message.to_owned()))
}

fn format_text(result: &Value) -> String {
    let node_id = result.get("node_id").and_then(Value::as_u64).unwrap_or(0);
    let count = result.get("count").and_then(Value::as_u64).unwrap_or(0);
    let returned = result.get("returned").and_then(Value::as_u64).unwrap_or(0);
    let truncated = result.get("truncated").and_then(Value::as_bool) == Some(true);
    let mut lines = vec![if truncated {
        format!("node {node_id}: {count} impacted node(s) (showing {returned}, truncated)")
    } else {
        format!("node {node_id}: {count} impacted node(s)")
    }];
    if let Some(dependents) = result.get("dependents").and_then(Value::as_array) {
        for dependent in dependents {
            let depth = dependent.get("depth").and_then(Value::as_u64).unwrap_or(0);
            let node = dependent.get("node");
            let kind = node
                .and_then(|value| value.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or("node");
            let name = node
                .and_then(|value| value.get("qualified_name"))
                .and_then(Value::as_str)
                .or_else(|| {
                    node.and_then(|value| value.get("name"))
                        .and_then(Value::as_str)
                })
                .unwrap_or("?");
            let path = node
                .and_then(|value| value.get("path"))
                .and_then(Value::as_str)
                .unwrap_or("");
            lines.push(format!("depth {depth}: {kind} {name} ({path})"));
        }
    }
    lines.join("\n")
}
