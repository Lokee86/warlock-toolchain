//! Incremental structural lifecycle: additions, renames, and deletions on
//! package-scoped adapters must stay incremental (no full-language rebuild)
//! and produce the same canonical records as a clean full scan.

#[path = "../index/tests/support/mod.rs"]
mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use arcana::managed::Arcana;
use arcana_index::adapters::blood::BloodAdapter;
use arcana_index::adapters::go::GoAdapter;
use arcana_index::adapters::python::PythonAdapter;
use arcana_index::adapters::rust::RustAdapter;
use arcana_index::adapters::typescript::TypeScriptAdapter;
use arcana_index::{
    AdapterContract, AdapterError, AdapterHost, AdapterMode, AdapterRequest, Analysis, FactRecord,
    FindFilter, LanguageAdapter, SnapshotLookup,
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

/// Repository adapter root containing the built TypeScript entrypoint
/// (`npm ci && npm run build` under `lexicon/adapters/typescript`). `None`
/// when the packaged adapter has not been built on this host.
fn typescript_adapter_root() -> Option<PathBuf> {
    if let Some(explicit) =
        std::env::var_os("LEXICON_TYPESCRIPT_ADAPTER").filter(|path| !path.is_empty())
    {
        let entrypoint = PathBuf::from(explicit);
        assert!(
            entrypoint.is_file(),
            "configured TypeScript entrypoint is missing"
        );
        return Some(entrypoint.parent().unwrap().to_path_buf());
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lexicon/adapters");
    root.join("typescript")
        .join("dist")
        .join("cli.js")
        .is_file()
        .then_some(root)
}

/// Build the packaged `go-semantic` helper into `<adapters>/go-semantic/` so
/// `GoAdapter::new(adapters)` discovers it. `None` when `go` is unavailable.
fn go_adapter_root(adapters: &Path) -> Option<()> {
    let helper_dir = adapters.join("go-semantic");
    fs::create_dir_all(&helper_dir).unwrap();
    let helper = helper_dir.join(format!(
        "lexicon-go-semantic{}",
        std::env::consts::EXE_SUFFIX
    ));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lexicon/adapters/go-semantic");
    let output = Command::new("go")
        .args(["build", "-trimpath", "-buildvcs=false", "-o"])
        .arg(&helper)
        .arg(".")
        .current_dir(source)
        .output()
        .ok()?;
    assert!(
        output.status.success(),
        "go-semantic helper build failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(())
}

fn register_real_adapter(host: &mut AdapterHost, adapters: &Path, language: &str) {
    match language {
        "typescript" => host.register(
            "typescript",
            Arc::new(TypeScriptAdapter::new(
                &typescript_adapter_root().expect("typescript adapter build missing"),
            )),
        ),
        "go" => host.register("go", Arc::new(GoAdapter::new(adapters))),
        other => panic!("no real adapter for {other}"),
    }
}

fn init_incremental(repo: &Path, adapters: &Path, language: &str) -> (Arcana, Arc<Requests>) {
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
        "typescript" => host.register(
            "typescript",
            Arc::new(Observed {
                inner: TypeScriptAdapter::new(
                    &typescript_adapter_root().expect("typescript adapter build missing"),
                ),
                requests: requests.clone(),
            }),
        ),
        "go" => host.register(
            "go",
            Arc::new(Observed {
                inner: GoAdapter::new(adapters),
                requests: requests.clone(),
            }),
        ),
        other => panic!("no observed adapter for {other}"),
    }
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(repo, host, &[language.to_owned()]).unwrap();
    // Initialization is a full analysis; clear it so later requests reflect
    // only incremental scans.
    requests.take();
    (lex.without_registered_consumers(), requests)
}

fn load_records(lex: &Arcana, language: &str) -> Vec<FactRecord> {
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

fn canonical_records(lex: &Arcana, language: &str) -> Vec<String> {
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
    let mut host = AdapterHost::new(adapters);
    if matches!(language, "typescript" | "go") {
        register_real_adapter(&mut host, adapters, language);
    }
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(repo, host, &[language.to_owned()]).unwrap();
    canonical_records(&lex, language)
}

fn assert_incremental_parity(
    lex: &Arcana,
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
fn python_verified_extension_and_fallbacks_match_clean_snapshot() {
    let root = TestDirectory::new("python-reuse");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(adapters.join("python")).unwrap();
    let mut text = "def f(value):\n    return value\n".to_owned();
    write(&repo, "lib.py", &text);
    write(&repo, "main.py", "from lib import f\nf(1)\n");
    write(&repo, "data/sub/file.json", "{}");
    let (tool, _) = Arcana::initialize_with_host_and_languages(
        &repo,
        AdapterHost::new(&adapters),
        &["python".to_owned()],
    )
    .unwrap();
    let tool = tool.without_registered_consumers();
    for tail in [
        "# first\n",
        "\n",
        "# new folder\n",
        "def added(): pass\n",
        "# generated by hand\n",
    ] {
        if tail == "# new folder\n" {
            write(&repo, "extra/file.json", "{}");
        }
        if tail == "# generated by hand\n" {
            // Same length prefix replacement with an extension cannot reuse stale facts.
            text = text.replace("added", "other");
        }
        text.push_str(tail);
        write(&repo, "lib.py", &text);
        tool.scan().unwrap();
        let incremental = tool.store().current().unwrap();
        tool.rebuild(&[]).unwrap();
        assert_eq!(
            incremental,
            tool.store().current().unwrap(),
            "tail {tail:?}"
        );
    }
}

#[test]
fn python_scoped_edit_preserves_ambiguous_imports_and_data_directories() {
    let root = TestDirectory::new("python-scope");
    let inc = root.path.join("inc/repo");
    let oracle = root.path.join("oracle/repo");
    let source = "import a.tools\nfrom tools import run\nrun()\n";
    for repo in [&inc, &oracle] {
        write(repo, "app.py", source);
        write(repo, "a/tools.py", "def run(): pass\n");
        write(repo, "b/tools.py", "def run(): pass\n");
        write(repo, "data/schemas/example.json", "{}");
    }
    let (lex, requests) = init_incremental(&inc, &root.path.join("adapters"), "python");
    write_both(&inc, &oracle, "app.py", &format!("{source}# edit\n"));
    lex.scan().unwrap();
    assert_last_requests(&requests, "comment edit", &["app.py"], &[]);
    assert_incremental_parity(
        &lex,
        &oracle,
        &root.path.join("oracle-adapters"),
        "python",
        "scoped edit",
    );
}

#[test]
fn python_scoped_target_keeps_transitive_caller_evidence() {
    let root = TestDirectory::new("python-flow");
    let inc = root.path.join("inc/repo");
    let oracle = root.path.join("oracle/repo");
    let source = "from pathlib import Path\ndef read(path: Path): return path.exists()\n";
    for repo in [&inc, &oracle] {
        write(repo, "a.py", source);
        write(
            repo,
            "b.py",
            "from a import read\ndef middle(path): return read(path)\n",
        );
        write(
            repo,
            "c.py",
            "from b import middle\ndef caller(path=None): return middle(path)\n",
        );
    }
    let (lex, requests) = init_incremental(&inc, &root.path.join("adapters"), "python");
    write_both(&inc, &oracle, "a.py", &format!("{source}# edit\n"));
    lex.scan().unwrap();
    assert_last_requests(&requests, "caller context", &["a.py", "b.py"], &[]);
    assert_incremental_parity(
        &lex,
        &oracle,
        &root.path.join("oracle-adapters"),
        "python",
        "parameter flow",
    );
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
fn rust_moving_include_between_modules_matches_clean_full_scan() {
    let root = TestDirectory::new("rust-include-move");
    let inc = root.path.join("inc/repo");
    let oracle = root.path.join("oracle/repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        );
        write(repo, "src/lib.rs", "mod a { include!(\"part.rs\"); }\n");
        write(repo, "src/part.rs", "pub fn included() {}\n");
    }
    let (arcana, requests) = init_incremental(&inc, &inc_adapters, "rust");
    assert_incremental_parity(&arcana, &oracle, &oracle_adapters, "rust", "include-in-a");

    write_both(
        &inc,
        &oracle,
        "src/lib.rs",
        "mod b { include!(\"part.rs\"); }\n",
    );
    arcana.scan().unwrap();
    assert!(!requests.take().is_empty(), "expected Rust adapter request");
    let nodes = SnapshotLookup::load_nodes(arcana.store(), "CURRENT")
        .unwrap()
        .find("included", 20);
    assert_eq!(nodes.len(), 1);
    assert_incremental_parity(
        &arcana,
        &oracle,
        &oracle_adapters,
        "rust",
        "include-moved-to-b",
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
fn rust_module_dependency_forms_match_clean_full_scan() {
    let root = TestDirectory::new("rust-module-dependencies");
    let inc = root.path.join("inc/repo");
    let oracle = root.path.join("oracle/repo");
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
            "src/lib.rs",
            "pub mod parent;\n\
             pub mod inline_owner;\n\
             pub mod consumer;\n\
             pub mod inline_target { pub mod nested {} }\n\
             #[path = \"relocated.rs\"]\n\
             pub mod relocated;\n",
        );
        write(
            repo,
            "src/parent/mod.rs",
            "pub mod a;\npub mod grouped;\npub mod direct;\npub mod aliased;\n",
        );
        write(repo, "src/parent/a.rs", "pub struct Value;\n");
        write(
            repo,
            "src/parent/grouped.rs",
            "use crate::parent::{a, a::Value};\n",
        );
        write(repo, "src/parent/direct.rs", "use crate::parent::a;\n");
        write(repo, "src/parent/aliased.rs", "use super::a as sibling;\n");
        write(
            repo,
            "src/inline_owner.rs",
            "pub mod inner { use crate::parent::a; }\n",
        );
        write(
            repo,
            "src/consumer.rs",
            "use crate::inline_target;\nuse crate::relocated;\n",
        );
        write(repo, "src/relocated.rs", "use crate::parent::a;\n");
    }
    let (arcana, requests) = init_incremental(&inc, &inc_adapters, "rust");
    assert_incremental_parity(
        &arcana,
        &oracle,
        &oracle_adapters,
        "rust",
        "module-forms-init",
    );

    write_both(
        &inc,
        &oracle,
        "src/parent/a.rs",
        "pub struct Value;\npub struct Extra;\n",
    );
    arcana.scan().unwrap();
    let taken = requests.take();
    assert!(!taken.is_empty(), "module target edit: expected request");
    for request in &taken {
        assert_eq!(request.mode, AdapterMode::Incremental);
    }
    let changed: BTreeSet<String> = taken
        .iter()
        .flat_map(|request| request.changed_files.iter().cloned())
        .collect();
    for path in [
        "src/parent/grouped.rs",
        "src/parent/direct.rs",
        "src/parent/aliased.rs",
        "src/inline_owner.rs",
        "src/relocated.rs",
    ] {
        assert!(
            changed.contains(path),
            "module target edit missed dependent {path}: {changed:?}"
        );
    }
    assert_incremental_parity(
        &arcana,
        &oracle,
        &oracle_adapters,
        "rust",
        "module-target-edit",
    );

    write_both(
        &inc,
        &oracle,
        "src/parent/aliased.rs",
        "use super::a as sibling;\npub fn alias() {}\n",
    );
    write_both(
        &inc,
        &oracle,
        "src/relocated.rs",
        "use crate::parent::a;\npub fn moved() {}\n",
    );
    arcana.scan().unwrap();
    let taken = requests.take();
    assert!(!taken.is_empty(), "module importer edit: expected request");
    for request in &taken {
        assert_eq!(request.mode, AdapterMode::Incremental);
    }
    assert_incremental_parity(
        &arcana,
        &oracle,
        &oracle_adapters,
        "rust",
        "module-importer-edit",
    );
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

#[test]
fn typescript_add_rename_delete_stay_incremental_and_match_full() {
    if typescript_adapter_root().is_none() {
        eprintln!("skipping typescript e2e: adapters/typescript/dist/cli.js not built");
        return;
    }
    let root = TestDirectory::new("structural-typescript");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "src/app.ts",
            "import { middle } from \"./lib/b\";\n\nexport function app(): number {\n    return middle();\n}\n",
        );
        write(
            repo,
            "src/lib/b.ts",
            "import { leaf } from \"./c\";\n\nexport function middle(): number {\n    return leaf();\n}\n",
        );
        write(
            repo,
            "src/lib/c.ts",
            "export function leaf(): number {\n    return 1;\n}\n",
        );
        write(
            repo,
            "src/leaf/only.ts",
            "export function only(): number {\n    return 0;\n}\n",
        );
    }

    let (lex, requests) = init_incremental(&inc, &inc_adapters, "typescript");
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "init");

    // Add an unreferenced module.
    write_both(
        &inc,
        &oracle,
        "src/extra.ts",
        "export function extra(): number {\n    return 2;\n}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "typescript add");
    }
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "add");

    // Rename that module.
    rename_both(&inc, &oracle, "src/extra.ts", "src/moved.ts");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('R')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "typescript rename");
    }
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "rename");

    // Delete the last file in a subdirectory and remove the directory: its
    // shared `directory` node and `contains` edges must be pruned exactly
    // like a clean full scan.
    remove_both(&inc, &oracle, "src/leaf/only.ts");
    for repo in [&inc, &oracle] {
        fs::remove_dir(repo.join("src/leaf")).unwrap();
    }
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "typescript delete");
    }
    assert_incremental_parity(
        &lex,
        &oracle,
        &oracle_adapters,
        "typescript",
        "delete-last-in-dir",
    );

    // Delete a referenced module: `src/lib/b.ts` imports `./c`, so the
    // dependency index must pull `b.ts` into the emit scope and its import
    // edge must degrade exactly like a full scan.
    remove_both(&inc, &oracle, "src/lib/c.ts");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    for request in requests.take() {
        assert_eq!(
            request.mode,
            AdapterMode::Incremental,
            "typescript delete-referenced"
        );
    }
    assert_incremental_parity(
        &lex,
        &oracle,
        &oracle_adapters,
        "typescript",
        "delete-referenced",
    );

    // Record a pending unresolved relative import, then add the file it
    // resolves to: the addition must fail closed to a full scan so the
    // import resolves exactly like a clean snapshot.
    write_both(
        &inc,
        &oracle,
        "src/app.ts",
        "import { middle } from \"./lib/b\";\nimport { missing } from \"./new\";\n\nexport function app(): number {\n    return middle() + missing();\n}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('M')));
    for request in requests.take() {
        assert_eq!(
            request.mode,
            AdapterMode::Incremental,
            "typescript modify-unresolved"
        );
    }
    assert_incremental_parity(
        &lex,
        &oracle,
        &oracle_adapters,
        "typescript",
        "modify-unresolved",
    );

    write_both(
        &inc,
        &oracle,
        "src/new.ts",
        "export function missing(): number {\n    return 3;\n}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    let taken = requests.take();
    assert!(
        !taken.is_empty(),
        "typescript add-resolves: expected requests"
    );
    for request in &taken {
        assert_eq!(
            request.mode,
            AdapterMode::Full,
            "typescript add resolving pending import must fail closed"
        );
    }
    assert_incremental_parity(
        &lex,
        &oracle,
        &oracle_adapters,
        "typescript",
        "add-resolves-unresolved",
    );
}

#[test]
fn typescript_new_file_local_import_stays_incremental() {
    if typescript_adapter_root().is_none() {
        eprintln!("skipping typescript e2e: adapters/typescript/dist/cli.js not built");
        return;
    }
    let root = TestDirectory::new("structural-typescript-local-import");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "src/app.ts",
            "export function app(): number {\n    return 0;\n}\n",
        );
        write(
            repo,
            "src/util.ts",
            "export function util(): number {\n    return 1;\n}\n",
        );
    }

    let (lex, requests) = init_incremental(&inc, &inc_adapters, "typescript");
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "init");

    // Add a brand-new file importing an existing untouched sibling: the
    // sibling is neither an emit root nor an indexed dependency, so the
    // source-side relative-import walk must stage it for the `imports` edge
    // to resolve exactly like a full scan (not `missing-target`).
    write_both(
        &inc,
        &oracle,
        "src/widget.ts",
        "import { util } from \"./util\";\n\nexport function widget(): number {\n    return util();\n}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    for request in requests.take() {
        assert_eq!(
            request.mode,
            AdapterMode::Incremental,
            "typescript add-local-import"
        );
    }
    assert_incremental_parity(
        &lex,
        &oracle,
        &oracle_adapters,
        "typescript",
        "add-local-import",
    );

    // The staged sibling must produce a resolved `imports` edge, not an
    // unresolved `missing-target` record.
    let unresolved: Vec<String> = canonical_records(&lex, "typescript")
        .into_iter()
        .filter(|line| line.contains("missing-target") && line.contains("./util"))
        .collect();
    assert!(
        unresolved.is_empty(),
        "add-local-import left unresolved records: {unresolved:?}"
    );
}

