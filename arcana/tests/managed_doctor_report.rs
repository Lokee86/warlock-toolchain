#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;

use arcana::managed::{Arcana, Store, doctor};
use arcana_index::AdapterHost;
use serde_json::json;
use support::scan_adapter::FixtureAdapter;

use support::TestDirectory;

#[test]
fn doctor_reports_passing_repository_checks_without_running_consumers() {
    let fixture = DoctorFixture::new("doctor-pass", &["go"]);
    fixture.create_go_runtime_helper();
    fixture.write_consumer(
        "example.json",
        json!({
            "version": 1,
            "command": std::env::current_exe().unwrap().to_string_lossy()
        }),
    );

    let report = doctor(&fixture.repository).unwrap();
    assert!(
        report.is_healthy(),
        "{:?}",
        report.failures().collect::<Vec<_>>()
    );
    for label in [
        "configuration loading",
        "source state index",
        "CURRENT snapshot and referenced objects",
        "configured adapter root",
        "runtime helper: go",
        "consumer definition: example.json",
        "consumer command: example.json",
    ] {
        assert!(passed(&report, label), "missing PASS {label}");
    }
}

#[test]
fn doctor_maps_generic_libraries_and_skips_interstack() {
    let fixture = DoctorFixture::new(
        "doctor-synthetic",
        &["generic-sh", "generic-sql", "interstack", "go"],
    );
    fixture.create_adapter_directory("generic");
    fixture.create_go_runtime_helper();

    let report = doctor(&fixture.repository).unwrap();
    assert!(passed(&report, "built-in adapter: generic"));
    assert!(passed(&report, "runtime helper: go"));
    assert!(!has_label(&report, "adapter directory: generic-sh"));
    assert!(!has_label(&report, "adapter directory: interstack"));
}

#[test]
fn doctor_reports_missing_native_go_helper() {
    let fixture = DoctorFixture::new("doctor-go-helper-missing", &["go"]);

    let report = doctor(&fixture.repository).unwrap();
    assert!(failed(&report, "runtime helper: go"));
    let error = report
        .checks
        .iter()
        .find(|check| check.label == "runtime helper: go")
        .and_then(|check| check.error.as_deref())
        .unwrap();
    assert!(
        error.contains("semantic frontend executable not found"),
        "{error}"
    );
    assert!(error.contains("install the packaged frontend"), "{error}");
    assert!(error.contains("LEXICON_GO_SEMANTIC_HELPER"), "{error}");
}

#[test]
fn doctor_reports_missing_typescript_runtime_entrypoint() {
    let fixture = DoctorFixture::new("doctor-typescript-helper-missing", &["typescript"]);

    let report = doctor(&fixture.repository).unwrap();
    assert!(failed(&report, "runtime helper: typescript"));
    let error = report
        .checks
        .iter()
        .find(|check| check.label == "runtime helper: typescript")
        .and_then(|check| check.error.as_deref())
        .unwrap();
    assert!(
        error.contains("TypeScript adapter entrypoint not found"),
        "{error}"
    );
    assert!(error.contains("LEXICON_TYPESCRIPT_ADAPTER"), "{error}");
}

#[test]
fn doctor_reports_missing_csharp_runtime_executable() {
    let fixture = DoctorFixture::new("doctor-csharp-helper-missing", &["csharp"]);

    let report = doctor(&fixture.repository).unwrap();
    assert!(failed(&report, "runtime helper: csharp"));
    let error = report
        .checks
        .iter()
        .find(|check| check.label == "runtime helper: csharp")
        .and_then(|check| check.error.as_deref())
        .unwrap();
    assert!(error.contains("C# adapter executable not found"), "{error}");
    assert!(error.contains("LEXICON_CSHARP_ADAPTER"), "{error}");
}

