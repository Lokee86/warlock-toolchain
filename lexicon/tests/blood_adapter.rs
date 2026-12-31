//! Contract tests for the native Blood adapter.

mod support;

use std::collections::BTreeMap;

use lexicon::adapters::blood::BloodAdapter;
use lexicon::{AdapterHost, AdapterMode, AdapterRequest, FactRecord, FactStream, LanguageAdapter};

use support::TestDirectory;
use support::write;

fn fixture_workspace(root: &support::TestDirectory) {
    fixture_workspace_at(&root.path);
}

fn fixture_workspace_at(root: &std::path::Path) {
    write(
        root,
        "workspace.blood",
        "Workspace {\n    members: [\"pkg-a\", \"pkg-b\"],\n}\n",
    );
    write(
        root,
        "pkg-a/package.blood",
        "Package {\n    name: \"pkg-a\",\n    entry: \"main.blood\",\n    deps: [\"pkg-b\"],\n    test_deps: [\"pkg-test\"],\n}\n",
    );
    write(
        root,
        "pkg-a/main.blood",
        concat!(
            "namespace demo.core;\n",
            "\n",
            "@derive(Debug)\n",
            "struct Point {\n",
            "    x: f64,\n",
            "    y: f64,\n",
            "}\n",
            "\n",
            "enum Shape {\n",
            "    Circle,\n",
            "    Square,\n",
            "}\n",
            "\n",
            "const ORIGIN: Point = Point { x: 0.0, y: 0.0 };\n",
            "\n",
            "trait Drawable {\n",
            "    fn draw(self);\n",
            "}\n",
            "\n",
            "impl Drawable for Point {\n",
            "    fn draw(self) { }\n",
            "}\n",
            "\n",
            "impl Drawable for Shape {\n",
            "    fn draw(self) { }\n",
            "}\n",
            "\n",
            "service Auth {\n",
            "    fn login(user: string) -> bool;\n",
            "}\n",
            "\n",
            "layer App: Auth {\n",
            "    fn login(user: string) -> bool {\n",
            "        true\n",
            "    }\n",
            "}\n",
            "\n",
            "fn helper(p: Point) -> f64 needs { Auth } fails { NetError } {\n",
            "    let mut total: f64 = p.x;\n",
            "    total = total + p.y;\n",
            "    total\n",
            "}\n",
            "\n",
            "fn Point.area(self) -> f64 {\n",
            "    self.x * self.y\n",
            "}\n",
            "\n",
            "test \"helpers work\" provide { App } {\n",
            "    let p: Point = Point { x: 1.0, y: 2.0 };\n",
            "    helper(p);\n",
            "    demo.core.helper(p);\n",
            "    Point.area(p);\n",
            "    p.area();\n",
            "    let d: dyn Drawable = p;\n",
            "    d.draw();\n",
            "    p.debug();\n",
            "    let r = helper;\n",
            "    r(p);\n",
            "    stdlib.print(p);\n",
            "}\n",
        ),
    );
    // A .blood/ directory is the language's local compiler store: never scanned.
    write(
        root,
        "pkg-a/.blood/cache.blood",
        "namespace cached;\nfn ignored() {}\n",
    );
    // Plain subfolders without package.blood stay in the parent package.
    write(
        root,
        "pkg-a/sub/extra.blood",
        "namespace demo.extra;\nfn extra_fn() {}\n",
    );
    write(
        root,
        "pkg-b/package.blood",
        "Package {\n    name: \"pkg-b\",\n}\n",
    );
    write(
        root,
        "pkg-b/lib.blood",
        "namespace demo.lib;\nfn lib_fn() {}\n",
    );
}

fn analyze(root: &TestDirectory, workers: usize, shards: usize) -> lexicon::Analysis {
    analyze_repository(&root.path, &root.path.join("adapters"), workers, shards)
}

fn analyze_dir(repository: &std::path::Path) -> lexicon::Analysis {
    analyze_repository(repository, &repository.join("adapters"), 1, 1)
}

fn analyze_repository(
    repository: &std::path::Path,
    adapter_dir: &std::path::Path,
    workers: usize,
    shards: usize,
) -> lexicon::Analysis {
    let host = AdapterHost::new(adapter_dir.to_path_buf());
    host.analyze(&AdapterRequest {
        language: "blood".into(),
        repository: repository.to_path_buf(),
        workers,
        shards,
        merge_fan_in: 2,
        ..Default::default()
    })
    .unwrap()
}

fn node_ids_by_name(records: &[FactRecord], kind: &str, name: &str) -> Vec<String> {
    records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) if node.kind == kind && node.qualified_name == name => {
                Some(node.id.clone())
            }
            _ => None,
        })
        .collect()
}

fn node_id(records: &[FactRecord], kind: &str, qualified_name: &str) -> String {
    let ids = node_ids_by_name(records, kind, qualified_name);
    assert_eq!(
        ids.len(),
        1,
        "expected one {kind} node named {qualified_name:?}, found {ids:?}"
    );
    ids.into_iter().next().unwrap()
}

fn package_module_id(records: &[FactRecord], name: &str, dir: &str) -> String {
    let ids: Vec<String> = records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node)
                if node.kind == "module"
                    && node.qualified_name == name
                    && node.path == dir
                    && node
                        .attributes
                        .as_ref()
                        .and_then(|attrs| attrs.get("blood_kind"))
                        .and_then(|value| value.as_str())
                        == Some("package") =>
            {
                Some(node.id.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        ids.len(),
        1,
        "expected one package module {name:?} at {dir:?}, found {ids:?}"
    );
    ids.into_iter().next().unwrap()
}

fn external_module_id(records: &[FactRecord], name: &str) -> String {
    let ids: Vec<String> = records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node)
                if node.kind == "module"
                    && node.qualified_name == name
                    && node
                        .attributes
                        .as_ref()
                        .and_then(|attrs| attrs.get("external"))
                        .and_then(|value| value.as_bool())
                        == Some(true) =>
            {
                Some(node.id.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        ids.len(),
        1,
        "expected one external module {name:?}, found {ids:?}"
    );
    ids.into_iter().next().unwrap()
}

fn has_edge(records: &[FactRecord], source: &str, target: &str, relation: &str) -> bool {
    records.iter().any(|record| {
        matches!(
            record,
            FactRecord::Edge(edge)
                if edge.source == source && edge.target == target && edge.relation == relation
        )
    })
}

fn edges_from<'a>(
    records: &'a [FactRecord],
    source: &str,
    relation: &str,
) -> Vec<&'a lexicon::EdgeRecord> {
    records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Edge(edge) if edge.source == source && edge.relation == relation => {
                Some(edge)
            }
            _ => None,
        })
        .collect()
}

fn has_unresolved(records: &[FactRecord], source: &str, relation: &str, reason: &str) -> bool {
    records.iter().any(|record| {
        matches!(
            record,
            FactRecord::Unresolved(value)
                if value.source == source
                    && value.relation == relation
                    && value.reason == reason
        )
    })
}

fn file_node(records: &[FactRecord], path: &str) -> Option<String> {
    records.iter().find_map(|record| match record {
        FactRecord::Node(node) if node.kind == "file" && node.path == path => Some(node.id.clone()),
        _ => None,
    })
}