#[test]
fn typescript_added_file_shadows_directory_index() {
    if typescript_adapter_root().is_none() {
        eprintln!("skipping typescript e2e: adapters/typescript/dist/cli.js not built");
        return;
    }
    let root = TestDirectory::new("structural-typescript-shadow");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "src/app.ts",
            "import { value } from \"./util\";\n\nexport function app(): number {\n    return value();\n}\n",
        );
        write(
            repo,
            "src/util/index.ts",
            "export function value(): number {\n    return 1;\n}\n",
        );
    }

    let (lex, requests) = init_incremental(&inc, &inc_adapters, "typescript");
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "init");

    // Adding `src/util.ts` shadows `src/util/index.ts` for `./util`: the
    // shadowed file joins the emit roots and `app.ts` re-resolves its edge
    // to the new module, matching a clean full scan.
    write_both(
        &inc,
        &oracle,
        "src/util.ts",
        "export function value(): number {\n    return 2;\n}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    assert_last_requests(
        &requests,
        "typescript add-shadow",
        &["src/app.ts", "src/util.ts", "src/util/index.ts"],
        &[],
    );
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "add-shadow");
}

#[test]
fn javascript_add_rename_delete_stay_incremental_and_match_full() {
    if typescript_adapter_root().is_none() {
        eprintln!("skipping javascript e2e: adapters/typescript/dist/cli.js not built");
        return;
    }
    let root = TestDirectory::new("structural-javascript");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    let inc_adapters = root.path.join("inc-adapters");
    let oracle_adapters = root.path.join("oracle-adapters");
    for repo in [&inc, &oracle] {
        write(
            repo,
            "src/app.js",
            "import { work } from \"./worker.js\";\n\nexport function app() {\n    return work();\n}\n",
        );
        write(
            repo,
            "src/worker.js",
            "export function work() {\n    return 1;\n}\n",
        );
        write(
            repo,
            "src/orphan.js",
            "export function alone() {\n    return 0;\n}\n",
        );
    }

    let (lex, requests) = init_incremental(&inc, &inc_adapters, "typescript");
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "init");

    write_both(
        &inc,
        &oracle,
        "src/extra.js",
        "export function extra() {\n    return 2;\n}\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "javascript add");
    }
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "add");

    rename_both(&inc, &oracle, "src/extra.js", "src/moved.js");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('R')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "javascript rename");
    }
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "rename");

    remove_both(&inc, &oracle, "src/orphan.js");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "javascript delete");
    }
    assert_incremental_parity(&lex, &oracle, &oracle_adapters, "typescript", "delete");
}

