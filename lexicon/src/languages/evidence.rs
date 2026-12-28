//! Read-only evidence for callers that already have a path or adapter facts.
//! A name is a convention. A declaration identifies its original record.
//! Neither establishes which command will run or whether a runner is installed.

use crate::{Analysis, EdgeRecord, FactRecord, NodeRecord};

/// Inferred from a single supplied path without opening the file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PathEvidence {
    pub adapter: String,
    pub source: bool,
    pub configuration: bool,
    pub test_convention: bool,
}

pub(super) fn test_path(adapter: &str, path: &str) -> bool {
    let mut components = path.rsplit(['/', '\\']);
    let name = components.next().unwrap_or_default();
    if components.any(|part| matches!(part, "test" | "tests" | "__tests__")) {
        return true;
    }
    match adapter {
        "go" => name.ends_with("_test.go"),
        "rust" => name == "tests.rs",
        "python" => name.starts_with("test_") || name.ends_with("_test.py"),
        "ruby" => name.ends_with("_spec.rb") || name.ends_with("_test.rb"),
        "typescript" => {
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            stem.ends_with(".test") || stem.ends_with(".spec")
        }
        "java" | "kotlin" | "csharp" => name
            .rsplit_once('.')
            .is_some_and(|(stem, _)| stem.ends_with("Test") || stem.ends_with("Tests")),
        _ => false,
    }
}

/// Evidence read directly from one normalized record, including owner and span.
/// Unknown or inferred boundaries are omitted. No records are synthesized.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProjectFact<'a> {
    Package(&'a NodeRecord),
    Test(&'a NodeRecord),
    TestTarget(&'a NodeRecord),
    TestDependency(&'a EdgeRecord),
}

impl Analysis {
    /// Retains all evidence in adapter order, including overlapping packages.
    /// An empty result means no supported evidence was recorded.
    pub fn project_facts(&self) -> impl Iterator<Item = ProjectFact<'_>> {
        self.records.iter().filter_map(project_fact)
    }
}

/// The same projection works with streamed facts and in-memory analysis.
pub fn project_fact(record: &FactRecord) -> Option<ProjectFact<'_>> {
    match record {
        FactRecord::Node(node) if node.kind == "test" => Some(ProjectFact::Test(node)),
        FactRecord::Node(node) if node.kind == "module" => module_fact(node),
        FactRecord::Edge(edge) if edge.relation == "depends-on" => {
            let attrs = edge.attributes.as_ref()?;
            (attrs["category"] == "test"
                || attrs["scope"] == "test"
                || attrs["configuration"] == "testImplementation"
                || attrs["source"] == "test_deps")
                .then_some(ProjectFact::TestDependency(edge))
        }
        _ => None,
    }
}

fn module_fact(node: &NodeRecord) -> Option<ProjectFact<'_>> {
    let attrs = node.attributes.as_ref()?;
    if attrs["inferred"] == true || attrs["dependency"] == true {
        None
    } else if attrs["target_kind"] == "test" {
        Some(ProjectFact::TestTarget(node))
    } else if attrs["package"].is_string()
        || attrs["blood_kind"] == "package"
        || attrs["build_module"] == true
        || attrs["build_system"].is_string() && attrs["manifest"].is_string()
    {
        Some(ProjectFact::Package(node))
    } else {
        None
    }
}