#[test]
fn doctor_accepts_native_adapters_without_an_adapter_directory() {
    let fixture = DoctorFixture::new("doctor-native-adapters", &["java", "kotlin"]);
    fs::remove_dir(&fixture.adapters).unwrap();

    let report = doctor(&fixture.repository).unwrap();
    for language in ["java", "kotlin"] {
        assert!(report.is_healthy());
        assert!(passed(&report, &format!("built-in adapter: {language}")));
        assert!(!has_label(
            &report,
            &format!("runtime executable: {language}")
        ));
    }
}

#[test]
fn doctor_aggregates_snapshot_adapter_and_consumer_failures() {
    let fixture = DoctorFixture::new("doctor-failures", &["java"]);
    fixture.create_adapter_directory("java");
    let (_, manifest) = fixture.store.current().unwrap();
    let object = manifest.language("java").unwrap().files.as_ref().unwrap()[0]
        .object_id
        .clone();
    fs::write(fixture.store.object_path(&object), b"corrupt\n").unwrap();

    fixture.write_consumer("bad.json", json!({"version": 1}));
    fixture.write_consumer(
        "missing.json",
        json!({"version": 1, "command": "definitely-missing-lexicon-consumer"}),
    );

    let report = doctor(&fixture.repository).unwrap();
    assert!(!report.is_healthy());
    for label in [
        "CURRENT snapshot and referenced objects",
        "consumer definition: bad.json",
        "consumer command: bad.json",
        "consumer command: missing.json",
    ] {
        assert!(
            failed(&report, label),
            "missing FAIL {label}: {:?}",
            report.checks
        );
    }
    assert!(passed(&report, "built-in adapter: java"));
    assert!(passed(&report, "consumer definition: missing.json"));
}

struct DoctorFixture {
    _root: TestDirectory,
    repository: std::path::PathBuf,
    adapters: std::path::PathBuf,
    store: Store,
}

impl DoctorFixture {
    fn new(name: &str, languages: &[&str]) -> Self {
        let root = TestDirectory::new(name);
        let repository = root.path.join("repository");
        let adapters = root.path.join("adapters");
        fs::create_dir_all(&repository).unwrap();
        fs::create_dir_all(&adapters).unwrap();
        let mut host = AdapterHost::new(&adapters);
        for language in languages {
            let file = match *language {
                "go" => "main.go",
                "generic-sh" => "script.sh",
                "generic-sql" => "query.sql",
                "java" => "Example.java",
                "kotlin" => "Example.kt",
                "csharp" => "Example.cs",
                "typescript" => "app.ts",
                "interstack" => continue,
                other => panic!("missing doctor fixture for {other}"),
            };
            fs::write(repository.join(file), "").unwrap();
            if !language.starts_with("generic-") {
                host.register(*language, std::sync::Arc::new(FixtureAdapter::new(false)));
            }
        }
        let (handle, _) = Arcana::initialize_with_host(&repository, host).unwrap();
        let store = handle.store().clone();
        Self {
            _root: root,
            repository,
            adapters,
            store,
        }
    }

    fn create_adapter_directory(&self, language: &str) {
        fs::create_dir_all(self.adapters.join(language)).unwrap();
    }

    fn create_go_runtime_helper(&self) {
        let name = if cfg!(windows) {
            "lexicon-go-semantic.exe"
        } else {
            "lexicon-go-semantic"
        };
        let path = self.adapters.join("go-semantic").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"helper").unwrap();
    }

    fn write_consumer(&self, name: &str, value: serde_json::Value) {
        let directory = self.store.root().join("consumers");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join(name), serde_json::to_vec(&value).unwrap()).unwrap();
    }
}

fn passed(report: &arcana::managed::DoctorReport, label: &str) -> bool {
    report
        .checks
        .iter()
        .any(|check| check.label == label && check.passed())
}

fn failed(report: &arcana::managed::DoctorReport, label: &str) -> bool {
    report
        .checks
        .iter()
        .any(|check| check.label == label && !check.passed())
}

fn has_label(report: &arcana::managed::DoctorReport, label: &str) -> bool {
    report.checks.iter().any(|check| check.label == label)
}
