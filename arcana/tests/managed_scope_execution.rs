#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Barrier};
use std::time::Duration;

use arcana_index::{
    AnalysisPlan, ExecutionBudget, build_analysis_scope, execution_plan_with_limits,
    logical_shard_count,
};

use support::TestDirectory;

#[test]
fn scope_copies_selected_source_and_language_configuration() {
    let source = TestDirectory::new("scope-python-source");
    let temporary = TestDirectory::new("scope-python-temp");
    write(&source.path, "a.py", "value = 1\n");
    write(&source.path, "b.py", "value = 2\n");
    write(
        &source.path,
        "pyproject.toml",
        "[project]\nname='example'\n",
    );

    let repository =
        build_analysis_scope(&source.path, &temporary.path, "python", &["a.py".into()]).unwrap();
    assert!(repository.join("a.py").is_file());
    assert!(repository.join("pyproject.toml").is_file());
    assert!(!repository.join("b.py").exists());
}

#[test]
fn python_scope_uses_import_statements_and_obeys_repository_ignores() {
    let source = TestDirectory::new("scope-imports");
    let temp = TestDirectory::new("scope-temp");
    write(
        &source.path,
        "app.py",
        "'''\nimport unrelated\n'''\nfrom pkg import (\n    child as alias,\n)\n",
    );
    write(&source.path, "pkg/__init__.py", "");
    write(
        &source.path,
        "pkg/child.py",
        "if True: import a; from . import b\n",
    );
    write(&source.path, "pkg/b.py", "from ..c \\\n    import run\n");
    write(&source.path, "a.py", "import app\n");
    write(&source.path, "c.py", "def run(): pass\n");
    write(&source.path, "unrelated.py", "");
    write(&source.path, ".lexiconignore", "ignored/\n");
    write(&source.path, "ignored/a.py", "raise Exception()\n");
    write(&source.path, "ignored/schemas/payload.json", "{}");
    write(&source.path, "schemas/payload.json", "{}");
    let repo =
        build_analysis_scope(&source.path, &temp.path, "python", &["app.py".into()]).unwrap();
    for file in [
        "app.py",
        "a.py",
        "pkg/__init__.py",
        "pkg/child.py",
        "pkg/b.py",
        "c.py",
    ] {
        assert!(repo.join(file).is_file(), "missing {file}");
    }
    assert!(repo.join("schemas").is_dir());
    assert!(!repo.join("schemas/payload.json").exists());
    assert!(!repo.join("ignored").exists());
    assert!(!repo.join("unrelated.py").exists());
}

#[test]
fn scope_never_copies_its_own_output_inside_the_checkout() {
    for (language, config) in [
        ("rust", "Cargo.toml"),
        ("go", "go.mod"),
        ("python", "pyproject.toml"),
        ("typescript", "package.json"),
        ("csharp", "Project.csproj"),
        ("ruby", "Gemfile"),
    ] {
        let source = TestDirectory::new("scope-local-output");
        fs::create_dir_all(source.path.join("scratch/scopes")).unwrap();
        write(&source.path, config, "");
        let repository = build_analysis_scope(
            &source.path,
            &source.path.join("scratch/scopes"),
            language,
            &[],
        )
        .unwrap();
        assert!(repository.join(config).is_file(), "{language}");
        assert!(!repository.join("scratch").exists(), "{language}");
    }
}

#[test]
fn scope_uses_repository_ignores_for_manifests_and_rust_targets() {
    let source = TestDirectory::new("scope-ignores");
    let temporary = TestDirectory::new("scope-ignores-temp");
    write(
        &source.path,
        ".lexiconignore",
        "fixtures/\npartial/Cargo.toml\n",
    );
    for dir in ["fixtures", "vendor", ".warlock/tools", "partial", "sibling"] {
        write(
            &source.path,
            &format!("{dir}/Cargo.toml"),
            "[lib]\npath = 'custom.rs'\n",
        );
        write(&source.path, &format!("{dir}/custom.rs"), "");
    }
    write(&source.path, "partial/leaf.rs", "");
    let repository = build_analysis_scope(
        &source.path,
        &temporary.path,
        "rust",
        &["partial/leaf.rs".into(), "fixtures/custom.rs".into()],
    )
    .unwrap();
    for dir in ["fixtures", "vendor", ".warlock"] {
        assert!(!repository.join(dir).exists(), "{dir}");
    }
    assert!(repository.join("partial/leaf.rs").is_file());
    assert!(!repository.join("partial/Cargo.toml").exists());
    assert!(!repository.join("partial/custom.rs").exists());
    assert!(repository.join("sibling/Cargo.toml").is_file());
    assert!(repository.join("sibling/custom.rs").is_file());
}