#[test]
fn overrides_edges_link_impl_and_layer_methods_to_contracts() {
    let root = TestDirectory::new("blood-overrides");
    fixture_workspace(&root);
    let analysis = analyze(&root, 1, 1);
    let records = &analysis.records;

    // `impl Drawable for Point`/`Shape` methods override the trait's `draw`.
    let trait_draw = node_id(records, "method", "demo.core.Drawable.draw");
    let point_draw = node_id(records, "method", "demo.core.Point.draw");
    let shape_draw = node_id(records, "method", "demo.core.Shape.draw");
    assert!(has_edge(records, &point_draw, &trait_draw, "overrides"));
    assert!(has_edge(records, &shape_draw, &trait_draw, "overrides"));

    // `layer App: Auth` method overrides the service operation.
    let layer_login = node_id(records, "method", "demo.core.App.login");
    let auth_login = node_id(records, "method", "demo.core.Auth.login");
    assert!(has_edge(records, &layer_login, &auth_login, "overrides"));

    // Inherent `fn Point.area` has no contract: no `overrides` edges.
    let area = node_id(records, "method", "demo.core.Point.area");
    assert!(edges_from(records, &area, "overrides").is_empty());
    // The trait declaration itself is never an overrides source.
    assert!(edges_from(records, &trait_draw, "overrides").is_empty());
}

#[test]
fn host_registers_blood_with_stable_fingerprint() {
    let root = TestDirectory::new("blood-register");
    let host = AdapterHost::new(root.path.join("adapters"));
    assert!(host.has_adapter("blood"));
    let first = host.fingerprint("blood").unwrap();
    let second = host.fingerprint("blood").unwrap();
    assert_eq!(first, second);
    assert!(first.starts_with("sha256:"));
    let adapter = BloodAdapter::new();
    assert_eq!(adapter.implementation_version(), "0.1.0");
}

#[test]
fn discovery_packages_files_and_dot_blood_exclusion() {
    let root = TestDirectory::new("blood-discovery");
    fixture_workspace(&root);
    let analysis = analyze(&root, 1, 1);

    assert!(file_node(&analysis.records, "pkg-a/main.blood").is_some());
    assert!(file_node(&analysis.records, "pkg-a/package.blood").is_some());
    assert!(file_node(&analysis.records, "workspace.blood").is_some());
    assert!(file_node(&analysis.records, "pkg-b/lib.blood").is_some());
    // `.blood/` compiler store contents are excluded entirely.
    for record in &analysis.records {
        if let FactRecord::Node(node) = record {
            assert!(
                !node.path.contains(".blood/"),
                "unexpected .blood/ path in record {node:?}"
            );
        }
    }
    // Package modules exist and own their files, including plain subfolders.
    let pkg_a = node_id(&analysis.records, "module", "pkg-a");
    let main_file = file_node(&analysis.records, "pkg-a/main.blood").unwrap();
    let sub_file = file_node(&analysis.records, "pkg-a/sub/extra.blood").unwrap();
    assert!(has_edge(&analysis.records, &pkg_a, &main_file, "contains"));
    assert!(has_edge(&analysis.records, &pkg_a, &sub_file, "contains"));
    let pkg_b = node_id(&analysis.records, "module", "pkg-b");
    let lib_file = file_node(&analysis.records, "pkg-b/lib.blood").unwrap();
    assert!(has_edge(&analysis.records, &pkg_b, &lib_file, "contains"));
}

fn module_at_path<'a>(records: &'a [FactRecord], path: &str) -> &'a lexicon::NodeRecord {
    let modules: Vec<_> = records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) if node.kind == "module" && node.path == path => Some(node),
            _ => None,
        })
        .collect();
    assert_eq!(
        modules.len(),
        1,
        "expected one module at {path:?}, found {modules:?}"
    );
    modules.into_iter().next().unwrap()
}

fn assert_member_workspace_ownership(records: &[FactRecord], prefix: &str) {
    let join = |relative: &str| {
        if prefix.is_empty() {
            relative.to_string()
        } else {
            format!("{prefix}/{relative}")
        }
    };
    let root = module_at_path(records, ".");
    let workspace = file_node(records, &join("workspace.blood")).unwrap();
    assert!(has_edge(records, &root.id, &workspace, "contains"));

    let widget = module_at_path(records, &join("pkg/widget"));
    let helpers = module_at_path(records, &join("pkg/helpers"));
    assert_eq!(widget.name, "widget");
    assert_eq!(helpers.name, "helpers");
    for module in [widget, helpers] {
        assert_eq!(
            module
                .attributes
                .as_ref()
                .and_then(|attributes| attributes.get("inferred"))
                .and_then(|value| value.as_bool()),
            Some(true),
            "member module {} should be inferred without a package.blood",
            module.path
        );
    }

    let widget_main = file_node(records, &join("pkg/widget/main.blood")).unwrap();
    let helpers_lib = file_node(records, &join("pkg/helpers/helpers.blood")).unwrap();
    assert!(has_edge(records, &widget.id, &widget_main, "contains"));
    assert!(has_edge(records, &helpers.id, &helpers_lib, "contains"));
    assert!(!has_edge(records, &root.id, &widget_main, "contains"));
    assert!(!has_edge(records, &root.id, &helpers_lib, "contains"));
}

fn member_workspace_fixture(root: &std::path::Path, prefix: &str) {
    let join = |relative: &str| {
        if prefix.is_empty() {
            relative.to_string()
        } else {
            format!("{prefix}/{relative}")
        }
    };
    write(
        root,
        &join("workspace.blood"),
        "Workspace {\n    members: [\"pkg/widget\", \"pkg/helpers\"],\n}\n",
    );
    write(
        root,
        &join("pkg/widget/main.blood"),
        "namespace demo.core;\nfn plus(x: i32) -> i32 { x + 1 }\n",
    );
    write(
        root,
        &join("pkg/helpers/helpers.blood"),
        "namespace helpers;\nfn data() -> i32 { 1 }\n",
    );
}

#[test]
fn workspace_root_members_without_manifests_keep_package_boundaries() {
    let root = TestDirectory::new("blood-root-members");
    member_workspace_fixture(&root.path, "");
    let analysis = analyze(&root, 1, 1);
    assert_member_workspace_ownership(&analysis.records, "");
}

#[test]
fn workspace_nested_members_without_manifests_keep_package_boundaries() {
    let root = TestDirectory::new("blood-nested-members");
    member_workspace_fixture(&root.path, "demo");
    let analysis = analyze(&root, 1, 1);
    assert_member_workspace_ownership(&analysis.records, "demo");
}

