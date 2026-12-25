//! Incremental structural lifecycle: additions, renames, and deletions on
//! package-scoped adapters must stay incremental (no full-language rebuild)
//! and produce the same canonical records as a clean full scan.

mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use lexicon::adapters::blood::BloodAdapter;
use lexicon::adapters::python::PythonAdapter;
use lexicon::adapters::rust::RustAdapter;
use lexicon::{
    AdapterContract, AdapterError, AdapterHost, AdapterMode, AdapterRequest, Analysis, FactRecord,
    LanguageAdapter, Lexicon,
};
use support::TestDirectory;
use support::scan_adapter::write;

#[derive(Default)]
struct Requests(Mutex<Vec<AdapterRequest>>);

impl Requests {
    fn take(&self) -> Vec<AdapterRequest> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

struct Observed<A> {
    inner: A,
    requests: Arc<Requests>,
}

impl<A: LanguageAdapter> LanguageAdapter for Observed<A> {
    fn contract(&self) -> AdapterContract {
        self.inner.contract()
    }

    fn implementation_version(&self) -> &'static str {
        self.inner.implementation_version()
    }

    fn implementation_fingerprint(&self) -> String {
        self.inner.implementation_fingerprint()
    }

    fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
        self.requests.0.lock().unwrap().push(request.clone());
        self.inner.analyze(request)
    }
}

fn init_incremental(repo: &Path, adapters: &Path, language: &str) -> (Lexicon, Arc<Requests>) {
    fs::create_dir_all(adapters.join(language)).unwrap();
    let mut host = AdapterHost::new(adapters);
    let requests = Arc::new(Requests::default());
    match language {
        "python" => host.register(
            "python",
            Arc::new(Observed {
                inner: PythonAdapter,
                requests: requests.clone(),
            }),
        ),
        "rust" => host.register(
            "rust",
            Arc::new(Observed {
                inner: RustAdapter,
                requests: requests.clone(),
            }),
        ),
        "blood" => host.register(
            "blood",
            Arc::new(Observed {
                inner: BloodAdapter::new(),
                requests: requests.clone(),
            }),
        ),
        other => panic!("no observed adapter for {other}"),
    }
    let (lex, _) =
        Lexicon::initialize_with_host_and_languages(repo, host, &[language.to_owned()]).unwrap();
    // Initialization is a full analysis; clear it so later requests reflect
    // only incremental scans.
    requests.take();
    (lex.without_registered_consumers(), requests)
}

fn load_records(lex: &Lexicon, language: &str) -> Vec<FactRecord> {
    let (_, manifest) = lex.store().current().unwrap();
    let Some(entry) = manifest.language(language) else {
        return Vec::new();
    };
    let mut records = Vec::new();
    for file in entry.files.as_deref().unwrap_or_default() {
        let loaded = lex.store().load_object(&file.object_id).unwrap();
        records.extend(loaded.records);
    }
    if !entry.shared_object_id.is_empty() {
        let loaded = lex.store().load_object(&entry.shared_object_id).unwrap();
        records.extend(loaded.records);
    }
    records
}

fn canonical_records(lex: &Lexicon, language: &str) -> Vec<String> {
    let mut lines = load_records(lex, language)
        .iter()
        .map(|record| format!("{record:?}"))
        .collect::<Vec<_>>();
    lines.sort();
    lines
}

fn full_scan_records(repo: &Path, adapters: &Path, language: &str) -> Vec<String> {
    // A clean initialize always runs a full-language analysis.
    let _ = fs::remove_dir_all(repo.join(".lexicon"));
    let _ = fs::remove_dir_all(repo.join(".warlock"));
    fs::create_dir_all(adapters.join(language)).unwrap();
    let host = AdapterHost::new(adapters);
    let (lex, _) =
        Lexicon::initialize_with_host_and_languages(repo, host, &[language.to_owned()]).unwrap();
    canonical_records(&lex, language)
}

