use std::process::Command;

fn warlock_ui() -> Command {
    Command::new(env!("CARGO_BIN_EXE_warlock-ui"))
}

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let output = warlock_ui().args(args).output().expect("spawn warlock-ui");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn version_variants_print_version() {
    for args in [["--version"], ["-V"]] {
        let (code, stdout, stderr) = run(&args);
        assert_eq!(code, Some(0), "{args:?}: {stderr}");
        let version = option_env!("WARLOCK_UI_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        assert_eq!(
            stdout.trim(),
            format!("warlock-ui {version}"),
            "{args:?}: {stdout}"
        );
    }
}

#[test]
fn help_variants_print_usage() {
    for args in [["--help"], ["-h"], ["help"]] {
        let (code, stdout, stderr) = run(&args);
        assert_eq!(code, Some(0), "{args:?}: {stderr}");
        assert!(stdout.contains("--repo"), "{args:?}: {stdout}");
        assert!(stdout.contains("--bundle"), "{args:?}: {stdout}");
        assert!(stdout.contains("--verbose"), "{args:?}: {stdout}");
        assert!(stdout.contains("--quiet"), "{args:?}: {stdout}");
        assert!(stdout.contains("warlock-ui --repo ."), "{args:?}: {stdout}");
        assert!(stdout.contains("Sync repository"), "{args:?}: {stdout}");
    }
}

#[test]
fn verbosity_does_not_hide_usage_errors_or_change_version_stdout() {
    for level in ["-v", "--verbose", "-vv", "--quiet"] {
        let (code, stdout, stderr) = run(&[level, "--version"]);
        assert_eq!(code, Some(0), "{level}: {stderr}");
        assert_eq!(stdout, run(&["--version"]).1);
        let (code, _, stderr) = run(&[level, "--repo"]);
        assert_eq!(code, Some(2), "{level}: {stderr}");
        assert!(stderr.contains("missing value"), "{level}: {stderr}");
    }
}

#[test]
fn unknown_flag_exits_two_with_error() {
    let (code, _stdout, stderr) = run(&["--bogus"]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("warlock-ui:"), "stderr: {stderr}");
    assert!(stderr.contains("--bogus"), "stderr: {stderr}");
}

#[test]
fn missing_option_values_exit_two() {
    for args in [["--repo"], ["--bundle"]] {
        let (code, _stdout, stderr) = run(&args);
        assert_eq!(code, Some(2), "{args:?}");
        assert!(stderr.contains("warlock-ui:"), "{args:?}: {stderr}");
        assert!(stderr.contains("missing value"), "{args:?}: {stderr}");
    }
}