#[test]
fn package_deps_emit_depends_on_edges() {
    let root = TestDirectory::new("blood-deps");
    fixture_workspace(&root);
    let analysis = analyze(&root, 1, 1);

    let pkg_a = node_id(&analysis.records, "module", "pkg-a");
    let pkg_b = node_id(&analysis.records, "module", "pkg-b");
    assert!(has_edge(&analysis.records, &pkg_a, &pkg_b, "depends-on"));
    // test_deps targets without a local package get a synthetic external node.
    let external = node_id(&analysis.records, "module", "pkg-test");
    assert!(has_edge(&analysis.records, &pkg_a, &external, "depends-on"));
    let dep_edges = edges_from(&analysis.records, &pkg_a, "depends-on");
    assert_eq!(dep_edges.len(), 2);
    let attr = |edge: &&lexicon::EdgeRecord, key: &str| {
        edge.attributes
            .as_ref()
            .and_then(|attrs| attrs.get(key))
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let categories: Vec<String> = dep_edges
        .iter()
        .map(|edge| attr(edge, "category"))
        .collect();
    let sources: Vec<String> = dep_edges.iter().map(|edge| attr(edge, "source")).collect();
    assert!(categories.iter().any(|kind| kind == "local"));
    assert!(categories.iter().any(|kind| kind == "test"));
    assert!(sources.iter().any(|kind| kind == "deps"));
    assert!(sources.iter().any(|kind| kind == "test_deps"));
}

#[test]
fn structured_test_dep_preserves_test_provenance() {
    let root = TestDirectory::new("blood-structured-test-dep");
    write(
        &root.path,
        "workspace.blood",
        "Workspace { members: [\"pkg/widget\",\"pkg/helpers\"] }\n",
    );
    write(
        &root.path,
        "pkg/widget/main.blood",
        "namespace demo.core;\nfn plus(x: i32) -> i32 { x + 1 }\n",
    );
    write(
        &root.path,
        "pkg/helpers/helpers.blood",
        "namespace helpers;\nfn data() -> i32 { 1 }\n",
    );
    write(
        &root.path,
        "pkg/widget/package.blood",
        "Package {\n  name: \"sample-widget\",\n  entry: \"main.blood\",\n  test_deps: [Dep { name: \"verify\", source: .Blood }],\n}\n",
    );
    write(
        &root.path,
        "pkg/helpers/package.blood",
        "Package {\n name: \"helpers\",\n entry: \"helpers.blood\",\n}\n",
    );
    let analysis = analyze(&root, 1, 1);
    let records = &analysis.records;

    let widget = package_module_id(records, "sample-widget", "pkg/widget");
    package_module_id(records, "helpers", "pkg/helpers");
    let verify = external_module_id(records, "verify");
    let edges = edges_from(records, &widget, "depends-on");
    assert_eq!(edges.len(), 1, "structured test dep edges: {edges:?}");
    let edge = edges[0];
    assert_eq!(edge.target, verify);
    let attrs = edge.attributes.as_ref().unwrap();
    assert_eq!(attrs["category"], "test");
    assert_eq!(attrs["source"], "test_deps");
    assert_eq!(attrs["dev"], true);
    assert_eq!(attrs["path"], false);
    assert_eq!(edge.owner.as_deref(), Some("pkg/widget/package.blood"));

    let verify_node = records
        .iter()
        .find_map(|record| match record {
            FactRecord::Node(node) if node.id == verify => Some(node),
            _ => None,
        })
        .unwrap();
    assert_eq!(verify_node.path, "@dependencies/blood/verify");
    assert_eq!(
        verify_node.attributes.as_ref().unwrap()["blood_kind"],
        "external-package"
    );

    let test_dependencies = analysis
        .project_facts()
        .filter(|fact| matches!(fact, lexicon::languages::ProjectFact::TestDependency(_)))
        .count();
    assert_eq!(test_dependencies, 1);
}

#[test]
fn structured_sources_distinguish_local_and_external_origins() {
    let root = TestDirectory::new("blood-structured-origins");
    write(
        &root.path,
        "workspace.blood",
        "Workspace { members: [\"pkg/widget\",\"pkg/helpers\",\"pkg/verify\",\"pkg/bare\"] }\n",
    );
    for (dir, name) in [
        ("pkg/widget", "sample-widget"),
        ("pkg/helpers", "helpers"),
        ("pkg/verify", "verify"),
        ("pkg/bare", "bare"),
    ] {
        write(
            &root.path,
            &format!("{dir}/main.blood"),
            &format!("namespace {name};\nfn run() -> i32 {{ 1 }}\n"),
        );
        write(
            &root.path,
            &format!("{dir}/package.blood"),
            &format!("Package {{\n  name: \"{name}\",\n  entry: \"main.blood\",\n}}\n"),
        );
    }
    write(
        &root.path,
        "pkg/widget/package.blood",
        concat!(
            "Package {\n",
            "  name: \"sample-widget\",\n",
            "  entry: \"main.blood\",\n",
            "  deps: [\n",
            "    \"helpers\",\n",
            "    Dep { name: \"bare\" },\n",
            "    // Use the local checkout here.\n",
            "    Dep { name: \"verify\", // local alias\n",
            "      source: .Path { // package-relative path\n",
            "        path: \"../verify\" } },\n",
            "  ],\n",
            "  test_deps: [\n",
            "    Dep { name: \"verify\", source: .Blood },\n",
            "    Dep { name: \"helpers\", source: .Git { url: \"https://example.com/helpers.git\", tag: \"v1.0.0\" } },\n",
            "  ],\n",
            "}\n",
        ),
    );
    let analysis = analyze(&root, 1, 1);
    let records = &analysis.records;

    let widget = package_module_id(records, "sample-widget", "pkg/widget");
    let local_helpers = package_module_id(records, "helpers", "pkg/helpers");
    let local_bare = package_module_id(records, "bare", "pkg/bare");
    let local_verify = package_module_id(records, "verify", "pkg/verify");
    let external_helpers = external_module_id(records, "helpers");
    let external_verify = external_module_id(records, "verify");
    assert_ne!(local_helpers, external_helpers);
    assert_ne!(local_verify, external_verify);

    let edges = edges_from(records, &widget, "depends-on");
    assert_eq!(edges.len(), 5, "dependency edges: {edges:?}");
    assert!(!has_unresolved(
        records,
        &widget,
        "depends-on",
        "unsupported-form"
    ));
    let edge = |target: &str, source: &str| {
        edges
            .iter()
            .find(|edge| {
                edge.target == target && edge.attributes.as_ref().unwrap()["source"] == source
            })
            .copied()
            .unwrap_or_else(|| panic!("missing {source} edge to {target}"))
    };

    let string_local = edge(&local_helpers, "deps");
    assert_eq!(
        string_local.attributes.as_ref().unwrap()["category"],
        "local"
    );
    assert_eq!(string_local.attributes.as_ref().unwrap()["path"], false);

    let path_local = edge(&local_verify, "deps");
    assert_eq!(path_local.attributes.as_ref().unwrap()["category"], "local");
    assert_eq!(path_local.attributes.as_ref().unwrap()["path"], true);
    assert_eq!(path_local.attributes.as_ref().unwrap()["dev"], false);

    let bare_local = edge(&local_bare, "deps");
    assert_eq!(bare_local.attributes.as_ref().unwrap()["category"], "local");
    assert_eq!(bare_local.attributes.as_ref().unwrap()["path"], false);
    assert_eq!(bare_local.attributes.as_ref().unwrap()["dev"], false);

    let blood_external = edge(&external_verify, "test_deps");
    assert_eq!(
        blood_external.attributes.as_ref().unwrap()["category"],
        "test"
    );
    assert_eq!(blood_external.attributes.as_ref().unwrap()["path"], false);
    assert_eq!(blood_external.attributes.as_ref().unwrap()["dev"], true);

    let git_external = edge(&external_helpers, "test_deps");
    assert_eq!(
        git_external.attributes.as_ref().unwrap()["category"],
        "test"
    );
    assert_eq!(git_external.attributes.as_ref().unwrap()["path"], false);
    assert_eq!(git_external.attributes.as_ref().unwrap()["dev"], true);

    assert!(
        edges.iter().all(|edge| edge.target != local_verify
            || edge.attributes.as_ref().unwrap()["source"] == "deps")
    );
    assert!(edges.iter().all(|edge| edge.target != local_helpers
        || edge.attributes.as_ref().unwrap()["source"] == "deps"));
    assert!(edges.iter().all(|edge| edge.target != external_verify
        || edge.attributes.as_ref().unwrap()["source"] == "test_deps"));
    assert!(edges.iter().all(|edge| edge.target != external_helpers
        || edge.attributes.as_ref().unwrap()["source"] == "test_deps"));
}

#[test]
fn ambiguous_names_need_an_explicit_path_and_escapes_resolve_before_lookup() {
    let root = TestDirectory::new("blood-ambiguous-names");
    for (dir, name) in [("a", "helpers"), ("b", "helpers"), ("x62", "wrong")] {
        write(
            &root.path,
            &format!("pkg/{dir}/package.blood"),
            &format!("Package {{ name: \"{name}\", entry: \"main.blood\" }}\n"),
        );
        write(
            &root.path,
            &format!("pkg/{dir}/main.blood"),
            "fn data() {}\n",
        );
    }
    write(&root.path, "pkg/widget/main.blood", "fn run() {}\n");
    let manifest = "pkg/widget/package.blood";
    for name in [r#""helpers""#, r#"Dep { name: "help\u{65}rs" }"#] {
        write(
            &root.path,
            manifest,
            &format!("Package {{ name: \"widget\", entry: \"main.blood\", deps: [{name}] }}\n"),
        );
        let records = analyze(&root, 1, 1).records;
        let widget = package_module_id(&records, "widget", "pkg/widget");
        assert!(edges_from(&records, &widget, "depends-on").is_empty());
        assert!(has_unresolved(
            &records,
            &widget,
            "depends-on",
            "ambiguous-target"
        ));
    }
    write(
        &root.path,
        manifest,
        r#"Package { name: "widget", entry: "main.blood",
            deps: [Dep { name: "helpers", source: .Path { path: "../\x62" } }]
        }"#,
    );
    let records = analyze(&root, 1, 1).records;
    let widget = package_module_id(&records, "widget", "pkg/widget");
    let target = package_module_id(&records, "helpers", "pkg/b");
    let edges = edges_from(&records, &widget, "depends-on");
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].target, target);
}