#[test]
fn go_add_rename_delete_stay_incremental_and_match_full() {
    let root = TestDirectory::new("structural-go");
    let adapters = root.path.join("adapters");
    go_adapter_root(&adapters).expect("Go is required for the packaged-helper semantic fixture");
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    for repo in [&inc, &oracle] {
        write(repo, "go.mod", "module example.com/demo\n\ngo 1.22\n");
        write(
            repo,
            "pkg/alpha.go",
            "package pkg\n\nfunc Alpha() int { return helper() }\n",
        );
        write(
            repo,
            "pkg/beta.go",
            "package pkg\n\nfunc helper() int { return 1 }\n",
        );
        write(
            repo,
            "cmd/tool/main.go",
            "package main\n\nimport \"example.com/demo/pkg\"\n\nfunc main() { _ = pkg.Alpha() }\n",
        );
    }

    let (lex, requests) = init_incremental(&inc, &adapters, "go");
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "init");
    {
        let index = SnapshotLookup::load_nodes(lex.store(), "CURRENT").unwrap();
        let filter = FindFilter {
            language: Some("go".into()),
            path: Some("pkg/alpha.go".into()),
            ..FindFilter::default()
        };
        assert!(
            index
                .find_filtered("Alpha", &filter, 10)
                .iter()
                .any(|node| { node.node.name == "Alpha" && node.node.path == "pkg/alpha.go" })
        );
        let current = lex.store().pin("CURRENT").unwrap();
        let graph = current.pin.protocol().unwrap();
        let result =
            graph.handle_line(r#"{"op":"resolve_symbol","name":"Alpha","path":"pkg/alpha.go"}"#);
        assert!(
            result["result"]["nodes"]
                .as_array()
                .is_some_and(|nodes| !nodes.is_empty()),
            "Go Alpha was not visible in the pinned graph: {result}"
        );
    }

    // Add a same-package file: sibling expansion keeps `pkg` package-node
    // ownership consistent.
    write_both(
        &inc,
        &oracle,
        "pkg/extra.go",
        "package pkg\n\nfunc Extra() int { return 9 }\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "go add");
    }
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "add");

    rename_both(&inc, &oracle, "pkg/extra.go", "pkg/moved.go");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('R')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "go rename");
    }
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "rename");

    // Delete the last file under `cmd/tool` (and the empty directories): the
    // orphaned `directory` nodes must be pruned like a clean full scan.
    remove_both(&inc, &oracle, "cmd/tool/main.go");
    for repo in [&inc, &oracle] {
        fs::remove_dir(repo.join("cmd/tool")).unwrap();
        fs::remove_dir(repo.join("cmd")).unwrap();
    }
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    for request in requests.take() {
        assert_eq!(request.mode, AdapterMode::Incremental, "go delete");
    }
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "delete-last-in-dir");

    // Delete a declaration-owning sibling: `alpha.go` calls `helper` from
    // `beta.go`, so the dependency index must re-emit `alpha.go` while
    // surviving sibling `moved.go` keeps the `pkg` package node.
    remove_both(&inc, &oracle, "pkg/beta.go");
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('D')));
    for request in requests.take() {
        assert_eq!(
            request.mode,
            AdapterMode::Incremental,
            "go delete-referenced"
        );
    }
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "delete-referenced");
}

