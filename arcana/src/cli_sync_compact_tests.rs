use std::fs;

use crate::lexicon::LexiconSnapshotMetadata;
use crate::repository::RepositorySnapshot;

use super::cli::SyncCommand;
use super::cli_sync::run_sync;
use super::cli_sync_build::{RebuildReason, SyncPlan, plan_snapshot};
use super::cli_sync_compact_test_support::{
    TestDirectory, edge, node, node_key, sha_id, write_object, write_snapshot,
};

#[test]
fn managed_sync_uses_compact_overlay_path_for_stable_file_nodes() {
    let temp = TestDirectory::new();
    let lexicon = temp.path.join(".lexicon");
    let state = temp.path.join(".arcana");
    fs::create_dir_all(lexicon.join("objects")).unwrap();
    fs::create_dir_all(lexicon.join("snapshots")).unwrap();

    let repository = sha_id("repository");
    let source = sha_id("source");
    let first_target = sha_id("first-target");
    let second_target = sha_id("second-target");
    let shared = write_object(
        &lexicon,
        None,
        None,
        vec![
            node(&repository, "repository", ".lexicon-repository", "repo"),
            node(&first_target, "function", "shared", "first"),
            node(&second_target, "function", "shared", "second"),
        ],
    );

    let first_content = sha_id("content-one");
    let first_file = write_object(
        &lexicon,
        Some("src/a.go"),
        Some(&first_content),
        vec![
            node(&source, "function", "src/a.go", "source"),
            edge(&source, &first_target),
        ],
    );
    let first_id = write_snapshot(&lexicon, "first", &shared, &first_content, &first_file);
    fs::write(
        lexicon.join("CURRENT"),
        format!(
            "{first_id}
"
        ),
    )
    .unwrap();
    run_sync(&SyncCommand {
        lexicon: lexicon.clone(),
        state: state.clone(),
        register: false,
        fail_on_warnings: false,
    })
    .unwrap();

    let second_content = sha_id("content-two");
    let second_file = write_object(
        &lexicon,
        Some("src/a.go"),
        Some(&second_content),
        vec![
            node(&source, "function", "src/a.go", "source"),
            edge(&source, &second_target),
        ],
    );
    let second_id = write_snapshot(&lexicon, "second", &shared, &second_content, &second_file);
    fs::write(
        lexicon.join("CURRENT"),
        format!(
            "{second_id}
"
        ),
    )
    .unwrap();

    let summary = run_sync(&SyncCommand {
        lexicon,
        state: state.clone(),
        register: false,
        fail_on_warnings: false,
    })
    .unwrap();
    assert!(summary.contains("mode=overlay"), "{summary}");

    let output = state
        .join("snapshots")
        .join(second_id.strip_prefix("sha256:").unwrap());
    assert!(output.join("overlay.arcana").is_file());
    let snapshot = RepositorySnapshot::open(output.join("repository.manifest")).unwrap();
    assert_eq!(snapshot.facts().edges.len(), 1);
    assert_eq!(
        snapshot.facts().edges[0].target.as_u64(),
        node_key(&second_target)
    );
}

