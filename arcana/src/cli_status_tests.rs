use super::cli::{self, Command, StatusCommand};
use super::cli_status::run_status;
use serde_json::Value;

#[test]
fn status_does_not_create_state_or_consume_a_legacy_pointer() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let base = dir.path().join("state");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&base).unwrap();
    std::fs::write(base.join("CURRENT"), "old").unwrap();
    let mut command = StatusCommand {
        repo,
        state: base.join("v2"),
        json: false,
    };
    let text = run_status(&command).unwrap();
    assert!(text.contains("initialized=false"));
    assert!(text.contains("arcana init"));
    command.json = true;
    let report: Value = serde_json::from_str(&run_status(&command).unwrap()).unwrap();
    assert_eq!(report["schema"], "arcana.status.v2");
    assert_eq!(report["initialized"], false);
    assert_eq!(report["snapshot_id"], Value::Null);
    assert_eq!(report["generation"], Value::Null);
    assert!(!command.state.exists());
}

#[test]
fn status_accepts_external_state_either_side_of_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("checkout");
    let base = dir.path().join("external");
    std::fs::create_dir(&repo).unwrap();
    let repo = repo.to_str().unwrap();
    let base = base.to_str().unwrap();
    for args in [
        ["--state", base, "status", "--repo", repo, "--json"],
        ["status", "--repo", repo, "--state", base, "--json"],
    ] {
        let Command::Status(command) = cli::parse(args.map(str::to_owned)).unwrap() else {
            panic!("status expected")
        };
        assert_eq!(command.state, std::path::Path::new(base).join("v2"));
        assert!(command.json);
    }
    assert!(cli::parse(["status", "--bogus"].map(str::to_owned)).is_err());
    assert!(cli::parse(["status", "--repo", repo, "--state", repo].map(str::to_owned)).is_err());
}

#[test]
fn global_state_keeps_nested_command_and_arguments_intact() {
    for args in [
        ["--state", "store", "consumer", "add", "--arg", "--state"],
        ["consumer", "--state", "store", "add", "--arg", "--state"],
        ["consumer", "add", "--state", "store", "--arg", "--state"],
    ] {
        let Command::Repository(actual) = cli::parse(args.map(str::to_owned)).unwrap() else {
            panic!("repository command")
        };
        assert_eq!(
            actual,
            ["consumer", "add", "--state", "store", "--arg", "--state"]
        );
    }
    let Command::Repository(actual) =
        cli::parse(["--state=store", "languages", "set", "rust"].map(str::to_owned)).unwrap()
    else {
        panic!("repository command")
    };
    assert_eq!(actual, ["languages", "set", "--state=store", "rust"]);
}
