//! CLI coverage for the setup/authoring surface (`init`, `config`, `schema`,
//! `new`), drift guards, subsystem selectors, managed codemaps, and review
//! decisions.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use archivist_cli::run;

fn temp_repo(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scribe-setup-{label}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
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

fn write_config(root: &Path, extra: &str) {
    fs::write(
        root.join("archivist.toml"),
        format!("docs_root = \"docs\"\n{extra}"),
    )
    .unwrap();
}

#[test]
fn init_config_schema_and_new_cover_setup_flow() {
    let root = temp_repo("setup");
    let repo = root.to_str().unwrap();

    let (code, out, err) = invoke(&["init", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{err}");
    assert!(root.join("archivist.toml").is_file());
    assert!(root.join("docs").is_dir());
    assert!(root.join(".warlock/archivist").is_dir());
    let gitignore = fs::read_to_string(root.join(".gitignore")).unwrap();
    assert!(gitignore.contains(".warlock"), "{gitignore}");
    assert!(out.contains("config_path"));

    // Existing config is refused unless --force.
    let (code, _, _) = invoke(&["init", "--repo", repo]);
    assert_eq!(code, 3);
    let (code, _, err) = invoke(&["init", "--repo", repo, "--force"]);
    assert_eq!(code, 0, "{err}");

    // --docs-root traversal is rejected.
    let (code, _, _) = invoke(&[
        "init",
        "--repo",
        repo,
        "--docs-root",
        "../outside",
        "--force",
    ]);
    assert_eq!(code, 2);

    let (code, out, err) = invoke(&["config", "paths", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{err}");
    let paths: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(paths["docs_root"].as_str().unwrap().ends_with("docs"));
    assert!(paths["state_root"].is_string());
    assert!(paths["config_path"].is_string());

    let (code, out, err) = invoke(&["config", "show", "--repo", repo]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("docs_root = \"docs\""));

    // schema init writes the five starter schemas and preserves existing files.
    let (code, _, err) = invoke(&["schema", "init", "--repo", repo]);
    assert_eq!(code, 0, "{err}");
    let schema_dir = root.join(".warlock/archivist/schemas");
    for name in ["general", "architecture", "reference", "guide", "decision"] {
        assert!(schema_dir.join(format!("{name}.toml")).is_file(), "{name}");
    }
    fs::write(schema_dir.join("general.toml"), "custom = true\n").unwrap();
    let (code, out, _) = invoke(&["schema", "init", "--repo", repo, "--json"]);
    assert_eq!(code, 0);
    assert!(out.contains("\"skipped\""));
    assert_eq!(
        fs::read_to_string(schema_dir.join("general.toml")).unwrap(),
        "custom = true\n"
    );

    // scribe new renders frontmatter + starter sections under docs_root.
    let (code, _, err) = invoke(&["new", "--repo", repo, "guide", "guides/howto.md"]);
    assert_eq!(code, 0, "{err}");
    let created = root.join("docs/guides/howto.md");
    assert!(created.is_file());
    let text = fs::read_to_string(&created).unwrap();
    assert!(text.contains("document_type: guide"), "{text}");
    assert!(text.contains("# Howto"), "{text}");
    assert!(text.contains("## Steps"), "{text}");

    // traversal outside docs_root is rejected; overwrite requires --force.
    let (code, _, _) = invoke(&["new", "--repo", repo, "guide", "../outside.md"]);
    assert_eq!(code, 2);
    assert!(!root.join("docs/outside.md").exists());
    let (code, _, _) = invoke(&["new", "--repo", repo, "guide", "guides/howto.md"]);
    assert_eq!(code, 3);
    let (code, _, err) = invoke(&["new", "--repo", repo, "guide", "guides/howto.md", "--force"]);
    assert_eq!(code, 0, "{err}");

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn codemap_path_check_and_workspace_coverage_gate_boundaries() {
    let root = temp_repo("coverage");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("crates/mapped")).unwrap();
    fs::create_dir_all(root.join("crates/unmapped")).unwrap();
    fs::write(root.join("src/real.rs"), "fn real() {}\n").unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/mapped\", \"crates/unmapped\"]\n",
    )
    .unwrap();
    write_config(&root, "[coverage]\nenabled = true\n");
    fs::write(
        root.join("docs/arch.md"),
        "# Arch\n\n## Code map\n\n- `src/real.rs`\n- `src/dead.rs`\n- `crates/mapped/`\n\n## Historical notes\n\n### Code map\n\n- `src/ancient.rs`\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/history.md"),
        "# Historical Grimoire notes\n\n## Code map\n\n- `internal/old/`\n",
    )
    .unwrap();
    let repo = root.to_str().unwrap();

    let (code, out, _) = invoke(&["check", "--repo", repo, "--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("CODEMAP_MISSING_PATH"), "{out}");
    assert!(out.contains("src/dead.rs"), "{out}");
    // Historical docs and ## Historical sections are skipped entirely.
    assert!(!out.contains("ancient"), "{out}");
    assert!(!out.contains("internal/old"), "{out}");
    // The unmapped workspace member is gated.
    assert!(out.contains("COV_UNMAPPED_BOUNDARY"), "{out}");
    assert!(out.contains("crates/unmapped"), "{out}");
    assert!(!out.contains("crates/mapped` has no"), "{out}");

    // Mapping the member + fixing the dead path clears both diagnostics.
    fs::write(root.join("src/dead.rs"), "fn dead() {}\n").unwrap();
    fs::write(
        root.join("docs/arch.md"),
        "# Arch\n\n## Code map\n\n- `src/real.rs`\n- `src/dead.rs`\n- `crates/mapped/`\n- `crates/unmapped/`\n",
    )
    .unwrap();
    let (code, out, _) = invoke(&["check", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{out}");

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn workspace_coverage_glob_respects_cargo_exclude() {
    let root = temp_repo("coverage-exclude");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("crates/keep")).unwrap();
    fs::create_dir_all(root.join("crates/skip")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/skip\"]\n",
    )
    .unwrap();
    write_config(&root, "[coverage]\nenabled = true\n");
    fs::write(root.join("docs/INDEX.md"), "# Index\n\n- [Arch](arch.md)\n").unwrap();
    fs::write(
        root.join("docs/arch.md"),
        "# Arch\n\n## Code map\n\n- `crates/keep/`\n",
    )
    .unwrap();
    let repo = root.to_str().unwrap();

    let (code, out, err) = invoke(&["check", "--repo", repo, "--coverage", "--json"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(!out.contains("COV_UNMAPPED_BOUNDARY"), "{out}");

    // Without the Cargo exclusion the glob child is still gated.
    fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\n",
    )
    .unwrap();
    let (code, out, _) = invoke(&["check", "--repo", repo, "--coverage", "--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("COV_UNMAPPED_BOUNDARY"), "{out}");
    assert!(out.contains("crates/skip"), "{out}");

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn drift_retired_pattern_and_changed_from_staleness() {
    let root = temp_repo("drift");
    fs::create_dir_all(root.join("docs/decisions")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/engine.rs"), "fn run_scan() {}\n").unwrap();
    write_config(
        &root,
        "[drift]\nretired_patterns = [\"grimoire retired runtime\"]\nignore_paths = [\"docs/exempt/**\"]\n",
    );
    fs::create_dir_all(root.join("docs/exempt")).unwrap();
    fs::write(
        root.join("docs/active.md"),
        "# Active\n\n## Code map\n\n- `src/engine.rs`\n\nThis mentions grimoire retired runtime in prose.\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/decisions/0001.md"),
        "# ADR 1\n\nHistorical: grimoire retired runtime was replaced.\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/exempt/legacy.md"),
        "# Legacy\n\ngrimoire retired runtime reference is exempt.\n",
    )
    .unwrap();
    let repo = root.to_str().unwrap();

    let (code, out, _) = invoke(&["check", "--repo", repo, "--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("DRIFT_RETIRED_PATTERN"), "{out}");
    assert!(out.contains("active.md"), "{out}");
    // Exactly one drift finding: decisions and ignore_paths docs are skipped.
    assert_eq!(out.matches("DRIFT_RETIRED_PATTERN").count(), 1, "{out}");

    // --changed-from: code change under a covered path warns when the owning
    // doc is untouched; touching the doc clears it.
    if Command::new("git").arg("--version").output().is_err() {
        fs::remove_dir_all(root).unwrap();
        return;
    }
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    fs::write(
        root.join("docs/active.md"),
        "# Active\n\n## Code map\n\n- `src/engine.rs`\n",
    )
    .unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-qm", "seed"]);
    fs::write(
        root.join("src/engine.rs"),
        "fn run_scan() { println!(\"x\"); }\n",
    )
    .unwrap();
    let (code, out, err) = invoke(&["check", "--repo", repo, "--changed-from", "HEAD", "--json"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("DRIFT_STALE_DOC"), "{out}");
    fs::write(
        root.join("docs/active.md"),
        "# Active\n\n## Code map\n\n- `src/engine.rs`\n\nUpdated notes.\n",
    )
    .unwrap();
    let (code, out, _) = invoke(&["check", "--repo", repo, "--changed-from", "HEAD", "--json"]);
    assert_eq!(code, 0);
    assert!(!out.contains("DRIFT_STALE_DOC"), "{out}");

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn check_and_sync_selectors_scope_subsystems() {
    let root = temp_repo("selectors");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("schemas")).unwrap();
    fs::write(
        root.join("schemas/contract.toml"),
        "required_headings = [\"Required\"]\n",
    )
    .unwrap();
    fs::write(
        root.join("archivist.toml"),
        "docs_root = \"docs\"\n\n[format]\nenabled = true\nschema_dir = \"schemas\"\ndefault_schema = \"contract\"\n\n[reverse_index]\nroots = [\"indexes\"]\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/broken.md"),
        "# Broken\n\n[missing](gone.md)\n",
    )
    .unwrap();
    let repo = root.to_str().unwrap();

    // --links reports link diagnostics only (no DOC_* section errors).
    let (code, out, _) = invoke(&["check", "--repo", repo, "--links", "--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("LINK_BROKEN_TARGET"), "{out}");
    assert!(!out.contains("DOC_MISSING_SECTION"), "{out}");

    // --format reports the schema violation only (no link diagnostics).
    let (code, out, _) = invoke(&["check", "--repo", repo, "--format", "--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("DOC_MISSING_SECTION"), "{out}");
    assert!(!out.contains("LINK_"), "{out}");

    // --reverse warns about the missing reverse-index file without writing.
    let (code, out, _) = invoke(&["check", "--repo", repo, "--reverse", "--json"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("REVERSE_INDEX_STALE"), "{out}");
    assert!(!root.join("indexes/reverse-index.md").exists());

    // sync --reverse renders the configured root file.
    let (code, out, err) = invoke(&["sync", "--repo", repo, "--reverse"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("1 reverse-index file(s)"), "{out}");
    assert!(root.join("indexes/reverse-index.md").is_file());

    // After rendering, check --reverse is clean.
    let (code, out, _) = invoke(&["check", "--repo", repo, "--reverse", "--json"]);
    assert_eq!(code, 0);
    assert!(!out.contains("REVERSE_INDEX_STALE"), "{out}");

    // --indexes reports the stale generated INDEX.md set as warnings.
    let (code, out, _) = invoke(&["check", "--repo", repo, "--indexes", "--json"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("INDEX_STALE"), "{out}");

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn reverse_index_recovery_and_undo_only_accept_configured_outputs() {
    use archivist_core::filetxn::sha256_hex;

    let root = temp_repo("reverse-undo");
    let repo = root.to_str().unwrap();
    fs::create_dir_all(root.join("docs")).unwrap();
    write_config(&root, "[reverse_index]\nroots = [\"indexes\"]\n");
    let index = root.join("indexes/reverse-index.md");
    let sibling = root.join("indexes/other.md");
    let (code, _, err) = invoke(&["sync", "--repo", repo, "--reverse"]);
    assert_eq!(code, 0, "{err}");

    // Interrupted undo deleted the index before publishing the shortened ledger.
    let state = archivist_core::state_root(&root);
    let log = state.join("txn/pending.json");
    let ledger = fs::read_to_string(state.join("review/ledger.json")).unwrap();
    let text = fs::read_to_string(&index).unwrap();
    fs::remove_file(&index).unwrap();
    let pending = |path: &Path| {
        serde_json::json!({
            "entries": [{"path":path, "before_text":text, "expected_after_sha256":null}],
            "ledger": {"before_sha256":sha256_hex(&ledger), "after_sha256":sha256_hex("next")}
        })
    };
    let undo = ["undo", "--repo", repo];
    fs::write(&log, pending(&sibling).to_string()).unwrap();
    assert_ne!(invoke(&undo).0, 0);
    assert!(!sibling.exists());
    assert!(log.exists());

    fs::write(&log, pending(&index).to_string()).unwrap();
    let (code, out, err) = invoke(&undo);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("undid"), "{out}");
    assert!(!index.exists());
    assert!(!log.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn codemap_inspect_check_and_fix_rewrite_managed_blocks() {
    let root = temp_repo("codemap");
    fs::create_dir_all(root.join("docs")).unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/real.rs"), "fn real() {}\n").unwrap();
    write_config(&root, "");
    fs::write(
        root.join("docs/map.md"),
        "# Map\n\n## Code map\n\n<!-- archivist:codemap:start -->\n- `src/real.rs`\n- `src/ghost.rs`\n<!-- archivist:codemap:end -->\n",
    )
    .unwrap();
    let repo = root.to_str().unwrap();

    let (code, out, err) = invoke(&["codemap", "inspect", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("src/ghost.rs"), "{out}");

    let (code, out, _) = invoke(&["codemap", "check", "--repo", repo, "--json"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("CODEMAP_MISSING_PATH"), "{out}");

    // --dry-run reports the plan without touching the file.
    let before = fs::read_to_string(root.join("docs/map.md")).unwrap();
    let (code, out, err) = invoke(&["codemap", "fix", "--repo", repo, "--dry-run", "--json"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("\"stale_targets\": 1"), "{out}");
    assert_eq!(
        fs::read_to_string(root.join("docs/map.md")).unwrap(),
        before
    );

    // fix rewrites the managed block, dropping the dead target.
    let (code, out, err) = invoke(&["codemap", "fix", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("\"updated\": 1"), "{out}");
    let after = fs::read_to_string(root.join("docs/map.md")).unwrap();
    assert!(!after.contains("src/ghost.rs"), "{after}");
    let (code, out, _) = invoke(&["codemap", "check", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{out}");

    // The rewrite is undoable via the review ledger.
    let (code, _, err) = invoke(&["undo", "--repo", repo]);
    assert_eq!(code, 0, "{err}");
    let restored = fs::read_to_string(root.join("docs/map.md")).unwrap();
    assert!(restored.contains("src/ghost.rs"), "{restored}");

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn review_decline_select_reconsider_and_undo() {
    let root = temp_repo("review");
    fs::create_dir_all(root.join("docs")).unwrap();
    write_config(&root, "");
    fs::write(
        root.join("docs/a.md"),
        "# A\n\nSee [b](missing-target.md).\n",
    )
    .unwrap();
    fs::write(root.join("docs/b.md"), "# B\n").unwrap();
    let repo = root.to_str().unwrap();

    let (code, _out, err) = invoke(&[
        "review",
        "decline",
        "--repo",
        repo,
        "--source",
        "docs/a.md",
        "--link",
        "missing-target.md",
        "--reason",
        "intentional",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(
        root.join(".warlock/archivist/review/declined.json")
            .is_file()
    );

    let (code, out, _) = invoke(&["review", "declined", "--repo", repo]);
    assert_eq!(code, 0);
    assert!(out.contains("missing-target.md"), "{out}");

    let (code, out, _) = invoke(&[
        "review",
        "reconsider",
        "--repo",
        repo,
        "--source",
        "docs/a.md",
        "--link",
        "missing-target.md",
        "--json",
    ]);
    assert_eq!(code, 0);
    assert!(out.contains("\"removed\": 1"), "{out}");

    // select rewrites the single matching link and is undoable.
    let (code, out, err) = invoke(&[
        "review",
        "select",
        "--repo",
        repo,
        "--source",
        "docs/a.md",
        "--link",
        "missing-target.md",
        "--target",
        "b.md",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("selected"), "{out}");
    let text = fs::read_to_string(root.join("docs/a.md")).unwrap();
    assert!(text.contains("[b](b.md)"), "{text}");

    let (code, _, err) = invoke(&["undo", "--repo", repo]);
    assert_eq!(code, 0, "{err}");
    let text = fs::read_to_string(root.join("docs/a.md")).unwrap();
    assert!(text.contains("[b](missing-target.md)"), "{text}");

    fs::remove_dir_all(root).unwrap();
}
