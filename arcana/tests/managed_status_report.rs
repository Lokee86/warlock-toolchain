#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;

use arcana::managed::{Arcana, CONSUMER_VERSION, ConsumerDefinition, state_root};
use arcana_index::AdapterHost;
use serde_json::json;
use support::scan_adapter::FixtureAdapter;

use support::TestDirectory;

#[test]
fn status_reports_sorted_snapshot_languages_selection_and_consumers() {
    let root = TestDirectory::new("status-report");
    let repository = root.path.join("repository");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(&repository).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    fs::write(repository.join("main.py"), "value = 1\n").unwrap();
    fs::write(repository.join("main.go"), "package main\n").unwrap();
    let mut host = AdapterHost::new(&adapters);
    host.register("go", std::sync::Arc::new(FixtureAdapter::new(false)));
    let (configured, _) = Arcana::initialize_with_host(&repository, host).unwrap();
    assert!(!configured.status().unwrap().stale);
    assert!(arcana::managed::status(&repository).unwrap().stale);
    let state = state_root(&repository);

    let consumers = state.join("consumers");
    fs::create_dir_all(&consumers).unwrap();
    for name in ["zeta.json", "alpha.json", "ignore.txt"] {
        fs::write(consumers.join(name), b"{}").unwrap();
    }

    let lexicon = Arcana::open(&repository).unwrap();
    let status = lexicon.status().unwrap();
    assert!(
        status.stale,
        "reopening with the default Go adapter invalidates reuse"
    );
    assert_eq!(status.repository_root, repository);
    assert!(status.current_snapshot_id.is_some());
    assert_eq!(status.detected_languages, vec!["go", "python"]);
    assert!(status.enabled_languages.is_empty());
    assert_eq!(status.registered_consumers, vec!["alpha", "zeta"]);
}

#[test]
fn consumer_definition_preserves_go_timeout_compatibility() {
    let definition = ConsumerDefinition::parse(
        serde_json::to_string(&json!({
            "version": CONSUMER_VERSION,
            "command": "arcana",
            "args": ["status"],
            "timeout": "1h2m3.5s"
        }))
        .unwrap()
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(definition.command, "arcana");
    assert_eq!(definition.args, vec!["status"]);
    assert_eq!(definition.timeout_nanos, 3_723_500_000_000);

    let numeric =
        ConsumerDefinition::parse(br#"{"version":1,"command":"arcana","timeout":1234}"#).unwrap();
    assert_eq!(numeric.timeout_nanos, 1234);

    assert!(
        ConsumerDefinition::parse(br#"{"version":1,"command":"arcana","timeout":"-1s"}"#).is_err()
    );
    assert!(ConsumerDefinition::parse(br#"{"version":1}"#).is_err());
}
