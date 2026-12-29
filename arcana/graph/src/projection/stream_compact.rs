use std::collections::BTreeMap;

use super::ProjectionError;
use super::identity::SourceIdentity;
use super::stream_compact_convert::{compact_span, node_kind, relation_code, unresolved_reason};
use super::stream_compact_node::{optional_intern, signature_digest};
use super::views::SpanRef;
use super::views::{EdgeRef, NodeRef, UnresolvedRef};
use super::views::{NodeReference, RecordCounts};
use crate::repository::{NodeKey, normalize_repository_path};
use crate::repository_store::{
    CompactRepositoryAssembler, CompactRepositoryBuild, CompactRepositoryDelta,
    RepositoryStoreFile, Sha256Identity, StagedNodeError, TempNodeRecord, TempUnresolvedRecord,
};

pub(super) type CompatibilityCounts = BTreeMap<String, usize>;

pub struct CompactPass {
    assembler: CompactRepositoryAssembler,
    planned_counts: RecordCounts,
    relation_counts: RecordCounts,
    compatibility: CompatibilityCounts,
}

impl Default for CompactPass {
    fn default() -> Self {
        Self::new()
    }
}

impl CompactPass {
    pub fn new() -> Self {
        Self {
            assembler: CompactRepositoryAssembler::with_capacity(0, 0, 0),
            planned_counts: RecordCounts::default(),
            relation_counts: RecordCounts::default(),
            compatibility: BTreeMap::new(),
        }
    }

    pub fn reserve_object(&mut self, counts: RecordCounts) -> Result<(), ProjectionError> {
        self.planned_counts = self
            .planned_counts
            .checked_add(counts)
            .ok_or(ProjectionError::Malformed("record count overflow"))?;
        self.assembler.reserve_nodes_to(self.planned_counts.nodes);
        Ok(())
    }

    pub fn reserve_relation_object(&mut self, counts: RecordCounts) -> Result<(), ProjectionError> {
        self.relation_counts = self
            .relation_counts
            .checked_add(RecordCounts {
                nodes: 0,
                edges: counts.edges,
                unresolved: counts.unresolved,
            })
            .ok_or(ProjectionError::Malformed("record count overflow"))?;
        if self.relation_counts.edges > self.planned_counts.edges
            || self.relation_counts.unresolved > self.planned_counts.unresolved
        {
            return Err(ProjectionError::Malformed(
                "relation count exceeds node-pass plan",
            ));
        }
        self.assembler
            .reserve_relations_to(self.relation_counts.edges, self.relation_counts.unresolved);
        Ok(())
    }

    pub fn ingest_node(&mut self, record: NodeRef<'_>) -> Result<(), ProjectionError> {
        validate_owner(record.owner)?;
        let path = normalized(record.path)?;
        if record.qualified_name.is_empty() {
            return Err(ProjectionError::Malformed("node qualified name"));
        }
        let key = record.id.node_key();
        let signature_digest = signature_digest(&record);
        let owner = optional_intern(&mut self.assembler, record.owner)?;
        let kind_code = node_kind(record.kind, &mut self.compatibility);
        let path = self.assembler.intern(&path)?;
        let name = self.assembler.intern(record.name)?;
        let qualified_name = self.assembler.intern(record.qualified_name)?;
        let span = compact_span(&mut self.assembler, record.span)?;
        self.assembler.push_node(TempNodeRecord {
            key,
            external_identity: Sha256Identity(record.id.digest()),
            signature_digest,
            content_id: record.content_id.map(SourceIdentity::content_id),
            owner,
            kind_code,
            path,
            name,
            qualified_name,
            span,
        });
        Ok(())
    }

    pub fn finish_node_pass(&mut self) -> Result<(), ProjectionError> {
        self.assembler
            .canonicalize_nodes()
            .map_err(node_staging_error)?;
        Ok(())
    }

    pub fn finish_delta_node_pass(&mut self) -> Result<(), ProjectionError> {
        self.assembler
            .canonicalize_nodes()
            .map_err(node_staging_error)
    }

    pub fn ingest_edge(&mut self, record: EdgeRef<'_>) -> Result<(), ProjectionError> {
        validate_owner(record.owner)?;
        let (source, target) = match (self.resolve(record.source), self.resolve(record.target)) {
            (Some(source), Some(target)) => (source, target),
            (source_res, target_res) => {
                let missing = if source_res.is_some() {
                    "target endpoint"
                } else if target_res.is_some() {
                    "source endpoint"
                } else {
                    "source and target endpoints"
                };
                let location = record_location(record.span.as_ref(), record.owner);
                *self
                    .compatibility
                    .entry(format!(
                        "skipped edge with missing {missing}: file={location} relation={}",
                        record.relation
                    ))
                    .or_default() += 1;
                return Ok(());
            }
        };
        let Some(relation_code) = relation_code(record.relation, "edge", &mut self.compatibility)
        else {
            return Ok(());
        };
        let span = compact_span(&mut self.assembler, record.span)?;
        self.assembler
            .push_edge(source, target, relation_code, span);
        Ok(())
    }

    pub fn ingest_edge_with_base(
        &mut self,
        record: EdgeRef<'_>,
        base: &mut RepositoryStoreFile,
    ) -> Result<(), ProjectionError> {
        validate_owner(record.owner)?;
        let source = self.resolve_with_base(record.source, base)?;
        let target = self.resolve_with_base(record.target, base)?;
        let Some(relation_code) = relation_code(record.relation, "edge", &mut self.compatibility)
        else {
            return Ok(());
        };
        let span = compact_span(&mut self.assembler, record.span)?;
        self.assembler
            .push_edge(source, target, relation_code, span);
        Ok(())
    }

