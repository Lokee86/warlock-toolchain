use crate::{emit, orchestrator};
use serde_json::Value;
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sample")
}

fn records() -> Vec<Value> {
    orchestrator::generate(&fixture(), None, None)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn node_id<'a>(records: &'a [Value], qualified_name: &str) -> &'a str {
    records
        .iter()
        .find(|record| record["record"] == "node" && record["qualified_name"] == qualified_name)
        .and_then(|record| record["id"].as_str())
        .unwrap_or_else(|| panic!("missing node {qualified_name}"))
}

fn has_edge(records: &[Value], source: &str, target: &str, relation: &str) -> bool {
    records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == relation
            && record["source"] == source
            && record["target"] == target
    })
}

fn edge_count(records: &[Value], source: &str, target: &str, relation: &str) -> usize {
    records
        .iter()
        .filter(|record| {
            record["record"] == "edge"
                && record["relation"] == relation
                && record["source"] == source
                && record["target"] == target
        })
        .count()
}

#[test]
fn emits_conservative_dataflow_for_rust_locals_parameters_fields_constants_and_shadowing() {
    let records = records();
    let flow = node_id(&records, "lexicon_fixture::lexicon_fixture::flow");
    let inner = node_id(&records, "lexicon_fixture::lexicon_fixture::inner");
    let update = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::FlowBox::update",
    );
    let field = node_id(&records, "lexicon_fixture::lexicon_fixture::FlowBox::field");
    let constant = node_id(&records, "lexicon_fixture::lexicon_fixture::FLOW_CONST");
    let targets = |source: &str, relation: &str| {
        records
            .iter()
            .filter(|record| {
                record["record"] == "edge"
                    && record["source"] == source
                    && record["relation"] == relation
            })
            .map(|record| record["target"].as_str().unwrap())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let flow_reads = targets(flow, "reads");
    let flow_writes = targets(flow, "writes");
    assert!(flow_reads.contains(constant));
    assert!(flow_writes.contains(field));
    assert!(flow_reads.iter().any(|target| records
        .iter()
        .any(|node| node["record"] == "node" && node["id"] == *target && node["name"] == "local")));
    assert!(flow_writes.iter().any(|target| records
        .iter()
        .any(|node| node["record"] == "node" && node["id"] == *target && node["name"] == "local")));
    assert!(targets(update, "reads").contains(field));
    assert!(targets(update, "writes").contains(field));
    assert!(targets(inner, "reads").iter().any(|target| records
        .iter()
        .any(|node| node["record"] == "node" && node["id"] == *target && node["name"] == "value")));
    let node_ids: std::collections::BTreeSet<_> = records
        .iter()
        .filter(|record| record["record"] == "node")
        .map(|record| record["id"].as_str().unwrap())
        .collect();
    assert!(records
        .iter()
        .filter(|record| record["record"] == "edge"
            && ["reads", "writes"].contains(&record["relation"].as_str().unwrap()))
        .all(|record| node_ids.contains(record["target"].as_str().unwrap())));
}

#[test]
fn indexes_rust_declarations_imports_traits_and_local_macros() {
    let records = records();
    assert!(records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["attributes"]["path"] == true
            && record["attributes"]["category"] == "runtime"
    }));
    for (kind, name) in [
        ("type", "Service"),
        ("type", "Worker"),
        ("trait", "Runnable"),
        ("function", "generated"),
        ("function", "Data"),
        ("import", "use crate :: child"),
    ] {
        assert!(
            records.iter().any(|record| {
                record["record"] == "node"
                    && record["kind"] == kind
                    && record["name"]
                        .as_str()
                        .is_some_and(|value| value.contains(name))
            }),
            "missing {kind} {name}"
        );
    }
    assert!(records
        .iter()
        .any(|record| record["record"] == "edge" && record["relation"] == "implements"));
    assert!(records
        .iter()
        .any(|record| record["record"] == "edge" && record["relation"] == "imports"));
    let root_file = node_id(&records, "src/lib.rs");
    let child_file = node_id(&records, "src/child.rs");
    assert!(records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["source"] == root_file
            && record["target"] == child_file
            && record["attributes"]["category"] == "local"
            && record["attributes"]["path"] == true
    }));
    for (category, source_fragment) in [
        ("runtime", "external_fixture"),
        ("development", "dev_fixture"),
        ("build", "build_fixture"),
        ("runtime", "target_fixture"),
    ] {
        assert!(
            records.iter().any(|record| {
                record["record"] == "edge"
                    && record["relation"] == "depends-on"
                    && record["attributes"]["category"] == category
                    && record["attributes"]["source"]
                        .as_str()
                        .is_some_and(|source| source.contains(source_fragment))
            }),
            "missing {category} dependency {source_fragment}"
        );
    }
    assert!(records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["attributes"]["target"] == "cfg(unix)"
    }));
    for node in records.iter().filter(|record| {
        record["record"] == "node"
            && record["qualified_name"]
                .as_str()
                .is_some_and(|name| name.starts_with("dependency:rust:"))
    }) {
        let path = node["path"].as_str().unwrap();
        assert!(path.starts_with("@dependencies/rust/"));
        assert!(!path.contains('\\'));
        assert!(!std::path::Path::new(path).is_absolute());
    }
}

