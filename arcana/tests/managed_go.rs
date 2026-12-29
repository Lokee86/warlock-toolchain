#[path = "../index/tests/support/mod.rs"]
mod support;

use arcana::managed::Arcana;
use arcana_index::{
    AdapterHost, AdapterMode, AdapterRequest, LanguageAdapter, LookupReference, SnapshotLookup,
    adapters::go::GoAdapter, build_analysis_scope,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    time::{SystemTime, UNIX_EPOCH},
};
use support::TestDirectory as TempDirectory;

fn helpers() -> &'static Path {
    static BUILD: OnceLock<PathBuf> = OnceLock::new();
    BUILD.get_or_init(|| {
        let path = std::env::temp_dir().join(format!("arcana-go-helper-{}", std::process::id()));
        let directory = path.join("go-semantic");
        fs::create_dir_all(&directory).unwrap();
        let executable = directory.join(format!(
            "lexicon-go-semantic{}",
            std::env::consts::EXE_SUFFIX
        ));
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lexicon/adapters/go-semantic");
        assert!(
            Command::new("go")
                .args(["build", "-o"])
                .arg(executable)
                .arg(".")
                .current_dir(source)
                .status()
                .unwrap()
                .success()
        );
        path
    })
}

#[test]
fn native_go_adapter_owns_full_and_incremental_scan_path() {
    let root = TempDirectory::new("cutover-scan");
    let repository = root.path.join("repository");
    fs::create_dir_all(repository.join("a")).unwrap();
    fs::create_dir_all(repository.join("b")).unwrap();
    fs::write(
        repository.join("go.mod"),
        "module example.com/cutover\n\ngo 1.22\n",
    )
    .unwrap();
    fs::write(
        repository.join("a").join("a.go"),
        "package a\n\nfunc Value() int { return 1 }\n",
    )
    .unwrap();
    fs::write(
        repository.join("b").join("b.go"),
        "package b\n\nfunc Stable() int { return 2 }\n",
    )
    .unwrap();

    let (engine, full) = Arcana::initialize_with_host_and_languages(
        &repository,
        AdapterHost::new(helpers()),
        &["go".to_owned()],
    )
    .unwrap();
    assert_eq!(full.languages, vec!["go"]);
    let (_, first_manifest) = engine.store().current().unwrap();
    let first_go = first_manifest.language("go").unwrap();
    let first_files = first_go.files.as_ref().unwrap();
    let first_a = first_files
        .iter()
        .find(|file| file.path == "a/a.go")
        .unwrap()
        .object_id
        .clone();
    let first_b = first_files
        .iter()
        .find(|file| file.path == "b/b.go")
        .unwrap()
        .object_id
        .clone();

    fs::write(
        repository.join("a").join("a.go"),
        "package a\n\nfunc Value() int { return 3 }\n",
    )
    .unwrap();
    let incremental = engine.scan().unwrap();
    assert_eq!(incremental.languages, vec!["go"]);
    assert_eq!(incremental.changed.len(), 1);
    assert_eq!(incremental.changed[0].new, "a/a.go");
    assert_ne!(incremental.snapshot_id, full.snapshot_id);

    let (_, second_manifest) = engine.store().current().unwrap();
    let second_go = second_manifest.language("go").unwrap();
    let second_files = second_go.files.as_ref().unwrap();
    let second_a = second_files
        .iter()
        .find(|file| file.path == "a/a.go")
        .unwrap();
    let second_b = second_files
        .iter()
        .find(|file| file.path == "b/b.go")
        .unwrap();
    assert_ne!(second_a.object_id, first_a);
    assert_eq!(second_b.object_id, first_b);
}

fn index_go_fixture(root: &TempDirectory, path: &str, source: &str) -> Arcana {
    let repo = root.path.join("repo");
    let file = repo.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(repo.join("go.mod"), "module example.com/app\n\ngo 1.22\n").unwrap();
    fs::write(file, source).unwrap();
    let host = AdapterHost::new(helpers());
    Arcana::initialize_with_host_and_languages(&repo, host, &["go".into()])
        .unwrap()
        .0
}

#[test]
fn local_type_members_keep_their_own_container_and_callers() {
    let root = TempDirectory::new("local-members");
    let lex = index_go_fixture(
        &root,
        "main.go",
        r#"package app
func F(v any) int {
 type Data struct { Value int }
 type Getter interface { Get() int }
 x := v.(Data)
 return x.Value + v.(Getter).Get()
}
func G(v any) int {
 type Getter interface { Get() int }
 return v.(Getter).Get()
}
"#,
    );
    let lookup = SnapshotLookup::load(lex.store(), "CURRENT").unwrap();
    for (member, parent, caller, relation) in [
        ("Value@3:21", "Data@3:7", "F", "reads"),
        ("Get@4:26", "Getter@4:7", "F", "calls"),
        ("Get@9:26", "Getter@9:7", "G", "calls"),
    ] {
        let refs = lookup.refs(&format!("main.go::{member}"), 10).unwrap();
        for (edge, source) in [("defines", parent), (relation, caller)] {
            let expected = lookup.resolve(&format!("main.go::{source}")).unwrap();
            assert!(refs.iter().any(|r| matches!(r, LookupReference::Edge(e)
                if e.edge.relation == edge && e.edge.source == expected.node.id)));
        }
    }
}

