use std::fs;
use std::path::PathBuf;

use archivist_cli::run;

fn scribe(args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_scribe"))
        .env_remove("WARLOCK_DIAGNOSTIC_FORMAT")
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn nested_help_matches_command_help_without_running_it() {
    for (group, command) in [
        ("config", "paths"),
        ("schema", "init"),
        ("codemap", "fix"),
        ("review", "select"),
        ("demon", "stop"),
    ] {
        let long = scribe(&[group, command, "--help", "--repo", "missing-help-fixture"]);
        assert!(long.status.success());
        assert!(long.stderr.is_empty());
        assert_eq!(
            long.stdout,
            scribe(&[group, command, "-h", "--repo", "missing-help-fixture"]).stdout
        );
        assert_eq!(long.stdout, scribe(&["help", group, command]).stdout);
        let text = String::from_utf8(long.stdout).unwrap();
        assert!(text.contains(&format!("Usage: scribe {group} {command}")));
        assert!(text.contains("--verbose"));
    }
}

#[test]
fn verbosity_preserves_machine_results_and_errors() {
    let dir = std::env::temp_dir().join(format!("scribe-output-{}", std::process::id()));
    fs::create_dir_all(dir.join("docs")).unwrap();
    let repo = dir.to_str().unwrap();
    let verbose = scribe(&["check", "--repo", repo, "--no-write-cache", "--json", "-vv"]);
    let quiet = scribe(&[
        "--quiet",
        "check",
        "--repo",
        repo,
        "--no-write-cache",
        "--json",
    ]);
    assert!(verbose.status.success() && quiet.status.success());
    assert_eq!(verbose.stdout, quiet.stdout);
    assert!(
        String::from_utf8(verbose.stderr)
            .unwrap()
            .contains("write-cache=false")
    );
    assert!(quiet.stderr.is_empty());
    assert!(!dir.join(".warlock").exists());
    fs::remove_dir_all(dir).unwrap();
    for level in ["--quiet", "-vv"] {
        let error = scribe(&["check", level, "--json", "--bogus"]);
        assert_eq!(error.status.code(), Some(2));
        assert!(serde_json::from_slice::<serde_json::Value>(&error.stderr).is_ok());
    }
}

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
fn quiet_codemap_check_suppresses_ok_but_keeps_findings() {
    let dir = std::env::temp_dir().join(format!("scribe-codemap-quiet-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("docs")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/real.rs"), "fn real() {}\n").unwrap();
    fs::write(dir.join("archivist.toml"), "docs_root = \"docs\"\n").unwrap();
    fs::write(
        dir.join("docs/map.md"),
        "# Map\n\n## Code map\n\n<!-- archivist:codemap:start -->\n- `src/real.rs`\n<!-- archivist:codemap:end -->\n",
    )
    .unwrap();
    let repo = dir.to_str().unwrap();

    let ok = scribe(&["codemap", "check", "--repo", repo]);
    assert!(ok.status.success());
    assert!(
        String::from_utf8(ok.stdout)
            .unwrap()
            .contains("codemap check: ok")
    );

    let quiet = scribe(&["--quiet", "codemap", "check", "--repo", repo]);
    assert!(quiet.status.success());
    assert!(quiet.stdout.is_empty());

    // Findings survive quiet mode.
    fs::write(
        dir.join("docs/map.md"),
        "# Map\n\n## Code map\n\n<!-- archivist:codemap:start -->\n- `src/ghost.rs`\n<!-- archivist:codemap:end -->\n",
    )
    .unwrap();
    let stale = scribe(&["--quiet", "codemap", "check", "--repo", repo]);
    assert_eq!(stale.status.code(), Some(1));
    assert!(
        String::from_utf8(stale.stdout)
            .unwrap()
            .contains("CODEMAP_MISSING_PATH")
    );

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