fn assert_incremental_parity(
    lex: &Lexicon,
    oracle: &Path,
    oracle_adapters: &Path,
    language: &str,
    label: &str,
) {
    let incremental = canonical_records(lex, language);
    let full = full_scan_records(oracle, oracle_adapters, language);
    if incremental != full {
        let inc_set: BTreeSet<&String> = incremental.iter().collect();
        let full_set: BTreeSet<&String> = full.iter().collect();
        let only_inc: Vec<&String> = incremental
            .iter()
            .filter(|r| !full_set.contains(r))
            .collect();
        let only_full: Vec<&String> = full.iter().filter(|r| !inc_set.contains(r)).collect();
        panic!(
            "{language} {label}: incremental snapshot diverges from clean full scan\n\
             only-incremental ({}):\n{}\nonly-full ({}):\n{}",
            only_inc.len(),
            only_inc
                .iter()
                .map(|r| r.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            only_full.len(),
            only_full
                .iter()
                .map(|r| r.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
}

fn paths(value: &[String]) -> BTreeSet<&str> {
    value.iter().map(String::as_str).collect()
}

fn assert_last_requests(requests: &Requests, label: &str, changed: &[&str], removed: &[&str]) {
    let taken = requests.take();
    assert!(!taken.is_empty(), "{label}: expected adapter requests");
    let mut got_changed = BTreeSet::new();
    let mut got_removed = BTreeSet::new();
    for request in &taken {
        assert_eq!(
            request.mode,
            AdapterMode::Incremental,
            "{label}: expected incremental adapter mode, got {:?}",
            request.mode
        );
        got_changed.extend(request.changed_files.iter().map(String::as_str));
        got_removed.extend(request.removed_files.iter().map(String::as_str));
    }
    assert_eq!(
        got_changed,
        paths(&changed.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
        "{label} changed_files"
    );
    assert_eq!(
        got_removed,
        paths(&removed.iter().map(|s| s.to_string()).collect::<Vec<_>>()),
        "{label} removed_files"
    );
}

fn rename_both(inc: &Path, oracle: &Path, from: &str, to: &str) {
    for root in [inc, oracle] {
        fs::rename(root.join(from), root.join(to)).unwrap();
    }
}

fn remove_both(inc: &Path, oracle: &Path, path: &str) {
    for root in [inc, oracle] {
        fs::remove_file(root.join(path)).unwrap();
    }
}

fn write_both(inc: &Path, oracle: &Path, path: &str, content: &str) {
    for root in [inc, oracle] {
        write(root, path, content);
    }
}

#[test]
fn python_add_rename_delete_stay_incremental_and_match_full() {
    let root = TestDirectory::new("structural-python");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "app.py",
            "import pkg.worker\n\ndef main():\n    return pkg.worker.run()\n",
        );
        write(repo, "pkg/__init__.py", "");
        write(repo, "pkg/worker.py", "def run():\n    return 1\n");
        write(repo, "pkg/orphan.py", "def alone():\n    return 0\n");
    }

    let (lex, requests) = init_incremental(&inc, &inc_adapters, "python");
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "python", "init");

    // Add an unreferenced module.
    write_both(
        &inc,
        &oracle,
        "pkg/extra.py",
        "def extra():\n    return 2\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    assert_last_requests(&requests, "python add", &["pkg/extra.py"], &[]);
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "python", "add");

    // Rename that module.
    rename_both(&inc, &oracle, "pkg/extra.py", "pkg/moved.py");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('R')));
    assert_last_requests(
        &requests,
        "python rename",
        &["pkg/moved.py"],
        &["pkg/extra.py"],
    );
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "python", "rename");

    // Delete the unreferenced module: emit scope collapses to nothing, only
    // removed_files remains.
    remove_both(&inc, &oracle, "pkg/orphan.py");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    assert_last_requests(&requests, "python delete", &[], &["pkg/orphan.py"]);
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "python", "delete");

    // Delete a referenced module: app.py imports pkg.worker, so the
    // dependency index must pull app.py into the emit scope and its shared
    // dependency edges must be re-derived exactly like a full scan.
    remove_both(&inc, &oracle, "pkg/worker.py");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    let taken = requests.take();
    assert!(
        !taken.is_empty(),
        "python delete: expected adapter requests"
    );
    for request in &taken {
        assert_eq!(request.mode, AdapterMode::Incremental);
    }
    assert_incremental_parity(
        &lex,
        &oracle,
        &oracle_adapters,
        "python",
        "delete-referenced",
    );
}