#[test]
fn local_type_fields_keep_reads_and_writes_in_external_tests() {
    let root = TempDirectory::new("local-fields");
    let path = "client_test/client_test.go";
    let lex = index_go_fixture(
        &root,
        path,
        r#"package client_test
import "time"
type Key[T any] struct{ V T }
func F() {
 type Data struct {
  *Key[int]
  time.Time
  Value int
 }
 var v Data
 v.Key = nil
 v.Time = time.Time{}
 v.Value = 1
 _, _, _ = v.Key, v.Time, v.Value
}
"#,
    );
    let lookup = SnapshotLookup::load(lex.store(), "CURRENT").unwrap();
    let parent = lookup
        .resolve(&format!("{path}::Data@5:7"))
        .unwrap()
        .node
        .id;
    for field in ["Key@6:4", "Time@7:8", "Value@8:3"] {
        let refs = lookup.refs(&format!("{path}::{field}"), 10).unwrap();
        for relation in ["defines", "reads", "writes"] {
            assert!(
                refs.iter().any(|r| matches!(r, LookupReference::Edge(e)
                    if e.edge.relation == relation && (relation != "defines" || e.edge.source == parent))),
                "{field} missing {relation}"
            );
        }
    }
}

#[test]
fn shadowed_local_type_keeps_package_lookup_in_repeated_test_suffix_path() {
    let root = TempDirectory::new("shadowed-type");
    let lex = index_go_fixture(
        &root,
        "client_test_test/main.go",
        "package client\ntype Item string\nfunc F(n int) any {\n type Item int\n return Item(n)\n}\n",
    );
    let lookup = SnapshotLookup::load(lex.store(), "CURRENT").unwrap();
    let package = lookup
        .resolve("client_test_test/main.go::Item")
        .unwrap()
        .node;
    let selector = "client_test_test/main.go::Item@4:7";
    let local = lookup.resolve(selector).unwrap().node;
    assert_eq!(package.span.unwrap().start_line, 2);
    assert_eq!(local.name, "Item");
    assert_ne!(package.id, local.id);
    assert!(lookup.refs(selector, 10).unwrap().iter().any(|r| matches!(r,
        LookupReference::Edge(e) if e.edge.relation == "converts-to" && e.edge.target == local.id
    )));
}

#[test]
fn moving_local_type_in_a_closure_matches_a_full_rebuild() {
    let root = TempDirectory::new("move-local-type");
    let source = "package app\nfunc Run(n int) any {\n return func() any { type alias int\n return alias(n) }()\n}\n";
    let lex = index_go_fixture(&root, "main.go", source);
    let file = root.path.join("repo/main.go");
    let languages = ["go".to_owned()];
    fs::write(file, source.replace("type alias", "\n type alias")).unwrap();
    let scan = lex.scan().unwrap();
    assert_eq!(
        scan.snapshot_id,
        lex.rebuild(&languages).unwrap().snapshot_id
    );
}

#[test]
fn package_scoped_incremental_matches_full_changed_owner() {
    let root = unique_temp("source");
    let temporary = unique_temp("scope");
    write_test_file(&root, "go.mod", "module example.com/scoped\n\ngo 1.22\n");
    write_test_file(
        &root,
        "pkg/a.go",
        "package pkg\n\nimport \"example.com/scoped/dep\"\n\nfunc Changed() { dep.Helper() }\n",
    );
    write_test_file(&root, "pkg/b.go", "package pkg\n\nfunc Sibling() {}\n");
    write_test_file(&root, "dep/dep.go", "package dep\n\nfunc Helper() {}\n");
    write_test_file(
        &root,
        "unrelated/other.go",
        "package unrelated\n\nfunc Other() {}\n",
    );

    let adapter = GoAdapter::new(helpers());
    let mut expected = adapter
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.clone(),
            ..AdapterRequest::default()
        })
        .unwrap();
    expected.header.mode = Some("incremental".into());
    expected.header.changed_files = Some(vec!["pkg/a.go".into()]);
    expected.header.removed_files = Some(Vec::new());
    expected.header.shared_complete = Some(true);
    expected.restrict_incremental_ownership();
    expected.canonicalize().unwrap();

    let scoped = build_analysis_scope(
        &root,
        &temporary,
        "go",
        &["pkg/a.go".into(), "dep/dep.go".into()],
    )
    .unwrap();
    assert!(scoped.join("pkg/a.go").is_file());
    assert!(scoped.join("pkg/b.go").is_file());
    assert!(scoped.join("dep/dep.go").is_file());
    assert!(!scoped.join("unrelated/other.go").exists());

    let mut incremental = adapter
        .analyze(&AdapterRequest {
            language: "go".into(),
            mode: AdapterMode::Incremental,
            repository: scoped,
            changed_files: vec!["pkg/a.go".into()],
            ..AdapterRequest::default()
        })
        .unwrap();
    incremental.restrict_incremental_ownership();
    incremental.canonicalize().unwrap();
    incremental.validate().unwrap();

    let changed_owner = |analysis: &arcana_index::Analysis| {
        analysis
            .owned_records()
            .filter(|(_, owner)| owner.as_deref() == Some("pkg/a.go"))
            .map(|(record, _)| record.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(changed_owner(&incremental), changed_owner(&expected));

    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(temporary);
}

fn unique_temp(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "lexicon-go-incremental-{label}-{}-{nonce}",
        std::process::id()
    ))
}

fn write_test_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}