#[test]
fn managed_sync_rebuilds_when_delta_carries_unowned_scope_nodes() {
    let temp = TestDirectory::new();
    let lexicon = temp.path.join(".lexicon");
    let state = temp.path.join(".arcana");
    fs::create_dir_all(lexicon.join("objects")).unwrap();
    fs::create_dir_all(lexicon.join("snapshots")).unwrap();

    let repository = sha_id("repository");
    let namespace = sha_id("namespace");
    let source = sha_id("source");
    let first_target = sha_id("first-target");
    let second_target = sha_id("second-target");
    let shared = write_object(
        &lexicon,
        None,
        None,
        vec![
            node(&repository, "repository", ".lexicon-repository", "repo"),
            node(&first_target, "function", "shared", "first"),
            node(&second_target, "function", "shared", "second"),
        ],
    );

    let first_content = sha_id("content-one");
    let first_file = write_object(
        &lexicon,
        Some("src/a.go"),
        Some(&first_content),
        vec![
            node(&namespace, "namespace", "src/a.go", "a"),
            node(&source, "function", "src/a.go", "source"),
            edge(&source, &first_target),
        ],
    );
    let first_id = write_snapshot(&lexicon, "first", &shared, &first_content, &first_file);
    fs::write(lexicon.join("CURRENT"), format!("{first_id}\n")).unwrap();
    run_sync(&SyncCommand {
        lexicon: lexicon.clone(),
        state: state.clone(),
        register: false,
        fail_on_warnings: false,
    })
    .unwrap();

    let second_content = sha_id("content-two");
    let second_file = write_object(
        &lexicon,
        Some("src/a.go"),
        Some(&second_content),
        vec![
            node(&namespace, "namespace", "src/a.go", "a"),
            node(&source, "function", "src/a.go", "source"),
            edge(&source, &second_target),
        ],
    );
    let second_id = write_snapshot(&lexicon, "second", &shared, &second_content, &second_file);
    fs::write(lexicon.join("CURRENT"), format!("{second_id}\n")).unwrap();

    let summary = run_sync(&SyncCommand {
        lexicon,
        state: state.clone(),
        register: false,
        fail_on_warnings: false,
    })
    .unwrap();
    assert!(
        summary.contains("mode=rebuild") && summary.contains("changed-node-set"),
        "{summary}"
    );

    let output = state
        .join("snapshots")
        .join(second_id.strip_prefix("sha256:").unwrap());
    let snapshot = RepositorySnapshot::open(output.join("repository.manifest")).unwrap();
    assert_eq!(snapshot.facts().edges.len(), 1);
    assert_eq!(
        snapshot.facts().edges[0].target.as_u64(),
        node_key(&second_target)
    );
}

#[test]
fn sync_planning_rejects_legacy_base_before_reading_current_objects() {
    let temp = TestDirectory::new();
    let lexicon = temp.path.join(".lexicon");
    let state = temp.path.join(".arcana");
    fs::create_dir_all(lexicon.join("objects")).unwrap();
    fs::create_dir_all(lexicon.join("snapshots")).unwrap();

    let repository = sha_id("repository");
    let source = sha_id("source");
    let target = sha_id("target");
    let shared = write_object(
        &lexicon,
        None,
        None,
        vec![
            node(&repository, "repository", ".lexicon-repository", "repo"),
            node(&target, "function", "shared", "target"),
        ],
    );

    let first_content = sha_id("plan-content-one");
    let first_file = write_object(
        &lexicon,
        Some("src/a.go"),
        Some(&first_content),
        vec![
            node(&source, "function", "src/a.go", "source"),
            edge(&source, &target),
        ],
    );
    let first_id = write_snapshot(&lexicon, "plan-first", &shared, &first_content, &first_file);
    fs::write(lexicon.join("CURRENT"), format!("{first_id}\n")).unwrap();
    run_sync(&SyncCommand {
        lexicon: lexicon.clone(),
        state: state.clone(),
        register: false,
        fail_on_warnings: false,
    })
    .unwrap();

    let previous_output = state
        .join("snapshots")
        .join(first_id.strip_prefix("sha256:").unwrap());
    fs::write(previous_output.join("repository.manifest"), "version=1\n").unwrap();

    let second_content = sha_id("plan-content-two");
    let second_file = write_object(
        &lexicon,
        Some("src/a.go"),
        Some(&second_content),
        vec![
            node(&source, "function", "src/a.go", "source"),
            edge(&source, &target),
        ],
    );
    let second_id = write_snapshot(
        &lexicon,
        "plan-second",
        &shared,
        &second_content,
        &second_file,
    );
    fs::write(lexicon.join("CURRENT"), format!("{second_id}\n")).unwrap();

    let digest = second_file.strip_prefix("sha256:").unwrap();
    fs::remove_file(
        lexicon
            .join("objects")
            .join(&digest[..2])
            .join(&digest[2..]),
    )
    .unwrap();

    let current = LexiconSnapshotMetadata::current(&lexicon).unwrap();
    let output = state
        .join("snapshots")
        .join(second_id.strip_prefix("sha256:").unwrap());
    let plan = plan_snapshot(&lexicon, &state, &output, Some(&first_id), &current).unwrap();

    assert!(matches!(
        plan,
        SyncPlan::Rebuild(RebuildReason::UnsupportedPreviousManifestVersion(1))
    ));
}