#[test]
fn scope_expands_go_packages_and_rust_crates() {
    let go = TestDirectory::new("scope-go-source");
    let temporary = TestDirectory::new("scope-go-temp");
    write(&go.path, "go.mod", "module example.com/test\n");
    write(&go.path, "pkg/a.go", "package pkg\n");
    write(&go.path, "pkg/b.go", "package pkg\n");
    write(&go.path, "other/c.go", "package other\n");
    write(&go.path, "nested/go.mod", "module example.com/nested\n");
    write(&go.path, "nested/d.go", "package nested\n");
    write(&go.path, "vendor/ignored.go", "package ignored\n");
    write(&go.path, ".lexicon/ignored.go", "package ignored\n");
    let repository =
        build_analysis_scope(&go.path, &temporary.path, "go", &["pkg/a.go".into()]).unwrap();
    assert!(repository.join("pkg/a.go").is_file());
    assert!(repository.join("pkg/b.go").is_file());
    assert!(!repository.join("other/c.go").exists());
    assert!(repository.join("go.mod").is_file());
    assert!(repository.join("nested/go.mod").is_file());
    assert!(!repository.join("nested/d.go").exists());
    assert!(!repository.join("vendor/ignored.go").exists());
    assert!(!repository.join(".lexicon/ignored.go").exists());

    let rust = TestDirectory::new("scope-rust-source");
    write(&rust.path, "Cargo.toml", "[package]\nname='root'\n");
    write(&rust.path, "src/lib.rs", "mod nested;\nmod sibling;\n");
    write(&rust.path, "src/nested/mod.rs", "pub mod leaf;\n");
    write(&rust.path, "src/nested/leaf.rs", "pub fn leaf() {}\n");
    write(&rust.path, "src/sibling.rs", "pub fn sibling() {}\n");
    write(&rust.path, "other.rs", "pub fn outside() {}\n");
    let repository = build_analysis_scope(
        &rust.path,
        &temporary.path,
        "rust",
        &["src/nested/leaf.rs".into()],
    )
    .unwrap();
    assert!(repository.join("src/nested/leaf.rs").is_file());
    assert!(repository.join("src/nested/mod.rs").is_file());
    assert!(repository.join("src/lib.rs").is_file());
    assert!(repository.join("Cargo.toml").is_file());
    assert!(!repository.join("src/sibling.rs").exists());
    assert!(!repository.join("other.rs").exists());
}

#[cfg(unix)]
#[test]
fn backslash_in_rust_filename_yields_a_valid_fact_path() {
    use arcana_index::{AdapterHost, AdapterRequest};
    let repo = TestDirectory::new("rust-literal-backslash");
    write(
        &repo.path,
        "Cargo.toml",
        "[package]\nname='app'\nversion='0.1.0'\n",
    );
    write(&repo.path, "src/lib.rs", "pub fn app() {}");
    write(&repo.path, r"src/other\name.rs", "pub fn other() {}");
    write(&repo.path, r"fixture\bad/Cargo.toml", "invalid");
    write(&repo.path, "fixture/bad/Cargo.toml", "invalid");
    let host = AdapterHost::new(repo.path.join("adapters"));
    let analysis = host
        .analyze(&AdapterRequest {
            language: "rust".into(),
            repository: repo.path.clone(),
            ..Default::default()
        })
        .unwrap();
    for path in [r"fixture\bad/Cargo.toml", "fixture/bad/Cargo.toml"] {
        assert!(analysis.records.iter().any(|record| matches!(record,
            arcana_index::FactRecord::Unresolved(issue) if issue.reason == "compiler-analysis-failed" && issue.expression == path
        )));
    }
    assert!(analysis.records.iter().any(|record| matches!(record,
        arcana_index::FactRecord::Node(node) if node.path == "src/other/name.rs"
    )));
}

#[test]
fn incremental_scan_rejects_a_planned_file_ignored_during_staging() {
    use arcana::managed::Arcana;
    use arcana_index::{AdapterHost, Change, PlanningInput, execute_analysis_plans, plan_scan};

    let repo = TestDirectory::new("scope-ignore-change");
    let adapters = TestDirectory::new("scope-ignore-adapters");
    let host = || AdapterHost::new(&adapters.path);
    write(
        &repo.path,
        "Cargo.toml",
        "[package]\nname='app'\nversion='0.1.0'\n",
    );
    write(&repo.path, "src/lib.rs", "pub mod leaf;");
    write(&repo.path, "src/leaf.rs", "pub fn before() {}");
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo.path, host(), &["rust".into()]).unwrap();
    let index = lex.store().pin("CURRENT").unwrap();
    let (before, manifest) = index.current().unwrap();
    write(&repo.path, "src/leaf.rs", "pub fn after() {}");
    let plan = plan_scan(
        &index,
        &manifest,
        &PlanningInput {
            changes: vec![Change {
                status: "M".into(),
                old: String::new(),
                new: "src/leaf.rs".into(),
            }],
            present_languages: vec!["rust".into()],
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!plan.analyses[0].full);
    assert!(
        plan.analyses[0]
            .changed_files
            .iter()
            .any(|path| path == "src/leaf.rs")
    );

    write(&repo.path, ".lexiconignore", "src/leaf.rs\n");
    let err = execute_analysis_plans(
        &index,
        &host(),
        &repo.path,
        &lex.store().root().join("tmp"),
        plan.manifest,
        &plan.analyses,
    )
    .unwrap_err();
    assert!(err.to_string().contains("src/leaf.rs"), "{err}");
    assert_eq!(lex.store().current().unwrap().0, before);
    write(&repo.path, ".lexiconignore", "");
    lex.scan().unwrap();
    assert_ne!(lex.store().current().unwrap().0, before);
}

