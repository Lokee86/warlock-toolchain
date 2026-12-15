use std::fs;
use std::path::PathBuf;

use archivist_cli::run;

fn invoke<const N: usize>(args: [&str; N]) -> (i32, String, String) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(
        args.into_iter().map(str::to_owned).collect(),
        &mut out,
        &mut err,
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn scribe_cli_end_to_end_sync_check_search_get_mv_undo_and_diagnostics() {
    let dir = std::env::temp_dir().join(format!("scribe-cli-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("docs/guides")).unwrap();
    fs::write(
        dir.join("docs/intro.md"),
        "# Intro\n\nSee [Setup Guide](guides/setup.md#install).\n",
    )
    .unwrap();
    fs::write(
        dir.join("docs/guides/setup.md"),
        "# Setup Guide\n\n## Install\nRun scribe sync to maintain indexes and links.\n",
    )
    .unwrap();
    let repo = dir.to_str().unwrap();

    // 1. sync generates INDEX.md files and indexes search.
    let (code, stdout, stderr) = invoke(["sync", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let synced: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(synced["indexes_updated"], 2);

    // 2. check passes with 0 diagnostics.
    let (code, stdout, stderr) = invoke(["check", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let checked: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(checked["ok"], true);

    // 3. search finds the Install section via BM25.
    let (code, stdout, stderr) =
        invoke(["search", "maintain", "indexes", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let hits: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(hits[0]["path"], "docs/guides/setup.md");
    assert_eq!(hits[0]["heading"], "Setup Guide > Install");

    // 4. get reads bounded lines.
    let (code, stdout, stderr) = invoke([
        "get",
        "docs/guides/setup.md",
        "--repo",
        repo,
        "--from",
        "3",
        "-l",
        "2",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let slice: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(slice["lines"][0], "## Install");

    // 5. mv rewrites inbound link in intro.md; undo restores it.
    let (code, _, stderr) = invoke([
        "mv",
        "docs/guides/setup.md",
        "docs/setup.md",
        "--repo",
        repo,
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        fs::read_to_string(dir.join("docs/intro.md"))
            .unwrap()
            .contains("](setup.md#install)")
    );
    let old = dir.join("docs/guides/setup.md");
    let new = dir.join("docs/setup.md");
    assert!(!old.exists());
    let moved = fs::read_to_string(&new).unwrap();
    assert_ne!(invoke(["undo", "--repo", repo, "--dry-run"]).0, 0);
    assert!(new.is_file());
    fs::write(&old, "external edit").unwrap();
    assert_ne!(invoke(["undo", "--repo", repo]).0, 0);
    assert_eq!(fs::read_to_string(&old).unwrap(), "external edit");
    assert!(new.is_file());
    fs::remove_file(&old).unwrap();
    let (code, _, stderr) = invoke(["undo", "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        fs::read_to_string(dir.join("docs/intro.md"))
            .unwrap()
            .contains("](guides/setup.md#install)")
    );

    assert_eq!(fs::read_to_string(&old).unwrap(), moved);
    assert!(!new.exists());
    // 6. watch --once and status succeed.
    let (code, _, stderr) = invoke(["watch", "--repo", repo, "--once"]);
    assert_eq!(code, 0, "{stderr}");
    let (code, stdout, stderr) = invoke(["status", "--repo", repo, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let status: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(status["docs_root"], "docs");

    // 7. Unknown command with --json emits warlock.diagnostic.v1 envelope + exit 2.
    let (code, _, stderr) = invoke(["bogus", "--json"]);
    assert_eq!(code, 2);
    let diag: serde_json::Value = serde_json::from_str(&stderr).unwrap();
    assert_eq!(diag["schema"], "warlock.diagnostic.v1");
    assert_eq!(diag["tool"], "scribe");
    assert_eq!(diag["code"], "SCRIBE_USAGE_ERROR");
    assert_eq!(diag["exit_code"], 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn version_and_help_succeed() {
    let (code, stdout, _) = invoke(["version"]);
    assert_eq!(code, 0);
    assert!(stdout.starts_with("scribe "));
    let (code, stdout, _) = invoke(["help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("Usage: scribe"));
    let _unused: Option<PathBuf> = None;
}