#[test]
fn go_new_package_and_interface_additions_fail_closed() {
    let root = TestDirectory::new("structural-go-guards");
    let adapters = root.path.join("adapters");
    if go_adapter_root(&adapters).is_none() {
        eprintln!("skipping go e2e: go toolchain unavailable");
        return;
    }
    let inc = root.path.join("inc").join("repo");
    let oracle = root.path.join("oracle").join("repo");
    for repo in [&inc, &oracle] {
        write(repo, "go.mod", "module example.com/demo\n\ngo 1.22\n");
        write(
            repo,
            "pkg/alpha.go",
            "package pkg\n\nfunc Alpha() int { return helper() }\n",
        );
        write(
            repo,
            "pkg/beta.go",
            "package pkg\n\nfunc helper() int { return 1 }\n",
        );
        write(
            repo,
            "cmd/tool/main.go",
            "package main\n\nimport \"example.com/demo/pkg\"\n\nfunc main() { _ = pkg.Alpha() }\n",
        );
    }

    let (lex, requests) = init_incremental(&inc, &adapters, "go");
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "init");

    // A file in a brand-new package directory: `go-semantic` records no
    // `missing-target` for previously absent import paths, so the addition
    // fails closed to a complete-language scan.
    write_both(
        &inc,
        &oracle,
        "newpkg/thing.go",
        "package newpkg\n\nfunc Thing() int { return 5 }\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    let taken = requests.take();
    assert!(!taken.is_empty(), "go new-package: expected requests");
    for request in &taken {
        assert_eq!(
            request.mode,
            AdapterMode::Full,
            "go addition in a new package directory must fail closed"
        );
    }
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "new-package");

    // An added file declaring an `interface` reshapes cross-package
    // `implements` evidence, so it also fails closed.
    write_both(
        &inc,
        &oracle,
        "pkg/shape.go",
        "package pkg\n\ntype Shape interface {\n\tArea() int\n}\n\ntype Unit struct{}\n\nfunc (Unit) Area() int { return 1 }\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    let taken = requests.take();
    assert!(!taken.is_empty(), "go interface-add: expected requests");
    for request in &taken {
        assert_eq!(
            request.mode,
            AdapterMode::Full,
            "go addition declaring an interface must fail closed"
        );
    }
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "interface-add");

    // A plain addition to an existing package stays fully incremental.
    write_both(
        &inc,
        &oracle,
        "pkg/extra.go",
        "package pkg\n\nfunc Extra() int { return 9 }\n",
    );
    let report = lex.scan().unwrap();
    assert!(report.changed.iter().any(|c| c.status.starts_with('A')));
    for request in requests.take() {
        assert_eq!(
            request.mode,
            AdapterMode::Incremental,
            "go add into existing package"
        );
    }
    assert_incremental_parity(&lex, &oracle, &adapters, "go", "add-existing-package");
}