#[test]
fn resolves_inherent_field_alias_constructor_ufcs_and_macro_calls() {
    let records = records();
    let top = node_id(&records, "lexicon_fixture::lexicon_fixture::top");
    for target in [
        "lexicon_fixture::lexicon_fixture::Service::factory",
        "lexicon_fixture::lexicon_fixture::Service::run_local",
        "lexicon_fixture::lexicon_fixture::Service::Runnable::run",
        "lexicon_fixture::lexicon_fixture::child::Worker::new",
        "lexicon_fixture::lexicon_fixture::child::Worker::work",
        "lexicon_fixture::lexicon_fixture::child::helper",
        "lexicon_fixture::lexicon_fixture::generated",
    ] {
        let target = node_id(&records, target);
        assert!(
            has_edge(&records, top, target, "calls")
                || has_edge(&records, top, target, "possible-calls"),
            "missing top call to {target}"
        );
    }
    let run_local = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::Service::run_local",
    );
    let work = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::child::Worker::work",
    );
    assert!(has_edge(&records, run_local, work, "calls"));
    let trait_run = node_id(&records, "lexicon_fixture::lexicon_fixture::Runnable::run");
    let service_run = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::Service::Runnable::run",
    );
    let alternate_run = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::Alternate::Runnable::run",
    );
    assert_eq!(edge_count(&records, service_run, trait_run, "overrides"), 1);
    assert_eq!(
        edge_count(&records, alternate_run, trait_run, "overrides"),
        1
    );
    let factory = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::Service::factory",
    );
    let new = node_id(&records, "lexicon_fixture::lexicon_fixture::Service::new");
    assert!(has_edge(&records, factory, new, "calls"));
    let enum_build = node_id(&records, "lexicon_fixture::lexicon_fixture::enum_build");
    let variant = node_id(&records, "lexicon_fixture::lexicon_fixture::Kind::Data");
    assert!(has_edge(&records, enum_build, variant, "calls"));
}

#[test]
fn propagates_callbacks_and_generic_trait_dispatch_as_possible_calls() {
    let records = records();
    let invoke = node_id(&records, "lexicon_fixture::lexicon_fixture::invoke");
    let helper = node_id(&records, "lexicon_fixture::lexicon_fixture::helper");
    assert!(has_edge(&records, invoke, helper, "possible-calls"));
    assert!(records.iter().any(|record| {
        record["record"] == "edge"
            && record["source"] == invoke
            && record["relation"] == "possible-calls"
            && records.iter().any(|node| {
                node["record"] == "node"
                    && node["id"] == record["target"]
                    && node["name"]
                        .as_str()
                        .is_some_and(|name| name.starts_with("closure@"))
            })
    }));
    let runner = node_id(&records, "lexicon_fixture::lexicon_fixture::invoke_runner");
    let service_run = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::Service::Runnable::run",
    );
    assert!(has_edge(&records, runner, service_run, "possible-calls"));
}

#[test]
fn resolves_local_methods_through_standard_combinators_and_trait_impls() {
    let records = records();
    let info = node_id(&records, "lexicon_fixture::lexicon_fixture::Snapshot::info");
    let closure = records
        .iter()
        .find(|record| {
            record["record"] == "node"
                && record["kind"] == "function"
                && record["qualified_name"].as_str().is_some_and(|name| {
                    name.starts_with("lexicon_fixture::lexicon_fixture::map_snapshot::closure@")
                })
        })
        .and_then(|record| record["id"].as_str())
        .expect("missing map_snapshot closure node");
    assert!(
        has_edge(&records, closure, info, "calls")
            || has_edge(&records, closure, info, "possible-calls"),
        "missing Result::map closure call to Snapshot::info"
    );

    let partial_cmp = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::Ordered::PartialOrd::partial_cmp",
    );
    let cmp = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::Ordered::Ord::cmp",
    );
    assert!(
        has_edge(&records, partial_cmp, cmp, "calls")
            || has_edge(&records, partial_cmp, cmp, "possible-calls"),
        "missing concrete Self dispatch to external-trait implementation"
    );
}

