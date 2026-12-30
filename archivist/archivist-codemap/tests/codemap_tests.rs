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

    assert_eq!(entries[0].line, 6);
    let folders = extract_codemap_entries(
        Path::new("docs/map.md"),
        "## Code map\n\x60src/\x60\n\x60engine/\x60\n\x60\x60\x60\n\x60example/missing.rs\x60\n\x60\x60\x60\n",
        &CodemapConfig::default(),
    );
    let issues = verify_against_arcana(&dir, &folders).unwrap();
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].message.contains("engine"));
    let rev = ReverseIndex::build(&entries);
    assert_eq!(rev.docs_for_file("src/engine.rs").len(), 1);
    assert_eq!(rev.docs_for_symbol("run_scan").len(), 1);

    let md = rev.render_markdown("Reverse Code Index");
    assert!(md.contains("# Reverse Code Index"));
    assert!(md.contains("- `src/engine.rs`: [docs/architecture/engine.md]"));
    assert!(md.contains("- `run_scan`: [docs/architecture/engine.md]"));

    // Candidate recommendation from prose mentioning `run_scan`.
    let recs = archivist_codemap::recommend_codemap_targets(
        &dir,
        "The scan orchestrator delegates to run_scan for incremental walks.",
        5,
    )
    .unwrap();
    assert!(!recs.is_empty());
    assert!(recs.iter().any(|c| matches!(
        &c.target,
        archivist_codemap::CodeTarget::Symbol { symbol, .. } if symbol == "run_scan"
    )));

    // An incomplete managed generation must never be treated as a loose import.
    let graph = dir
        .join("v2/generations")
        .join("0".repeat(64))
        .join("graph");
    fs::create_dir_all(&graph).unwrap();
    for entry in fs::read_dir(&dir).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_file() {
            fs::copy(entry.path(), graph.join(entry.file_name())).unwrap();
        }
    }
    for error in [
        verify_against_arcana(&graph, &entries).unwrap_err(),
        archivist_codemap::recommend_codemap_targets(&graph, "run_scan", 1).unwrap_err(),
    ] {
        assert!(error.to_string().contains("pin Arcana graph"), "{error}");
    }

    // Managed codemap section rewrite prunes stale targets deterministically.
    let stale = vec![archivist_codemap::CodeTarget::Symbol {
        path: Some("src/missing.rs".into()),
        symbol: "ghost".into(),
    }];
    let targets: Vec<_> = entries.iter().map(|e| e.target.clone()).collect();
    let rewritten = archivist_codemap::rewrite_codemap_block(
        "# Doc\n\n<!-- archivist:codemap:start -->\n- `src/missing.rs#ghost`\n<!-- archivist:codemap:end -->\n",
        "archivist",
        &targets,
        &stale,
    )
    .unwrap();
    assert!(rewritten.contains("- `src/engine.rs`"));
    assert!(rewritten.contains("- `src/engine.rs#run_scan`"));
    assert!(!rewritten.contains("ghost"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn generated_code_targets_round_trip() {
    use archivist_codemap::parse_code_target;
    for raw in [
        "Cargo.toml",
        "src/",
        "src/lib.rs#run",
        "#run_scan",
        "crate::run_scan",
    ] {
        let target = parse_code_target(raw).unwrap();
        assert_eq!(parse_code_target(&target.display_token()), Some(target));
    }
}

#[test]
fn verify_codemap_paths_on_disk_and_workspace_coverage_gate() {
    let dir = std::env::temp_dir().join(format!("archivist-codemap-paths-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("crates/mapped")).unwrap();
    fs::create_dir_all(dir.join("crates/unmapped")).unwrap();
    fs::write(dir.join("src/engine.rs"), "fn run_scan() {}\n").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/mapped\", \"crates/unmapped\"]\n",
    )
    .unwrap();

    let doc = "# Map\n\n## Code map\n\n- `src/engine.rs`\n- `src/dead.rs`\n- `crates/mapped/`\n\n## Historical\n\n### Code map\n\n- `src/ancient.rs`\n";
    let entries = extract_codemap_entries(Path::new("docs/map.md"), doc, &CodemapConfig::default());
    // The Historical section's code map is skipped entirely.
    assert_eq!(entries.len(), 3, "{entries:?}");

    let diags = archivist_codemap::verify_codemap_paths_on_disk(&dir, &entries);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].code, "CODEMAP_MISSING_PATH");
    assert!(diags[0].message.contains("src/dead.rs"));

    let config = archivist_core::config::CoverageConfig {
        enabled: true,
        manifest: "Cargo.toml".into(),
        ignore_members: Vec::new(),
    };
    let cov = archivist_codemap::check_workspace_coverage(&dir, &entries, &config).unwrap();
    assert_eq!(cov.len(), 1, "{cov:?}");
    assert_eq!(cov[0].code, "COV_UNMAPPED_BOUNDARY");
    assert!(cov[0].message.contains("crates/unmapped"));

    // ignore_members suppresses the member-specific diagnostic.
    let config = archivist_core::config::CoverageConfig {
        enabled: true,
        manifest: "Cargo.toml".into(),
        ignore_members: vec!["crates/unmapped".into()],
    };
    assert!(
        archivist_codemap::check_workspace_coverage(&dir, &entries, &config)
            .unwrap()
            .is_empty()
    );

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn workspace_coverage_keeps_explicit_members_listed_in_exclude() {
    let dir = std::env::temp_dir().join(format!(
        "archivist-codemap-explicit-exclude-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("crates/explicit")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]
members = [\"crates/explicit\"]
exclude = [\"crates/explicit\"]
",
    )
    .unwrap();

    // Cargo precedence keeps the literal member; coverage still gates it.
    let entries = extract_codemap_entries(
        Path::new("docs/map.md"),
        "# Map
",
        &CodemapConfig::default(),
    );
    let config = archivist_core::config::CoverageConfig {
        enabled: true,
        manifest: "Cargo.toml".into(),
        ignore_members: Vec::new(),
    };
    let cov = archivist_codemap::check_workspace_coverage(&dir, &entries, &config).unwrap();
    assert_eq!(cov.len(), 1, "{cov:?}");
    assert!(cov[0].message.contains("crates/explicit"));

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn workspace_coverage_exclude_wildcards_do_not_drop_glob_children() {
    let dir = std::env::temp_dir().join(format!(
        "archivist-codemap-wildcard-exclude-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("crates/child")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]
members = [\"crates/*\"]
exclude = [\"crates/*\"]
",
    )
    .unwrap();

    // Wildcards in exclude match nothing literally; the child is still a member.
    let entries = extract_codemap_entries(
        Path::new("docs/map.md"),
        "# Map
",
        &CodemapConfig::default(),
    );
    let config = archivist_core::config::CoverageConfig {
        enabled: true,
        manifest: "Cargo.toml".into(),
        ignore_members: Vec::new(),
    };
    let cov = archivist_codemap::check_workspace_coverage(&dir, &entries, &config).unwrap();
    assert_eq!(cov.len(), 1, "{cov:?}");
    assert!(cov[0].message.contains("crates/child"));

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn workspace_coverage_exclude_matches_literal_path_prefixes() {
    let dir = std::env::temp_dir().join(format!(
        "archivist-codemap-prefix-exclude-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("crates/group/child")).unwrap();
    fs::create_dir_all(dir.join("crates/group2")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]
members = [\"crates/group/*\", \"crates/group2\"]
exclude = [\"crates/group\"]
",
    )
    .unwrap();

    // crates/group is a literal prefix of crates/group/child (excluded) but not
    // of the sibling crates/group2 (preserved).
    let entries = extract_codemap_entries(
        Path::new("docs/map.md"),
        "# Map
",
        &CodemapConfig::default(),
    );
    let config = archivist_core::config::CoverageConfig {
        enabled: true,
        manifest: "Cargo.toml".into(),
        ignore_members: Vec::new(),
    };
    let cov = archivist_codemap::check_workspace_coverage(&dir, &entries, &config).unwrap();
    assert_eq!(cov.len(), 1, "{cov:?}");
    assert!(cov[0].message.contains("crates/group2"));

    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn workspace_coverage_glob_honors_cargo_exclude_and_keeps_configured_ignores() {
    let dir =
        std::env::temp_dir().join(format!("archivist-codemap-exclude-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("crates/keep")).unwrap();
    fs::create_dir_all(dir.join("crates/skip")).unwrap();
    fs::create_dir_all(dir.join("crates/also-skip")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"./crates/skip/\", \"crates/also-skip\"]\n",
    )
    .unwrap();

    let doc = "# Map\n\n## Code map\n\n- `crates/keep/`\n";
    let entries = extract_codemap_entries(Path::new("docs/map.md"), doc, &CodemapConfig::default());
    let config = archivist_core::config::CoverageConfig {
        enabled: true,
        manifest: "Cargo.toml".into(),
        ignore_members: Vec::new(),
    };
    let cov = archivist_codemap::check_workspace_coverage(&dir, &entries, &config).unwrap();
    assert!(cov.is_empty(), "{cov:?}");

    // Configured ignore_members still apply to non-excluded members.
    fs::create_dir_all(dir.join("crates/unmapped")).unwrap();
    let cov = archivist_codemap::check_workspace_coverage(&dir, &entries, &config).unwrap();
    assert_eq!(cov.len(), 1, "{cov:?}");
    assert!(cov[0].message.contains("crates/unmapped"));
    let config = archivist_core::config::CoverageConfig {
        enabled: true,
        manifest: "Cargo.toml".into(),
        ignore_members: vec!["crates/unmapped".into()],
    };
    assert!(
        archivist_codemap::check_workspace_coverage(&dir, &entries, &config)
            .unwrap()
            .is_empty()
    );

    fs::remove_dir_all(&dir).unwrap();
}
