use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use pitlord_core::{
    CyclicEdge, Graph, GraphSource, InspectOptions, LoadOptions, Node, PitlordError, Relationship,
    ScanRatchet, ScanRatchetEntry,
};
use pitlord_scan::{
    Analyzer, AnalyzerContext, AnalyzerMetadata, DETECTOR_DEPENDENCY_KNOTS,
    DependencyKnotsAnalyzer, ScanEngine, ScanInput,
};

struct MemoryGraphLoader {
    graph: Graph,
}

impl GraphSource for MemoryGraphLoader {
    fn load_graph_with_options(
        &self,
        _snapshot: &Path,
        _options: &LoadOptions,
    ) -> Result<Graph, PitlordError> {
        Ok(self.graph.clone())
    }

    fn inspect_architecture(
        &self,
        _snapshot: &Path,
        _options: &InspectOptions,
    ) -> Result<pitlord_core::ArchitectureSummary, PitlordError> {
        Err(PitlordError::invalid("not used"))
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
        _from: &str,
        _relation: &str,
        _to: &str,
    ) -> Result<bool, PitlordError> {
        Ok(false)
    }
}

/// Builds a Graph from `(from_path, to_path)` import pairs across distinct regions.
fn graph_from_imports(files: &[&str], edges: &[(&str, &str)]) -> Graph {
    let mut id_by_path: BTreeMap<&str, u32> = BTreeMap::new();
    let mut sources = Vec::new();
    for (idx, &path) in files.iter().enumerate() {
        let id = (idx + 1) as u32;
        id_by_path.insert(path, id);
        sources.push(Node {
            node_id: id,
            key: path.to_owned(),
            identity: path.to_owned(),
            kind: "file".to_owned(),
            path: path.to_owned(),
            name: path.rsplit('/').next().unwrap_or(path).to_owned(),
            span: None,
        });
    }

    let mut outgoing: BTreeMap<u32, Vec<Relationship>> = BTreeMap::new();
    for &(from, to) in edges {
        let from_id = id_by_path[from];
        let to_id = id_by_path[to];
        outgoing.entry(from_id).or_default().push(Relationship {
            relation: "imports".to_owned(),
            node: sources[(to_id - 1) as usize].clone(),
        });
    }

    Graph {
        sources,
        outgoing,
        relationships: edges.len(),
        source_languages: Default::default(),
    }
}

fn run_knot_scan(graph: Graph) -> (pitlord_core::ScanResult, BTreeSet<CyclicEdge>) {
    run_with_analyzer(graph, Arc::new(DependencyKnotsAnalyzer))
}

fn run_with_analyzer(
    graph: Graph,
    analyzer: Arc<dyn Analyzer>,
) -> (pitlord_core::ScanResult, BTreeSet<CyclicEdge>) {
    let loader = MemoryGraphLoader { graph };
    let engine = ScanEngine {
        loader: Some(&loader),
        analyzers: Some(vec![analyzer]),
    };
    let (res, edges) = engine
        .run_with_knot_edges(&ScanInput {
            repo_root: PathBuf::from("."),
            snapshot_path: PathBuf::from("memory-snap"),
            path_prefix: ".".to_owned(),
            guard_analyzers: Vec::new(),
            jobs: 1,
            timeout: None,
        })
        .unwrap();
    (
        res,
        edges.expect("dependency-knots analyzer returns cyclic edge set"),
    )
}

#[test]
fn padded_knot_analyzer_id_still_returns_cyclic_edges() {
    struct Padded;
    impl Analyzer for Padded {
        fn metadata(&self) -> AnalyzerMetadata {
            AnalyzerMetadata {
                id: format!(" {DETECTOR_DEPENDENCY_KNOTS} "),
                ..DependencyKnotsAnalyzer.metadata()
            }
        }

        fn analyze(
            &self,
            ctx: &AnalyzerContext<'_>,
        ) -> Result<Vec<pitlord_core::Finding>, PitlordError> {
            DependencyKnotsAnalyzer.analyze(ctx)
        }
    }

    let graph = graph_from_imports(
        &["a/a.rs", "b/b.rs"],
        &[("a/a.rs", "b/b.rs"), ("b/b.rs", "a/a.rs")],
    );
    let (_, edges) = run_with_analyzer(graph, Arc::new(Padded));
    assert_eq!(edges.len(), 2);
}

