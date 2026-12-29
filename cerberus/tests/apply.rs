use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

#[cfg(not(target_os = "macos"))]
use cerberus::prepare;
use serde_json::{Value, json};
use tempfile::tempdir;

const BIN: &str = env!("CARGO_BIN_EXE_cerberus");

#[cfg(target_os = "macos")]
fn prepare(root: &Path, request: &Value) -> Result<cerberus::Prepared, cerberus::Failure> {
    cerberus::prepare_with_launcher(root, request, Path::new(BIN))
}

fn cli(root: &Path, args: &Value) -> (i32, Value) {
    let mut child = Command::new(BIN)
        .args(["apply", "--repo"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(args.to_string().as_bytes())
        .unwrap();
    let Output { status, stdout, .. } = child.wait_with_output().unwrap();
    (
        status.code().unwrap(),
        serde_json::from_slice(&stdout).unwrap(),
    )
}

fn create() -> Value {
    json!({"path":"src/new.rs", "create":"fn sample() {}\n"})
}

fn request(checks: Value) -> Value {
    json!({"edits":[create()], "checks":checks})
}

#[test]
fn write_check_applies_nonoverlapping_original_spans_and_preserves_other_bytes() {
    let root = tempdir().unwrap();
    let file = root.path().join("old.txt");
    fs::write(&file, "éa foo\r\nb\r\n").unwrap();
    let args = json!({"edits":[
        {"path":"old.txt","old":"b","new":"foo"},
        create(),
        {"path":"old.txt","old":"foo","new":"bar"}], "verify_write":true});
    let (status, result) = cli(root.path(), &args);
    assert_eq!(status, 0, "{result}");
    assert_eq!(
        result,
        json!({"write":"applied","files":2,"verification":"written","checks_run":0,"checks_total":0})
    );
    assert_eq!(fs::read_to_string(file).unwrap(), "éa bar\r\nfoo\r\n");
    assert_eq!(
        fs::read_to_string(root.path().join("src/new.rs")).unwrap(),
        "fn sample() {}\n"
    );
    assert!(!root.path().join(".warlock").exists());
}

#[test]
fn invalid_last_edit_or_check_never_starts_the_batch() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("x"), "ababa").unwrap();
    fs::write(root.join("y"), [0, 255]).unwrap();
    for edit in [
        create(),
        json!({"path":"src","create":"x"}),
        json!({"path":"x","old":"aba","new":"x"}),
        json!({"path":"x","old":"z","new":"x"}),
        json!({"path":"x","old":"","new":"x"}),
        json!({"path":"x","create":"x"}),
        json!({"path":"y","old":"x","new":"x"}),
        json!({"path":"src/foo","create":"x","old":"x","new":"x"}),
        json!({"path":"x","old":"ababa","new":"x","extra":true}),
    ] {
        let args = json!({"edits":[create(),edit],"verify_write":true});
        assert!(prepare(root, &args).is_err(), "{args}");
    }
    for args in [
        json!({"edits":[create()]}),
        json!({"edits":[create()],"verify_write":false}),
        json!({"edits":[create()],"verify_write":true,"checks":[]}),
        json!({"edits":[create()],"verify_write":true,"extra":"no"}),
        json!({"edits":[create(),{"path":"x","old":"ababa","new":"x"},{"path":"x","old":"baba","new":""}],"verify_write":true}),
        request(json!([])),
        request(json!([{"argv":[BIN,"--version"]},{"argv":[]} ])),
        request(json!([{"argv":["foo"],"cwd":"missing"}])),
        request(json!([{"argv":["foo"],"extra":true}])),
        request(json!([{"argv":["foo","a\u{0}b"]}])),
    ] {
        assert!(prepare(root, &args).is_err(), "{args}");
    }
    assert!(!root.join("src").exists());
    assert_eq!(fs::read_to_string(root.join("x")).unwrap(), "ababa");
}

#[test]
fn declines_paths_and_aliases_including_hard_links() {
    let root = tempdir().unwrap();
    for path in [
        "../out",
        "/etc/foo",
        "C:\\drive",
        "x/../f",
        "x/./f",
        "f:stream",
        "CON.txt",
        "x./foo",
        ".git/config",
        ".GIT/index",
        ".warlock/a",
        "a/.arcana/state",
        ".lexicon/foo",
    ] {
        let args = json!({"edits":[{"path":path,"create":"x"}],"verify_write":true});
        assert!(prepare(root.path(), &args).is_err(), "{path}");
    }
    let elsewhere = tempdir().unwrap();
    let other = elsewhere.path().join("keep");
    fs::write(&other, "stable").unwrap();
    fs::hard_link(&other, root.path().join("alias")).unwrap();
    let args =
        json!({"edits":[{"path":"alias","old":"stable","new":"overwrite"}],"verify_write":true});
    assert!(prepare(root.path(), &args).is_err());
    assert_eq!(fs::read_to_string(&other).unwrap(), "stable");
}