#[test]
fn classifies_standard_collection_calls_as_builtin_not_dynamic() {
    let records = records();
    let source = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::builtin_collections",
    );
    let calls: Vec<_> = records
        .iter()
        .filter(|record| {
            record["record"] == "unresolved"
                && record["source"] == source
                && record["relation"] == "calls"
        })
        .collect();
    assert!(!calls.is_empty());
    assert!(calls
        .iter()
        .all(|record| record["reason"] == "builtin-target"));
}

#[test]
fn preserves_parseable_pointer_reference_and_generic_type_text() {
    let records = records();
    let source = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::builtin_type_text",
    );
    let builtin_map = node_id(&records, "lexicon_fixture::lexicon_fixture::builtin_map");
    assert!(has_edge(&records, source, builtin_map, "calls"));
    let unresolved: Vec<_> = records
        .iter()
        .filter(|record| {
            record["record"] == "unresolved"
                && record["source"] == source
                && record["relation"] == "calls"
        })
        .collect();
    assert!(!unresolved.is_empty());
    assert!(unresolved
        .iter()
        .all(|record| record["reason"] == "builtin-target"));
}

#[test]
fn resolves_typed_values_and_standard_callback_inputs() {
    let records = records();
    let source = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::builtin_value_flow",
    );
    let dynamic_calls: Vec<_> = records
        .iter()
        .filter(|record| {
            record["record"] == "unresolved"
                && record["relation"] == "calls"
                && record["reason"] == "dynamic-target"
                && (record["source"] == source
                    || record["qualified_name"]
                        .as_str()
                        .is_some_and(|name| name.contains("builtin_value_flow::closure@")))
        })
        .collect();
    assert!(
        dynamic_calls.is_empty(),
        "unexpected dynamic calls: {dynamic_calls:?}"
    );

    let code = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::LocalError::code",
    );
    let map_error_closure = records
        .iter()
        .find(|record| {
            record["record"] == "node"
                && record["qualified_name"].as_str().is_some_and(|name| {
                    name.starts_with("lexicon_fixture::lexicon_fixture::map_error_value::closure@")
                })
        })
        .and_then(|record| record["id"].as_str())
        .expect("missing map_error_value closure node");
    assert!(
        has_edge(&records, map_error_closure, code, "calls")
            || has_edge(&records, map_error_closure, code, "possible-calls"),
        "missing map_err error-value call to LocalError::code"
    );
}

#[test]
fn classifies_generated_macros_and_standard_runtime_flow_without_false_dynamics() {
    let records = records();
    let source = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::final_runtime_calibration",
    );
    let closure_prefix = "lexicon_fixture::lexicon_fixture::final_runtime_calibration::closure@";
    let source_ids: std::collections::BTreeSet<_> = records
        .iter()
        .filter(|record| {
            record["record"] == "node"
                && (record["id"] == source
                    || record["qualified_name"]
                        .as_str()
                        .is_some_and(|name| name.starts_with(closure_prefix)))
        })
        .filter_map(|record| record["id"].as_str())
        .collect();
    let dynamic_calls: Vec<_> = records
        .iter()
        .filter(|record| {
            record["record"] == "unresolved"
                && record["relation"] == "calls"
                && record["reason"] == "dynamic-target"
                && record["source"]
                    .as_str()
                    .is_some_and(|id| source_ids.contains(id))
        })
        .collect();
    assert!(
        dynamic_calls.is_empty(),
        "unexpected dynamic calls: {dynamic_calls:?}"
    );
    assert!(records.iter().any(|record| {
        record["record"] == "unresolved"
            && record["source"] == source
            && record["relation"] == "calls"
            && record["reason"] == "generated-target"
            && record["expression"]
                .as_str()
                .is_some_and(|expression| expression.starts_with("field !"))
    }));

    let finish = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::LocalHasher::finish",
    );
    assert!(source_ids.iter().any(|source_id| {
        has_edge(&records, source_id, finish, "calls")
            || has_edge(&records, source_id, finish, "possible-calls")
    }));
}