fn assert_scan_matches_rebuild(tool: &Arcana, languages: &[&str]) {
    let scan = tool.scan().unwrap().snapshot_id;
    let facts: Vec<_> = languages
        .iter()
        .map(|lang| canonical_records(tool, lang))
        .collect();
    let rebuild = tool.rebuild(&[]).unwrap().snapshot_id;
    for (lang, expected) in languages.iter().zip(facts) {
        assert_eq!(expected, canonical_records(tool, lang), "{lang}");
    }
    assert_eq!(scan, rebuild);
}

#[test]
fn python_relative_import_add_remove_and_module_to_package() {
    let root = TestDirectory::new("python-relative");
    let repo = root.path.join("repo");
    write(&repo, "pkg/__init__.py", "");
    write(
        &repo,
        "pkg/main.py",
        "from . import tools\ndef caller(): return tools.run()\n",
    );
    let (tool, _) = init_incremental(&repo, &root.path.join("adapters"), "python");
    let source = "from . import main\ndef run(): return main.caller()\n";
    write(&repo, "pkg/tools.py", source);
    assert_scan_matches_rebuild(&tool, &["python"]);
    assert_eq!(
        load_records(&tool, "python")
            .iter()
            .filter(|r| matches!(r, FactRecord::Edge(e) if e.relation == "calls"))
            .count(),
        2
    );
    fs::remove_file(repo.join("pkg/tools.py")).unwrap();
    assert_scan_matches_rebuild(&tool, &["python"]);
    write(&repo, "pkg/tools.py", source);
    tool.scan().unwrap();
    fs::remove_file(repo.join("pkg/tools.py")).unwrap();
    write(
        &repo,
        "pkg/tools/__init__.py",
        "from .. import main\ndef run(): return main.caller()\n",
    );
    assert_scan_matches_rebuild(&tool, &["python"]);
}