    pub fn ingest_unresolved(&mut self, record: UnresolvedRef<'_>) -> Result<(), ProjectionError> {
        validate_owner(record.owner)?;
        let Some(source) = self.resolve(record.source) else {
            let location = record_location(record.span.as_ref(), record.owner);
            *self
                .compatibility
                .entry(format!(
                    "skipped unresolved reference with missing source endpoint: file={location} relation={}",
                    record.relation
                ))
                .or_default() += 1;
            return Ok(());
        };
        let Some(relation_code) =
            relation_code(record.relation, "unresolved", &mut self.compatibility)
        else {
            return Ok(());
        };
        let (reason_code, store_label) = unresolved_reason(record.reason, &mut self.compatibility)?;
        let expression = self.assembler.intern(record.expression)?;
        let candidate_namespace = optional_intern(&mut self.assembler, record.candidate_namespace)?;
        let candidate_name = optional_intern(&mut self.assembler, record.candidate_name)?;
        let unknown_reason = store_label
            .then(|| self.assembler.intern(record.reason))
            .transpose()?;
        let span = compact_span(&mut self.assembler, record.span)?;
        self.assembler.push_unresolved(TempUnresolvedRecord {
            source,
            relation_code,
            reason_code,
            expression,
            candidate_namespace,
            candidate_name,
            unknown_reason,
            span,
        });
        Ok(())
    }

    pub fn ingest_unresolved_with_base(
        &mut self,
        record: UnresolvedRef<'_>,
        base: &mut RepositoryStoreFile,
    ) -> Result<(), ProjectionError> {
        validate_owner(record.owner)?;
        let source = self.resolve_with_base(record.source, base)?;
        let Some(relation_code) =
            relation_code(record.relation, "unresolved", &mut self.compatibility)
        else {
            return Ok(());
        };
        let (reason_code, store_label) = unresolved_reason(record.reason, &mut self.compatibility)?;
        let expression = self.assembler.intern(record.expression)?;
        let candidate_namespace = optional_intern(&mut self.assembler, record.candidate_namespace)?;
        let candidate_name = optional_intern(&mut self.assembler, record.candidate_name)?;
        let unknown_reason = store_label
            .then(|| self.assembler.intern(record.reason))
            .transpose()?;
        let span = compact_span(&mut self.assembler, record.span)?;
        self.assembler.push_unresolved(TempUnresolvedRecord {
            source,
            relation_code,
            reason_code,
            expression,
            candidate_namespace,
            candidate_name,
            unknown_reason,
            span,
        });
        Ok(())
    }

    pub fn finish(self) -> Result<(CompactRepositoryBuild, Vec<String>), ProjectionError> {
        let Self {
            assembler,
            compatibility,
            ..
        } = self;
        let warnings = compatibility
            .into_iter()
            .map(|(message, count)| format!("{message} ({count} record(s))"))
            .collect();
        Ok((assembler.finish()?, warnings))
    }

    pub fn finish_delta(self) -> Result<(CompactRepositoryDelta, Vec<String>), ProjectionError> {
        let Self {
            assembler,
            compatibility,
            ..
        } = self;
        let warnings = compatibility
            .into_iter()
            .map(|(message, count)| format!("{message} ({count} record(s))"))
            .collect();
        Ok((assembler.finish_delta()?, warnings))
    }

    fn resolve(&self, reference: NodeReference) -> Option<NodeKey> {
        match reference {
            NodeReference::Key(key) => self.assembler.contains_node_key(key).then_some(key),
            NodeReference::Identity(identity) => {
                let key = identity.node_key();
                self.assembler
                    .contains_node_identity(key, Sha256Identity(identity.digest()))
                    .then_some(key)
            }
        }
    }

    fn resolve_with_base(
        &self,
        reference: NodeReference,
        base: &mut RepositoryStoreFile,
    ) -> Result<NodeKey, ProjectionError> {
        match reference {
            NodeReference::Key(key) => {
                if self.assembler.contains_node_key(key) || base.contains_node_key(key)? {
                    Ok(key)
                } else {
                    Err(ProjectionError::UnknownRelationshipNode)
                }
            }
            NodeReference::Identity(identity) => {
                let key = identity.node_key();
                if self
                    .assembler
                    .contains_node_identity(key, Sha256Identity(identity.digest()))
                    || base.contains_node_identity(key, Sha256Identity(identity.digest()))?
                {
                    Ok(key)
                } else {
                    Err(ProjectionError::UnknownRelationshipNode)
                }
            }
        }
    }
}

fn node_staging_error(error: StagedNodeError) -> ProjectionError {
    match error {
        StagedNodeError::IdentityCollision { .. } => {
            ProjectionError::Malformed("node identity collision")
        }
        StagedNodeError::ConflictingDefinition { identity } => {
            ProjectionError::ConflictingNode(identity.canonical_string())
        }
    }
}

fn record_location(span: Option<&SpanRef<'_>>, owner: Option<&str>) -> String {
    if let Some(span) = span
        && !span.path.is_empty()
    {
        if span.start_line > 0 {
            return format!("{}:{}", span.path, span.start_line);
        }
        return span.path.to_owned();
    }
    if let Some(owner) = owner
        && !owner.is_empty()
    {
        return owner.to_owned();
    }
    "<unknown>".to_owned()
}

fn validate_owner(owner: Option<&str>) -> Result<(), ProjectionError> {
    if let Some(owner) = owner {
        normalized(owner)?;
    }
    Ok(())
}

fn normalized(path: &str) -> Result<String, ProjectionError> {
    normalize_repository_path(path).map_err(|_| ProjectionError::InvalidPath {
        field: "fact",
        path: path.to_owned(),
    })
}

#[cfg(test)]
#[path = "stream_compact_tests.rs"]
mod tests;