#[test]
fn rust_add_rename_delete_stay_incremental_and_match_full() {
    let root = TestDirectory::new("structural-rust");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
        write(
            repo,
            "src/main.rs",
            "mod worker;\n\nfn main() {\n    worker::run();\n}\n",
        );
        write(repo, "src/worker.rs", "pub fn run() -> i32 {\n    1\n}\n");
        write(repo, "src/orphan.rs", "pub fn alone() -> i32 {\n    0\n}\n");
    }

    let (lex, requests) = init_incremental(&inc, &inc_adapters, "rust");
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "rust", "init");

    write_both(
        &inc,
        &oracle,
        "src/extra.rs",
        "pub fn extra() -> i32 {\n    2\n}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    assert_last_requests(&requests, "rust add", &["src/extra.rs"], &[]);
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "rust", "add");

    rename_both(&inc, &oracle, "src/extra.rs", "src/moved.rs");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('R')));
    assert_last_requests(
        &requests,
        "rust rename",
        &["src/moved.rs"],
        &["src/extra.rs"],
    );
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "rust", "rename");

    remove_both(&inc, &oracle, "src/orphan.rs");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    assert_last_requests(&requests, "rust delete", &[], &["src/orphan.rs"]);
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "rust", "delete");

    // Delete a module declared by main.rs: the dependency index must pull
    // main.rs into the emit scope so the stale `mod worker;` is re-derived.
    remove_both(&inc, &oracle, "src/worker.rs");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    let taken = requests.take();
    assert!(!taken.is_empty(), "rust delete: expected adapter requests");
    for request in &taken {
        assert_eq!(request.mode, AdapterMode::Incremental);
    }
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "rust", "delete-referenced");
}

#[test]
fn blood_add_rename_delete_stay_incremental_and_match_full() {
    let root = TestDirectory::new("structural-blood");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "workspace.blood",
            "Workspace {\n    members: [\"pkg\"],\n}\n",
        );
        write(
            repo,
            "pkg/package.blood",
            "Package {\n    name: \"pkg\",\n    entry: \"main.blood\",\n}\n",
        );
        write(
            repo,
            "pkg/main.blood",
            "namespace demo.main;\nfn main() {}\n",
        );
        write(
            repo,
            "pkg/worker.blood",
            "namespace demo.worker;\nfn work() {}\n",
        );
        write(
            repo,
            "pkg/orphan.blood",
            "namespace demo.orphan;\nfn alone() {}\n",
        );
    }

    let (lex, requests) = init_incremental(&inc, &inc_adapters, "blood");
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "blood", "init");

    write_both(
        &inc,
        &oracle,
        "pkg/extra.blood",
        "namespace demo.extra;\nfn extra() {}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    assert_last_requests(&requests, "blood add", &["pkg/extra.blood"], &[]);
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "blood", "add");

    rename_both(&inc, &oracle, "pkg/extra.blood", "pkg/moved.blood");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('R')));
    assert_last_requests(
        &requests,
        "blood rename",
        &["pkg/moved.blood"],
        &["pkg/extra.blood"],
    );
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "blood", "rename");

    remove_both(&inc, &oracle, "pkg/orphan.blood");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    assert_last_requests(&requests, "blood delete", &[], &["pkg/orphan.blood"]);
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "blood", "delete");
}