#[test]
fn python_addition_shadows_a_nested_package_and_removal_restores_it() {
    let root = TestDirectory::new("python-shadow");
    let repo = root.path.join("repo");
    write(
        &repo,
        "main.py",
        "import tools\ndef caller(): return tools.run()\n",
    );
    write(&repo, "a/tools/__init__.py", "def run(): return 1\n");
    let (tool, _) = init_incremental(&repo, &root.path.join("adapters"), "python");
    let initial = tool.store().current().unwrap().0;
    write(&repo, "tools.py", "def run(): return 2\n");
    assert_scan_matches_rebuild(&tool, &["python"]);
    fs::remove_file(repo.join("tools.py")).unwrap();
    assert_scan_matches_rebuild(&tool, &["python"]);
    assert_eq!(tool.store().current().unwrap().0, initial);
}

#[test]
fn blood_path_switch_finds_unchanged_same_named_package() {
    let root = TestDirectory::new("blood-path");
    let repo = root.path.join("repo");
    write(
        &repo,
        "workspace.blood",
        r#"Workspace { members: ["app","one","two"] }"#,
    );
    for pkg in ["app", "one", "two"] {
        write(
            &repo,
            &format!("{pkg}/main.blood"),
            &format!("namespace demo.{pkg};\nfn main() {{}}\n"),
        );
    }
    let widget = r#"Package { name: "widget", entry: "main.blood" }"#;
    for pkg in ["one", "two"] {
        write(&repo, &format!("{pkg}/package.blood"), widget);
    }
    let app = r#"Package { name: "app", entry: "main.blood", deps: [Dep { name: "widget", source: .Path { path: "../one" } }] }"#;
    write(&repo, "app/package.blood", app);
    let (tool, _) = init_incremental(&repo, &root.path.join("adapters"), "blood");
    write(&repo, "app/package.blood", &app.replace("../one", "../two"));
    assert_scan_matches_rebuild(&tool, &["blood"]);
    let records = load_records(&tool, "blood");
    assert!(records.iter().any(|r| {
        let FactRecord::Edge(edge) = r else {
            return false;
        };
        edge.relation == "depends-on" && records.iter().any(|t| {
            matches!(t, FactRecord::Node(n) if n.id == edge.target && n.path.starts_with("two"))
        })
    }));
}