#[test]
fn unsupported_dep_forms_emit_unresolved_evidence() {
    let root = TestDirectory::new("blood-unsupported-deps");
    write(
        &root.path,
        "pkg/widget/main.blood",
        "namespace demo.core;\nfn plus(x: i32) -> i32 { x + 1 }\n",
    );
    write(
        &root.path,
        "pkg/widget/package.blood",
        concat!(
            "Package {\n",
            "  name: \"bad-deps\",\n",
            "  entry: \"main.blood\",\n",
            "  deps: [\n",
            "    \"good-dep\",\n",
            "    Dep { name: dynamic_name, source: .Blood },\n",
            "    Dep { name: \"bad-path\", source: .Path { path: dynamic_path } },\n",
            "    Dep { name: \"unknown-source\", source: .Registry },\n",
            "    Dep { name: \"bad-git\", source: .Git { url: dynamic_url } },\n",
            "    Dep { name },\n",
            "    Other { name: \"x\" },\n",
            "    Dep { name: \"spread\", source: .Blood, ..base },\n",
            "    Dep { name: \"duplicate\", source: .Blood, source: .Blood },\n",
            "    Dep { name: \"dup-path\", source: .Path { path: \"../widget\", path: dynamic_path } },\n",
            "    Dep { name: \"dup-git\", source: .Git { url: \"repo\", branch: \"main\", branch: other } },\n",
            "    Dep { name: \"invalid\\q\", source: .Blood },\n",
            "    Dep { name: \"absent\", source: .Path { path: \"../absent\" } },\n",
            "  ],\n",
            "  test_deps: compute_deps(),\n",
            "}\n",
        ),
    );
    let analysis = analyze(&root, 1, 1);
    let records = &analysis.records;

    let widget = package_module_id(records, "bad-deps", "pkg/widget");
    let good_dep = external_module_id(records, "good-dep");
    let edges = edges_from(records, &widget, "depends-on");
    assert_eq!(
        edges.len(),
        1,
        "only the static dependency emits an edge: {edges:?}"
    );
    assert_eq!(edges[0].target, good_dep);

    let unresolved: Vec<&lexicon::UnresolvedRecord> = records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Unresolved(value)
                if value.source == widget
                    && value.relation == "depends-on"
                    && value.reason == "unsupported-form" =>
            {
                Some(value)
            }
            _ => None,
        })
        .collect();
    assert_eq!(unresolved.len(), 12, "unsupported records: {unresolved:?}");
    assert!(has_unresolved(
        records,
        &widget,
        "depends-on",
        "missing-target"
    ));
    assert!(
        unresolved
            .iter()
            .any(|value| value.expression.contains("Dep { name: dynamic_name")),
        "expected dynamic Dep record evidence"
    );
}

#[test]
fn declarations_namespaces_and_stable_ids_across_checkout_paths() {
    let first_root = TestDirectory::new("blood-ids-a");
    let second_root = TestDirectory::new("blood-ids-b");
    // Same layout and basename under different absolute checkout paths.
    let first_dir = first_root.path.join("checkout-a").join("repo");
    let second_dir = second_root.path.join("checkout-b").join("repo");
    fixture_workspace_at(&first_dir);
    fixture_workspace_at(&second_dir);
    let first = analyze_dir(&first_dir);
    let second = analyze_dir(&second_dir);

    for analysis in [&first, &second] {
        // Namespaces, types, functions, methods, tests, constants.
        node_id(&analysis.records, "namespace", "demo.core");
        node_id(&analysis.records, "type", "demo.core.Point");
        node_id(&analysis.records, "type", "demo.core.Shape");
        node_id(&analysis.records, "trait", "demo.core.Drawable");
        node_id(&analysis.records, "interface", "demo.core.Auth");
        node_id(&analysis.records, "module", "demo.core.App");
        node_id(&analysis.records, "function", "demo.core.helper");
        node_id(&analysis.records, "method", "demo.core.Point.area");
        node_id(&analysis.records, "method", "demo.core.Point.draw");
        node_id(&analysis.records, "test", "demo.core.test.helpers work");
        node_id(&analysis.records, "constant", "demo.core.ORIGIN");
        node_id(&analysis.records, "constant", "demo.core.Shape.Circle");
        node_id(&analysis.records, "field", "demo.core.Point.x");
    }

    // Canonical identity must not include the checkout path: same relative
    // layout produces identical node IDs and identical serialized facts.
    let canonical = |analysis: &lexicon::Analysis| {
        let mut header = analysis.header.clone();
        header.repository = "repo".into();
        FactStream {
            header,
            records: analysis.records.clone(),
        }
        .canonical_jsonl()
        .unwrap()
    };
    assert_eq!(canonical(&first), canonical(&second));
}

