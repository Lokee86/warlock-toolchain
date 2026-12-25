use crate::{AdapterError, FactRecord, NodeRecord, SourceSpan, node_id as lexicon_node_id};

use super::{
    discovery::Inventory,
    observations::{Observation, SemanticErrorHandler, SemanticOutcomeOperation, Span},
    semantic_fact_index::FactIndex,
    semantic_facts::source_span,
    semantic_facts_support::push_edge,
};

const CAPABILITIES: &str = "control-flow,error-handling,calls,source-spans,outcome-obligations";
const ACTION_KINDS: &[&str] = &["propagate", "record", "recover"];
const FLOW_KINDS: &[&str] = &[
    "fallback",
    "enclosing-propagation",
    "intentional-suppression",
    "continuation",
];
const OBLIGATIONS: &[&str] = &["fallible", "async"];

pub(super) fn add(
    observation: &Observation,
    inventory: &Inventory,
    records: &mut Vec<FactRecord>,
    index: &mut FactIndex,
) -> Result<bool, AdapterError> {
    let Observation::SemanticFile {
        owner,
        generated,
        handlers,
        outcomes,
    } = observation
    else {
        return Ok(false);
    };
    if !inventory.files.iter().any(|file| file.path == *owner) {
        return Err(AdapterError::new(format!(
            "Go semantic-file owner is not in the inventory: {owner:?}"
        )));
    }
    if *generated {
        return Ok(true);
    }

    let identity = format!("@semantic/capabilities/go/{owner}");
    let capability_id = protocol_id(&identity);
    index.push_node(
        records,
        NodeRecord {
            attributes: None,
            content_id: None,
            id: capability_id,
            kind: "protocol".into(),
            name: format!("semantic-capabilities:go:{CAPABILITIES}"),
            owner: Some(owner.clone()),
            path: owner.clone(),
            qualified_name: identity,
            span: None,
        },
    );
    for handler in handlers {
        emit_handler(owner, handler, records, index)?;
    }
    for outcome in outcomes {
        emit_outcome(owner, outcome, records, index)?;
    }
    Ok(true)
}

fn emit_handler(
    owner: &str,
    handler: &SemanticErrorHandler,
    records: &mut Vec<FactRecord>,
    index: &mut FactIndex,
) -> Result<(), AdapterError> {
    let identity = format!("@semantic/error-handler/go/{owner}:{}", handler.key);
    let handler_span = file_span(owner, &handler.span);
    let handler_id = protocol_id(&identity);
    index.push_node(
        records,
        NodeRecord {
            attributes: None,
            content_id: None,
            id: handler_id.clone(),
            kind: "protocol".into(),
            name: "error-handler:go".into(),
            owner: Some(owner.to_owned()),
            path: owner.to_owned(),
            qualified_name: identity.clone(),
            span: handler_span,
        },
    );
    for tag in &handler.actions {
        if !ACTION_KINDS.contains(&tag.kind.as_str()) {
            return Err(AdapterError::new(format!(
                "Go semantic-file action kind is unsupported: {:?}",
                tag.kind
            )));
        }
        let tag_identity = format!(
            "{identity}/{}:{}:{}",
            tag.kind, tag.span.start_line, tag.span.start_column
        );
        let tag_span = file_span(owner, &tag.span);
        let tag_id = protocol_id(&tag_identity);
        index.push_node(
            records,
            NodeRecord {
                attributes: None,
                content_id: None,
                id: tag_id.clone(),
                kind: "protocol".into(),
                name: format!("error-action:{}", tag.kind),
                owner: Some(owner.to_owned()),
                path: owner.to_owned(),
                qualified_name: tag_identity,
                span: tag_span.clone(),
            },
        );
        push_edge(
            records,
            index,
            handler_id.clone(),
            tag_id,
            "contains",
            Some(owner.to_owned()),
            tag_span,
        );
    }
    for tag in &handler.flows {
        if !FLOW_KINDS.contains(&tag.kind.as_str()) {
            return Err(AdapterError::new(format!(
                "Go semantic-file flow kind is unsupported: {:?}",
                tag.kind
            )));
        }
        let tag_identity = format!(
            "{identity}/flow-{}:{}:{}",
            tag.kind, tag.span.start_line, tag.span.start_column
        );
        let tag_span = file_span(owner, &tag.span);
        let tag_id = protocol_id(&tag_identity);
        index.push_node(
            records,
            NodeRecord {
                attributes: None,
                content_id: None,
                id: tag_id.clone(),
                kind: "protocol".into(),
                name: format!("error-flow:{}", tag.kind),
                owner: Some(owner.to_owned()),
                path: owner.to_owned(),
                qualified_name: tag_identity,
                span: tag_span.clone(),
            },
        );
        push_edge(
            records,
            index,
            handler_id.clone(),
            tag_id,
            "contains",
            Some(owner.to_owned()),
            tag_span,
        );
    }
    Ok(())
}

fn emit_outcome(
    owner: &str,
    outcome: &SemanticOutcomeOperation,
    records: &mut Vec<FactRecord>,
    index: &mut FactIndex,
) -> Result<(), AdapterError> {
    if !OBLIGATIONS.contains(&outcome.obligation.as_str()) {
        return Err(AdapterError::new(format!(
            "Go semantic-file obligation is unsupported: {:?}",
            outcome.obligation
        )));
    }
    let identity = format!("@semantic/outcome-operation/go/{owner}:{}", outcome.key);
    let operation_id = protocol_id(&identity);
    index.push_node(
        records,
        NodeRecord {
            attributes: None,
            content_id: None,
            id: operation_id.clone(),
            kind: "protocol".into(),
            name: format!("outcome-operation:go:{}", outcome.obligation),
            owner: Some(owner.to_owned()),
            path: owner.to_owned(),
            qualified_name: identity.clone(),
            span: file_span(owner, &outcome.span),
        },
    );
    let Some(consume) = &outcome.consume_span else {
        return Ok(());
    };
    let consume_identity = format!(
        "{identity}/consume:{}:{}",
        consume.start_line, consume.start_column
    );
    let consume_span = file_span(owner, consume);
    let consume_id = protocol_id(&consume_identity);
    index.push_node(
        records,
        NodeRecord {
            attributes: None,
            content_id: None,
            id: consume_id.clone(),
            kind: "protocol".into(),
            name: "outcome-action:consume".into(),
            owner: Some(owner.to_owned()),
            path: owner.to_owned(),
            qualified_name: consume_identity,
            span: consume_span.clone(),
        },
    );
    push_edge(
        records,
        index,
        operation_id,
        consume_id,
        "contains",
        Some(owner.to_owned()),
        consume_span,
    );
    Ok(())
}

fn file_span(owner: &str, span: &Span) -> Option<SourceSpan> {
    Some(source_span(owner, span))
}

fn protocol_id(identity: &str) -> String {
    lexicon_node_id("go", "protocol", identity)
}