#[test]
fn resolves_self_variants_generated_defaults_and_closure_captures() {
    let records = records();
    let failure = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::LocalError::failure",
    );
    let variant = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::LocalError::Failure",
    );
    assert!(has_edge(&records, failure, variant, "calls"));

    let generated_default = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::generated_default",
    );
    assert!(records.iter().any(|record| {
        record["record"] == "unresolved"
            && record["source"] == generated_default
            && record["relation"] == "calls"
            && record["reason"] == "generated-target"
            && record["expression"]
                .as_str()
                .is_some_and(|expression| expression.contains("GeneratedDefault :: default"))
    }));

    let closure = records
        .iter()
        .find(|record| {
            record["record"] == "node"
                && record["qualified_name"].as_str().is_some_and(|name| {
                    name.starts_with(
                        "lexicon_fixture::lexicon_fixture::captured_snapshot::closure@",
                    )
                })
        })
        .and_then(|record| record["id"].as_str())
        .expect("missing captured_snapshot closure node");
    let info = node_id(&records, "lexicon_fixture::lexicon_fixture::Snapshot::info");
    assert!(
        has_edge(&records, closure, info, "calls")
            || has_edge(&records, closure, info, "possible-calls"),
        "missing captured Snapshot::info call"
    );
}

#[test]
fn classifies_nested_bare_function_alias_calls_as_dynamic() {
    let records = records();
    let invoke_aliases = node_id(&records, "lexicon_fixture::lexicon_fixture::invoke_aliases");
    assert!(records.iter().any(|record| {
        record["record"] == "unresolved"
            && record["source"] == invoke_aliases
            && record["relation"] == "calls"
            && record["reason"] == "dynamic-target"
            && record["expression"] == "callback (& mut bytes)"
    }));
    assert!(!records.iter().any(|record| {
        record["record"] == "unresolved"
            && record["source"] == invoke_aliases
            && record["reason"] == "missing-target"
    }));
}

#[test]
fn propagates_callable_aliases_through_tuple_container_destructuring() {
    let records = records();
    let source = node_id(
        &records,
        "lexicon_fixture::lexicon_fixture::invoke_tuple_aliases",
    );
    let dynamic_calls: Vec<_> = records
        .iter()
        .filter(|record| {
            record["record"] == "unresolved"
                && record["source"] == source
                && record["relation"] == "calls"
                && record["reason"] == "dynamic-target"
        })
        .collect();
    assert_eq!(dynamic_calls.len(), 2);
    assert!(!records.iter().any(|record| {
        record["record"] == "unresolved"
            && record["source"] == source
            && record["reason"] == "missing-target"
    }));
}

#[test]
fn classifies_only_current_unresolved_reasons() {
    let records = records();
    let reasons: Vec<_> = records
        .iter()
        .filter(|record| record["record"] == "unresolved" && record["relation"] == "calls")
        .filter_map(|record| record["reason"].as_str())
        .collect();
    assert!(reasons.contains(&"missing-target"));
    assert!(reasons.contains(&"external-target"));
    assert!(reasons.contains(&"builtin-target"));
    assert!(reasons.contains(&"generated-target"));
    for legacy in ["method-call", "associated-target", "macro-call"] {
        assert!(!reasons.contains(&legacy));
    }
    let ambiguous = node_id(&records, "lexicon_fixture::lexicon_fixture::ambiguous");
    assert_eq!(
        records
            .iter()
            .filter(|record| record["record"] == "edge"
                && record["source"] == ambiguous
                && record["relation"] == "possible-calls")
            .count(),
        2
    );
}

#[test]
fn repeat_runs_are_byte_identical_and_paths_are_relative() {
    let first = orchestrator::generate(&fixture(), None, None).unwrap();
    assert_eq!(
        first,
        orchestrator::generate(&fixture(), None, None).unwrap()
    );
    for record in first.lines().skip(1) {
        let value: Value = serde_json::from_str(record).unwrap();
        if let Some(path) = value.get("path").and_then(Value::as_str) {
            assert!(!path.contains(":\\"));
            assert!(!path.starts_with('/'));
        }
    }
}

#[test]
fn header_and_fact_order_are_canonical() {
    let output = orchestrator::generate(&fixture(), None, None).unwrap();
    assert_eq!(
        output.lines().next().unwrap(),
        r#"{"adapter_version":"0.5.0","language":"rust","record":"lexicon","repository":"lexicon_fixture","schema_version":1}"#
    );
    let records: Vec<Value> = output
        .lines()
        .skip(1)
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut previous = None;
    for record in records {
        let key = emit::fact_sort_key(&record);
        if let Some(previous) = &previous {
            assert!(previous <= &key);
        }
        previous = Some(key);
    }
}

