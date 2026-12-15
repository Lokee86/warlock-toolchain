use std::fs;
use std::path::Path;

use arcana::repository::{
    NodeFact, NodeKey, NodeKind, PublishRepositorySnapshot, RepositoryFacts,
    compile_repository_facts, publish_repository_snapshot,
};
use arcana::repository_store::write_repository_store;
use arcana::snapshot::publish_snapshot;
use arcana::storage::write_packed;
use archivist_codemap::{ReverseIndex, extract_codemap_entries, verify_against_arcana};
use archivist_core::config::CodemapConfig;

#[test]
fn verifies_codemap_targets_in_process_against_arcana_and_builds_reverse_index() {
    let dir = std::env::temp_dir().join(format!("archivist-codemap-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // Build a real Arcana snapshot in-process.
    let facts = RepositoryFacts::new(
        vec![
            NodeFact {
                key: NodeKey::from_u64(1),
                kind: NodeKind::File,
                path: "src/engine.rs".into(),
                name: "engine.rs".into(),
                qualified_name: "src/engine.rs".into(),
                span: None,
                external_identity: None,
                content_id: None,
            },
            NodeFact {
                key: NodeKey::from_u64(2),
                kind: NodeKind::Function,
                path: "src/engine.rs".into(),
                name: "run_scan".into(),
                qualified_name: "engine::run_scan".into(),
                span: None,
                external_identity: None,
                content_id: None,
            },
        ],
        Vec::new(),
    );
    let compiled = compile_repository_facts(&facts).unwrap();
    write_packed(dir.join("graph.arcana"), &compiled.dataset).unwrap();
    publish_snapshot(dir.join("graph.manifest"), "graph.arcana", None, 1).unwrap();
    write_repository_store(dir.join("repository.arcana"), &facts).unwrap();
    publish_repository_snapshot(
        dir.join("repository.manifest"),
        PublishRepositorySnapshot {
            graph_manifest_file: Path::new("graph.manifest"),
            repository_store_file: Path::new("repository.arcana"),
            adapter_name: "lexicon",
            adapter_version: "test",
            created_unix_seconds: 1,
        },
    )
    .unwrap();

    let doc = r#"
# Engine Architecture

## Code Map

- `src/engine.rs` — main scan loop
- `src/engine.rs#run_scan` — primary entrypoint
- `src/missing.rs#ghost` — stale reference
"#;
    let entries = extract_codemap_entries(
        Path::new("docs/architecture/engine.md"),
        doc,
        &CodemapConfig::default(),
    );
    assert_eq!(entries.len(), 3);

    let diags = verify_against_arcana(&dir, &entries).unwrap();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].code, "CODEMAP_MISSING_TARGET");

    let rev = ReverseIndex::build(&entries);
    assert_eq!(rev.docs_for_file("src/engine.rs").len(), 1);
    assert_eq!(rev.docs_for_symbol("run_scan").len(), 1);

    let _ = fs::remove_dir_all(&dir);
}
