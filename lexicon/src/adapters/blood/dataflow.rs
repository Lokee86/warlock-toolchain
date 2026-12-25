//! Conservative `reads`/`writes` emission for locals, fields, and constants.

use std::collections::BTreeMap;

use super::facts::{Facts, source_span};
use super::model::*;
use super::resolve::{FileScope, Index, LocalInfo, MemberResolution, Scope};

/// Emits a single path access. Only owners proven from static types or
/// namespaces produce edges; anything else records an `unresolved` fact.
pub(crate) fn emit_access(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    access: &Access,
) {
    let span = Some(source_span(access.span, &file.relative));
    let owner = Some(file.relative.as_str());
    let relation = if access.write { "writes" } else { "reads" };
    let segments = &access.segments;
    if segments.is_empty() {
        return;
    }
    let unresolved = |facts: &mut Facts, reason: &str, candidate: Option<String>| {
        facts.add_unresolved(
            &scope.node_id,
            relation,
            &access.text,
            reason,
            span.clone(),
            owner,
            candidate,
            Some(file.namespace.clone()),
        );
    };

    if segments.len() == 1 {
        emit_bare_access(index, file, scope, locals, facts, access, &unresolved);
        return;
    }
    emit_qualified_access(index, file, scope, locals, facts, access, &unresolved);
}

/// `x` — a bare local/param read or a single-segment symbol reference.
fn emit_bare_access(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    access: &Access,
    unresolved: &dyn Fn(&mut Facts, &str, Option<String>),
) {
    let span = Some(source_span(access.span, &file.relative));
    let owner = Some(file.relative.as_str());
    let relation = if access.write { "writes" } else { "reads" };
    let name = &access.segments[0];
    // Bare `self` reads and `_` discards carry no targetable symbol.
    if name == "self" || name == "_" {
        return;
    }
    if let Some(local) = locals.get(name) {
        facts.add_dataflow_edge(&scope.node_id, &local.id, relation, span, owner);
        return;
    }
    if super::resolve::is_builtin_name(name) {
        return;
    }
    match index.symbol(&file.package, &file.namespace, name) {
        super::resolve::Outcome::Unique(symbol) => {
            facts.add_dataflow_edge(&scope.node_id, &symbol.id(), relation, span, owner)
        }
        super::resolve::Outcome::Ambiguous => {
            unresolved(facts, "ambiguous-target", Some(name.clone()))
        }
        super::resolve::Outcome::Missing => {
            unresolved(facts, "external-target", Some(name.clone()))
        }
    }
}

/// `x.f` / `x.f.g` — a member path rooted in a local/param/`self`, or a
/// namespace/type-qualified member (`ns.CONST`, `Enum.Variant`).
fn emit_qualified_access(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    locals: &BTreeMap<String, LocalInfo>,
    facts: &mut Facts,
    access: &Access,
    unresolved: &dyn Fn(&mut Facts, &str, Option<String>),
) {
    let span = Some(source_span(access.span, &file.relative));
    let owner = Some(file.relative.as_str());
    let relation = if access.write { "writes" } else { "reads" };
    let segments = &access.segments;
    // Receiver-qualified access: `x.f` where `x` is a typed local/param, or
    // `self.f` inside a method.
    let receiver = &segments[0];
    if receiver == "_" {
        return;
    }
    let receiver_type = if receiver == "self" || receiver == "Self" {
        scope.self_type.clone()
    } else {
        locals
            .get(receiver)
            .and_then(|local| local.ty.canonical.clone())
    };
    if let Some(type_canonical) = receiver_type {
        emit_typed_member(index, file, scope, facts, access, &type_canonical);
        return;
    }
    if let Some(local) = locals.get(receiver) {
        // Annotated but builtin/external receiver — not an untyped target.
        if local.ty.builtin {
            unresolved(facts, "builtin-target", Some(segments[1].clone()));
            return;
        }
        if local.ty.external {
            unresolved(facts, "external-target", Some(segments[1].clone()));
            return;
        }
        if local.ty.unknown_member {
            unresolved(facts, "missing-target", Some(segments[1].clone()));
            return;
        }
    }

    // Namespace/type-qualified member: `ns.CONST`, `Enum.Variant`, `ns.T.f`.
    match index.member_path(&file.package, &file.namespace, segments) {
        MemberResolution::Resolved(ids) if ids.len() == 1 => {
            facts.add_dataflow_edge(&scope.node_id, &ids[0], relation, span, owner);
        }
        MemberResolution::Resolved(_) | MemberResolution::Ambiguous => {
            unresolved(facts, "ambiguous-target", segments.last().cloned())
        }
        MemberResolution::Missing => unresolved(
            facts,
            if super::resolve::is_builtin_name(receiver)
                || super::resolve::is_std_rooted(&segments.join("."))
            {
                "builtin-target"
            } else {
                "external-target"
            },
            segments.last().cloned(),
        ),
    }
}

/// Field/method member access on a statically typed receiver.
fn emit_typed_member(
    index: &Index,
    file: &FileScope,
    scope: &Scope,
    facts: &mut Facts,
    access: &Access,
    type_canonical: &str,
) {
    let span = Some(source_span(access.span, &file.relative));
    let owner = Some(file.relative.as_str());
    let relation = if access.write { "writes" } else { "reads" };
    let segments = &access.segments;
    let unresolved = |facts: &mut Facts, reason: &str, candidate: Option<String>| {
        facts.add_unresolved(
            &scope.node_id,
            relation,
            &access.text,
            reason,
            span.clone(),
            owner,
            candidate,
            Some(file.namespace.clone()),
        );
    };
    let member = &segments[1];
    let targets = index.fields_on(type_canonical, member);
    match targets.len() {
        1 => {
            let relation = if access.write && segments.len() == 2 {
                "writes"
            } else {
                // Deeper chains (`x.f.g`) read `x.f`; the write owner below
                // `f` is not statically proven.
                "reads"
            };
            facts.add_dataflow_edge(&scope.node_id, &targets[0], relation, span.clone(), owner);
            if access.write && segments.len() > 2 {
                unresolved(
                    facts,
                    "unresolved-symbol",
                    Some(segments.last().unwrap().clone()),
                );
            }
        }
        0 => {
            // Method/const member or unknown field.
            let methods = index.methods_on(type_canonical, member);
            if methods.len() == 1 && !access.write {
                facts.add_dataflow_edge(&scope.node_id, &methods[0], "reads", span, owner);
                return;
            }
            unresolved(
                facts,
                if index
                    .derives
                    .get(type_canonical)
                    .is_some_and(|d| !d.is_empty())
                {
                    "generated-target"
                } else {
                    "missing-target"
                },
                Some(member.clone()),
            );
        }
        _ => {
            unresolved(facts, "ambiguous-target", Some(member.clone()));
        }
    }
}
