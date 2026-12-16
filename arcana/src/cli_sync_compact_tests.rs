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
