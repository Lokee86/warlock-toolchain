use pitlord_core::{
    Disposition, Evidence, Finding, Graph, Node, PitlordError, Scope, Severity, finding_id,
};

use crate::analyzer::{Analyzer, AnalyzerContext, AnalyzerMetadata};
use crate::prepared::normalized_unit_path;
use crate::semantic_capability::SemanticCapability;
use crate::semantic_swallowed_error::{
    semantic_capability_paths, semantic_node_scope_key, source_span_from_arcana,
};
use crate::source_role::{SourceRole, classify_source_role};

pub const ANALYZER_UNOBSERVED_OUTCOME: &str = "unobserved-outcome";

const UNOBSERVED_OUTCOME_CAPABILITIES: &[SemanticCapability] = &[
    SemanticCapability::Calls,
    SemanticCapability::SourceSpans,
    SemanticCapability::OutcomeObligations,
];

#[derive(Debug, Default)]
pub struct UnobservedOutcomeAnalyzer;

impl Analyzer for UnobservedOutcomeAnalyzer {
    fn metadata(&self) -> AnalyzerMetadata {
        AnalyzerMetadata {
            id: ANALYZER_UNOBSERVED_OUTCOME.to_owned(),
            category: "outcome-handling".to_owned(),
            language: String::new(),
            requires_graph: true,
            requires_prepared_graph: false,
            capabilities: UNOBSERVED_OUTCOME_CAPABILITIES.to_vec(),
        }
    }

    fn analyze(&self, ctx: &AnalyzerContext<'_>) -> Result<Vec<Finding>, PitlordError> {
        let supported_paths = semantic_capability_paths(ctx.graph, UNOBSERVED_OUTCOME_CAPABILITIES);
        let mut findings = Vec::new();
        for node in &ctx.graph.sources {
            if node.kind != "protocol" || !node.name.starts_with("outcome-operation:") {
                continue;
            }
            let unit_path = normalized_unit_path(&node.path);
            if classify_source_role(&unit_path) != SourceRole::Production {
                continue;
            }
            if !supported_paths.contains(&unit_path) {
                continue;
            }
            if outcome_is_consumed(ctx.graph, node.node_id) {
                continue;
            }
            findings.push(unobserved_outcome_finding(node));
        }
        Ok(findings)
    }
}

fn outcome_is_consumed(graph: &Graph, node_id: u32) -> bool {
    let Some(relationships) = graph.outgoing.get(&node_id) else {
        return false;
    };
    relationships.iter().any(|rel| {
        rel.relation == "contains"
            && rel.node.kind == "protocol"
            && rel.node.name == "outcome-action:consume"
    })
}

