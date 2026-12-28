use lexicon::languages::{for_path, language_enabled, owns_source};

#[test]
fn typescript_owns_existing_javascript_and_typescript_extensions() {
    for path in [
        "src/app.js",
        "src/view.jsx",
        "src/config.mjs",
        "src/legacy.cjs",
        "src/app.ts",
        "src/view.tsx",
        "src/config.mts",
        "src/legacy.cts",
        "src/component.svelte",
    ] {
        assert!(
            owns_source("typescript", path),
            "missing ownership for {path}"
        );
        assert_eq!(for_path(path), vec!["typescript"]);
    }
    assert!(!owns_source("typescript", "src/page.astro"));
}

#[test]
fn config_files_trigger_languages_without_becoming_sources() {
    assert_eq!(for_path("pyproject.toml"), vec!["python"]);
    assert!(!owns_source("python", "pyproject.toml"));
    assert_eq!(for_path("Cargo.toml"), vec!["rust"]);
    assert!(!owns_source("rust", "Cargo.toml"));
}

#[test]
fn generic_enablement_matches_go_registry_behavior() {
    assert_eq!(for_path("scripts/build.ps1"), vec!["generic-ps1"]);
    assert!(owns_source("generic-ps1", "scripts/build.ps1"));
    assert!(language_enabled("generic-ps1", &["generic".into()]));
    assert!(!language_enabled("generic-ps1", &["python".into()]));
}

#[test]
fn registry_routes_aliases_and_reports_path_hints_without_loading_frontends() {
    use lexicon::languages::{Grammar, adapter_for_alias, path_evidence, source};
    for (alias, owner) in [
        ("goLang", "go"),
        ("C++", "c-family"),
        ("C#", "csharp"),
        ("JavaScript", "typescript"),
        ("Svelte", "typescript"),
        ("blood", "blood"),
    ] {
        assert_eq!(adapter_for_alias(alias), Some(owner));
        assert_eq!(lexicon::verification_capabilities(alias).language, owner);
    }
    assert!(adapter_for_alias("unknown").is_none());
    assert!(path_evidence("opaque.bin").is_empty());
    for path in [
        "src/test/java/AppTest.java",
        "src/foo.spec.ts",
        "abc_test.go",
        "tests/model.blood",
        "tests/it.rs",
        "test_encoder.py",
    ] {
        let candidates = path_evidence(path);
        assert!(
            candidates.iter().any(|entry| entry.test_convention),
            "{path}"
        );
        assert!(candidates.iter().all(|entry| entry.source));
    }
    let cargo = path_evidence("pkg/Cargo.toml");
    assert_eq!(cargo.len(), 1);
    assert!(cargo[0].configuration);
    assert!(!cargo[0].source);
    assert!(!cargo[0].test_convention);
    assert_eq!(
        source("h", None).grammar_candidates,
        &[Grammar::C, Grammar::Cpp]
    );
    assert_eq!(source("h", Some("cpp")).grammar_candidates, &[Grammar::Cpp]);
}

#[test]
fn declared_test_facts_preserve_original_provenance_and_exclude_inferred_packages() {
    use lexicon::{
        EdgeRecord, FactRecord, NodeRecord,
        languages::{ProjectFact, project_fact},
    };
    let dependency = FactRecord::Edge(EdgeRecord {
        source: "crate".into(),
        target: "testlib".into(),
        owner: Some("package.blood".into()),
        relation: "depends-on".into(),
        attributes: Some(serde_json::json!({"category": "local", "source":"test_deps"})),
        span: None,
    });
    let Some(ProjectFact::TestDependency(edge)) = project_fact(&dependency) else {
        panic!("missing Blood test dependency");
    };
    assert_eq!(edge.owner.as_deref(), Some("package.blood"));
    let node = |attrs| {
        FactRecord::Node(NodeRecord {
            attributes: Some(attrs),
            content_id: None,
            id: "test-target".into(),
            kind: "module".into(),
            name: "smoke".into(),
            owner: None,
            path: "Cargo.toml".into(),
            qualified_name: "crate::smoke".into(),
            span: None,
        })
    };
    let target = node(serde_json::json!({"target_kind":"test", "package":"app"}));
    assert!(
        matches!(project_fact(&target), Some(ProjectFact::TestTarget(n)) if n.path == "Cargo.toml")
    );
    assert!(
        project_fact(&node(
            serde_json::json!({"blood_kind":"package","inferred":true})
        ))
        .is_none()
    );
    assert!(
        project_fact(&node(
            serde_json::json!({"dependency":true, "package":"foo"})
        ))
        .is_none()
    );
}