#[test]
fn discovers_nested_cargo_workspace_without_root_manifest() {
    let repository =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/nested_repository");
    assert!(!repository.join("Cargo.toml").exists());

    let records: Vec<Value> = orchestrator::generate(&repository, None, None)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();

    for package in ["nested-core", "nested-cli"] {
        assert!(
            records.iter().any(|record| {
                record["record"] == "node"
                    && record["kind"] == "module"
                    && record["attributes"]["package"] == package
            }),
            "missing nested Cargo package {package}"
        );
    }
    assert!(records.iter().any(|record| {
        record["record"] == "node"
            && record["kind"] == "file"
            && record["path"]
                .as_str()
                .is_some_and(|path| path.starts_with("native/vector-engine/"))
    }));
}

#[test]
fn known_callback_invocations_emit_possible_calls_to_closures() {
    let dir = std::env::temp_dir().join(format!(
        "lexicon-rust-callback-{}-{}",
        std::process::id(),
        "demo"
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |relative: &str, contents: &str| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        "src/lib.rs",
        "fn helper(line: &str, entry: &str) -> bool { line == entry }\n\
         pub fn run(lines: &str, entry: &str) -> bool {\n\
        \x20   lines.lines().any(|line| helper(line, entry))\n\
         }\n\
         fn stored(lines: &str, entry: &str) -> impl Fn(&str) -> bool + '_ {\n\
        \x20   |line| helper(line, entry)\n\
         }\n",
    );
    let dir = dir.canonicalize().unwrap();
    let records: Vec<Value> = orchestrator::generate(&dir, None, None)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    let run = node_id(&records, "demo::demo::run");
    let target_qn = |id: &str| {
        records
            .iter()
            .find(|record| record["record"] == "node" && record["id"] == id)
            .and_then(|record| record["qualified_name"].as_str())
            .unwrap_or("")
    };
    assert!(records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "possible-calls"
            && record["source"] == run
            && target_qn(record["target"].as_str().unwrap_or_default())
                .starts_with("demo::demo::run::closure@")
    }));
    assert!(!records.iter().any(|record| {
        record["record"] == "edge"
            && (record["relation"] == "calls" || record["relation"] == "possible-calls")
            && target_qn(record["target"].as_str().unwrap_or_default())
                .starts_with("demo::demo::stored::closure@")
    }));
}

#[test]
fn path_dependency_targets_only_the_importable_library() {
    let dir = std::env::temp_dir().join(format!(
        "lexicon-rust-multi-target-{}-{}",
        std::process::id(),
        "dep"
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |relative: &str, contents: &str| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"widget\", \"consumer\"]\nresolver = \"2\"\n",
    );
    write(
        "widget/Cargo.toml",
        "[package]\nname = \"sample-widget\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[test]]\nname = \"custom_tests\"\npath = \"checks/suite.rs\"\nrequired-features = [\"extras\"]\n\n[features]\nextras = []\n",
    );
    write("widget/src/lib.rs", "pub mod math;");
    write("widget/src/math.rs", "pub fn plus(x: i32) -> i32 { x + 1 }");
    write(
        "widget/checks/suite.rs",
        "#[test] fn integration_check() { assert_eq!(sample_widget::math::plus(3), 4); }",
    );
    write(
        "consumer/Cargo.toml",
        "[package]\nname = \"widget-consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nsample-widget = { path = \"../widget\" }\n",
    );
    write(
        "consumer/src/lib.rs",
        "pub fn use_it() -> i32 { sample_widget::math::plus(0) }",
    );
    let dir = dir.canonicalize().unwrap();
    let records: Vec<Value> = orchestrator::generate(&dir, None, None)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    let consumer = node_id(&records, "widget-consumer::widget_consumer");
    let library = node_id(&records, "sample-widget::sample_widget");
    let custom_tests = node_id(&records, "sample-widget::custom_tests");
    assert!(records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["source"] == consumer
            && record["target"] == library
            && record["attributes"]["category"] == "runtime"
    }));
    assert!(!records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["target"] == custom_tests
    }));
}