#[test]
fn rejects_competing_unicode_spellings_before_creating_any_parent() {
    let root = tempdir().unwrap();
    for (a, b) in [
        ("caf\u{e9}/item", "cafe\u{301}/other"),
        ("one/caf\u{e9}", "one/cafe\u{301}"),
        ("greek/\u{3c3}", "greek/\u{3c2}"),
    ] {
        let args = json!({"edits":[
            {"path":a,"create":"a"},
            {"path":b,"create":"b"}
        ],"verify_write":true});
        assert!(prepare(root.path(), &args).is_err(), "{a} / {b}");
    }
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);

    // The key only detects competing spellings. It cannot rewrite a lone path.
    let name = "cafe\u{301}";
    let args = json!({"edits":[{"path":name,"create":"new"}],"verify_write":true});
    let plan = prepare(root.path(), &args).unwrap();
    assert_eq!(plan.review()["edits"][0]["path"], name);
    plan.execute(|| true, || false).unwrap();
    assert_eq!(fs::read_to_string(root.path().join(name)).unwrap(), "new");
}

#[test]
fn refused_and_stale_reviews_cannot_apply_the_first_file() {
    let root = tempdir().unwrap();
    let path = root.path().join("old");
    fs::write(&path, "a").unwrap();
    let args = json!({"edits":[create(),{"path":"old","old":"a","new":"b"}],"verify_write":true});
    let plan = || prepare(root.path(), &args).unwrap();
    assert_eq!(
        plan().execute(|| false, || false).unwrap_err().code,
        "access_denied"
    );
    assert_eq!(
        plan().execute(|| true, || true).unwrap_err().code,
        "cancelled"
    );
    let prepared = plan();
    assert_eq!(prepared.review()["edits"], args["edits"]);
    fs::write(&path, "z").unwrap();
    let err = prepared.execute(|| true, || false).unwrap_err();
    assert_eq!(err.code, "stale_review");
    assert_eq!(err.result["write"], "none");
    assert!(!root.path().join("src").exists());
    assert_eq!(fs::read_to_string(path).unwrap(), "z");
}

#[test]
fn final_grant_callback_cannot_clobber_an_intervening_save() {
    let root = tempdir().unwrap();
    let path = root.path().join("old");
    fs::write(&path, "a").unwrap();
    let args = json!({"edits":[{"path":"old","old":"a","new":"b"}],"verify_write":true});
    let calls = std::cell::Cell::new(0);
    let error = prepare(root.path(), &args)
        .unwrap()
        .execute(
            || {
                calls.set(calls.get() + 1);
                if calls.get() == 3 {
                    fs::write(&path, "editor save").unwrap();
                }
                true
            },
            || false,
        )
        .unwrap_err();
    assert_eq!(error.code, "stale_review");
    assert_eq!(error.result["write"], "none");
    assert_eq!(fs::read_to_string(path).unwrap(), "editor save");
}

#[test]
fn cancellation_after_inspection_prevents_existing_file_write() {
    let root = tempdir().unwrap();
    let path = root.path().join("old");
    fs::write(&path, "a").unwrap();
    let args = json!({"edits":[{"path":"old","old":"a","new":"b"}],"verify_write":true});
    // cancelled() calls: 1 validate + 1 apply-loop guard + 1 pre-read
    // Pass::Replace guard + 1 pre-write check; flip on that final check.
    let calls = std::cell::Cell::new(0);
    let error = prepare(root.path(), &args)
        .unwrap()
        .execute(
            || true,
            || {
                calls.set(calls.get() + 1);
                calls.get() >= 4
            },
        )
        .unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert_eq!(error.result["write"], "none");
    assert_eq!(fs::read_to_string(path).unwrap(), "a");
}

#[test]
fn revoked_grant_between_inspection_and_write_keeps_the_original_file() {
    let root = tempdir().unwrap();
    let old = root.path().join("old");
    let first = root.path().join("src/new.rs");
    fs::write(&old, "a").unwrap();
    let args = json!({"edits":[create(),{"path":"old","old":"a","new":"b"}],"verify_write":true});
    let subsequent_grant_checks = std::cell::Cell::new(0);
    let error = prepare(root.path(), &args)
        .unwrap()
        .execute(
            || {
                if !first.exists() {
                    return true;
                }
                subsequent_grant_checks.set(subsequent_grant_checks.get() + 1);
                subsequent_grant_checks.get() == 1
            },
            || false,
        )
        .unwrap_err();
    assert_eq!(error.code, "access_denied");
    assert_eq!(error.result["write"], "partial");
    assert_eq!(error.result["files"], 1);
    assert_eq!(error.result["verification"], "not_run");
    assert_eq!(
        error.result["outcomes"],
        json!([{"path":"src/new.rs","status":"written"},{"path":"old","status":"untouched"}])
    );
    assert_eq!(fs::read_to_string(old).unwrap(), "a");
}