#[test]
fn sync_skips_dangling_edge_with_file_and_relation_warning_and_supports_fail_on_warnings() {
    let directory = TestDirectory::new();
    let lexicon = directory.path.join(".lexicon");
    let state = directory.path.join(".arcana");
    fs::create_dir_all(lexicon.join("objects")).unwrap();
    fs::create_dir_all(lexicon.join("snapshots")).unwrap();

    let repository = sha_id("dangling-repository");
    let source = sha_id("dangling-source");
    let valid_target = sha_id("dangling-valid-target");
    let missing_target = sha_id("dangling-missing-target");
    let shared = write_object(
        &lexicon,
        None,
        None,
        vec![
            node(&repository, "repository", ".lexicon-repository", "repo"),
            node(&valid_target, "function", "lib/base.rb", "base"),
        ],
    );

    let file_content = sha_id("dangling-file-content");
    let file_object = write_object(
        &lexicon,
        Some("src/a.go"),
        Some(&file_content),
        vec![
            node(&source, "type", "src/a.go", "User"),
            edge(&source, &valid_target),
            serde_json::json!({
                "record": "edge",
                "relation": "extends",
                "source": source,
                "target": missing_target,
                "span": {
                    "path": "src/a.go",
                    "start_line": 4,
                    "start_column": 1,
                    "end_line": 4,
                    "end_column": 25
                }
            }),
        ],
    );
    let snapshot_id = write_snapshot(
        &lexicon,
        "dangling-commit",
        &shared,
        &file_content,
        &file_object,
    );
    fs::write(lexicon.join("CURRENT"), format!("{snapshot_id}\n")).unwrap();

    // With --fail-on-warnings, sync fails and does not publish CURRENT.
    let strict_state = directory.path.join(".arcana-strict");
    let err = run_sync(&SyncCommand {
        lexicon: lexicon.clone(),
        state: strict_state.clone(),
        register: false,
        fail_on_warnings: true,
    })
    .unwrap_err();
    assert!(
        err.to_string().contains("--fail-on-warnings"),
        "unexpected error: {err}"
    );
    assert!(!strict_state.join("CURRENT").exists());

    // Without --fail-on-warnings, sync succeeds, skips the bad edge, and records a warning naming file + relation.
    let (summary, returned_warnings) = super::cli_sync::run_sync_with_warnings(
        &SyncCommand {
            lexicon,
            state: state.clone(),
            register: false,
            fail_on_warnings: false,
        },
        None,
    )
    .unwrap();
    assert!(
        summary.contains("compatibility_warnings=1"),
        "unexpected summary: {summary}"
    );

    let output = state
        .join("snapshots")
        .join(snapshot_id.strip_prefix("sha256:").unwrap());
    let warnings = fs::read_to_string(output.join("compatibility.warnings")).unwrap();
    assert_eq!(returned_warnings, [warnings.trim()]);
    assert!(
        warnings.contains("src/a.go:4") && warnings.contains("relation=extends"),
        "warning must name file and relation: {warnings}"
    );

    // Valid edges were still compiled into the graph; only the dangling edge was skipped.
    let snapshot =
        crate::repository::RepositoryQuerySnapshot::open(output.join("repository.manifest"))
            .unwrap();
    let user_ids = snapshot.node_ids_by_name("User").unwrap();
    assert_eq!(user_ids.len(), 1);
    assert_eq!(snapshot.graph().edge_count(), 1);
}