#[test]
fn implements_references_and_call_shapes() {
    let root = TestDirectory::new("blood-calls");
    fixture_workspace(&root);
    let analysis = analyze(&root, 1, 1);
    let records = &analysis.records;

    // `impl Drawable for Point` / `impl Drawable for Shape`.
    let point = node_id(records, "type", "demo.core.Point");
    let shape = node_id(records, "type", "demo.core.Shape");
    let drawable = node_id(records, "trait", "demo.core.Drawable");
    assert!(has_edge(records, &point, &drawable, "implements"));
    assert!(has_edge(records, &shape, &drawable, "implements"));
    // `layer App: Auth` implements the service.
    let app = node_id(records, "module", "demo.core.App");
    let auth = node_id(records, "interface", "demo.core.Auth");
    assert!(has_edge(records, &app, &auth, "implements"));

    let helper = node_id(records, "function", "demo.core.helper");
    let test = node_id(records, "test", "demo.core.test.helpers work");
    // needs { Auth } references the service; fails { NetError } is honest
    // unresolved evidence (NetError is not declared).
    assert!(has_edge(records, &helper, &auth, "references"));
    assert!(has_unresolved(
        records,
        &helper,
        "references",
        "external-target"
    ));
    // provide { App } references the layer.
    assert!(has_edge(records, &test, &app, "references"));

    // Definite calls: in-namespace `helper(p)`, qualified `demo.core.helper`,
    // static `Point.area(p)`, typed receiver `p.area()`.
    let area = node_id(records, "method", "demo.core.Point.area");
    let calls: Vec<&String> = edges_from(records, &test, "calls")
        .iter()
        .map(|edge| &edge.target)
        .collect();
    assert!(calls.contains(&&helper), "expected definite call to helper");
    assert!(
        calls.contains(&&area),
        "expected definite call to Point.area"
    );

    // `d.draw()` with `d: dyn Drawable` fans out to every local implementor
    // (plus the trait declaration) as possible-calls.
    let possible: Vec<&String> = edges_from(records, &test, "possible-calls")
        .iter()
        .map(|edge| &edge.target)
        .collect();
    let point_draw = node_id(records, "method", "demo.core.Point.draw");
    let shape_draw = node_id(records, "method", "demo.core.Shape.draw");
    assert!(possible.contains(&&point_draw));
    assert!(possible.contains(&&shape_draw));
    // possible-calls never overlap with definite calls for this call site.
    assert!(!calls.contains(&&point_draw));
}

#[test]
fn reads_writes_and_unresolved_honesty() {
    let root = TestDirectory::new("blood-flow");
    fixture_workspace(&root);
    let analysis = analyze(&root, 1, 1);
    let records = &analysis.records;

    // `total = total + p.y` writes the local, reads the local and the field.
    let helper = node_id(records, "function", "demo.core.helper");
    let writes = edges_from(records, &helper, "writes");
    let reads = edges_from(records, &helper, "reads");
    assert!(!writes.is_empty(), "expected writes from helper");
    let field_y = node_id(records, "field", "demo.core.Point.y");
    assert!(reads.iter().any(|edge| edge.target == field_y));

    // Unannotated receivers and external calls produce unresolved records.
    let test = node_id(records, "test", "demo.core.test.helpers work");
    assert!(has_unresolved(records, &test, "calls", "dynamic-target"));
    assert!(has_unresolved(records, &test, "calls", "external-target"));
    // `p.debug()` hits a @derive-generated member of Point.
    assert!(has_unresolved(records, &test, "calls", "generated-target"));
}

#[test]
fn malformed_sources_remain_resilient_unresolved_evidence() {
    let root = TestDirectory::new("blood-malformed");
    write(
        &root.path,
        "package.blood",
        "Package {\n    name: \"bad\",\n}\n",
    );
    write(
        &root.path,
        "good.blood",
        "namespace demo.good;\nfn ok() {}\n",
    );
    write(
        &root.path,
        "bad.blood",
        "namespace demo.bad;\nfn broken( {\n    let x = ;\n",
    );

    let analysis = analyze(&root, 1, 1);
    // The scan completes, good items still resolve, and the broken file
    // records explicit unresolved evidence instead of aborting the run.
    node_id(&analysis.records, "function", "demo.good.ok");
    let bad_file = file_node(&analysis.records, "bad.blood").unwrap();
    assert!(
        analysis.records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(value) if value.source == bad_file
        )),
        "expected unresolved evidence for bad.blood"
    );
}

#[test]
fn deterministic_across_worker_and_shard_counts() {
    let root = TestDirectory::new("blood-determinism");
    fixture_workspace(&root);
    let serial = analyze(&root, 1, 1);
    let parallel = analyze(&root, 4, 4);
    let canonical = |analysis: &lexicon::Analysis| {
        FactStream {
            header: analysis.header.clone(),
            records: analysis.records.clone(),
        }
        .canonical_jsonl()
        .unwrap()
    };
    assert_eq!(canonical(&serial), canonical(&parallel));
}