#[test]
fn cancellation_between_parent_creates_never_leaves_an_empty_target() {
    for cancel_at in ["outer", "outer/inner"] {
        let root = tempdir().unwrap();
        let args =
            json!({"edits":[{"path":"outer/inner/new","create":"content"}],"verify_write":true});
        let error = prepare(root.path(), &args)
            .unwrap()
            .execute(|| true, || root.path().join(cancel_at).is_dir())
            .unwrap_err();
        assert_eq!(error.code, "cancelled");
        assert_eq!(error.result["write"], "none");
        assert_eq!(error.result["files"], 0);
        assert_eq!(error.result["verification"], "not_run");
        assert!(root.path().join("outer").is_dir());
        assert_eq!(
            root.path().join("outer/inner").is_dir(),
            cancel_at == "outer/inner"
        );
        assert!(!root.path().join("outer/inner/new").exists());
    }
}

#[test]
fn changed_parent_during_apply_reports_partial_and_skips_verification() {
    let root = tempdir().unwrap();
    let second = root.path().join("docs");
    let args = json!({"edits":[create(),{"path":"docs/b","create":"x"}],"checks":[{"argv":[BIN,"--version"]}]});
    let plan = prepare(root.path(), &args).unwrap();
    let err = plan
        .execute(
            || {
                if root.path().join("src/new.rs").exists() && !second.exists() {
                    fs::write(&second, "block").unwrap();
                }
                true
            },
            || false,
        )
        .unwrap_err();
    assert_eq!(err.result["write"], "partial");
    assert_eq!(err.result["checks_run"], 0);
    assert_eq!(
        err.result["outcomes"],
        json!([{"path":"src/new.rs","status":"written"},{"path":"docs/b","status":"untouched"}])
    );
    assert_eq!(fs::read_to_string(second).unwrap(), "block");
}

#[test]
fn missing_runner_is_a_launch_error_after_apply() {
    let root = tempdir().unwrap();
    let (status, result) = cli(
        root.path(),
        &request(json!([{"argv":["cerberus-missing-program-17a16"]}])),
    );
    assert_eq!(status, 2, "{result}");
    assert_eq!(result["write"], "applied");
    assert_eq!(result["verification"], "error");
    assert_eq!(result["checks_run"], 0);
    assert_eq!(result["error"]["code"], "launch_error");
    assert!(root.path().join("src/new.rs").exists());
}

#[test]
fn a_replaced_parent_invalidates_the_whole_review() {
    let root = tempdir().unwrap();
    let parent = root.path().join("reviewed");
    fs::create_dir(&parent).unwrap();
    let args = json!({"edits":[create(),{"path":"reviewed/new","create":"x"}],"verify_write":true});
    let plan = prepare(root.path(), &args).unwrap();
    fs::rename(&parent, root.path().join("previous")).unwrap();
    fs::create_dir(&parent).unwrap();
    let error = plan.execute(|| true, || false).unwrap_err();
    assert_eq!(error.result["write"], "none");
    assert!(!root.path().join("src").exists());
    assert!(!parent.join("new").exists());
}

#[test]
fn write_check_detects_a_concurrent_change_without_undoing_it() {
    let root = tempdir().unwrap();
    let path = root.path().join("src/new.rs");
    let args = json!({"edits":[create()],"verify_write":true});
    let plan = prepare(root.path(), &args).unwrap();
    let result = plan
        .execute(
            || {
                if path.exists() {
                    fs::write(&path, "concurrent").unwrap();
                }
                true
            },
            || false,
        )
        .unwrap();
    assert_eq!(result["write"], "applied");
    assert_eq!(result["verification"], "failed");
    assert_eq!(fs::read_to_string(path).unwrap(), "concurrent");
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_redirect_an_edit_or_check() {
    let root = tempdir().unwrap();
    let outside = tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("src")).unwrap();
    let args = json!({"edits":[create()],"verify_write":true});
    assert!(prepare(root.path(), &args).is_err());
    let args = json!({"edits":[{"path":"new","create":"x"}],"checks":[{"argv":[BIN,"--version"],"cwd":"src"}]});
    assert!(prepare(root.path(), &args).is_err());
    assert!(!outside.path().join("new.rs").exists());
}