#[test]
fn strict_sync_rechecks_unchanged_warnings_before_advancing_current() {
    let temp = TestDirectory::new();
    let lexicon = temp.path.join(".lexicon");
    let state = temp.path.join(".arcana");
    fs::create_dir_all(lexicon.join("snapshots")).unwrap();
    let repository = sha_id("repository");
    let shared = write_object(
        &lexicon,
        None,
        None,
        vec![
            node(&repository, "repository", ".lexicon-repository", "repo"),
            edge(&repository, &sha_id("missing")),
        ],
    );
    let publish = |label| {
        let content = sha_id(label);
        let file = write_object(
            &lexicon,
            Some("src/a.go"),
            Some(&content),
            vec![node(&sha_id("file"), "function", "src/a.go", "source")],
        );
        let id = write_snapshot(&lexicon, label, &shared, &content, &file);
        fs::write(lexicon.join("CURRENT"), format!("{id}\n")).unwrap();
        id
    };
    let mut command = SyncCommand {
        lexicon: lexicon.clone(),
        state: state.clone(),
        register: false,
        fail_on_warnings: false,
    };
    let first = publish("first");
    assert!(
        run_sync(&command)
            .unwrap()
            .contains("compatibility_warnings=1")
    );
    publish("second");
    command.fail_on_warnings = true;
    for _ in 0..2 {
        assert!(matches!(
            run_sync(&command),
            Err(super::cli_sync::SyncError::WarningsAsErrors(1))
        ));
        assert_eq!(
            fs::read_to_string(state.join("CURRENT")).unwrap().trim(),
            first
        );
    }
}

fn neighbor_names(
    snapshot: &crate::repository::RepositoryQuerySnapshot,
    name: &str,
    reverse: bool,
) -> Vec<String> {
    let id = snapshot.node_ids_by_name(name).unwrap()[0];
    let neighbors = if reverse {
        snapshot.graph().reverse_neighbors(id).unwrap()
    } else {
        snapshot.graph().forward_neighbors(id).unwrap()
    };
    let mut names: Vec<String> = neighbors
        .into_iter()
        .map(|n| snapshot.entry(n.node).unwrap().unwrap().fact.name)
        .collect();
    names.sort();
    names
}

