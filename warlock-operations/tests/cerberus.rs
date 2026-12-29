#![cfg(feature = "cerberus")]

use std::fs;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use serde_json::{Value, json};
use warlock_operations::{Configuration, Workspace, bounded_result};

const APPLY: &str = "warlock_cerberus_apply";

fn request() -> Value {
    json!({"edits":[{"path":"src/a.rs","create":"fn a() {}\n"}],"verify_write":true})
}

fn host() -> Configuration {
    Configuration {
        cerberus_inherit_sandbox: true,
        ..Default::default()
    }
}

#[test]
fn checkout_access_and_arguments_cannot_grant_execution() {
    let repo = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let ws = Workspace::open(repo.path(), data.path(), Configuration::default()).unwrap();
    let err = ws.prepare(APPLY, &request()).err().unwrap();
    assert_eq!(err.code, "sandbox_required");
    assert_eq!(err.value()["write"], "none");
    let mut injected = request();
    injected["cerberus_inherit_sandbox"] = json!(true);
    assert_eq!(
        ws.prepare(APPLY, &injected).err().unwrap().code,
        "invalid_arguments"
    );
    assert!(
        serde_json::from_value::<Configuration>(json!({"cerberus_inherit_sandbox":true})).is_err()
    );
    assert!(!repo.path().join("src").exists());
}

#[test]
fn approval_cancellation_and_live_checkout_grant_precede_writes() {
    let repo = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let grant = Arc::new(AtomicBool::new(true));
    let authorized = grant.clone();
    let ws = Workspace::open_with_access(repo.path(), data.path(), host(), move || {
        authorized.load(Ordering::Acquire)
    })
    .unwrap();
    let prepared = || ws.prepare(APPLY, &request()).unwrap();
    let rejected = prepared().execute(false).unwrap_err();
    assert_eq!(rejected.code, "approval_required");
    assert_eq!(rejected.value()["verification"], "not_run");
    for approved in [false, true] {
        let error = prepared()
            .execute_with_cancel(approved, || true)
            .unwrap_err();
        assert_eq!(error.code, "cancelled");
        let receipt = error.value();
        assert_eq!(receipt["write"], "none");
        assert_eq!(receipt["files"], 0);
        assert_eq!(receipt["verification"], "not_run");
        assert_eq!(receipt["checks_run"], 0);
    }
    let pending = prepared();
    grant.store(false, Ordering::Release);
    assert_eq!(pending.execute(true).unwrap_err().value()["write"], "none");
    assert!(!repo.path().join("src").exists());
    assert!(!repo.path().join(".warlock").exists());
}

#[test]
fn a_racing_change_invalidates_review_even_if_the_original_text_still_matches() {
    let repo = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let target = repo.path().join("a.txt");
    fs::write(&target, "old").unwrap();
    let ws = Workspace::open(repo.path(), data.path(), host()).unwrap();
    let edits = json!({"edits":[{"path":"a.txt","old":"old","new":"new"}],"verify_write":true});
    let prepared = ws.prepare(APPLY, &edits).unwrap();
    let review = prepared.approval().unwrap().to_string();
    assert!(review.contains("old") && review.contains("new") && review.contains("a.txt"));
    fs::write(&target, "user edit: old").unwrap();
    assert_eq!(prepared.execute(true).unwrap_err().value()["write"], "none");
    assert_eq!(fs::read_to_string(&target).unwrap(), "user edit: old");
    let result = ws.prepare(APPLY, &edits).unwrap().execute(true).unwrap();
    assert_eq!(result["verification"], "written");
    assert_eq!(fs::read_to_string(&target).unwrap(), "user edit: new");
}

#[test]
fn bounded_result_preserves_partial_writes() {
    let result = bounded_result(
        json!({
            "write":"partial","verification":"not_run","phase":"apply",
            "outcomes":[{"path":"a.rs","status":"written"}],
            "error":{"code":"io_error","message":"x".repeat(100_000)}
        }),
        2048,
    );
    assert_eq!(result["write"], "partial");
    assert_eq!(result["error"]["code"], "io_error");
    assert_eq!(result["outcomes"][0]["path"], "a.rs");
    assert!(result.to_string().len() <= 2048);
}