#[test]
fn rust_scoped_missing_implicit_bin_retries_against_the_full_tree() {
    use arcana::managed::Arcana;
    use arcana_index::{AdapterHost, FactRecord};

    let repo = TestDirectory::new("rust-bin-retry");
    let adapters = TestDirectory::new("rust-bin-adapters");
    write(
        &repo.path,
        "Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    );
    write(&repo.path, "src/lib.rs", "pub fn app() {}");
    write(
        &repo.path,
        "helper/Cargo.toml",
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\n[workspace]\n",
    );
    write(&repo.path, "helper/src/bin/tool.rs", "fn main() {}");
    let (lex, _) = Arcana::initialize_with_host_and_languages(
        &repo.path,
        AdapterHost::new(&adapters.path),
        &["rust".to_owned()],
    )
    .unwrap();
    write(&repo.path, "src/lib.rs", "pub fn app() { let _ = 42; }");
    lex.scan().unwrap();
    let (_, manifest) = lex.store().current().unwrap();
    let entry = manifest.language("rust").unwrap();
    let shared = lex.store().load_object(&entry.shared_object_id).unwrap();
    assert!(!shared.records.iter().any(|record| matches!(record,
        FactRecord::Unresolved(item) if item.reason == "compiler-analysis-failed" && item.expression == "helper/Cargo.toml"
    )));
    assert!(
        entry
            .files
            .as_deref()
            .unwrap_or_default()
            .iter()
            .any(|f| f.path == "helper/src/bin/tool.rs")
    );
}

#[test]
fn execution_plan_matches_go_partitioning_vectors() {
    let source = TestDirectory::new("execution-source");
    for index in 0..160 {
        write(
            &source.path,
            &format!("file_{index:03}.py"),
            "package sample\n",
        );
    }
    let plan = full_plan("python");
    let execution = execution_plan_with_limits(&source.path, &plan, 4, Some(3)).unwrap();
    assert_eq!(execution.logical_shards, 4);
    assert_eq!(execution.active_workers, 2);
    assert_eq!(execution.merge_fan_in, 2);
    assert_eq!(execution.source_files, 160);

    for index in 160..257 {
        write(
            &source.path,
            &format!("file_{index:03}.py"),
            "package sample\n",
        );
    }
    let execution = execution_plan_with_limits(&source.path, &plan, 16, None).unwrap();
    assert_eq!(execution.logical_shards, 8);
    assert_eq!(execution.active_workers, 4);
    assert_eq!(execution.merge_fan_in, 4);

    assert_eq!(logical_shard_count(536, 0), 16);
    assert_eq!(logical_shard_count(10_000, 0), 512);
    assert_eq!(logical_shard_count(250_000, 0), 4096);
}

#[test]
fn unsupported_adapter_skips_inventory_and_incremental_inventory_is_deduplicated() {
    let missing = PathBuf::from("definitely-missing-source-root");
    let ruby = execution_plan_with_limits(&missing, &full_plan("ruby"), 8, None).unwrap();
    assert_eq!(ruby.logical_shards, 1);
    assert_eq!(ruby.active_workers, 1);
    assert_eq!(ruby.source_files, 0);
    assert_eq!(ruby.source_bytes, 0);

    let source = TestDirectory::new("execution-incremental");
    write(&source.path, "a.py", "a");
    write(&source.path, "b.py", "bb");
    let plan = AnalysisPlan {
        language: "python".into(),
        full: false,
        known_present: false,
        changed_files: vec!["a.py".into(), "missing.py".into()],
        added_files: Vec::new(),
        removed_files: Vec::new(),
        context_files: vec!["a.py".into(), "b.py".into()],
    };
    let execution = execution_plan_with_limits(&source.path, &plan, 4, None).unwrap();
    assert_eq!(execution.source_files, 2);
    assert_eq!(execution.source_bytes, 3);
}

#[test]
fn weighted_budget_blocks_until_capacity_is_released() {
    let budget = Arc::new(ExecutionBudget::new(2));
    let held = budget.acquire(2);
    let barrier = Arc::new(Barrier::new(2));
    let other_budget = Arc::clone(&budget);
    let other_barrier = Arc::clone(&barrier);
    let handle = std::thread::spawn(move || {
        other_barrier.wait();
        let _permit = other_budget.acquire(1);
        true
    });
    barrier.wait();
    std::thread::sleep(Duration::from_millis(20));
    assert!(!handle.is_finished());
    drop(held);
    assert!(handle.join().unwrap());

    assert_eq!(ExecutionBudget::new(0).capacity(), 1);
}

fn full_plan(language: &str) -> AnalysisPlan {
    AnalysisPlan {
        language: language.into(),
        full: true,
        known_present: false,
        changed_files: Vec::new(),
        added_files: Vec::new(),
        removed_files: Vec::new(),
        context_files: Vec::new(),
    }
}

fn write(root: &std::path::Path, relative: &str, data: &str) {
    let path = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}
