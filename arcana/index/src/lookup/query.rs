use std::collections::BTreeSet;

use super::{
    FindCandidate, FindFilter, FindMatches, LookupDirection, LookupEdge, LookupError, LookupNode,
    LookupReference, LookupUnresolved, SnapshotLookup,
};

impl SnapshotLookup {
    pub fn snapshot_id(&self) -> &str {
        &self.snapshot_id
    }

    pub fn find(&self, query: &str, limit: usize) -> Vec<LookupNode> {
        self.find_filtered(
            query,
            &FindFilter {
                include_locals: true,
                ..FindFilter::default()
            },
            limit,
        )
    }

    pub fn find_filtered(&self, query: &str, filter: &FindFilter, limit: usize) -> Vec<LookupNode> {
        if query.trim().is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut matches = FindMatches::new(query, filter, limit);
        for (index, entry) in self.nodes.iter().enumerate() {
            matches.consider(FindCandidate {
                index,
                id: entry.node.id.as_str(),
                languages: &entry.languages,
                kind: &entry.node.kind,
                name: &entry.node.name,
                qualified_name: &entry.node.qualified_name,
                path: &entry.node.path,
            });
        }
        matches
            .into_indices()
            .into_iter()
            .map(|index| self.nodes[index].clone())
            .collect()
    }

    pub fn resolve(&self, selector: &str) -> Result<LookupNode, LookupError> {
        if let Some(node) = self.node(selector) {
            return Ok(node.clone());
        }
        let candidates = self
            .nodes
            .iter()
            .filter(|node| {
                node.node.qualified_name == selector
                    || node.node.name == selector
                    || node.node.path == selector
            })
            .collect::<Vec<_>>();
        match candidates.as_slice() {
            [node] => Ok((*node).clone()),
            [] => Err(LookupError::NotFound(selector.to_owned())),
            _ => Err(LookupError::Ambiguous {
                selector: selector.to_owned(),
                candidates: candidates
                    .iter()
                    .map(|node| node.node.id.clone())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
            }),
        }
    }

    pub fn refs(&self, selector: &str, limit: usize) -> Result<Vec<LookupReference>, LookupError> {
        if !self.relationships_loaded {
            return Err(LookupError::RelationshipsNotLoaded);
        }
        let node = self.resolve(selector)?;
        Ok(self.references_for(&node.node.id, limit, |_| true))
    }

    pub fn calls(&self, selector: &str, limit: usize) -> Result<Vec<LookupReference>, LookupError> {
        if !self.relationships_loaded {
            return Err(LookupError::RelationshipsNotLoaded);
        }
        let node = self.resolve(selector)?;
        Ok(self.references_for(&node.node.id, limit, is_call_relation))
    }

    /// Counts possible incoming references by name in the selected language.
    /// A name match alone cannot establish a target.
    pub fn unresolved_candidate_count(
        &self,
        node: &LookupNode,
        calls_only: bool,
    ) -> Result<usize, LookupError> {
        if !self.relationships_loaded {
            return Err(LookupError::RelationshipsNotLoaded);
        }
        let name = node.node.name.as_str();
        if name.is_empty() {
            return Ok(0);
        }
        Ok(self
            .unresolved
            .iter()
            .filter(|stored| {
                (!calls_only || is_call_relation(&stored.record.relation))
                    && node.languages.contains(&stored.language)
                    && stored.record.source != node.node.id
                    && stored
                        .record
                        .candidate_name
                        .as_deref()
                        .is_some_and(|candidate| {
                            candidate == name
                                || candidate.strip_suffix(name).is_some_and(|prefix| {
                                    prefix.ends_with('.')
                                        || prefix.ends_with("::")
                                        || prefix.ends_with('#')
                                })
                        })
            })
            .count())
    }

    fn references_for(
        &self,
        id: &str,
        limit: usize,
        include: impl Fn(&str) -> bool,
    ) -> Vec<LookupReference> {
        if limit == 0 {
            return Vec::new();
        }
        let mut values = Vec::new();
        for stored in &self.edges {
            if !include(&stored.record.relation) {
                continue;
            }
            let direction = if stored.record.source == id {
                Some(LookupDirection::Outgoing)
            } else if stored.record.target == id {
                Some(LookupDirection::Incoming)
            } else {
                None
            };
            if let Some(direction) = direction {
                values.push(LookupReference::Edge(Box::new(LookupEdge {
                    language: stored.language.clone(),
                    direction,
                    source: self.node(&stored.record.source).cloned(),
                    target: self.node(&stored.record.target).cloned(),
                    edge: stored.record.clone(),
                })));
            }
        }
        for stored in &self.unresolved {
            if stored.record.source == id && include(&stored.record.relation) {
                values.push(LookupReference::Unresolved(Box::new(LookupUnresolved {
                    language: stored.language.clone(),
                    record: stored.record.clone(),
                })));
            }
        }
        values.sort_by_key(reference_key);
        values.truncate(limit);
        values
    }
}

fn is_call_relation(relation: &str) -> bool {
    matches!(relation, "calls" | "possible-calls" | "calls-endpoint")
}

fn reference_key(reference: &LookupReference) -> (u8, String, String, String) {
    match reference {
        LookupReference::Edge(value) => {
            let other = match value.direction {
                LookupDirection::Outgoing => value.edge.target.clone(),
                LookupDirection::Incoming => value.edge.source.clone(),
            };
            (
                match value.direction {
                    LookupDirection::Outgoing => 0,
                    LookupDirection::Incoming => 1,
                },
                value.edge.relation.clone(),
                other,
                value.language.clone(),
            )
        }
        LookupReference::Unresolved(value) => (
            2,
            value.record.relation.clone(),
            value.record.expression.clone(),
            value.language.clone(),
        ),
    }
}