#[test]
fn incremental_records_match_full_analysis_for_changed_file() {
    let root = TestDirectory::new("blood-incremental");
    fixture_workspace(&root);
    let host = AdapterHost::new(root.path.join("adapters"));
    let request = |mode: AdapterMode, changed: Vec<String>, removed: Vec<String>| AdapterRequest {
        language: "blood".into(),
        mode,
        repository: root.path.clone(),
        changed_files: changed,
        removed_files: removed,
        workers: 1,
        shards: 1,
        merge_fan_in: 2,
    };

    let full = host
        .analyze(&request(AdapterMode::Full, Vec::new(), Vec::new()))
        .unwrap();
    let incremental = host
        .analyze(&request(
            AdapterMode::Incremental,
            vec!["pkg-a/main.blood".into()],
            vec!["pkg-b/lib.blood".into()],
        ))
        .unwrap();

    assert_eq!(incremental.header.mode.as_deref(), Some("incremental"));
    assert_eq!(
        incremental.header.changed_files,
        Some(vec!["pkg-a/main.blood".to_string()])
    );
    assert_eq!(
        incremental.header.removed_files,
        Some(vec!["pkg-b/lib.blood".to_string()])
    );
    assert_eq!(incremental.header.shared_complete, Some(true));

    // Every surviving file-owned record belongs to the changed file.
    for record in &incremental.records {
        let owner = match record {
            FactRecord::Node(node) => node.owner.as_deref(),
            FactRecord::Edge(edge) => edge.owner.as_deref(),
            FactRecord::Unresolved(value) => value.owner.as_deref(),
        };
        assert!(
            owner.is_none() || owner == Some("pkg-a/main.blood"),
            "unexpected record owner {owner:?} in incremental analysis"
        );
    }

    // Records owned by the changed file are identical to the full analysis.
    let owned = |analysis: &lexicon::Analysis| -> BTreeMap<String, String> {
        analysis
            .records
            .iter()
            .filter_map(|record| {
                let (key, owner) = match record {
                    FactRecord::Node(node) => (format!("node:{}", node.id), node.owner.as_deref()),
                    FactRecord::Edge(edge) => (
                        format!("edge:{}:{}:{}", edge.source, edge.relation, edge.target),
                        edge.owner.as_deref(),
                    ),
                    FactRecord::Unresolved(value) => (
                        format!(
                            "unresolved:{}:{}:{}",
                            value.source, value.relation, value.expression
                        ),
                        value.owner.as_deref(),
                    ),
                };
                (owner == Some("pkg-a/main.blood")).then_some(key)
            })
            .map(|key| (key.clone(), key))
            .collect()
    };
    assert_eq!(owned(&full), owned(&incremental));
}
#[test]
fn qualified_layers_variant_ctors_and_pattern_bindings() {
    // Real-corpus idioms (undermind/bsoup): dotted layer names, layer/service
    // constructor calls, qualified enum-variant constructors, destructuring
    // patterns, `is` patterns, and `let x = Type.method(..)` type inference.
    let root = TestDirectory::new("blood-qualified");
    write(
        &root.path,
        "package.blood",
        "Package {\n    name: \"svc\",\n}\n",
    );
    write(
        &root.path,
        "src/main.blood",
        concat!(
            "namespace demo.svc;\n",
            "\n",
            "service PortProbe {\n",
            "    fn probe(port: u16) -> Probe;\n",
            "}\n",
            "\n",
            "enum Probe { Taken, Free }\n",
            "\n",
            "layer PortProbe.Taken(move ports: Vec<u16>): PortProbe {\n",
            "    fn probe(port: u16) -> Probe { .Taken }\n",
            "}\n",
            "\n",
            "enum Rule {\n",
            "    Exactly { text: str }\n",
            "}\n",
            "\n",
            "struct Soup {\n",
            "    html: str,\n",
            "}\n",
            "\n",
            "fn Soup.parse(html: str) -> Soup { Soup { html } }\n",
            "fn Soup.root(self) -> u64 { 0 }\n",
            "fn bounds(c: u8, i: u8) -> u8 { c + i }\n",
            "fn read() -> Probe { .Free }\n",
            "\n",
            "fn exercise(html: str, maybe: Probe) -> u64 needs { PortProbe } {\n",
            "    let s = Soup.parse(html)?\n",
            "    let root = s.root()\n",
            "    let (from, to) = bounds(1, 2)\n",
            "    let total = from + to\n",
            "    let .Some(m) = maybe else { return 0 }\n",
            "    if read() is .Some(v) { m == v }\n",
            "    match root {\n",
            "        .Data { count } => count,\n",
            "        Wrapper { inner: i } => i,\n",
            "        other => 0,\n",
            "    }\n",
            "    for (k, v2) in entries { }\n",
            "    let probe = PortProbe.Taken([])\n",
            "    let rule = Rule.Exactly(\"x\".clone())\n",
            "    let matched = match rule {\n",
            "        Rule.Exactly => 1,\n",
            "        _ => 0,\n",
            "    }\n",
            "    let p = PortProbe.probe(8080)\n",
            "    root\n",
            "}\n",
        ),
    );
    let analysis = analyze_dir(&root.path);
    let records = &analysis.records;

    // The layer keeps its qualified declared name, including methods.
    let layer = node_id(records, "module", "demo.svc.PortProbe.Taken");
    let layer_probe = node_id(records, "method", "demo.svc.PortProbe.Taken.probe");
    let service_probe = node_id(records, "method", "demo.svc.PortProbe.probe");
    let service = node_id(records, "interface", "demo.svc.PortProbe");
    assert!(has_edge(records, &layer, &service, "implements"));

    let exercise = node_id(records, "function", "demo.svc.exercise");
    let calls: Vec<String> = edges_from(records, &exercise, "calls")
        .iter()
        .map(|edge| edge.target.clone())
        .collect();
    let possible: Vec<String> = edges_from(records, &exercise, "possible-calls")
        .iter()
        .map(|edge| edge.target.clone())
        .collect();

    // `PortProbe.Taken([])` is a constructor call to the dotted layer name.
    assert!(calls.contains(&layer), "expected calls -> PortProbe.Taken");
    // `Rule.Exactly(..)` constructs the enum variant.
    let variant = node_id(records, "constant", "demo.svc.Rule.Exactly");
    assert!(calls.contains(&variant), "expected calls -> Rule.Exactly");
    // `Rule.Exactly` in pattern position references the same variant.
    assert!(has_edge(records, &exercise, &variant, "references"));
    // `let s = Soup.parse(html)?` infers `s: Soup` from the declared return
    // type, so `s.root()` is a definite call.
    let soup_root = node_id(records, "method", "demo.svc.Soup.root");
    let soup_parse = node_id(records, "method", "demo.svc.Soup.parse");
    assert!(calls.contains(&soup_root), "expected calls -> Soup.root");
    assert!(calls.contains(&soup_parse), "expected calls -> Soup.parse");
    // `PortProbe.probe(8080)` dispatches to the service declaration and its
    // only local provider.
    assert!(possible.contains(&service_probe));
    assert!(possible.contains(&layer_probe));

    // Destructuring/`is`/`match`/`for` patterns bind real locals.
    for name in ["from", "to", "m", "v", "count", "i", "other", "k", "v2"] {
        assert!(
            !node_ids_by_name(records, "variable", name).is_empty(),
            "expected variable node for pattern binding {name}"
        );
        assert!(
            !records.iter().any(|record| matches!(
                record,
                FactRecord::Unresolved(record)
                    if record.expression == name && record.reason == "external-target"
            )),
            "pattern binding {name} must not read as external-symbol"
        );
    }
}

fn builtin_fixture_workspace(root: &std::path::Path) {
    write(root, "package.blood", "Package {\n    name: \"flow\",\n}\n");
    write(
        root,
        "src/main.blood",
        concat!(
            "namespace demo.flow;\n",
            "\n",
            "struct Edge {\n",
            "    src_symbol: str,\n",
            "    weight: u64,\n",
            "}\n",
            "\n",
            "fn make_edge() -> Edge { Edge { src_symbol: \"a\", weight: 1 } }\n",
            "fn Edge.bump(self) -> u64 { self.weight + 1 }\n",
            "fn Edge.dupe(self) -> Self { self }\n",
            "\n",
            "struct Boom {\n",
            "    msg: str,\n",
            "}\n",
            "fn fallible() -> Edge fails { Boom } { Edge { src_symbol: \"b\", weight: 2 } }\n",
            "\n",
            "fn flow(items: Vec<Edge>, rows: [Edge], name: str, probe: Option<Edge>) -> u64 fails { Boom } {\n",
            "    let mut total: u64 = 0\n",
            "    let _ = make_edge()\n",
            "    for e in items {\n",
            "        total = total + e.weight\n",
            "        e.bump()\n",
            "    }\n",
            "    // A second binding of the same name re-resolves instead of wiping it.\n",
            "    for e in rows {\n",
            "        total = total + e.weight\n",
            "    }\n",
            "    for edge in rows {\n",
            "        total = total + edge.weight\n",
            "    }\n",
            "    for m in move items {\n",
            "        total = total + m.weight\n",
            "    }\n",
            "    let second = items[0]\n",
            "    total = total + second.weight\n",
            "    let .Some(hit) = probe else {\n",
            "        return 0\n",
            "    }\n",
            "    total = total + hit.weight\n",
            "    hit.src_symbol.clone()\n",
            "    match (try fallible()) {\n",
            "        .Ok(got) => total = total + got.weight,\n",
            "        .Err(boom) => total = total + boom.msg.len(),\n",
            "    }\n",
            "    let made = Edge.new()\n",
            "    made.bump()\n",
            "    let cur = std.json.Cursor.new(name)\n",
            "    cur.to_str()\n",
            "    for _ in items { }\n",
            "    let s: str = name\n",
            "    s.len()\n",
            "    name.clone()\n",
            "    let v: Vec<Edge> = items\n",
            "    v.is_empty()\n",
            "    probe.unwrap()\n",
            "    Set.new()\n",
            "    Map.new()\n",
            "    std.sys.Clock.now()\n",
            "    try {\n",
            "        fail \"x\"\n",
            "    } catch {\n",
            "        Err(db_err) => db_err.len(),\n",
            "        _ => 0,\n",
            "    }\n",
            "    let fresh = make_edge()\n",
            "    fresh.bump()\n",
            "    let alias = fresh\n",
            "    alias.bump()\n",
            "    let score_map: Map<str, i64> = Map.new()\n",
            "    let refs = score_map.lookup(name) ?? 0i64\n",
            "    refs.to_f64()\n",
            "    let st = try { std.sys.Fs.lstat(name)? } catch { _ => return 0 }\n",
            "    st.len\n",
            "    s.name.clone()\n",
            "    hit.bogus.m()\n",
            "    total\n",
            "}\n",
        ),
    );
}

