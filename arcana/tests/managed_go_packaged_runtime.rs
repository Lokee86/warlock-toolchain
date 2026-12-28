use std::{fs, path::PathBuf, process::Command};

use arcana::managed::Arcana;
use arcana_index::{AdapterHost, AdapterRequest, FactRecord};

#[path = "../index/tests/support/mod.rs"]
mod support;
use support::TestDirectory;

#[test]
fn packaged_go_semantic_helper_runs_from_adapter_root() {
    let root = TestDirectory::new("go-packaged-runtime");
    let adapter_root = root.path.join("adapters");
    let helper_dir = adapter_root.join("go-semantic");
    let repository = root.path.join("repository");
    fs::create_dir_all(&helper_dir).unwrap();
    fs::create_dir_all(&repository).unwrap();

    let helper = helper_dir.join(format!(
        "lexicon-go-semantic{}",
        std::env::consts::EXE_SUFFIX
    ));
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../lexicon/adapters/go-semantic");
    let output = Command::new("go")
        .args(["build", "-trimpath", "-buildvcs=false", "-o"])
        .arg(&helper)
        .arg(".")
        .current_dir(source)
        .output()
        .expect("build packaged Go semantic helper");
    assert!(
        output.status.success(),
        "helper build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    fs::write(
        repository.join("go.mod"),
        "module example.com/packaged\n\ngo 1.22\n",
    )
    .unwrap();
    fs::write(
        repository.join("main.go"),
        "package packaged\n\nfunc Value() int { return 1 }\nfunc Run() int { f := Value; return f() }\n",
    )
    .unwrap();

    for dir in [
        ".devenv/state/go/pkg/mod/golang.org/x/tools@v0.40.0/cmd/fiximports/testdata/src/bad",
        ".devenv/state/generated",
        "gopath/pkg/mod/example.com/tools@v1.0.0/cmd",
        "vendor/example.com/invalid",
        "cmd/testdata/bad",
        "local-cache",
    ] {
        let dir = repository.join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("bad.go"), "// intentionally malformed fixture\n").unwrap();
    }
    fs::write(
        repository.join(".lexiconignore"),
        "/local-cache/\n/ignored.go\n",
    )
    .unwrap();

    let host = AdapterHost::new(&adapter_root);
    let request = AdapterRequest {
        language: "go".into(),
        repository,
        workers: 1,
        shards: 1,
        merge_fan_in: 2,
        ..AdapterRequest::default()
    };
    let analysis = host.analyze(&request).unwrap();

    assert_eq!(analysis.header.language, "go");
    assert_eq!(analysis.header.repository, "example.com/packaged");
    assert!(
        analysis
            .records
            .iter()
            .any(|r| matches!(r, FactRecord::Edge(e) if e.relation == "calls"))
    );

    fs::write(
        request.repository.join("ignored.go"),
        "package packaged\nfunc broken(\n",
    )
    .unwrap();
    fs::write(
        request.repository.join("local-cache/routes.go"),
        "malformed\nhttp.HandleFunc(\"/fixture\", handler)\n",
    )
    .unwrap();
    assert_eq!(host.analyze(&request).unwrap().records, analysis.records);

    fs::write(
        request.repository.join("routes.go"),
        r#"package packaged
func register(http interface{ HandleFunc(string, func() int) }) {
    http.HandleFunc("/visible", Run)
}
"#,
    )
    .unwrap();
    let (lex, _) = Arcana::initialize_with_host_and_languages(
        &request.repository,
        AdapterHost::new(&adapter_root),
        &["go".to_owned()],
    )
    .unwrap();
    let (_, snapshot) = lex.store().current().unwrap();
    let entry = snapshot.language("interstack").unwrap();
    let graph = lex.store().load_object(&entry.shared_object_id).unwrap();
    let has_route = |path: &str| {
        graph.records.iter().any(|r| {
        matches!(r, FactRecord::Node(n) if n.kind == "http-endpoint" && n.name.contains(path))
    })
    };
    assert!(has_route("/visible"));
    assert!(!has_route("/fixture"));

    fs::write(request.repository.join("broken.go"), "// no package\n").unwrap();
    let error = host.analyze(&request).unwrap_err().to_string();
    assert!(
        error.contains("structural analysis failed: parse broken.go"),
        "{error}"
    );
    assert!(!error.contains("too large"), "{error}");
}