#[test]
fn same_named_library_and_binary_targets_keep_distinct_identities() {
    let dir = std::env::temp_dir().join(format!(
        "lexicon-rust-same-named-targets-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let write = |relative: &str, text: &str| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/probe\", \"crates/consumer\", \"crates/control\"]\nresolver = \"2\"\n",
    );
    write(
        "crates/probe/Cargo.toml",
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write("crates/probe/src/lib.rs", "pub fn answer() -> i32 { 42 }\n");
    write("crates/probe/src/main.rs", "fn main() {}\n");
    write(
        "crates/consumer/Cargo.toml",
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nprobe = { path = \"../probe\" }\n",
    );
    write(
        "crates/consumer/src/lib.rs",
        "pub fn use_probe() -> i32 { probe::answer() }\n",
    );
    write(
        "crates/control/Cargo.toml",
        "[package]\nname = \"control\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[bin]]\nname = \"control-cli\"\npath = \"src/main.rs\"\n",
    );
    write("crates/control/src/lib.rs", "pub fn control() {}\n");
    write("crates/control/src/main.rs", "fn main() {}\n");
    let repo = dir.canonicalize().unwrap();
    let first = orchestrator::generate(&repo, None, None).unwrap();
    let second = orchestrator::generate(&repo, None, None).unwrap();
    assert_eq!(first, second);
    let records: Vec<Value> = first
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let target_nodes = |package: &str| -> Vec<&Value> {
        records
            .iter()
            .filter(|record| {
                record["record"] == "node"
                    && record["kind"] == "module"
                    && record["path"] == format!("crates/{package}/Cargo.toml")
            })
            .collect()
    };
    fn target_kind(node: &Value) -> Option<&str> {
        node["attributes"]["target_kind"].as_str()
    }
    let file_node = |path: &str| -> &Value {
        records
            .iter()
            .find(|record| {
                record["record"] == "node" && record["kind"] == "file" && record["path"] == path
            })
            .unwrap_or_else(|| panic!("missing file node {path}"))
    };
    let contains = |source: &str, target: &str| -> bool {
        records.iter().any(|record| {
            record["record"] == "edge"
                && record["relation"] == "contains"
                && record["source"] == source
                && record["target"] == target
        })
    };

    let probe_targets = target_nodes("probe");
    assert_eq!(probe_targets.len(), 2);
    let probe_lib = probe_targets
        .iter()
        .find(|node| target_kind(node) == Some("lib"))
        .copied()
        .expect("missing probe library target");
    let probe_bin = probe_targets
        .iter()
        .find(|node| target_kind(node) == Some("bin"))
        .copied()
        .expect("missing probe binary target");
    assert_ne!(probe_lib["id"], probe_bin["id"]);
    assert_ne!(probe_lib["qualified_name"], probe_bin["qualified_name"]);
    assert_eq!(probe_lib["qualified_name"], "probe::probe");
    assert_eq!(probe_bin["name"], "probe");
    let probe_lib_file = file_node("crates/probe/src/lib.rs");
    let probe_bin_file = file_node("crates/probe/src/main.rs");
    assert!(contains(
        probe_lib["id"].as_str().unwrap(),
        probe_lib_file["id"].as_str().unwrap()
    ));
    assert!(contains(
        probe_bin["id"].as_str().unwrap(),
        probe_bin_file["id"].as_str().unwrap()
    ));
    assert!(!contains(
        probe_lib["id"].as_str().unwrap(),
        probe_bin_file["id"].as_str().unwrap()
    ));
    assert!(!contains(
        probe_bin["id"].as_str().unwrap(),
        probe_lib_file["id"].as_str().unwrap()
    ));

    let answer = node_id(&records, "probe::probe::answer");
    let bin_main = format!("{}::main", probe_bin["qualified_name"].as_str().unwrap());
    let main = node_id(&records, &bin_main);
    assert_ne!(answer, main);
    let consumer = node_id(&records, "consumer::consumer");
    assert!(records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["source"] == consumer
            && record["target"] == probe_lib["id"]
    }));
    assert!(!records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["target"] == probe_bin["id"]
    }));

    let control_targets = target_nodes("control");
    assert_eq!(control_targets.len(), 2);
    let control_lib = control_targets
        .iter()
        .find(|node| target_kind(node) == Some("lib"))
        .copied()
        .expect("missing control library target");
    let control_bin = control_targets
        .iter()
        .find(|node| target_kind(node) == Some("bin"))
        .copied()
        .expect("missing control binary target");
    assert_eq!(control_lib["qualified_name"], "control::control");
    assert_eq!(control_bin["qualified_name"], "control::control-cli");
    assert!(contains(
        control_lib["id"].as_str().unwrap(),
        file_node("crates/control/src/lib.rs")["id"]
            .as_str()
            .unwrap()
    ));
    assert!(contains(
        control_bin["id"].as_str().unwrap(),
        file_node("crates/control/src/main.rs")["id"]
            .as_str()
            .unwrap()
    ));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn same_named_library_dependency_chain_stays_connected_through_library() {
    let dir = std::env::temp_dir().join(format!(
        "lexicon-rust-dependency-chain-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let write = |relative: &str, text: &str| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/foo\", \"crates/bar\", \"crates/consumer\"]\nresolver = \"2\"\n",
    );
    write(
        "crates/bar/Cargo.toml",
        "[package]\nname = \"bar\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write("crates/bar/src/lib.rs", "pub fn leaf() -> i32 { 1 }\n");
    write(
        "crates/foo/Cargo.toml",
        "[package]\nname = \"foo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbar = { path = \"../bar\" }\n",
    );
    write(
        "crates/foo/src/lib.rs",
        "pub fn mid() -> i32 { bar::leaf() }\n",
    );
    write("crates/foo/src/main.rs", "fn main() {}\n");
    write(
        "crates/consumer/Cargo.toml",
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nfoo = { path = \"../foo\" }\n",
    );
    write(
        "crates/consumer/src/lib.rs",
        "pub fn top() -> i32 { foo::mid() }\n",
    );
    let repo = dir.canonicalize().unwrap();
    let records: Vec<Value> = orchestrator::generate(&repo, None, None)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    std::fs::remove_dir_all(dir).unwrap();
    let target_nodes = |package: &str| -> Vec<&Value> {
        records
            .iter()
            .filter(|record| {
                record["record"] == "node"
                    && record["kind"] == "module"
                    && record["path"] == format!("crates/{package}/Cargo.toml")
            })
            .collect()
    };
    let foo_targets = target_nodes("foo");
    assert_eq!(foo_targets.len(), 2);
    let foo_lib = foo_targets
        .iter()
        .find(|node| node["attributes"]["target_kind"] == "lib")
        .copied()
        .expect("missing foo library target");
    let foo_bin = foo_targets
        .iter()
        .find(|node| node["attributes"]["target_kind"] == "bin")
        .copied()
        .expect("missing foo binary target");
    assert_eq!(foo_lib["qualified_name"], "foo::foo");
    assert_eq!(foo_bin["qualified_name"], "foo::foo@bin");
    assert!(
        foo_bin["id"].as_str().unwrap() < foo_lib["id"].as_str().unwrap(),
        "fixture must sort the binary before the library by node id"
    );
    let bar_targets = target_nodes("bar");
    assert_eq!(bar_targets.len(), 1);
    let bar_lib = bar_targets[0];
    let consumer = node_id(&records, "consumer::consumer");
    let foo_lib_id = foo_lib["id"].as_str().unwrap();
    let foo_bin_id = foo_bin["id"].as_str().unwrap();
    let bar_lib_id = bar_lib["id"].as_str().unwrap();
    assert!(has_edge(&records, consumer, foo_lib_id, "depends-on"));
    assert!(has_edge(&records, foo_lib_id, bar_lib_id, "depends-on"));
    assert!(!records.iter().any(|record| {
        record["record"] == "edge"
            && record["relation"] == "depends-on"
            && record["source"] == foo_bin_id
    }));
}

#[test]
fn cdylib_library_and_binary_targets_keep_library_base_identity() {
    let dir = std::env::temp_dir().join(format!(
        "lexicon-rust-cdylib-targets-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let write = |relative: &str, text: &str| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"plugin\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n",
    );
    write("src/lib.rs", "pub fn exported() {}\n");
    write("src/main.rs", "fn main() {}\n");
    let repo = dir.canonicalize().unwrap();
    let records: Vec<Value> = orchestrator::generate(&repo, None, None)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    std::fs::remove_dir_all(dir).unwrap();
    let targets: Vec<&Value> = records
        .iter()
        .filter(|record| {
            record["record"] == "node"
                && record["kind"] == "module"
                && record["path"] == "Cargo.toml"
        })
        .collect();
    assert_eq!(targets.len(), 2);
    let library = targets
        .iter()
        .find(|node| node["attributes"]["target_kind"] == "cdylib")
        .copied()
        .expect("missing cdylib library target");
    let binary = targets
        .iter()
        .find(|node| node["attributes"]["target_kind"] == "bin")
        .copied()
        .expect("missing binary target");
    assert_eq!(library["qualified_name"], "plugin::plugin");
    assert_eq!(binary["qualified_name"], "plugin::plugin@bin");
    assert_ne!(library["id"], binary["id"]);
    assert!(has_edge(
        &records,
        library["id"].as_str().unwrap(),
        node_id(&records, "src/lib.rs"),
        "contains"
    ));
    assert!(has_edge(
        &records,
        binary["id"].as_str().unwrap(),
        node_id(&records, "src/main.rs"),
        "contains"
    ));
    assert!(!has_edge(
        &records,
        library["id"].as_str().unwrap(),
        node_id(&records, "src/main.rs"),
        "contains"
    ));
    assert!(!has_edge(
        &records,
        binary["id"].as_str().unwrap(),
        node_id(&records, "src/lib.rs"),
        "contains"
    ));
}

#[test]
fn unreferenced_file_keeps_library_identity_when_test_targets_change() {
    let dir = std::env::temp_dir().join(format!(
        "lexicon-rust-fallback-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let write = |relative: &str, text: &str| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"stable-owner\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write("src/lib.rs", "pub fn library() {}\n");
    write("src/main.rs", "fn main() {}\n");
    write("src/orphan.rs", "pub fn orphan() {}\n");
    let repo = dir.canonicalize().unwrap();
    let analyze = || -> Vec<Value> {
        orchestrator::generate(&repo, None, None)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    let first = analyze();
    let id = node_id(&first, "stable-owner::stable_owner::orphan").to_owned();
    write("tests/zzz.rs", "#[test] fn test_case() {}\n");
    write("benches/zzz.rs", "fn main() {}\n");
    let second = analyze();
    assert_eq!(node_id(&second, "stable-owner::stable_owner::orphan"), id);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn module_imports_project_implementation_file_dependencies() {
    let dir = std::env::temp_dir().join(format!(
        "lexicon-rust-module-deps-{}-{}",
        std::process::id(),
        "forms"
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |relative: &str, contents: &str| {
        let path = dir.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(
        "src/lib.rs",
        "use self::inline_target;\npub mod parent;\npub mod inline_owner;\npub mod consumer;\npub mod inline_target { pub mod nested {} }\n",
    );
    write(
        "src/parent/mod.rs",
        "pub mod a;\npub mod grouped;\npub mod direct;\npub mod aliased;\n",
    );
    write("src/parent/a.rs", "pub struct Value;\n");
    write(
        "src/parent/grouped.rs",
        "use crate::parent::{a, a::Value};\n",
    );
    write("src/parent/direct.rs", "use crate::parent::a;\n");
    write("src/parent/aliased.rs", "use super::a as sibling;\n");
    write(
        "src/inline_owner.rs",
        "pub mod inner { use crate::parent::a; }\n",
    );
    write("src/consumer.rs", "use crate::inline_target;\n");
    let repo = dir.canonicalize().unwrap();
    let records: Vec<Value> = orchestrator::generate(&repo, None, None)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    for (source, target) in [
        ("src/parent/grouped.rs", "src/parent/a.rs"),
        ("src/parent/direct.rs", "src/parent/a.rs"),
        ("src/parent/aliased.rs", "src/parent/a.rs"),
        ("src/inline_owner.rs", "src/parent/a.rs"),
        ("src/consumer.rs", "src/lib.rs"),
    ] {
        assert!(
            has_edge(
                &records,
                node_id(&records, source),
                node_id(&records, target),
                "depends-on"
            ),
            "missing local dependency {source} -> {target}"
        );
    }
    // Importing an inline module declared in the same file emits no self-edge.
    assert!(!has_edge(
        &records,
        node_id(&records, "src/lib.rs"),
        node_id(&records, "src/lib.rs"),
        "depends-on"
    ));
    assert!(has_edge(
        &records,
        node_id(&records, "src/lib.rs"),
        node_id(&records, "demo::demo::inline_target"),
        "imports"
    ));
    let module_a = node_id(&records, "demo::demo::parent::a");
    assert!(records.iter().any(|record| {
        record["record"] == "node"
            && record["id"] == module_a
            && record["path"] == "src/parent/mod.rs"
    }));
    assert!(has_edge(
        &records,
        node_id(&records, "src/parent/aliased.rs"),
        module_a,
        "imports"
    ));
}