#[test]
fn successive_disjoint_overlays_revert_and_repeated_open_match_clean_control() {
    use super::cli_sync_compact_test_support::write_multi_file_snapshot;
    use crate::repository::RepositoryQuerySnapshot;

    let temp = TestDirectory::new();
    let lexicon = temp.path.join(".lexicon");
    let state = temp.path.join(".arcana");
    let control = temp.path.join(".arcana-control");
    fs::create_dir_all(lexicon.join("objects")).unwrap();
    fs::create_dir_all(lexicon.join("snapshots")).unwrap();

    let shared = write_object(
        &lexicon,
        None,
        None,
        vec![node(
            &sha_id("multi-repo"),
            "repository",
            ".lexicon-repository",
            "repo",
        )],
    );
    let (a1, a2, ac) = (
        sha_id("alpha_one"),
        sha_id("alpha_two"),
        sha_id("alpha_call"),
    );
    let (b1, b2, bc) = (sha_id("beta_one"), sha_id("beta_two"), sha_id("beta_call"));
    let make_obj = |file: &str, label: &str, nodes: Vec<serde_json::Value>| {
        let content = sha_id(label);
        let obj = write_object(&lexicon, Some(file), Some(&content), nodes);
        (content, obj)
    };
    let alpha_a1 = make_obj(
        "alpha.gd",
        "a1",
        vec![
            node(&a1, "function", "alpha.gd", "alpha_one"),
            node(&a2, "function", "alpha.gd", "alpha_two"),
            node(&ac, "function", "alpha.gd", "alpha_call"),
            edge(&ac, &a1),
        ],
    );
    let alpha_a2 = make_obj(
        "alpha.gd",
        "a2",
        vec![
            node(&a1, "function", "alpha.gd", "alpha_one"),
            node(&a2, "function", "alpha.gd", "alpha_two"),
            node(&ac, "function", "alpha.gd", "alpha_call"),
            edge(&ac, &a2),
        ],
    );
    let beta_b1 = make_obj(
        "beta.gd",
        "b1",
        vec![
            node(&b1, "function", "beta.gd", "beta_one"),
            node(&b2, "function", "beta.gd", "beta_two"),
            node(&bc, "function", "beta.gd", "beta_call"),
            edge(&bc, &b1),
        ],
    );
    let beta_b2 = make_obj(
        "beta.gd",
        "b2",
        vec![
            node(&b1, "function", "beta.gd", "beta_one"),
            node(&b2, "function", "beta.gd", "beta_two"),
            node(&bc, "function", "beta.gd", "beta_call"),
            edge(&bc, &b2),
        ],
    );

    let publish = |label: &str, a: &(String, String), b: &(String, String)| {
        let id = write_multi_file_snapshot(
            &lexicon,
            label,
            &shared,
            &[("alpha.gd", &a.0, &a.1), ("beta.gd", &b.0, &b.1)],
        );
        fs::write(lexicon.join("CURRENT"), format!("{id}\n")).unwrap();
        id
    };
    let sync = |target: &std::path::Path| {
        run_sync(&SyncCommand {
            lexicon: lexicon.clone(),
            state: target.to_path_buf(),
            register: false,
            fail_on_warnings: false,
        })
        .unwrap()
    };
    let open = |target: &std::path::Path, id: &str| {
        let dir = target
            .join("snapshots")
            .join(id.strip_prefix("sha256:").unwrap());
        RepositoryQuerySnapshot::open(dir.join("repository.manifest")).unwrap()
    };

    // Initial build
    let s0 = publish("s0", &alpha_a1, &beta_b1);
    assert!(sync(&state).contains("mode=rebuild"));
    let g0 = open(&state, &s0);
    assert_eq!(neighbor_names(&g0, "alpha_call", false), vec!["alpha_one"]);
    assert_eq!(neighbor_names(&g0, "beta_call", false), vec!["beta_one"]);
    assert!(neighbor_names(&g0, "alpha_two", true).is_empty());

    // First overlay: alpha.gd -> alpha_two
    let s1 = publish("s1", &alpha_a2, &beta_b1);
    assert!(sync(&state).contains("mode=overlay"));
    let g1 = open(&state, &s1);
    assert_eq!(neighbor_names(&g1, "alpha_call", false), vec!["alpha_two"]);
    assert_eq!(neighbor_names(&g1, "beta_call", false), vec!["beta_one"]);
    assert_eq!(neighbor_names(&g1, "alpha_two", true), vec!["alpha_call"]);

    // Second overlay: beta.gd -> beta_two (disjoint from alpha.gd)
    let s2 = publish("s2", &alpha_a2, &beta_b2);
    assert!(sync(&state).contains("mode=overlay"));
    assert!(sync(&control).contains("mode=rebuild"));
    for graph in [open(&state, &s2), open(&control, &s2)] {
        assert_eq!(
            neighbor_names(&graph, "alpha_call", false),
            vec!["alpha_two"]
        );
        assert_eq!(neighbor_names(&graph, "beta_call", false), vec!["beta_two"]);
        assert_eq!(
            neighbor_names(&graph, "alpha_two", true),
            vec!["alpha_call"]
        );
        assert_eq!(neighbor_names(&graph, "beta_two", true), vec!["beta_call"]);
    }

    // Repeated open returns mode=existing and preserves composed answers
    assert!(sync(&state).contains("mode=existing"));
    let g2_again = open(&state, &s2);
    assert_eq!(
        neighbor_names(&g2_again, "alpha_call", false),
        vec!["alpha_two"]
    );
    assert_eq!(
        neighbor_names(&g2_again, "beta_call", false),
        vec!["beta_two"]
    );
    assert_eq!(
        neighbor_names(&g2_again, "alpha_two", true),
        vec!["alpha_call"]
    );

    // Third overlay: revert alpha.gd -> alpha_one while keeping beta.gd -> beta_two
    let s3 = publish("s3", &alpha_a1, &beta_b2);
    assert!(sync(&state).contains("mode=overlay"));
    let g3 = open(&state, &s3);
    assert_eq!(neighbor_names(&g3, "alpha_call", false), vec!["alpha_one"]);
    assert_eq!(neighbor_names(&g3, "beta_call", false), vec!["beta_two"]);
    assert!(neighbor_names(&g3, "alpha_two", true).is_empty());
    assert_eq!(neighbor_names(&g3, "beta_two", true), vec!["beta_call"]);

    // Fourth overlay: revert beta.gd -> beta_one (composed overlay returns to empty)
    let s4 = publish("s4", &alpha_a1, &beta_b1);
    assert!(sync(&state).contains("mode=overlay"));
    let s4_dir = state
        .join("snapshots")
        .join(s4.strip_prefix("sha256:").unwrap());
    assert!(!s4_dir.join("overlay.arcana").exists());
    let g4 = open(&state, &s4);
    assert_eq!(neighbor_names(&g4, "alpha_call", false), vec!["alpha_one"]);
    assert_eq!(neighbor_names(&g4, "beta_call", false), vec!["beta_one"]);
}