fn unobserved_outcome_finding(node: &Node) -> Finding {
    let rest = node.name.strip_prefix("outcome-operation:").unwrap_or("");
    let (language, obligation) = match rest.split_once(':') {
        Some((lang, ob)) => (lang, ob),
        None => (rest, "outcome"),
    };
    let scope_key = semantic_node_scope_key(node);
    Finding {
        id: finding_id(ANALYZER_UNOBSERVED_OUTCOME, &scope_key),
        rule_id: ANALYZER_UNOBSERVED_OUTCOME.to_owned(),
        analyzer: String::new(),
        detector: ANALYZER_UNOBSERVED_OUTCOME.to_owned(),
        language: language.to_owned(),
        category: String::new(),
        disposition: Disposition::Advisory,
        severity: Severity::Warning,
        scope: Scope {
            kind: "file".to_owned(),
            id: String::new(),
            path: normalized_unit_path(&node.path),
            name: String::new(),
        },
        location: source_span_from_arcana(node),
        summary: "Operation result requires observation but is discarded".to_owned(),
        rationale: "The language adapter proved that this operation creates an outcome obligation and found no semantic consumption of that outcome.".to_owned(),
        evidence: vec![Evidence {
            kind: "semantic-outcome-obligation".to_owned(),
            message: obligation.to_owned(),
        }],
        required_outcome: "The operation outcome must be consumed, transferred, awaited, handled, or explicitly discarded.".to_owned(),
        recommended_action: "Observe the operation outcome or make the intentional discard explicit.".to_owned(),
        suggested_fix: None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashSet};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use pitlord_core::{
        ArchitectureSummary, GraphSource, InspectOptions, LoadOptions, Relationship, Span,
    };

    use super::*;
    use crate::analyzer::{ScanEngine, ScanInput};

    struct StaticGraphLoader(Graph);

    impl GraphSource for StaticGraphLoader {
        fn load_graph_with_options(
            &self,
            _snapshot: &Path,
            _options: &LoadOptions,
        ) -> Result<Graph, PitlordError> {
            Ok(self.0.clone())
        }

        fn resolve_qualified(
            &self,
            _snapshot: &Path,
            _qualified: &str,
        ) -> Result<Vec<Node>, PitlordError> {
            Ok(Vec::new())
        }

        fn has_qualified_relationship(
            &self,
            _snapshot: &Path,
            _source_qualified: &str,
            _relation: &str,
            _target_qualified: &str,
        ) -> Result<bool, PitlordError> {
            Ok(false)
        }

        fn inspect_architecture(
            &self,
            _snapshot: &Path,
            _options: &InspectOptions,
        ) -> Result<ArchitectureSummary, PitlordError> {
            Ok(ArchitectureSummary::default())
        }
    }

    #[test]
    fn uses_normalized_facts_across_languages() {
        let caps = |lang: &str| {
            format!("semantic-capabilities:{lang}:calls,source-spans,outcome-obligations")
        };
        let nodes = vec![
            Node {
                node_id: 1,
                kind: "protocol".to_owned(),
                path: "src/lib.rs".to_owned(),
                name: caps("rust"),
                ..Default::default()
            },
            Node {
                node_id: 2,
                kind: "protocol".to_owned(),
                path: "src/lib.rs".to_owned(),
                name: "outcome-operation:rust:fallible".to_owned(),
                identity: "rust-discarded".to_owned(),
                span: Some(Span {
                    path: "src/lib.rs".to_owned(),
                    start_line: 4,
                    start_column: 5,
                    end_line: 4,
                    end_column: 15,
                }),
                ..Default::default()
            },
            Node {
                node_id: 3,
                kind: "protocol".to_owned(),
                path: "src/app.ts".to_owned(),
                name: caps("typescript"),
                ..Default::default()
            },
            Node {
                node_id: 4,
                kind: "protocol".to_owned(),
                path: "src/app.ts".to_owned(),
                name: "outcome-operation:typescript:async".to_owned(),
                identity: "ts-observed".to_owned(),
                ..Default::default()
            },
            Node {
                node_id: 5,
                kind: "protocol".to_owned(),
                path: "src/app.ts".to_owned(),
                name: "outcome-action:consume".to_owned(),
                ..Default::default()
            },
            Node {
                node_id: 6,
                kind: "protocol".to_owned(),
                path: "src/app.py".to_owned(),
                name: caps("python"),
                ..Default::default()
            },
            Node {
                node_id: 7,
                kind: "protocol".to_owned(),
                path: "src/app.py".to_owned(),
                name: "outcome-operation:python:async".to_owned(),
                identity: "python-discarded".to_owned(),
                span: Some(Span {
                    path: "src/app.py".to_owned(),
                    start_line: 7,
                    start_column: 5,
                    end_line: 7,
                    end_column: 11,
                }),
                ..Default::default()
            },
            Node {
                node_id: 8,
                kind: "protocol".to_owned(),
                path: "src/sem.blood".to_owned(),
                name: caps("blood"),
                ..Default::default()
            },
            Node {
                node_id: 9,
                kind: "protocol".to_owned(),
                path: "src/sem.blood".to_owned(),
                name: "outcome-operation:blood:fallible".to_owned(),
                identity: "blood-discarded".to_owned(),
                span: Some(Span {
                    path: "src/sem.blood".to_owned(),
                    start_line: 9,
                    start_column: 4,
                    end_line: 9,
                    end_column: 12,
                }),
                ..Default::default()
            },
            Node {
                node_id: 10,
                kind: "protocol".to_owned(),
                path: "src/App.java".to_owned(),
                name: caps("java"),
                ..Default::default()
            },
            Node {
                node_id: 11,
                kind: "protocol".to_owned(),
                path: "src/App.java".to_owned(),
                name: "outcome-operation:java:async".to_owned(),
                identity: "java-discarded".to_owned(),
                span: Some(Span {
                    path: "src/App.java".to_owned(),
                    start_line: 8,
                    start_column: 9,
                    end_line: 8,
                    end_column: 40,
                }),
                ..Default::default()
            },
            Node {
                node_id: 12,
                kind: "protocol".to_owned(),
                path: "src/App.kt".to_owned(),
                name: caps("kotlin"),
                ..Default::default()
            },
            Node {
                node_id: 13,
                kind: "protocol".to_owned(),
                path: "src/App.kt".to_owned(),
                name: "outcome-operation:kotlin:fallible".to_owned(),
                identity: "kotlin-discarded".to_owned(),
                span: Some(Span {
                    path: "src/App.kt".to_owned(),
                    start_line: 6,
                    start_column: 5,
                    end_line: 6,
                    end_column: 28,
                }),
                ..Default::default()
            },
            Node {
                node_id: 14,
                kind: "protocol".to_owned(),
                path: "src/app.ts".to_owned(),
                name: "outcome-operation:typescript:async".to_owned(),
                identity: "ts-discarded".to_owned(),
                span: Some(Span {
                    path: "src/app.ts".to_owned(),
                    start_line: 11,
                    start_column: 5,
                    end_line: 11,
                    end_column: 22,
                }),
                ..Default::default()
            },
            Node {
                node_id: 15,
                kind: "protocol".to_owned(),
                path: "src/app.js".to_owned(),
                name: caps("javascript"),
                ..Default::default()
            },
            Node {
                node_id: 16,
                kind: "protocol".to_owned(),
                path: "src/app.js".to_owned(),
                name: "outcome-operation:javascript:async".to_owned(),
                identity: "js-discarded".to_owned(),
                span: Some(Span {
                    path: "src/app.js".to_owned(),
                    start_line: 5,
                    start_column: 5,
                    end_line: 5,
                    end_column: 19,
                }),
                ..Default::default()
            },
            Node {
                node_id: 19,
                kind: "protocol".to_owned(),
                path: "main.go".to_owned(),
                name: caps("go"),
                ..Default::default()
            },
            Node {
                node_id: 20,
                kind: "protocol".to_owned(),
                path: "main.go".to_owned(),
                name: "outcome-operation:go:fallible".to_owned(),
                identity: "go-discarded".to_owned(),
                span: Some(Span {
                    path: "main.go".to_owned(),
                    start_line: 7,
                    start_column: 2,
                    end_line: 7,
                    end_column: 9,
                }),
                ..Default::default()
            },
            Node {
                node_id: 21,
                kind: "protocol".to_owned(),
                path: "src/Program.cs".to_owned(),
                name: caps("csharp"),
                ..Default::default()
            },
            Node {
                node_id: 22,
                kind: "protocol".to_owned(),
                path: "src/Program.cs".to_owned(),
                name: "outcome-operation:csharp:async".to_owned(),
                identity: "csharp-discarded".to_owned(),
                span: Some(Span {
                    path: "src/Program.cs".to_owned(),
                    start_line: 9,
                    start_column: 13,
                    end_line: 9,
                    end_column: 26,
                }),
                ..Default::default()
            },
            // Ruby advertises only control-flow,error-handling,calls,source-spans
            // (no outcome-obligations): it must fail closed even if an
            // outcome-operation node exists.
            Node {
                node_id: 17,
                kind: "protocol".to_owned(),
                path: "src/app.rb".to_owned(),
                name: "semantic-capabilities:ruby:control-flow,error-handling,calls,source-spans"
                    .to_owned(),
                ..Default::default()
            },
            Node {
                node_id: 18,
                kind: "protocol".to_owned(),
                path: "src/app.rb".to_owned(),
                name: "outcome-operation:ruby:async".to_owned(),
                identity: "ruby-discarded".to_owned(),
                span: Some(Span {
                    path: "src/app.rb".to_owned(),
                    start_line: 4,
                    start_column: 5,
                    end_line: 4,
                    end_column: 15,
                }),
                ..Default::default()
            },
        ];
        let mut outgoing = BTreeMap::new();
        outgoing.insert(
            4,
            vec![Relationship {
                relation: "contains".to_owned(),
                node: nodes[4].clone(),
            }],
        );
        let loader = StaticGraphLoader(Graph {
            sources: nodes,
            outgoing,
            relationships: 1,
            source_languages: Default::default(),
        });

        let result = ScanEngine {
            loader: Some(&loader),
            analyzers: Some(vec![Arc::new(UnobservedOutcomeAnalyzer)]),
        }
        .run(&ScanInput {
            snapshot_path: PathBuf::from("snapshot"),
            ..Default::default()
        })
        .unwrap();

        assert_eq!(result.findings.len(), 9);
        let languages: HashSet<&str> = result
            .findings
            .iter()
            .map(|f| f.language.as_str())
            .collect();
        assert!(languages.contains("rust"));
        assert!(languages.contains("python"));
        assert!(languages.contains("blood"));
        assert!(languages.contains("java"));
        assert!(languages.contains("kotlin"));
        assert!(languages.contains("typescript"));
        assert!(languages.contains("javascript"));
        assert!(languages.contains("go"));
        assert!(languages.contains("csharp"));
        // Ruby fails closed: no outcome-obligations capability.
        assert!(!languages.contains("ruby"));
        for finding in &result.findings {
            assert_eq!(finding.rule_id, ANALYZER_UNOBSERVED_OUTCOME);
            assert!(finding.location.is_some());
        }
    }

    #[test]
    fn defaults_obligation_when_second_colon_is_absent_and_uses_span_fallback() {
        let node = Node {
            node_id: 2,
            kind: "protocol".to_owned(),
            path: "src/lib.rs".to_owned(),
            name: "outcome-operation:rust".to_owned(),
            identity: String::new(),
            span: Some(Span {
                path: "src/lib.rs".to_owned(),
                start_line: 1,
                start_column: 2,
                end_line: 1,
                end_column: 9,
            }),
            ..Default::default()
        };
        let finding = unobserved_outcome_finding(&node);
        assert_eq!(finding.language, "rust");
        assert_eq!(finding.evidence[0].message, "outcome");
        assert_eq!(
            finding.id,
            finding_id(ANALYZER_UNOBSERVED_OUTCOME, "src/lib.rs:1:2:1:9")
        );
    }

    #[test]
    fn rejects_missing_capabilities() {
        let loader = StaticGraphLoader(Graph::default());
        let err = ScanEngine {
            loader: Some(&loader),
            analyzers: Some(vec![Arc::new(UnobservedOutcomeAnalyzer)]),
        }
        .run(&ScanInput {
            snapshot_path: PathBuf::from("snapshot"),
            ..Default::default()
        })
        .unwrap_err();
        assert!(
            err.to_string().contains("requires semantic capabilities"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn metadata_matches_contract() {
        let meta = UnobservedOutcomeAnalyzer.metadata();
        assert_eq!(meta.id, ANALYZER_UNOBSERVED_OUTCOME);
        assert_eq!(meta.category, "outcome-handling");
        assert!(meta.requires_graph);
        assert!(!meta.requires_prepared_graph);
        assert_eq!(meta.capabilities, UNOBSERVED_OUTCOME_CAPABILITIES);
    }
}