#[test]
fn jvm_manifest_edits_refresh_every_enabled_reader() {
    for (languages, manifest) in [
        (&["kotlin"][..], "pom.xml"),
        (&["kotlin"][..], "build.gradle"),
        (&["java"][..], "build.gradle.kts"),
        (&["java", "kotlin"][..], "pom.xml"),
        (&["java", "kotlin"][..], "build.gradle"),
        (&["java", "kotlin"][..], "build.gradle.kts"),
    ] {
        let root = TestDirectory::new("jvm-readers");
        let repo = root.path.join("repo");
        let adapters = root.path.join("adapters");
        for lang in languages {
            fs::create_dir_all(adapters.join(lang)).unwrap();
        }
        write(&repo, "Main.java", "class Main {}\n");
        write(&repo, "Other.kt", "class Other\n");
        let body = if manifest == "pom.xml" {
            "<project><dependencies><dependency><groupId>demo</groupId><artifactId>alpha</artifactId><version>1</version></dependency></dependencies></project>"
        } else {
            "dependencies {\n implementation(\"demo:alpha:1\")\n}\n"
        };
        let enabled: Vec<_> = languages.iter().map(|s| s.to_string()).collect();
        let (tool, _) =
            Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(adapters), &enabled)
                .unwrap();
        write(&repo, manifest, body);
        assert_scan_matches_rebuild(&tool, languages);
        write(&repo, manifest, &body.replace("alpha", "omega"));
        assert_scan_matches_rebuild(&tool, languages);
        for lang in languages {
            let records = canonical_records(&tool, lang).join("\n");
            assert!(
                !records.contains("demo:alpha") && records.contains("demo:omega"),
                "{lang} {manifest} {records}"
            );
        }
        fs::create_dir_all(repo.join("module")).unwrap();
        let renamed = repo.join("module").join(manifest);
        fs::rename(repo.join(manifest), &renamed).unwrap();
        assert_scan_matches_rebuild(&tool, languages);
        fs::remove_file(&renamed).unwrap();
        assert_scan_matches_rebuild(&tool, languages);
    }
}