#[test]
fn scalar_and_prelude_types_never_emit_external_symbol() {
    // `str`, `u64`, `Vec<Edge>`, `[Edge]`, `Option<Edge>`, `Self` are all
    // builtin/self types: no `references / external-symbol` records (rust
    // adapter parity), while generic arguments still produce real edges.
    let root = TestDirectory::new("blood-scalars");
    builtin_fixture_workspace(&root.path);
    let analysis = analyze_dir(&root.path);
    let records = &analysis.records;

    assert!(
        !records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(value)
                if value.relation == "references" && value.reason == "external-target"
        )),
        "builtin type annotations must not produce references/external-symbol"
    );

    // `Self` in `fn Edge.dupe(self) -> Self` references the enclosing type.
    let edge_type = node_id(records, "type", "demo.flow.Edge");
    let dupe = node_id(records, "method", "demo.flow.Edge.dupe");
    assert!(has_edge(records, &dupe, &edge_type, "references"));

    // `Vec<Edge>` / `Option<Edge>` annotations reference the argument type.
    let flow = node_id(records, "function", "demo.flow.flow");
    assert!(has_edge(records, &flow, &edge_type, "references"));

    // Builtin/stdlib call targets classify as `builtin-target` (rust parity).
    assert!(has_unresolved(records, &flow, "calls", "builtin-target"));
    assert!(
        !records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(value)
                if value.source == flow && value.relation == "calls"
                    && value.reason == "unresolved-symbol"
        )),
        "typed builtin receivers must not report untyped-receiver"
    );
}

#[test]
fn wildcard_catch_and_for_in_bindings_resolve_cleanly() {
    let root = TestDirectory::new("blood-patterns");
    builtin_fixture_workspace(&root.path);
    let analysis = analyze_dir(&root.path);
    let records = &analysis.records;
    let flow = node_id(records, "function", "demo.flow.flow");

    // `_` discards (`let _ =`, `for _ in`, catch arm) bind and read nothing.
    assert!(
        !records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(value) if value.expression == "_"
        )),
        "wildcard `_` must not produce unresolved records"
    );

    // `catch { Err(db_err) => ... }` binds `db_err` as a local.
    assert!(
        !node_ids_by_name(records, "variable", "db_err").is_empty(),
        "catch pattern must bind db_err"
    );
    assert!(
        !records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(value)
                if value.expression == "db_err" && value.reason == "external-target"
        )),
        "catch-bound db_err must not read as external-symbol"
    );

    // `for e in items` over `Vec<Edge>` types `e` as `Edge`: `e.weight` reads
    // the declared field and `e.bump()` is a definite call.
    let weight = node_id(records, "field", "demo.flow.Edge.weight");
    let bump = node_id(records, "method", "demo.flow.Edge.bump");
    let reads: Vec<String> = edges_from(records, &flow, "reads")
        .iter()
        .map(|edge| edge.target.clone())
        .collect();
    assert!(
        reads.contains(&weight),
        "for-in element field access must read Edge.weight"
    );
    let calls: Vec<String> = edges_from(records, &flow, "calls")
        .iter()
        .map(|edge| edge.target.clone())
        .collect();
    // `e.bump()`, `edge.bump()`-style element calls, and `fresh.bump()` via
    // `let fresh = make_edge()` return-type inference all dispatch.
    assert!(
        calls.contains(&bump),
        "typed element receiver must call Edge.bump"
    );
}

#[test]
fn pattern_container_index_and_redeclared_bindings_propagate() {
    let root = TestDirectory::new("blood-containers");
    builtin_fixture_workspace(&root.path);
    let analysis = analyze_dir(&root.path);
    let records = &analysis.records;
    let flow = node_id(records, "function", "demo.flow.flow");

    // Redeclared `for e in rows`, `let second = items[0]`, `move items`,
    // `.Some(hit)`/`.Ok(got)`/`.Err(boom)` arms all bind typed locals.
    for name in [
        "e", "second", "m", "hit", "got", "boom", "made", "cur", "alias",
    ] {
        assert!(
            !node_ids_by_name(records, "variable", name).is_empty(),
            "{name} must be bound as a local"
        );
    }
    // No resolved-typed binding may leak a read as external.
    for text in [
        "e.weight",
        "second.weight",
        "m.weight",
        "hit.weight",
        "got.weight",
    ] {
        assert!(
            !records.iter().any(|record| matches!(
                record,
                FactRecord::Unresolved(value)
                    if value.expression == text && value.relation == "reads"
            )),
            "{text} must resolve to a declared field read"
        );
    }

    // `.Err(boom)` on `try fallible()` draws the `fails { Boom }` type, so
    // `boom.msg.len()` resolves `boom.msg` to `str` — a builtin target, not
    // an untyped/external receiver.
    assert!(
        records.iter().any(|record| matches!(
            record,
            FactRecord::Unresolved(value)
                if value.expression == "boom.msg.len()"
                    && value.reason == "builtin-target"
        )),
        "catch-Err binding must type boom as the fails type"
    );

    // `let made = Edge.new()` binds `made: Edge` via the constructor
    // convention, so `made.bump()` is a definite call.
    let bump = node_id(records, "method", "demo.flow.Edge.bump");
    let calls: Vec<String> = edges_from(records, &flow, "calls")
        .iter()
        .map(|edge| edge.target.clone())
        .collect();
    assert!(
        calls.contains(&bump),
        "ctor-inferred receiver must call Edge.bump"
    );

    // `hit.src_symbol.clone()` (field-of-local receiver) and
    // `cur.to_str()` (stdlib ctor type) are builtin targets, never
    // untyped/external.
    for text in ["hit.src_symbol.clone()", "cur.to_str()", "boom.msg.len()"] {
        assert!(
            !records.iter().any(|record| matches!(
                record,
                FactRecord::Unresolved(value)
                    if value.expression == text
                        && (value.reason == "unresolved-symbol"
                            || value.reason == "external-target")
            )),
            "{text} must not report untyped/external"
        );
    }
}

#[test]
fn coalesce_try_and_opaque_member_chains_classify() {
    let root = TestDirectory::new("blood-coalesce");
    builtin_fixture_workspace(&root.path);
    let analysis = analyze_dir(&root.path);
    let records = &analysis.records;

    // `let refs = score_map.lookup(name) ?? 0i64` unwraps `Option<i64>` —
    // `refs.to_f64()` is a builtin target, never untyped.
    for (expr, reason) in [
        ("refs.to_f64()", "builtin-target"),
        ("st.len", "builtin-target"),
        ("s.name.clone()", "builtin-target"),
        ("hit.bogus.m()", "missing-target"),
    ] {
        assert!(
            records.iter().any(|record| matches!(
                record,
                FactRecord::Unresolved(value)
                    if value.expression == expr && value.reason == reason
            )),
            "{expr} must classify as {reason}"
        );
        assert!(
            !records.iter().any(|record| matches!(
                record,
                FactRecord::Unresolved(value)
                    if value.expression == expr
                        && matches!(value.reason.as_str(), "unresolved-symbol" | "external-target")
            )),
            "{expr} must not report untyped/external"
        );
    }
}