#[test]
fn unverified_overlay_generation_triggers_clean_rebuild_for_existing_and_next_sync() {
    use super::cli_sync_compact_test_support::write_multi_file_snapshot;

    let temp = TestDirectory::new();
    let lexicon = temp.path.join(".lexicon");
    let state = temp.path.join(".arcana");
    fs::create_dir_all(lexicon.join("objects")).unwrap();
    fs::create_dir_all(lexicon.join("snapshots")).unwrap();

    let shared = write_object(
        &lexicon,
        None,
        None,
        vec![node(
            &sha_id("recover-repo"),
            "repository",
            ".lexicon-repository",
            "repo",
        )],
    );
    let (src, t1, t2, t3) = (
        sha_id("recover-src"),
        sha_id("recover-t1"),
        sha_id("recover-t2"),
        sha_id("recover-t3"),
    );

    let make = |label: &str, target: &str| {
        let content = sha_id(label);
        let obj = write_object(
            &lexicon,
            Some("a.gd"),
            Some(&content),
            vec![
                node(&src, "function", "a.gd", "caller"),
                node(&t1, "function", "a.gd", "t1"),
                node(&t2, "function", "a.gd", "t2"),
                node(&t3, "function", "a.gd", "t3"),
                edge(&src, target),
            ],
        );
        let id = write_multi_file_snapshot(&lexicon, label, &shared, &[("a.gd", &content, &obj)]);
        fs::write(lexicon.join("CURRENT"), format!("{id}\n")).unwrap();
        id
    };
    let sync = || {
        run_sync(&SyncCommand {
            lexicon: lexicon.clone(),
            state: state.clone(),
            register: false,
            fail_on_warnings: false,
        })
        .unwrap()
    };

    make("r0", &t1);
    assert!(sync().contains("mode=rebuild"));
    let s1 = make("r1", &t2);
    assert!(sync().contains("mode=overlay"));

    let s1_dir = state
        .join("snapshots")
        .join(s1.strip_prefix("sha256:").unwrap());
    fs::remove_file(s1_dir.join("overlay.format")).unwrap();

    let recovered = sync();
    assert!(
        recovered.contains("mode=rebuild reason=unverified-overlay-generation"),
        "{recovered}"
    );
    assert!(!s1_dir.join("overlay.arcana").exists());

    let s2 = make("r2", &t3);
    assert!(sync().contains("mode=overlay"));
    let s2_dir = state
        .join("snapshots")
        .join(s2.strip_prefix("sha256:").unwrap());
    fs::remove_file(s2_dir.join("overlay.format")).unwrap();

    make("r3", &t1);
    let rebuilt_next = sync();
    assert!(
        rebuilt_next.contains("mode=rebuild reason=unverified-overlay-generation"),
        "{rebuilt_next}"
    );
}