#[test]
fn ignored_sources_never_enter_resolution_or_shared_facts() {
    for (language, ext, source) in [
        (
            "python",
            "py",
            "def probe():\n    try: int('')\n    except ValueError: pass\n",
        ),
        ("ruby", "rb", "def probe\n  1\nend\n"),
        ("java", "java", "class probe {}\n"),
        ("kotlin", "kt", "fun probe() = 1\n"),
        ("c-family", "c", "int probe(void){return 1;}\n"),
        ("gdscript", "gd", "extends Node\nfunc probe():\n    pass\n"),
        ("lotusscript", "lss", "Sub probe()\nEnd Sub\n"),
        ("generic-sh", "sh", "probe() { echo ok; }\n"),
        ("csharp", "cs", "class probe { public int Run() => 1; }\n"),
    ] {
        if language == "csharp" && std::env::var_os("LEXICON_CSHARP_ADAPTER").is_none() {
            continue;
        }
        let root = TestDirectory::new("ignored-sources");
        let repo = root.path.join("repo");
        let adapters = root.path.join("adapters");
        fs::create_dir_all(adapters.join(language)).unwrap();
        let visible = if language == "python" {
            "from ignored import ignored_probe\ndef visible_probe(): return ignored_probe()\n"
                .to_owned()
        } else {
            source.replace("probe", "visible_probe")
        };
        write(&repo, &format!("visible.{ext}"), &visible);
        let ignored = format!("ignored.{ext}");
        let masked = format!("hidden/masked.{ext}");
        write(&repo, &ignored, &source.replace("probe", "ignored_probe"));
        write(&repo, &masked, &source.replace("probe", "masked_probe"));
        write(&repo, ".lexiconignore", &format!("hidden/\n{ignored}\n"));
        let enabled = if language == "generic-sh" {
            "generic"
        } else {
            language
        };
        let (tool, _) = Arcana::initialize_with_host_and_languages(
            &repo,
            AdapterHost::new(adapters),
            &[enabled.to_owned()],
        )
        .unwrap();
        let records = load_records(&tool, language);
        let paths: Vec<_> = records
            .iter()
            .filter_map(|r| match r {
                FactRecord::Node(n) => Some(n.path.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            paths.contains(&format!("visible.{ext}").as_str()),
            "{language} {paths:?}"
        );
        assert!(
            !paths.contains(&ignored.as_str()) && !paths.contains(&masked.as_str()),
            "{language}"
        );
        if language == "python" {
            assert!(!records.iter().any(|r| {
                matches!(r, FactRecord::Edge(e) if matches!(e.relation.as_str(), "calls" | "possible-calls"))
            }));
        }
        let initial = tool.store().current().unwrap().0;
        write(&repo, &masked, &source.replace("probe", "new_probe"));
        assert_eq!(tool.scan().unwrap().snapshot_id, initial);
        assert_eq!(tool.rebuild(&[]).unwrap().snapshot_id, initial);
        write(&repo, ".lexiconignore", "hidden/\n");
        assert_scan_matches_rebuild(&tool, &[language]);
        assert!(
            load_records(&tool, language)
                .iter()
                .any(|r| matches!(r, FactRecord::Node(n) if n.path == ignored)),
            "{language}"
        );
    }
}