fn semantic_fixture_workspace(root: &std::path::Path) {
    write(root, "package.blood", "Package {\n    name: \"sem\",\n}\n");
    write(
        root,
        "src/sem.blood",
        concat!(
            "namespace demo.sem;\n",
            "\n",
            "struct Err { msg: str }\n",
            "\n",
            "fn load(k: str) -> u64 fails { Err } { k.len() }\n",
            "fn side(k: str) -> u64 { k.len() }\n",
            "fn println(x: str) -> u64 { 0 }\n",
            "\n",
            "fn handlers(k: str, probe: Option<u64>) -> u64 fails { Err } {\n",
            "    let a = try { load(k)? } catch { _ => 0 }\n",
            "    try { load(k)? } catch { _ => () }\n",
            "    side(k);\n",
            "    try { load(k)? } catch { e => println(e.msg) }\n",
            "    match (try load(k)) {\n",
            "        .Ok(v) => v,\n",
            "        .Err(e) => return Err { msg: e.msg },\n",
            "    }\n",
            "    let .Some(hit) = probe else { return 0 }\n",
            "    let st = load(k)\n",
            "    load(k)\n",
            "    st + hit + a\n",
            "}\n",
        ),
    );
    write(
        root,
        "src/gen.blood",
        concat!(
            "// Code generated by tool. DO NOT EDIT.\n",
            "namespace demo.gen;\n",
            "fn generated_fn(k: str) -> u64 fails { Err } {\n",
            "    try { load(k)? } catch { _ => () }\n",
            "    0\n",
            "}\n",
        ),
    );
}

fn protocol_nodes<'a>(records: &'a [FactRecord], name: &str) -> Vec<&'a lexicon::NodeRecord> {
    records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) if node.kind == "protocol" && node.name == name => Some(node),
            _ => None,
        })
        .collect()
}

fn protocol_contained<'a>(
    records: &'a [FactRecord],
    source: &str,
    name: &str,
) -> Vec<&'a lexicon::EdgeRecord> {
    let targets: Vec<String> = protocol_nodes(records, name)
        .iter()
        .map(|node| node.id.clone())
        .collect();
    edges_from(records, source, "contains")
        .into_iter()
        .filter(|edge| targets.contains(&edge.target))
        .collect()
}

#[test]
fn semantic_capabilities_and_generated_file_omission() {
    let root = TestDirectory::new("blood-semantic");
    semantic_fixture_workspace(&root.path);
    let analysis = analyze_dir(&root.path);
    lexicon::FactStream {
        header: analysis.header.clone(),
        records: analysis.records.clone(),
    }
    .validate()
    .expect("semantic-facts-v1 records must validate canonically");
    let records = &analysis.records;

    // One capability node per non-generated `.blood` file.
    let caps: Vec<&lexicon::NodeRecord> = records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node)
                if node.kind == "protocol"
                    && node.name.starts_with("semantic-capabilities:blood:") =>
            {
                Some(node)
            }
            _ => None,
        })
        .collect();
    assert_eq!(caps.len(), 1, "generated files must not emit capabilities");
    assert_eq!(caps[0].path, "src/sem.blood");
    assert_eq!(
        caps[0].name,
        "semantic-capabilities:blood:control-flow,error-handling,calls,source-spans,outcome-obligations"
    );
    assert_eq!(
        caps[0].qualified_name,
        "@semantic/capabilities/blood/src/sem.blood"
    );

    // The generated file emits no protocol nodes at all.
    for node in records.iter().filter_map(|record| match record {
        FactRecord::Node(node) if node.kind == "protocol" => Some(node),
        _ => None,
    }) {
        assert_ne!(
            node.path, "src/gen.blood",
            "generated file emitted protocol node {node:?}"
        );
    }
}

#[test]
fn semantic_error_handlers_classify_actions_and_flows() {
    let root = TestDirectory::new("blood-semantic-handlers");
    semantic_fixture_workspace(&root.path);
    let analysis = analyze_dir(&root.path);
    let records = &analysis.records;

    let handlers = protocol_nodes(records, "error-handler:blood");
    // catch `_ => 0`, catch `_ => ()`, catch `e => println(..)`, match
    // `.Err(e) => return Err { .. }`, and the `let ... else` fallback.
    assert_eq!(handlers.len(), 5, "handler nodes: {handlers:?}");
    for handler in &handlers {
        assert_eq!(handler.path, "src/sem.blood");
        assert!(handler.span.is_some(), "handlers carry stable spans");
        assert!(
            handler
                .qualified_name
                .starts_with("@semantic/error-handler/blood/src/sem.blood:"),
            "stable location key: {}",
            handler.qualified_name
        );
    }

    // `_ => 0` supplies the consumed `try` result -> recover; the
    // `let ... else` arm returns a plain value -> recover.
    let recover: Vec<usize> = handlers
        .iter()
        .map(|handler| protocol_contained(records, &handler.id, "error-action:recover").len())
        .collect();
    assert_eq!(
        recover.iter().sum::<usize>(),
        2,
        "expected two recover dispositions"
    );

    // `e => println(e.msg)` records the error.
    let record_count: usize = handlers
        .iter()
        .map(|handler| protocol_contained(records, &handler.id, "error-action:record").len())
        .sum();
    assert_eq!(record_count, 1);

    // `.Err(e) => return Err { .. }` propagates the error onward.
    let propagate_count: usize = handlers
        .iter()
        .map(|handler| protocol_contained(records, &handler.id, "error-action:propagate").len())
        .sum();
    assert_eq!(propagate_count, 1);

    // `catch { _ => () }` is swallowed; the following `side(k)` statement
    // proves execution continues -> continuation flow (still a finding).
    let continued: Vec<&&lexicon::NodeRecord> = handlers
        .iter()
        .filter(|handler| {
            !protocol_contained(records, &handler.id, "error-flow:continuation").is_empty()
        })
        .collect();
    assert_eq!(continued.len(), 1);
    let handler_with_flow = continued[0];
    let actions: usize = [
        "error-action:propagate",
        "error-action:record",
        "error-action:recover",
    ]
    .iter()
    .map(|name| protocol_contained(records, &handler_with_flow.id, name).len())
    .sum();
    assert_eq!(actions, 0, "the () arm must report no action");
}

#[test]
fn semantic_outcome_operations_only_for_proven_fallible() {
    let root = TestDirectory::new("blood-semantic-outcomes");
    semantic_fixture_workspace(&root.path);
    let analysis = analyze_dir(&root.path);
    let records = &analysis.records;

    let ops = protocol_nodes(records, "outcome-operation:blood:fallible");
    // `load(k)` proven-fallible call sites: four inside `try`/match bodies,
    // `let st = load(k)`, and the bare `load(k)` statement; plus the four
    // `try` expressions themselves.
    assert_eq!(ops.len(), 10, "outcome operations: {ops:?}");
    for op in &ops {
        assert_eq!(op.path, "src/sem.blood");
        assert!(op.span.is_some());
        assert!(
            op.qualified_name
                .starts_with("@semantic/outcome-operation/blood/src/sem.blood:"),
            "stable location key: {}",
            op.qualified_name
        );
    }

    // Every operation except the bare `load(k)` statement consumes its
    // outcome; `side(k)` and the unresolvable `load` in the generated file
    // never produce operations.
    let consumed: Vec<&&lexicon::NodeRecord> = ops
        .iter()
        .filter(|op| !protocol_contained(records, &op.id, "outcome-action:consume").is_empty())
        .collect();
    assert_eq!(
        consumed.len(),
        9,
        "only the bare `load(k)` statement leaves its outcome unobserved"
    );
}
