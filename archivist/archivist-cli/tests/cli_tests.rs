use std::fs;
use std::path::PathBuf;

use archivist_cli::run;

fn temp_repo(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scribe-cli-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("docs/architecture")).unwrap();
    dir
}

fn invoke(args: &[&str]) -> (i32, String, String) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let code = run(owned, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn check_can_report_diagnostics_without_creating_repository_state() {
    let root = temp_repo("no-write");
    let repo = root.to_str().unwrap();
    fs::write(root.join("docs/example.md"), "# Example\n").unwrap();
    let (code, out, err) = invoke(&["check", "--repo", repo, "--no-write-cache", "--json"]);
    assert!(err.is_empty(), "{err}");
    assert!(out.contains("diagnostics"));
    assert!(!root.join(".warlock").exists());
    assert!(!root.join(".archivist").exists());
    assert_eq!(
        invoke(&["check", "--repo", repo, "--json"]),
        (code, out, err)
    );
    assert!(root.join(".warlock").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn scribe_cli_full_workflow_and_subcommands() {
    let root = temp_repo("full");
    let root_s = root.to_string_lossy().into_owned();

    fs::write(
        root.join("archivist.toml"),
        r#"
[frontmatter]
enabled = true
default_format = "yaml"
default_author = "warlock"
unknown_fields = "remove"

[frontmatter.fields.document_id]
type = "uuid"
required = true
generated = true

[frontmatter.fields.author]
type = "string"
required = true
default_from = "frontmatter.default_author"
"#,
    )
    .unwrap();

    fs::write(
        root.join("docs/architecture/engine.md"),
        "---\nstray: drop\n---\n# Engine\n\n## Code map\n\n- `src/engine.rs#run_scan`\n\n## Details\nIncremental BM25 search and graph verification.\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/engine.rs"), "fn run_scan() {}\n").unwrap();

    // 1. sync --fix-frontmatter normalizes frontmatter, creates INDEX.md, builds BM25 index.
    let (code, out, err) = invoke(&["sync", "--repo", &root_s, "--fix-frontmatter", "--json"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("\"frontmatter_fixed\": 1"));
    assert!(root.join("docs/INDEX.md").is_file());
    let engine_md = fs::read_to_string(root.join("docs/architecture/engine.md")).unwrap();
    assert!(engine_md.contains("author: warlock"));
    assert!(!engine_md.contains("stray:"));

    // 2. check passes cleanly after sync.
    let (code, out, err) = invoke(&["check", "--repo", &root_s, "--json"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("\"ok\": true"));

    // 3. search & get return ranked section hits and bounded lines.
    let (code, out, err) = invoke(&[
        "search",
        "--repo",
        &root_s,
        "--json",
        "BM25",
        "verification",
    ]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("engine.md"));

    let (code, out, err) = invoke(&[
        "get",
        "--repo",
        &root_s,
        "docs/architecture/engine.md",
        "--from",
        "1",
        "--lines",
        "5",
    ]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("1: ---"));

    // 4. codemap reverse-index renders Markdown mapping back to engine.md.
    let (code, out, err) = invoke(&["codemap", "reverse-index", "--repo", &root_s]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("`src/engine.rs`"));
    assert!(out.contains("`run_scan`"));

    // 5. watch --once records daemon status and review queue.
    let (code, _out, err) = invoke(&["watch", "--repo", &root_s, "--once"]);
    assert_eq!(code, 0, "stderr: {err}");

    let (code, out, err) = invoke(&["demon", "status", "--repo", &root_s, "--json"]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("\"cycles\": 1"));
    assert!(out.contains("\"running\": false"));

    let (code, out, err) = invoke(&["review", "list", "--repo", &root_s]);
    assert_eq!(code, 0, "stderr: {err}");
    assert!(out.contains("review queue: empty"));

    // 6. status & version & structured JSON error diagnostic.
    let (code, out, _) = invoke(&["status", "--repo", &root_s, "--json"]);
    assert_eq!(code, 0);
    assert!(out.contains("\"indexed_search_docs\""));

    let (code, _, err) = invoke(&["bogus-cmd", "--json"]);
    assert_eq!(code, 2);
    assert!(err.contains("warlock.diagnostic.v1"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn sync_preview_is_read_only_and_locked_edits_fail_closed() {
    let root = temp_repo("preview");
    let repo = root.to_str().unwrap();
    let doc = root.join("docs/doc.md");
    fs::write(
        root.join("archivist.toml"),
        "[frontmatter]\nenabled=true\n[frontmatter.fields.created]\ntype='date'\ngenerated=true\n",
    )
    .unwrap();
    fs::write(&doc, "# Title\n").unwrap();
    let (code, out, err) = invoke(&[
        "sync",
        "--repo",
        repo,
        "--fix-frontmatter",
        "--dry-run",
        "--json",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("\"frontmatter_fixed\": 1"));
    let state = root.join(".warlock/archivist");
    assert!(!state.exists());
    assert!(!root.join("docs/INDEX.md").exists());
    assert_eq!(fs::read_to_string(&doc).unwrap(), "# Title\n");

    let lock = archivist_core::StateLock::acquire(&state).unwrap();
    assert_ne!(invoke(&["sync", "--repo", repo, "--fix-frontmatter"]).0, 0);
    assert_ne!(
        invoke(&["mv", "docs/doc.md", "docs/new.md", "--repo", repo]).0,
        0
    );
    drop(lock);
    assert_eq!(fs::read_to_string(&doc).unwrap(), "# Title\n");
    assert!(!root.join("docs/new.md").exists());
    fs::create_dir_all(state.join("review")).unwrap();
    fs::write(state.join("review/ledger.json"), "{broken").unwrap();
    assert_ne!(invoke(&["sync", "--repo", repo, "--fix-frontmatter"]).0, 0);
    assert_eq!(fs::read_to_string(&doc).unwrap(), "# Title\n");
    assert!(!root.join("docs/INDEX.md").exists());
    fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
fn blocked_ledger_replacement_rolls_back_move_and_undo() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = temp_repo("blocked-ledger");
    let repo = root.to_str().unwrap();
    let state = archivist_core::state_root(&root);
    let ledger = state.join("review/ledger.json");
    let a = root.join("docs/a.md");
    let b = root.join("docs/b.md");
    let link = root.join("docs/in.md");
    fs::create_dir_all(ledger.parent().unwrap()).unwrap();
    fs::write(&ledger, r#"{"entries":[]}"#).unwrap();
    fs::write(&a, "# A").unwrap();
    fs::write(&link, "[a](a.md)").unwrap();
    let mv = ["mv", "docs/a.md", "docs/b.md", "--repo", repo];
    let undo = ["undo", "--repo", repo];
    for args in [mv.as_slice(), undo.as_slice()] {
        let before = fs::read(&ledger).unwrap();
        let files = || [&a, &b, &link].map(|path| fs::read(path).ok());
        let original = files();
        // Allow reads but deny replacement until the handle closes.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&ledger)
            .unwrap();
        assert_ne!(invoke(args).0, 0);
        drop(lock);
        assert_eq!(files(), original);
        assert_eq!(fs::read(&ledger).unwrap(), before);
        assert!(!state.join("txn/pending.json").exists());
        assert_eq!(invoke(args).0, 0);
    }
    assert_eq!(fs::read_to_string(&a).unwrap(), "# A");
    assert_eq!(fs::read_to_string(&link).unwrap(), "[a](a.md)");
    assert!(!b.exists());
    fs::remove_dir_all(root).unwrap();
}

// Pause after the first replacement so the parent can stop a real writer with
// its journal on disk. The test waits for the file, never a fixed startup delay.
fn interrupt_after_write(root: &std::path::Path, args: &[&str], first_write: &std::path::Path) {
    use std::time::{Duration, Instant};
    let config = root.join("archivist.toml");
    fs::write(
        &config,
        "[io]\nmax_concurrent_writes = 1\nbatch_yield_ms = 60000\n",
    )
    .unwrap();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_scribe"))
        .args(args)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !first_write.exists() && Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("writer exited early: {status}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    fs::remove_file(config).unwrap();
    assert!(first_write.is_file());
}

#[test]
fn interrupted_move_and_undo_recover_deletions_links_and_history() {
    let root = temp_repo("interrupt");
    let repo = root.to_str().unwrap();
    let state = archivist_core::state_root(&root);
    let log = state.join("txn/pending.json");
    let ledger = state.join("review/ledger.json");
    let a = root.join("docs/a.md");
    let b = root.join("docs/b.md");
    let link = root.join("docs/in.md");
    fs::write(&a, "# A").unwrap();
    fs::write(&link, "[a](a.md)").unwrap();
    let mv = ["mv", "docs/a.md", "docs/b.md", "--repo", repo];
    let undo = ["undo", "--repo", repo];

    interrupt_after_write(&root, &mv, &b);
    assert!(log.is_file());
    assert!(!ledger.exists());
    // Advance the interrupted batch to the last step before ledger publication.
    fs::write(&link, "[a](b.md)").unwrap();
    fs::remove_file(&a).unwrap();
    assert_eq!(invoke(&mv).0, 0);
    assert!(!a.exists());
    assert_eq!(fs::read_to_string(&b).unwrap(), "# A");
    assert_eq!(fs::read_to_string(&link).unwrap(), "[a](b.md)");
    let first = fs::read(&ledger).unwrap();

    let c = root.join("docs/c.md");
    assert_eq!(
        invoke(&["mv", "docs/b.md", "docs/c.md", "--repo", repo]).0,
        0
    );
    let original = fs::read(&ledger).unwrap();
    interrupt_after_write(&root, &undo, &b);
    let pending = fs::read(&log).unwrap();
    fs::write(&link, "[a](b.md)").unwrap();
    fs::remove_file(&c).unwrap();
    assert_eq!(fs::read(&ledger).unwrap(), original);
    assert_eq!(invoke(&undo).0, 0);
    assert_eq!(fs::read(&ledger).unwrap(), first);
    assert_eq!(fs::read_to_string(&b).unwrap(), "# A");
    assert_eq!(fs::read_to_string(&link).unwrap(), "[a](b.md)");
    assert!(!c.exists());
    assert!(!log.exists());

    // The shortened ledger reached disk but journal cleanup did not.
    fs::write(&log, pending).unwrap();
    assert_eq!(
        archivist_core::recover_pending_txn(&root.join("docs"), &state).unwrap(),
        0
    );
    assert!(b.is_file());
    assert!(!c.exists());
    assert!(!log.exists());
    assert_eq!(invoke(&undo).0, 0);
    assert_eq!(fs::read_to_string(&a).unwrap(), "# A");
    assert_eq!(fs::read_to_string(&link).unwrap(), "[a](a.md)");
    assert!(!b.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn check_invalidates_cached_decisions_on_drift_policy_changes() {
    let root = temp_repo("drift-cache");
    let repo = root.to_str().unwrap();
    fs::write(root.join("docs/guide.md"), "# Operations\n\nOldName\n").unwrap();
    let check = ["check", "--repo", repo, "--json"];
    let readonly = ["check", "--repo", repo, "--json", "--no-write-cache"];
    let policy = "[drift]\nretired_patterns = [\"OldName\"]\n";
    let ignored = format!("{policy}ignore_paths = [\"docs/guide.md\"]\n");
    for (config, code) in [("", 0), (policy, 1), (&ignored, 0), (policy, 1), ("", 0)] {
        fs::write(root.join("archivist.toml"), config).unwrap();
        let before = invoke(&readonly);
        assert_eq!(before.0, code, "{before:?}");
        assert_eq!(before.1.contains("DRIFT_RETIRED_PATTERN"), code == 1);
        assert_eq!(invoke(&check), before);
        assert_eq!(invoke(&readonly), before);
    }
    fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[test]
fn blocked_ledger_rolls_back_generated_indexes_and_link_repairs() {
    use std::os::windows::fs::OpenOptionsExt;
    for (command, flag) in [
        ("sync", "--indexes"),
        ("watch", "--once"),
        ("sync", "--links"),
    ] {
        let root = temp_repo("blocked-sync");
        let repo = root.to_str().unwrap();
        let state = archivist_core::state_root(&root);
        let ledger = state.join("review/ledger.json");
        fs::create_dir_all(ledger.parent().unwrap()).unwrap();
        let original = r#"{"entries":[]}"#;
        fs::write(&ledger, original).unwrap();
        let guide = root.join("docs/guide.md");
        let index = root.join("docs/INDEX.md");
        let text = if flag == "--links" {
            "[a](moved/a.md)"
        } else {
            "# Guide"
        };
        fs::write(&guide, text).unwrap();
        fs::write(root.join("docs/architecture/a.md"), "# A").unwrap();
        let args = [command, flag, "--repo", repo];
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&ledger)
            .unwrap();
        let failed = invoke(&args);
        assert_eq!(failed.0, 7, "{failed:?}");
        drop(lock);
        assert_eq!(fs::read_to_string(&ledger).unwrap(), original);
        assert!(!state.join("txn/pending.json").exists());
        assert!(!index.exists());
        assert_eq!(fs::read_to_string(&guide).unwrap(), text);
        assert_eq!(invoke(&args).0, 0);
        if flag == "--links" {
            assert!(
                fs::read_to_string(&guide)
                    .unwrap()
                    .contains("architecture/a.md")
            );
        } else {
            assert!(index.exists());
        }
        assert_eq!(invoke(&["undo", "--repo", repo]).0, 0);
        assert!(!index.exists());
        assert_eq!(fs::read_to_string(&guide).unwrap(), text);
        fs::remove_dir_all(root).unwrap();
    }
}
