use super::{EdgeFact, NodeFact, UnresolvedReferenceFact};

/// The complete set of facts extracted from one repository.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RepositoryFacts {
    pub nodes: Vec<NodeFact>,
    pub edges: Vec<EdgeFact>,
    pub unresolved: Vec<UnresolvedReferenceFact>,
}

impl RepositoryFacts {
    pub fn new(nodes: Vec<NodeFact>, edges: Vec<EdgeFact>) -> Self {
        Self {
            nodes,
            edges,
            unresolved: Vec::new(),
        }
    }

    pub fn with_unresolved(
        nodes: Vec<NodeFact>,
        edges: Vec<EdgeFact>,
        unresolved: Vec<UnresolvedReferenceFact>,
    ) -> Self {
        Self {
            nodes,
            edges,
            unresolved,
        }
    }

    /// Produces a copy with nodes and edges in canonical order.
    pub fn canonicalized(&self) -> Self {
        let mut facts = self.clone();
        facts.nodes.sort_unstable();
        facts.edges.sort_unstable();
        facts.unresolved.sort_unstable();
        facts
    }
}