#[test]
fn knot_edge_ratchet_covers_repro_matrix_splits_merges_and_tightening() {
    let dir = std::env::temp_dir().join(format!("pitlord-knot-matrix-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ratchet_path = dir.join("ratchet.json");

    // Five modules in distinct regions so boundary-aware mode qualifies all cross-region knots.
    let files = ["a/a.rs", "b/b.rs", "c/c.rs", "d/d.rs", "e/e.rs"];
    let base_edges = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "c/c.rs"),
        ("c/c.rs", "a/a.rs"),
        ("c/c.rs", "d/d.rs"),
        ("d/d.rs", "a/a.rs"),
    ];

    // Seed base (4 files, 5 cyclic edges).
    let (base_res, base_cyclic) = run_knot_scan(graph_from_imports(&files, &base_edges));
    assert_eq!(base_res.findings.len(), 1);
    assert_eq!(base_cyclic.len(), 5);

    let mut ratchet = ScanRatchet::load(&ratchet_path).unwrap();
    let seeded = ratchet
        .evaluate_and_ratchet_with_knots(&base_res.findings, Some(&base_cyclic), true)
        .unwrap();
    assert!(seeded.regressions.is_empty());
    ratchet.save(&ratchet_path).unwrap();
    let original_bytes = fs::read(&ratchet_path).unwrap();

    // 1. No change -> Pass.
    let (res, cyclic) = run_knot_scan(graph_from_imports(&files, &base_edges));
    let mut r = ScanRatchet::load(&ratchet_path).unwrap();
    let out = r
        .evaluate_and_ratchet_with_knots(&res.findings, Some(&cyclic), false)
        .unwrap();
    assert!(out.regressions.is_empty());

    // 2. Remove C -> D (D -> A stays acyclic in source; remaining knot is 3 files, 3 cyclic edges) -> Pass!
    let shrink_edges = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "c/c.rs"),
        ("c/c.rs", "a/a.rs"),
        ("d/d.rs", "a/a.rs"),
    ];
    let (res, cyclic) = run_knot_scan(graph_from_imports(&files, &shrink_edges));
    assert_eq!(cyclic.len(), 3);
    let mut r = ScanRatchet::load(&ratchet_path).unwrap();
    let out = r
        .evaluate_and_ratchet_with_knots(&res.findings, Some(&cyclic), false)
        .unwrap();
    assert!(out.regressions.is_empty(), "shrinking a knot must pass");
    assert_eq!(out.removed, 2);

    // 3. Add A -> C (4 files, 6 edges; same membership, denser) -> Fail!
    let denser_edges = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "c/c.rs"),
        ("c/c.rs", "a/a.rs"),
        ("c/c.rs", "d/d.rs"),
        ("d/d.rs", "a/a.rs"),
        ("a/a.rs", "c/c.rs"),
    ];
    let (res, cyclic) = run_knot_scan(graph_from_imports(&files, &denser_edges));
    let mut r = ScanRatchet::load(&ratchet_path).unwrap();
    let out = r
        .evaluate_and_ratchet_with_knots(&res.findings, Some(&cyclic), false)
        .unwrap();
    assert_eq!(out.regressions.len(), 1);
    assert!(out.regressions[0].summary.contains("a/a.rs -> c/c.rs"));
    // Ratchet file on disk remains byte-for-byte unchanged on failure.
    assert_eq!(fs::read(&ratchet_path).unwrap(), original_bytes);

    // 4. Rewire: replace C -> A with A -> C (4 files, 5 edges) -> Fail under strict edge policy!
    let rewired_edges = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "c/c.rs"),
        ("a/a.rs", "c/c.rs"),
        ("c/c.rs", "d/d.rs"),
        ("d/d.rs", "a/a.rs"),
    ];
    let (res, cyclic) = run_knot_scan(graph_from_imports(&files, &rewired_edges));
    let mut r = ScanRatchet::load(&ratchet_path).unwrap();
    let out = r
        .evaluate_and_ratchet_with_knots(&res.findings, Some(&cyclic), false)
        .unwrap();
    assert_eq!(out.regressions.len(), 1);
    assert!(out.regressions[0].summary.contains("a/a.rs -> c/c.rs"));

    // 5. Larger: add D -> E and E -> A (5 files, 7 edges) -> Fail!
    let larger_edges = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "c/c.rs"),
        ("c/c.rs", "a/a.rs"),
        ("c/c.rs", "d/d.rs"),
        ("d/d.rs", "a/a.rs"),
        ("d/d.rs", "e/e.rs"),
        ("e/e.rs", "a/a.rs"),
    ];
    let (res, cyclic) = run_knot_scan(graph_from_imports(&files, &larger_edges));
    let mut r = ScanRatchet::load(&ratchet_path).unwrap();
    let out = r
        .evaluate_and_ratchet_with_knots(&res.findings, Some(&cyclic), false)
        .unwrap();
    assert_eq!(out.regressions.len(), 2);

    // 6. Break all cycles -> Pass!
    let acyclic_edges = [("a/a.rs", "b/b.rs"), ("b/b.rs", "c/c.rs")];
    let (res, cyclic) = run_knot_scan(graph_from_imports(&files, &acyclic_edges));
    assert!(cyclic.is_empty());
    let mut r = ScanRatchet::load(&ratchet_path).unwrap();
    let out = r
        .evaluate_and_ratchet_with_knots(&res.findings, Some(&cyclic), false)
        .unwrap();
    assert!(out.regressions.is_empty());
    assert_eq!(out.removed, 5);

    // 7. Reintroduction after tightening -> Fail!
    let (res_shrink, cyclic_shrink) = run_knot_scan(graph_from_imports(&files, &shrink_edges));
    let mut tightened = ScanRatchet::load(&ratchet_path).unwrap();
    let t_out = tightened
        .evaluate_and_ratchet_with_knots(&res_shrink.findings, Some(&cyclic_shrink), false)
        .unwrap();
    assert!(t_out.regressions.is_empty());
    tightened.save(&ratchet_path).unwrap();

    let (res_reintro, cyclic_reintro) = run_knot_scan(graph_from_imports(&files, &base_edges));
    let mut after_tighten = ScanRatchet::load(&ratchet_path).unwrap();
    let reintro_out = after_tighten
        .evaluate_and_ratchet_with_knots(&res_reintro.findings, Some(&cyclic_reintro), false)
        .unwrap();
    assert_eq!(reintro_out.regressions.len(), 2); // C->D and D->A re-entered cyclic set!

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn knot_edge_ratchet_handles_split_merge_offset_21st_knot_and_legacy_entries() {
    // 1. Split one knot into two smaller independent knots (no new edges) -> Pass.
    let split_files = ["a/a.rs", "b/b.rs", "c/c.rs", "d/d.rs"];
    let big_knot = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "a/a.rs"),
        ("b/b.rs", "c/c.rs"),
        ("c/c.rs", "d/d.rs"),
        ("d/d.rs", "c/c.rs"),
        ("d/d.rs", "a/a.rs"),
    ];
    let (base_res, base_cyclic) = run_knot_scan(graph_from_imports(&split_files, &big_knot));
    let mut ratchet = ScanRatchet::default();
    ratchet
        .evaluate_and_ratchet_with_knots(&base_res.findings, Some(&base_cyclic), true)
        .unwrap();

    let two_small = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "a/a.rs"),
        ("c/c.rs", "d/d.rs"),
        ("d/d.rs", "c/c.rs"),
    ];
    let (split_res, split_cyclic) = run_knot_scan(graph_from_imports(&split_files, &two_small));
    let split_out = ratchet
        .clone()
        .evaluate_and_ratchet_with_knots(&split_res.findings, Some(&split_cyclic), false)
        .unwrap();
    assert!(split_out.regressions.is_empty());
    assert_eq!(split_out.removed, 2);

    // 2. Merge two knots via new bridge edges -> Fail!
    let mut two_ratchet = ScanRatchet::default();
    two_ratchet
        .evaluate_and_ratchet_with_knots(&split_res.findings, Some(&split_cyclic), true)
        .unwrap();
    let merge_out = two_ratchet
        .evaluate_and_ratchet_with_knots(&base_res.findings, Some(&base_cyclic), false)
        .unwrap();
    assert_eq!(merge_out.regressions.len(), 2);

    // 3. Unrelated new cycle offset by a larger removal elsewhere -> Fail!
    let offset_files = ["a/a.rs", "b/b.rs", "c/c.rs", "d/d.rs", "x/x.rs", "y/y.rs"];
    let offset_candidate = [
        ("a/a.rs", "b/b.rs"),
        ("b/b.rs", "a/a.rs"),
        ("x/x.rs", "y/y.rs"),
        ("y/y.rs", "x/x.rs"),
    ];
    let (off_res, off_cyclic) = run_knot_scan(graph_from_imports(&offset_files, &offset_candidate));
    let off_out = ratchet
        .clone()
        .evaluate_and_ratchet_with_knots(&off_res.findings, Some(&off_cyclic), false)
        .unwrap();
    assert_eq!(off_out.regressions.len(), 2); // x->y and y->x fail despite net edge count drop

    // 4. 21st knot below top-20 display cutoff still fails the ratchet!
    let mut many_files_owned = Vec::new();
    let mut base_pairs_owned = Vec::new();
    for k in 0..21usize {
        let f1 = format!("r{k:02}a/a.rs");
        let f2 = format!("r{k:02}b/b.rs");
        many_files_owned.push(f1.clone());
        many_files_owned.push(f2.clone());
        if k < 20 {
            base_pairs_owned.push((f1.clone(), f2.clone()));
            base_pairs_owned.push((f2.clone(), f1.clone()));
        }
    }
    let many_files: Vec<&str> = many_files_owned.iter().map(String::as_str).collect();
    let base_pairs: Vec<(&str, &str)> = base_pairs_owned
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let (res20, cyclic20) = run_knot_scan(graph_from_imports(&many_files, &base_pairs));
    assert_eq!(res20.findings.len(), 20);

    let mut r20 = ScanRatchet::default();
    r20.evaluate_and_ratchet_with_knots(&res20.findings, Some(&cyclic20), true)
        .unwrap();

    // Add a 21st knot (display report still truncated to 20, but cyclic_edges has 42 edges!).
    let mut cand_pairs = base_pairs;
    cand_pairs.push(("r20a/a.rs", "r20b/b.rs"));
    cand_pairs.push(("r20b/b.rs", "r20a/a.rs"));
    let (res21, cyclic21) = run_knot_scan(graph_from_imports(&many_files, &cand_pairs));
    assert_eq!(res21.findings.len(), 20); // Human report stays capped at 20.
    assert_eq!(cyclic21.len(), 42); // Complete edge set includes the 21st knot!
    let out21 = r20
        .evaluate_and_ratchet_with_knots(&res21.findings, Some(&cyclic21), false)
        .unwrap();
    assert_eq!(out21.regressions.len(), 2);

    // 5. Legacy v0.5.2 ratchet file with component-ID knot entry fails with explicit error,
    //    and re-seeding removes legacy knot entries while preserving unrelated detectors.
    let mut legacy = ScanRatchet {
        version: 1,
        entries: BTreeMap::from([
            (
                "legacy-knot-id".to_owned(),
                ScanRatchetEntry {
                    detector: DETECTOR_DEPENDENCY_KNOTS.to_owned(),
                    path: "a/a.rs".to_owned(),
                    symbol: "4-file dependency knot".to_owned(),
                    metric: Some(4),
                },
            ),
            (
                "bypass-1".to_owned(),
                ScanRatchetEntry {
                    detector: "boundary-bypass".to_owned(),
                    path: "a/a.rs".to_owned(),
                    symbol: "bypass".to_owned(),
                    metric: None,
                },
            ),
        ]),
        dependency_knots_tracked: false,
        dependency_knot_edges: BTreeSet::new(),
    };
    let err = legacy
        .evaluate_and_ratchet_with_knots(&base_res.findings, Some(&base_cyclic), false)
        .unwrap_err();
    assert!(err.to_string().contains("legacy dependency-knots"));

    // A knot-only migration cannot tell whether an unrelated finding was resolved.
    legacy
        .evaluate_and_ratchet_with_knots(&base_res.findings, Some(&base_cyclic), true)
        .unwrap();
    assert!(!legacy.entries.contains_key("legacy-knot-id"));
    assert!(legacy.entries.contains_key("bypass-1"));
    assert_eq!(legacy.dependency_knot_edges, base_cyclic);

    // Regular tightening still removes resolved entries after migration.
    legacy
        .evaluate_and_ratchet_with_knots(&base_res.findings, Some(&base_cyclic), false)
        .unwrap();
    assert!(!legacy.entries.contains_key("bypass-1"));
}
