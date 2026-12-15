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
