use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use lexicon::adapters::rust::RustAdapter;
use lexicon::{AdapterHost, AdapterRequest, FactRecord, FactStream, LanguageAdapter};

static TEMP_REPOSITORY_ID: AtomicUsize = AtomicUsize::new(0);

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("adapters")
        .join("rust")
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn analyze(name: &str) -> lexicon::Analysis {
    analyze_repository(fixture(name), 1, 1, 2)
}

fn analyze_repository(
    repository: PathBuf,
    workers: usize,
    shards: usize,
    merge_fan_in: usize,
) -> lexicon::Analysis {
    let mut analysis = RustAdapter
        .analyze(&AdapterRequest {
            language: "rust".into(),
            repository,
            workers,
            shards,
            merge_fan_in,
            ..Default::default()
        })
        .unwrap();
    analysis.canonicalize().unwrap();
    analysis.validate().unwrap();
    analysis
}

fn canonical_bytes(analysis: &lexicon::Analysis) -> Vec<u8> {
    FactStream {
        header: analysis.header.clone(),
        records: analysis.records.clone(),
    }
    .canonical_jsonl()
    .unwrap()
}

struct TempRepository(PathBuf);

impl TempRepository {
    fn new(label: &str) -> Self {
        let id = TEMP_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("lexicon-rust-{label}-{}-{id}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
}

impl Drop for TempRepository {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rust_is_registered_by_default_with_native_fingerprint() {
    let host = AdapterHost::new(fixture("sample").join("unused-adapters"));
    assert!(host.has_adapter("rust"));
    assert!(host.fingerprint("rust").unwrap().starts_with("sha256:"));
}

#[test]
fn rust_sample_preserves_calls_relationships_dataflow_and_unresolved_semantics() {
    let analysis = analyze("sample");

    for (source, target, relation) in [
        (
            "lexicon_fixture::lexicon_fixture::Service::run_local",
            "lexicon_fixture::lexicon_fixture::child::Worker::work",
            "calls",
        ),
        (
            "lexicon_fixture::lexicon_fixture::Service::Runnable::run",
            "lexicon_fixture::lexicon_fixture::Runnable::run",
            "overrides",
        ),
        (
            "lexicon_fixture::lexicon_fixture::flow",
            "lexicon_fixture::lexicon_fixture::FLOW_CONST",
            "reads",
        ),
    ] {
        assert_edge(&analysis.records, source, target, relation);
    }

    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge) if edge.relation == "implements"
    )));
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "depends-on"
                && edge.attributes.as_ref().and_then(|value| value.get("path"))
                    == Some(&serde_json::json!(true))
    )));
    for reason in [
        "missing-target",
        "external-target",
        "builtin-target",
        "generated-target",
        "dynamic-target",
    ] {
        assert!(
            analysis.records.iter().any(|record| matches!(
                record,
                FactRecord::Unresolved(value)
                    if value.relation == "calls" && value.reason == reason
            )),
            "missing unresolved reason {reason}"
        );
    }
}

#[test]
fn error_handlers_keep_identity_across_line_shifts_and_distinguish_cleanup() {
    let repo = TempRepository::new("handler-identities");
    repo.write("Cargo.toml", "[package]\nname='cleanup'\nversion='0.1.0'\n");
    let source = r#"
use std::fs;
fn clean() -> std::io::Result<()> {
    match fs::remove_dir_all("old") {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    match fs::read("required") {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => {}
    }
    if let Err(_) = fs::remove_file("old") {}
    if let Err(_) = fs::remove_file("old") {}
    Ok(())
}
"#;
    let handlers = |text: &str| {
        repo.write("src/lib.rs", text);
        let analysis = analyze_repository(repo.0.clone(), 1, 1, 2);
        let mut ids = BTreeSet::new();
        let mut recovered = 0;
        for record in &analysis.records {
            if let FactRecord::Node(node) = record {
                if node.name == "error-handler:rust" {
                    ids.insert(node.id.clone());
                }
                recovered += usize::from(node.name == "error-action:recover");
            }
        }
        (ids, recovered)
    };
    let (ids, recovered) = handlers(source);
    assert_eq!(ids.len(), 5);
    assert_eq!(ids, handlers(&format!("// unrelated import\n\n{source}")).0);
    assert_eq!(recovered, 1);
    let shadowed = r#"
mod fs { pub use std::fs::read as remove_file; }
fn check() {
    match fs::remove_file("required") {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => {}
    }
}
"#;
    assert_eq!(handlers(shadowed).1, 0);
    let nested = shadowed
        .replace("mod fs", "use std::fs; mod custom")
        .replace("match fs::", "use crate::custom as fs; match fs::");
    assert_eq!(handlers(&nested).1, 0);
    let inner_std = shadowed
        .replace("mod fs", "mod custom")
        .replace("fn check()", "use crate::custom as fs; fn check()")
        .replace("match fs::", "use std::fs; match fs::");
    assert_eq!(handlers(&inner_std).1, 1);
    let direct = shadowed.replace("match fs::", "match std::fs::");
    assert_eq!(handlers(&direct).1, 1);
}

#[test]
fn intentional_rust_error_handling_needs_local_evidence() {
    let repo = TempRepository::new("handler-dispositions");
    repo.write(
        "Cargo.toml",
        "[package]\nname='dispositions'\nversion='0.1.0'\n",
    );
    let source = r#"
use std::fs;
use std::io::ErrorKind;
fn load() -> std::io::Result<()> {
    let status = match check() { Ok(_) => 0, Err(_) => 3 };
    let opt = match check() { Ok(v) => Some(v), Err(_) => None };
    match fs::metadata("optional") {
        Ok(_) => {},
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    match receiver.recv_timeout(delay) {
        Err(RecvTimeoutError::Disconnected) => return Err(disconnected),
        Err(RecvTimeoutError::Timeout) => {}
        Ok(_) => {}
    }
    Ok(())
}
fn conservative() -> bool {
    match check() { Ok(_) => false, Err(_) => true }
}
"#;
    let count = |text: &str| {
        repo.write("src/lib.rs", text);
        analyze_repository(repo.0.clone(), 1, 1, 2)
            .records
            .iter()
            .filter(|r| matches!(r, FactRecord::Node(n) if n.name == "error-action:recover"))
            .count()
    };
    let recovered = count(source);
    // Some(v) belongs to an Ok arm, never to an error handler.
    assert_eq!(recovered, 5);
    for (from, to) in [
        ("return Err(e),", "{ return Err(e); }"),
        ("return Err(disconnected),", "{ return Err(disconnected); }"),
        ("return Err(disconnected),", "return,"),
    ] {
        assert_eq!(count(&source.replace(from, to)), recovered, "{to}");
    }
    for (from, to) in [
        ("let status =", "let _ ="),
        ("let opt =", "let _ ="),
        ("Err(_) => true", "Err(_) => {}"),
        ("e.kind()", "other.kind()"),
        ("Err(e) => return Err(e)", "Err(e) => {}"),
        ("return Err(e),", "{ if failed { return Err(e); } }"),
        ("return Err(e),", "return,"),
        (
            "Err(e) => return Err(e)",
            "Err(e) if transient(e) => return Err(e)",
        ),
        ("fs::metadata", "custom::metadata"),
        ("receiver.recv_timeout", "receiver.receive"),
        (
            "Err(RecvTimeoutError::Disconnected) => return Err(disconnected),",
            "",
        ),
    ] {
        assert_eq!(count(&source.replace(from, to)), recovered - 1, "{to}");
    }
}

#[test]
fn nested_function_and_module_handlers_have_independent_ordinals() {
    let repo = TempRepository::new("handler-owners");
    repo.write("Cargo.toml", "[package]\nname='owners'\nversion='0.1.0'\n");
    let check = r#"fn check() { if let Err(_) = std::fs::remove_file("old") {} }"#;
    let ids = |prefix: &str| {
        repo.write("src/lib.rs", &format!("{prefix}\nmod owner {{ {check} }}"));
        analyze_repository(repo.0.clone(), 1, 1, 2)
            .records
            .into_iter()
            .filter_map(|r| match r {
                FactRecord::Node(node) if node.name == "error-handler:rust" => {
                    Some((node.span.unwrap().start_line, node.id))
                }
                _ => None,
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = ids("");
    let after = ids(&format!("fn owner() {{ {check} }}"));
    assert_eq!(after.len(), 2);
    assert_eq!(before[&2], after[&2]);
}

#[test]
fn rust_semantic_fixture_preserves_protocol_facts() {
    let analysis = analyze("semantic_fixture");
    let nodes = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) => Some(node),
            _ => None,
        })
        .collect::<Vec<_>>();

    let handlers = nodes
        .iter()
        .filter(|node| node.name == "error-handler:rust")
        .count();
    assert_eq!(handlers, 7);

    let actions = nodes
        .iter()
        .map(|node| node.name.as_str())
        .filter(|name| name.starts_with("error-action:"))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        actions,
        [
            "error-action:propagate",
            "error-action:record",
            "error-action:recover",
        ]
        .into_iter()
        .collect()
    );

    let flows = nodes
        .iter()
        .map(|node| node.name.as_str())
        .filter(|name| name.starts_with("error-flow:"))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        flows,
        [
            "error-flow:continuation",
            "error-flow:enclosing-propagation",
            "error-flow:fallback",
        ]
        .into_iter()
        .collect()
    );

    let operations = nodes
        .iter()
        .filter(|node| node.name == "outcome-operation:rust:fallible")
        .collect::<Vec<_>>();
    assert_eq!(operations.len(), 6);

    let action_ids = nodes
        .iter()
        .filter(|node| node.name == "outcome-action:consume")
        .map(|node| node.id.as_str())
        .collect::<BTreeSet<_>>();
    let consumed = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Edge(edge)
                if edge.relation == "contains" && action_ids.contains(edge.target.as_str()) =>
            {
                Some(edge.source.as_str())
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(consumed.len(), 4);
}

#[test]
fn rust_discovers_nested_workspace_without_root_manifest() {
    let analysis = analyze("nested_repository");
    for package in ["nested-core", "nested-cli"] {
        assert!(
            analysis.records.iter().any(|record| matches!(
                record,
                FactRecord::Node(node)
                    if node.kind == "module"
                        && node.attributes.as_ref().and_then(|value| value.get("package"))
                            == Some(&serde_json::json!(package))
            )),
            "missing nested package {package}"
        );
    }
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Node(node)
            if node.kind == "file" && node.path.starts_with("native/vector-engine/")
    )));
}

#[test]
fn rust_analysis_is_deterministic() {
    for fixture in ["sample", "semantic_fixture", "nested_repository"] {
        assert_eq!(
            analyze(fixture),
            analyze(fixture),
            "fixture {fixture} changed output"
        );
    }
}

#[test]
fn rust_parallel_analysis_matches_serial_records_and_bytes() {
    let serial = analyze_repository(fixture("sample"), 1, 1, 2);
    let serial_bytes = canonical_bytes(&serial);
    for (workers, shards, fan_in) in [(2, 3, 2), (3, 4, 4), (4, 5, 8)] {
        let parallel = analyze_repository(fixture("sample"), workers, shards, fan_in);
        assert_eq!(
            parallel.records, serial.records,
            "records differ for workers={workers}, shards={shards}, fan_in={fan_in}"
        );
        assert_eq!(
            canonical_bytes(&parallel),
            serial_bytes,
            "bytes differ for workers={workers}, shards={shards}, fan_in={fan_in}"
        );
    }
}

#[test]
fn rust_parser_recovers_partial_file_and_preserves_path_module_ownership() {
    let repository = TempRepository::new("recovery-path");
    repository.write(
        "Cargo.toml",
        "[package]\nname = \"recovery_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repository.write(
        "src/lib.rs",
        "#[path = \"alternate.rs\"]\nmod relocated;\npub fn root_marker() {}\n",
    );
    repository.write(
        "src/alternate.rs",
        "pub fn recovered_before() {}\npub fn half_edited( {\npub fn recovered_after() {}\n",
    );

    let analysis = analyze_repository(repository.0.clone(), 3, 5, 4);
    let module = node(
        &analysis.records,
        "recovery_fixture::recovery_fixture::relocated",
    );
    let recovered = node(
        &analysis.records,
        "recovery_fixture::recovery_fixture::relocated::recovered_before",
    );
    assert_eq!(recovered.path, "src/alternate.rs");
    let file = analysis
        .records
        .iter()
        .find_map(|record| match record {
            FactRecord::Node(node) if node.kind == "file" && node.path == "src/alternate.rs" => {
                Some(node)
            }
            _ => None,
        })
        .expect("missing external module file node");
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "contains"
                && edge.source == file.id
                && edge.target == recovered.id
    )));
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "contains"
                && edge.source == module.id
                && edge.target == file.id
    )));
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Node(node)
            if node.qualified_name
                == "recovery_fixture::recovery_fixture::relocated::recovered_after"
                && node.path == "src/alternate.rs"
    )));
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Unresolved(value)
            if value.relation == "contains"
                && value.expression == "Rust syntax could not be fully parsed"
                && value.reason == "unsupported-form"
                && value.span.as_ref().is_some_and(|span| span.path == "src/alternate.rs")
    )));
}

fn node<'a>(records: &'a [FactRecord], qualified: &str) -> &'a lexicon::NodeRecord {
    records
        .iter()
        .find_map(|record| match record {
            FactRecord::Node(node) if node.qualified_name == qualified => Some(node),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing node {qualified}"))
}

fn assert_edge(records: &[FactRecord], source: &str, target: &str, relation: &str) {
    let source = node(records, source);
    let target = node(records, target);
    assert!(
        records.iter().any(|record| matches!(
            record,
            FactRecord::Edge(edge)
                if edge.source == source.id
                    && edge.target == target.id
                    && edge.relation == relation
        )),
        "missing {relation}: {source:?} -> {target:?}"
    );
}

#[test]
fn rust_array_literals_merge_elements_and_tuples_preserve_destructuring() {
    let repo = TempRepository::new("array-tuple-values");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"arr_tuple\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub struct Alpha;
pub struct Beta;

impl Alpha {
    pub fn new() -> Self { Self }
    pub fn run_a(&self) {}
}

impl Beta {
    pub fn new() -> Self { Self }
    pub fn run_b(&self) {}
}

pub fn first_cb() {}
pub fn second_cb() {}

pub fn iterate_array_elements() {
    let callbacks: [fn(); 2] = [first_cb, second_cb];
    for cb in callbacks {
        cb();
    }
}

pub fn index_array_elements(index: usize) {
    let callbacks: [fn(); 2] = [first_cb, second_cb];
    callbacks[index]();
}

pub fn index_named_position() {
    const FIRST: usize = 0;
    let callbacks: [fn(); 2] = [first_cb, second_cb];
    callbacks[FIRST]();
}

pub fn index_array_constant_zero() {
    let callbacks = [first_cb, second_cb];
    callbacks[0]();
}

pub fn index_array_constant_one() {
    let callbacks: [fn(); 2] = [first_cb, second_cb];
    callbacks[1]();
}

pub fn index_inline_array_literal() {
    [first_cb, second_cb][1_usize]();
}

pub fn index_ref_array_constant() {
    let callbacks = [first_cb, second_cb];
    (&callbacks)[0]();
}

pub fn index_mut_array_stays_sound() {
    let mut callbacks = [first_cb, second_cb];
    callbacks[0] = second_cb;
    callbacks[0]();
}

pub fn index_copied_array() {
    let callbacks: [fn(); 2] = [first_cb, second_cb];
    let copied = callbacks;
    let alias = &copied;
    copied[0]();
    alias[0]();
}

pub fn index_conditional_shadow() {
    let callbacks: [fn(); 2] = [first_cb, first_cb];
    #[cfg(feature = "alt")]
    #[allow(unused)]
    let callbacks: [fn(); 2] = [second_cb, second_cb];
    callbacks[0]();
}

pub fn index_disabled_shadow() {
    let callbacks: [fn(); 2] = [first_cb, second_cb];
    #[cfg(any())]
    #[cfg(feature = "alt")]
    let callbacks: [fn(); 2] = [second_cb, first_cb];
    callbacks[0]();
}

pub fn index_after_patterns() {
    let callbacks: [fn(); 2] = [first_cb, second_cb];
    { let (callbacks, _) = (1, 2); let _ = callbacks; }
    if let Some(callbacks) = Some(1) { let _ = callbacks; }
    for callbacks in [1] { let _ = callbacks; }
    match Some(1) { Some(callbacks) => { let _ = callbacks; }, None => {} }
    callbacks[0]();
}

pub fn index_array_shadowing_scalar() {
    let callbacks = 0;
    {
        let callbacks: [fn(); 2] = [first_cb, second_cb];
        callbacks[0]();
    }
    let _ = callbacks;
}

pub fn index_shadowed_array_stays_sound() {
    let callbacks = [first_cb, second_cb];
    {
        let callbacks = [second_cb, first_cb];
        callbacks[0]();
    }
}

pub fn index_out_of_bounds_array_falls_back() {
    let callbacks = [first_cb, second_cb];
    callbacks[5]();
}

pub fn returned_callbacks() -> [fn(); 2] {
    [first_cb, second_cb]
}

pub fn index_propagated_array() {
    returned_callbacks()[0]();
}

pub fn tuple_field_access() {
    let pair = (Alpha::new(), Beta::new());
    pair.0.run_a();
    pair.1.run_b();
}

pub fn tuple_pattern_destructuring() {
    let (a, b) = (Alpha::new(), Beta::new());
    a.run_a();
    b.run_b();
}

pub fn wrapped_tuple_destructuring() {
    if let Some((wa, wb)) = Some((Alpha::new(), Beta::new())) {
        wa.run_a();
        wb.run_b();
    }
}
"#,
    );

    let mut source = fs::read_to_string(repo.0.join("src/lib.rs")).unwrap();
    for index in [0, 31, 32] {
        source.push_str(&format!(
            "pub fn wide_{index}() {{ let cb: [fn(); 33] = [first_cb, {}]; cb[{index}](); }}\n",
            "second_cb,".repeat(32)
        ));
    }
    repo.write("src/lib.rs", &source);
    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    for caller in [
        "arr_tuple::arr_tuple::wide_32",
        "arr_tuple::arr_tuple::index_conditional_shadow",
        "arr_tuple::arr_tuple::iterate_array_elements",
        "arr_tuple::arr_tuple::index_array_elements",
        "arr_tuple::arr_tuple::index_named_position",
        "arr_tuple::arr_tuple::index_propagated_array",
        "arr_tuple::arr_tuple::index_mut_array_stays_sound",
        "arr_tuple::arr_tuple::index_out_of_bounds_array_falls_back",
    ] {
        assert_edge(
            &analysis.records,
            caller,
            "arr_tuple::arr_tuple::first_cb",
            "possible-calls",
        );
        assert_edge(
            &analysis.records,
            caller,
            "arr_tuple::arr_tuple::second_cb",
            "possible-calls",
        );
    }
    for caller in [
        "arr_tuple::arr_tuple::wide_0",
        "arr_tuple::arr_tuple::index_disabled_shadow",
        "arr_tuple::arr_tuple::index_array_constant_zero",
        "arr_tuple::arr_tuple::index_ref_array_constant",
        "arr_tuple::arr_tuple::index_array_shadowing_scalar",
        "arr_tuple::arr_tuple::index_after_patterns",
        "arr_tuple::arr_tuple::index_copied_array",
    ] {
        assert_edge(
            &analysis.records,
            caller,
            "arr_tuple::arr_tuple::first_cb",
            "calls",
        );
        assert_no_call_edge(&analysis.records, caller, "arr_tuple::arr_tuple::second_cb");
    }
    for caller in [
        "arr_tuple::arr_tuple::wide_31",
        "arr_tuple::arr_tuple::index_array_constant_one",
        "arr_tuple::arr_tuple::index_inline_array_literal",
        "arr_tuple::arr_tuple::index_shadowed_array_stays_sound",
    ] {
        assert_edge(
            &analysis.records,
            caller,
            "arr_tuple::arr_tuple::second_cb",
            "calls",
        );
        assert_no_call_edge(&analysis.records, caller, "arr_tuple::arr_tuple::first_cb");
    }
    for caller in [
        "arr_tuple::arr_tuple::tuple_field_access",
        "arr_tuple::arr_tuple::tuple_pattern_destructuring",
        "arr_tuple::arr_tuple::wrapped_tuple_destructuring",
    ] {
        assert_edge(
            &analysis.records,
            caller,
            "arr_tuple::arr_tuple::Alpha::run_a",
            "calls",
        );
        assert_edge(
            &analysis.records,
            caller,
            "arr_tuple::arr_tuple::Beta::run_b",
            "calls",
        );
    }
}

#[test]
fn rust_concrete_result_err_patterns_resolve_error_methods() {
    let repo = TempRepository::new("result-err-slot");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"res_err\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub struct ReportError;

impl ReportError {
    pub fn report(&self) {}
}

pub fn fail() -> Result<(), ReportError> {
    Err(ReportError)
}

pub fn handle_returned() {
    if let Err(err) = fail() {
        err.report();
    }
}

pub fn handle_argument(result: Result<(), ReportError>) {
    if let Err(err) = result {
        err.report();
    }
}

pub fn drive_argument() {
    handle_argument(Err(ReportError));
}
"#,
    );

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    assert_edge(
        &analysis.records,
        "res_err::res_err::handle_returned",
        "res_err::res_err::ReportError::report",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "res_err::res_err::handle_argument",
        "res_err::res_err::ReportError::report",
        "calls",
    );
}

#[test]
fn rust_generic_self_methods_preserve_propagated_type_arguments() {
    let repo = TempRepository::new("generic-self");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"gen_self\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub struct Alpha;
impl Alpha {
    pub fn ping(&self) {}
}

pub struct Boxed<T>(pub T);

impl<T> Boxed<T> {
    pub fn id(self) -> Self {
        self
    }
}

pub fn round_trip(input: Boxed<Alpha>) {
    let wrapped = input.id();
    let Boxed(inner) = wrapped;
    inner.ping();
}
"#,
    );

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    assert_edge(
        &analysis.records,
        "gen_self::gen_self::round_trip",
        "gen_self::gen_self::Alpha::ping",
        "possible-calls",
    );
}

#[test]
fn rust_short_names_isolate_unrelated_crates_and_explicit_builtin_imports() {
    let repo = TempRepository::new("short-name-scope");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crate_a\", \"crate_b\"]\nresolver = \"2\"\n",
    );
    repo.write(
        "crate_a/Cargo.toml",
        "[package]\nname = \"crate_a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\next_dep = \"1.0\"\n",
    );
    repo.write(
        "crate_a/src/lib.rs",
        r#"
pub struct Command;
impl Command {
    pub fn new() -> Self { Self }
    pub fn status(&self) {}
}

pub struct Client;
impl Client {
    pub fn send(&self) {}
}

pub mod cli {
    pub struct Command;
    impl Command {
        pub fn status(&self) {}
    }
    pub fn local_only() {}
}

pub mod wrapper {
    pub use std::process::Command;
}

pub mod reexported_runner {
    use crate::wrapper::Command;

    pub fn spawn(mut cmd: Command) {
        let _ = cmd.status();
    }
}

pub mod runner {
    use crate::cli::local_only;
    use crate::cli::*;
    use ext_dep::Client;
    use std::process::Command;

    pub fn spawn(mut cmd: Command, client: Client) {
        let _ = cmd.status();
        let _ = Command::new();
        let _ = client.send();
        local_only();
    }
}

pub mod facade {
    pub use crate::cli::local_only;
}

pub fn call_child_reexport() {
    facade::local_only();
}

pub fn probe() {
    only_in_b();
}
"#,
    );
    repo.write(
        "crate_b/Cargo.toml",
        "[package]\nname = \"crate_b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("crate_b/src/lib.rs", "pub fn only_in_b() {}\n");

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    assert_no_call_edge(
        &analysis.records,
        "crate_a::crate_a::probe",
        "crate_b::crate_b::only_in_b",
    );

    assert_no_call_edge(
        &analysis.records,
        "crate_a::crate_a::runner::spawn",
        "crate_a::crate_a::Command::status",
    );
    assert_no_call_edge(
        &analysis.records,
        "crate_a::crate_a::runner::spawn",
        "crate_a::crate_a::Command::new",
    );
    assert_no_call_edge(
        &analysis.records,
        "crate_a::crate_a::runner::spawn",
        "crate_a::crate_a::cli::Command::status",
    );
    assert_no_call_edge(
        &analysis.records,
        "crate_a::crate_a::runner::spawn",
        "crate_a::crate_a::Client::send",
    );
    assert_no_call_edge(
        &analysis.records,
        "crate_a::crate_a::reexported_runner::spawn",
        "crate_a::crate_a::Command::status",
    );
    let reexported_spawn = node(
        &analysis.records,
        "crate_a::crate_a::reexported_runner::spawn",
    );
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Unresolved(value)
            if value.source == reexported_spawn.id
                && value.relation == "calls"
                && value.reason == "builtin-target"
                && value.expression.contains("status")
    )));
    assert_edge(
        &analysis.records,
        "crate_a::crate_a::call_child_reexport",
        "crate_a::crate_a::cli::local_only",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "crate_a::crate_a::runner::spawn",
        "crate_a::crate_a::cli::local_only",
        "calls",
    );

    let spawn = node(&analysis.records, "crate_a::crate_a::runner::spawn");
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Unresolved(value)
            if value.source == spawn.id
                && value.relation == "calls"
                && value.reason == "builtin-target"
                && value.expression.contains("status")
    )));
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Unresolved(value)
            if value.source == spawn.id
                && value.relation == "calls"
                && value.reason == "builtin-target"
                && value.expression.replace(' ', "").contains("Command::new")
    )));
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Unresolved(value)
            if value.source == spawn.id
                && value.relation == "calls"
                && value.reason == "external-target"
                && value.expression.contains("send")
    )));
}

#[test]
fn rust_transitive_dependencies_stay_out_of_bare_name_fallback() {
    let repo = TempRepository::new("transitive-scope");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"b\", \"c\", \"d\"]\nresolver = \"2\"\n",
    );
    repo.write(
        "a/Cargo.toml",
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nb = { path = \"../b\" }\n",
    );
    repo.write(
        "a/src/lib.rs",
        r#"
pub fn check() {
    drop(String::new());
    b::direct_helper();
    b::reexported();
    b::prelude::glob_reexported();
}

pub mod via_glob {
    use b::prelude::*;

    pub fn run() {
        glob_reexported();
    }
}

pub fn probe_transitive() {
    transitive_only();
    direct_unimported();
}
"#,
    );
    repo.write(
        "b/Cargo.toml",
        "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nc = { path = \"../c\" }\n",
    );
    repo.write(
        "b/src/lib.rs",
        r#"
pub use c::reexported;

pub mod prelude {
    pub use c::*;
}

pub fn direct_helper() {}
pub fn direct_unimported() {}
"#,
    );
    repo.write(
        "c/Cargo.toml",
        "[package]\nname = \"c\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "c/src/lib.rs",
        r#"
pub fn drop(_: String) {}
pub fn reexported() {}
pub fn glob_reexported() {}
pub fn transitive_only() {}
"#,
    );
    repo.write(
        "d/Cargo.toml",
        "[package]\nname = \"d\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("d/src/lib.rs", "pub fn drop(_: String) {}\n");

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    assert_no_call_edge(&analysis.records, "a::a::check", "c::c::drop");
    assert_no_call_edge(&analysis.records, "a::a::check", "d::d::drop");
    assert_no_call_edge(
        &analysis.records,
        "a::a::probe_transitive",
        "c::c::transitive_only",
    );
    assert_no_call_edge(
        &analysis.records,
        "a::a::probe_transitive",
        "b::b::direct_unimported",
    );
    assert_edge(
        &analysis.records,
        "a::a::via_glob::run",
        "c::c::glob_reexported",
        "calls",
    );

    let check = node(&analysis.records, "a::a::check");
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Unresolved(value)
            if value.source == check.id
                && value.relation == "calls"
                && value.reason == "builtin-target"
                && value.expression.contains("drop")
    )));
    assert_edge(
        &analysis.records,
        "a::a::check",
        "b::b::direct_helper",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "a::a::check",
        "c::c::reexported",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "a::a::check",
        "c::c::glob_reexported",
        "calls",
    );
}

fn assert_no_call_edge(records: &[FactRecord], source: &str, target: &str) {
    let source = node(records, source);
    let target = node(records, target);
    assert!(
        !records.iter().any(|record| matches!(
            record,
            FactRecord::Edge(edge)
                if edge.source == source.id
                    && edge.target == target.id
                    && matches!(edge.relation.as_str(), "calls" | "possible-calls")
        )),
        "unexpected call edge: {source:?} -> {target:?}"
    );
}

#[test]
fn rust_concrete_parameters_and_returns_stay_isolated_from_generic_wrappers() {
    let repo = TempRepository::new("concrete-isolation");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"concrete_iso\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub struct Alpha;
pub struct Beta;

impl Alpha {
    pub fn new() -> Self { Self }
    pub fn check(&self) -> Alpha {
        self.ping();
        Alpha::new()
    }
    pub fn ping(&self) {}
}

impl Beta {
    pub fn new() -> Self { Self }
    pub fn ping(&self) {}
}

pub fn with_ctx<T>(f: impl FnOnce() -> T) -> T {
    f()
}

pub fn drive() {
    let a = with_ctx(|| Alpha::new());
    let _b = with_ctx(|| Beta::new());
    let checked = a.check();
    checked.ping();
}
"#,
    );

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    assert_edge(
        &analysis.records,
        "concrete_iso::concrete_iso::Alpha::check",
        "concrete_iso::concrete_iso::Alpha::ping",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "concrete_iso::concrete_iso::drive",
        "concrete_iso::concrete_iso::Alpha::ping",
        "calls",
    );
    let check = node(
        &analysis.records,
        "concrete_iso::concrete_iso::Alpha::check",
    );
    let beta_ping = node(&analysis.records, "concrete_iso::concrete_iso::Beta::ping");
    assert!(!analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.source == check.id
                && edge.target == beta_ping.id
                && matches!(edge.relation.as_str(), "calls" | "possible-calls")
    )));
}

#[test]
fn rust_globs_respect_private_bindings_and_constructor_fields() {
    let repo = TempRepository::new("rust-glob-visibility");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"vis\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("src/lib.rs", r#"
mod origin { pub fn wrong() {} }
mod parent {
    use crate::origin::wrong as hidden;
    pub mod facade {
        pub use crate::parent::*;
        pub fn inside() { hidden(); }
    }
}
mod other { pub fn hidden() {} }
mod consumer {
    use crate::parent::facade::*;
    use crate::other::*;
    pub fn run() { hidden(); }
}
mod types {
    struct Private(pub u8);
    pub struct Restricted(pub u8, u8);
    pub struct Public(pub /* one */ u8, pub // two
        u8);
    pub fn local() { Private(0); Restricted(1, 2); }
}
mod factories {
    pub fn Private(_: u8) {}
    pub fn Restricted(_: u8, _: u8) {}
}
mod exports {
    pub use crate::types::*;
    pub use crate::factories::*;
}
pub fn make() { crate::exports::Private(0); crate::exports::Restricted(1, 2); crate::exports::Public(3, 4); }
"#);
    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let records = &analysis.records;
    let run = "vis::vis::consumer::run";
    let hidden = "vis::vis::origin::wrong";
    assert_edge(records, "vis::vis::parent::facade::inside", hidden, "calls");
    assert_edge(records, run, "vis::vis::other::hidden", "calls");
    assert_no_call_edge(records, run, hidden);

    let make = "vis::vis::make";
    for name in ["Private", "Restricted"] {
        let constructor = format!("vis::vis::types::{name}::constructor");
        assert_edge(records, "vis::vis::types::local", &constructor, "calls");
        assert_edge(
            records,
            make,
            &format!("vis::vis::factories::{name}"),
            "calls",
        );
        assert_no_call_edge(records, make, &constructor);
    }
    assert_edge(
        records,
        make,
        "vis::vis::types::Public::constructor",
        "calls",
    );
}

#[test]
fn rust_qualified_names_keep_namespace_and_shadowing_rules() {
    let repo = TempRepository::new("rust-namespaces");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"ns\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[dependencies]\nexternal = \"1.0\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub mod source {
    pub struct Item { pub n: u8 }
    impl Item { pub fn ping(&self) {} }
    pub fn first() {}
}
pub mod facade {
    pub use crate::source::Item;
    pub use crate::source::*;
    pub fn Item() {}
    pub fn first() {}
}
pub mod only_glob {
    pub use crate::source::*;
    pub fn Item() {}
}
pub fn from_glob(x: crate::only_glob::Item) { x.ping(); }
pub mod mixed {
    pub struct Token { pub n: u8 }
    fn Token() {}
    pub fn run() { crate::combined::Token(); }
    pub fn through_alias() { crate::named::Make(); }
    pub fn direct() { Token(); }
    impl Token { pub fn ping(&self) {} }
}
pub mod factory { pub fn Token() {} }
pub mod named { pub use crate::combined::Token as Make; }
pub mod combined { pub use crate::mixed::*; pub use crate::factory::*; }
pub fn use_mixed(x: crate::combined::Token) { x.ping(); crate::combined::Token(); }
pub mod imported {
    use crate::mixed::*;
    use crate::factory::*;
    pub fn run(x: Token) { x.ping(); Token(); }
}
pub mod values { pub fn Command() {} pub fn Renamed(_: u8) {} }
pub mod fallback {
    pub fn Data(_: u8) {}
    pub fn execute() {}
}
pub mod outside {
    pub use external::Event::Data;
    pub use external::execute;
    pub use crate::fallback::*;
    pub fn run() { Data(1); }
}
pub fn qualified() { crate::outside::execute(); }
pub mod early {
    pub use crate::fallback::*;
    pub use crate::late::execute;
}
pub mod moved { pub use crate::early::execute as through; }
pub mod relayed { pub use crate::moved::through as alias; }
pub mod late { pub use external::execute; }
pub fn reordered() { crate::moved::through(); crate::relayed::alias(); }
pub mod typed_alias { pub struct Item { pub n: u8 } impl Item { pub fn ping(&self) {} } }
pub mod builtin_alias { pub use std::mem::drop as Item; }
pub mod both {
    pub use crate::typed_alias::Item;
    pub use std::mem::drop as Item;
}
pub mod competing { pub fn Item(_: u8) {} }
pub mod chained {
    pub use crate::both::Item;
    pub use crate::competing::*;
}
pub fn call_chained(x: crate::chained::Item) { x.ping(); crate::chained::Item(x); }
pub mod private_value {
    pub use crate::typed_alias::Item;
    use std::mem::drop as Item;
    pub fn inner() { Item(1); }
}
pub mod public_type {
    use crate::private_value::Item;
    use crate::competing::*;
    pub fn run(x: Item) { x.ping(); Item(1); }
}
pub mod hidden_glob { pub fn Item(_: u8) {} }
pub mod private_shadow {
    pub struct Item { pub n: u8 }
    use std::mem::drop as Item;
    pub use crate::hidden_glob::*;
}
pub mod import_shadow {
    use crate::private_shadow::Item;
    use crate::competing::*;
    pub fn run() { Item(1); }
}
pub mod builtin_type_local {
    pub use std::process::Command as Item;
    pub fn Item() {}
}
pub mod builtin_type_named {
    pub use std::process::Command as Item;
    pub use crate::command_fn::Item;
}
pub mod command_fn { pub fn Item() {} }
pub mod pair_local {
    use crate::builtin_type_local::Item;
    pub fn run() { let _ = Item::new("sh"); Item(); }
}
pub mod pair_named {
    use crate::builtin_type_named::Item;
    pub fn run() { let _ = Item::new("sh"); Item(); }
}
pub mod split_alias {
    pub use std::process::Command as Item;
    pub use external::execute as Item;
    pub use crate::competing::*;
}
pub fn call_split() { crate::split_alias::Item(1); }
pub mod type_first {
    use crate::typed_alias::Item;
    use crate::builtin_alias::Item;
    pub fn run(x: Item) { x.ping(); Item(x); }
}
pub mod type_last {
    use crate::builtin_alias::Item;
    use crate::typed_alias::Item;
    pub fn run(x: Item) { x.ping(); Item(x); }
}
pub mod imported_action { pub use external::execute; }
pub mod relay_glob { pub use crate::imported_action::*; }
pub mod through_glob {
    pub use crate::relay_glob::execute;
    pub use crate::fallback::*;
    pub fn inside() { execute(); }
}
pub fn outside_glob() { crate::through_glob::execute(); }
pub mod hidden_origin { pub fn pick() {} }
pub mod bridge {
    use crate::hidden_origin::pick;
    pub fn run() { pick(); }
    pub mod child { pub fn run() { super::pick(); } }
}
pub mod visible_origin { pub fn pick() {} }
pub mod facade_globs { pub use crate::bridge::*; pub use crate::visible_origin::*; }
pub fn choose_export() { crate::facade_globs::pick(); }
pub mod forwarded {
    use crate::outside::Data as Renamed;
    use crate::values::*;
    pub fn run() { Renamed(1); }
}
pub mod origin { pub fn f() {} }
pub mod indirect { pub use crate::origin::*; }
pub mod other { pub mod m { pub fn f() {} } }
pub mod boundary {
    pub use crate::other::*;
    pub mod m { pub use crate::indirect::*; }
}
pub fn nested() { crate::boundary::m::f(); }
pub mod hidden { fn select() {} }
pub mod exposed { pub fn select() {} pub(crate) fn shared() {} }
pub mod exports { pub use crate::hidden::*; pub use crate::exposed::*; }
pub fn choose() { crate::exports::select(); crate::exports::shared(); }
pub mod runner {
    use std::process::Command;
    use crate::values::*;
    pub fn run() { Command(); }
}
pub mod sibling {
    pub fn swap() {}
}
pub mod glob_user {
    use std::mem::*;
    fn local_call() {}
    pub fn run(a: &mut u32, b: &mut u32) { swap(a, b); local_call(); }
}
pub fn typed(x: facade::Item) { x.ping(); }
pub fn direct() { crate::facade::first(); }
pub struct T;
impl T { pub fn run(&self) {} }
pub struct Alpha;
impl Alpha { pub fn run(&self) {} }
fn id<T>(x: T) -> T { x }
pub fn generic() { id(Alpha).run(); }
fn first() {}
fn second() {}
fn third() {}
pub fn conditional() { [#[cfg(any())] first as fn(), second as fn(), third][1](); }
pub fn uncertain() { [#[cfg(unix)] first as fn(), second as fn(), third][1](); }
pub fn shadowed() {
    let a: [fn(); 2] = [first, second];
    { let a = 1; let _ = a; }
    { let a: [fn(); 2] = [second, first]; a[1](); }
    a[0]();
}
pub fn local() { let a: [fn(); 2] = [#[cfg(all())] first, second]; a[1](); }
pub fn inline() { [#[cfg(all())] first as fn(), second][1](); }
"#,
    );
    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let records = &analysis.records;
    assert_edge(
        records,
        "ns::ns::typed",
        "ns::ns::source::Item::ping",
        "calls",
    );
    assert_edge(records, "ns::ns::direct", "ns::ns::facade::first", "calls");
    assert_no_call_edge(records, "ns::ns::direct", "ns::ns::source::first");
    assert_no_call_edge(records, "ns::ns::outside::run", "ns::ns::fallback::Data");
    assert_no_call_edge(records, "ns::ns::qualified", "ns::ns::fallback::execute");
    assert_no_call_edge(records, "ns::ns::reordered", "ns::ns::fallback::execute");
    for caller in ["ns::ns::through_glob::inside", "ns::ns::outside_glob"] {
        assert_no_call_edge(records, caller, "ns::ns::fallback::execute");
    }
    let reordered = node(records, "ns::ns::reordered");
    for expression in ["crate::moved::through()", "crate::relayed::alias()"] {
        assert!(
            records.iter().any(|r| matches!(r,
            FactRecord::Unresolved(u) if u.source == reordered.id
                && u.relation == "calls" && u.expression.replace(' ', "") == expression)),
            "{expression}"
        );
    }
    assert_edge(
        records,
        "ns::ns::call_chained",
        "ns::ns::typed_alias::Item::ping",
        "calls",
    );
    assert_no_call_edge(records, "ns::ns::call_chained", "ns::ns::competing::Item");
    assert_no_call_edge(records, "ns::ns::call_split", "ns::ns::competing::Item");
    assert_edge(
        records,
        "ns::ns::import_shadow::run",
        "ns::ns::competing::Item",
        "calls",
    );
    assert_no_call_edge(
        records,
        "ns::ns::import_shadow::run",
        "ns::ns::hidden_glob::Item",
    );
    assert_edge(
        records,
        "ns::ns::public_type::run",
        "ns::ns::competing::Item",
        "calls",
    );
    assert_edge(
        records,
        "ns::ns::public_type::run",
        "ns::ns::typed_alias::Item::ping",
        "calls",
    );
    for (caller, target) in [
        ("pair_local", "builtin_type_local"),
        ("pair_named", "command_fn"),
    ] {
        let name = format!("ns::ns::{caller}::run");
        let owner = node(records, &name);
        assert_edge(records, &name, &format!("ns::ns::{target}::Item"), "calls");
        assert!(records.iter().any(|r| matches!(r, FactRecord::Unresolved(u)
            if u.source == owner.id && u.reason == "builtin-target" && u.expression.replace(' ', "").contains("Item::new"))),"{name}");
    }
    for user in ["type_first", "type_last"] {
        assert_edge(
            records,
            &format!("ns::ns::{user}::run"),
            "ns::ns::typed_alias::Item::ping",
            "calls",
        );
    }
    assert_edge(
        records,
        "ns::ns::choose_export",
        "ns::ns::visible_origin::pick",
        "calls",
    );
    assert_no_call_edge(
        records,
        "ns::ns::choose_export",
        "ns::ns::hidden_origin::pick",
    );
    for user in ["bridge", "bridge::child"] {
        assert_edge(
            records,
            &format!("ns::ns::{user}::run"),
            "ns::ns::hidden_origin::pick",
            "calls",
        );
    }
    assert_no_call_edge(records, "ns::ns::forwarded::run", "ns::ns::values::Renamed");
    assert_edge(records, "ns::ns::nested", "ns::ns::origin::f", "calls");
    assert_no_call_edge(records, "ns::ns::nested", "ns::ns::other::m::f");
    assert_edge(
        records,
        "ns::ns::choose",
        "ns::ns::exposed::select",
        "calls",
    );
    assert_edge(
        records,
        "ns::ns::choose",
        "ns::ns::exposed::shared",
        "calls",
    );
    assert_no_call_edge(records, "ns::ns::choose", "ns::ns::hidden::select");
    for caller in ["ns::ns::mixed::run", "ns::ns::mixed::through_alias"] {
        assert_edge(records, caller, "ns::ns::factory::Token", "calls");
    }
    let direct = node(records, "ns::ns::mixed::direct");
    let private = records
        .iter()
        .find_map(|record| match record {
            FactRecord::Node(n)
                if n.kind == "function" && n.qualified_name == "ns::ns::mixed::Token" =>
            {
                Some(n)
            }
            _ => None,
        })
        .unwrap();
    assert!(records.iter().any(|r| matches!(r, FactRecord::Edge(e)
        if e.source == direct.id && e.target == private.id && e.relation == "calls")));
    assert_no_call_edge(records, "ns::ns::mixed::direct", "ns::ns::factory::Token");
    for caller in ["ns::ns::use_mixed", "ns::ns::imported::run"] {
        assert_edge(records, caller, "ns::ns::mixed::Token::ping", "calls");
        assert_edge(records, caller, "ns::ns::factory::Token", "calls");
    }
    assert_no_call_edge(records, "ns::ns::glob_user::run", "ns::ns::sibling::swap");
    assert_edge(
        records,
        "ns::ns::glob_user::run",
        "ns::ns::glob_user::local_call",
        "calls",
    );
    // Propagated values for unconstrained T are possibilities, not fixed return types.
    assert_edge(
        records,
        "ns::ns::generic",
        "ns::ns::Alpha::run",
        "possible-calls",
    );
    assert_no_call_edge(records, "ns::ns::generic", "ns::ns::T::run");
    assert_edge(
        records,
        "ns::ns::from_glob",
        "ns::ns::source::Item::ping",
        "calls",
    );
    assert_edge(
        records,
        "ns::ns::runner::run",
        "ns::ns::values::Command",
        "calls",
    );
    assert_edge(records, "ns::ns::shadowed", "ns::ns::first", "calls");
    assert_no_call_edge(records, "ns::ns::shadowed", "ns::ns::second");
    assert_edge(records, "ns::ns::conditional", "ns::ns::third", "calls");
    assert_no_call_edge(records, "ns::ns::conditional", "ns::ns::second");
    assert_edge(
        records,
        "ns::ns::uncertain",
        "ns::ns::third",
        "possible-calls",
    );
    assert_edge(
        records,
        "ns::ns::uncertain",
        "ns::ns::second",
        "possible-calls",
    );
    for caller in ["ns::ns::local", "ns::ns::inline"] {
        assert_edge(records, caller, "ns::ns::second", "calls");
        assert_no_call_edge(records, caller, "ns::ns::first");
    }
}

#[test]
fn rust_duplicate_crate_names_keep_first_dependency_scope() {
    let repo = TempRepository::new("rust-duplicate-names");
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    repo.write(
        "a/Cargo.toml",
        &format!("{manifest}[dependencies]\nhelper = {{ path = \"../helper\" }}\n"),
    );
    repo.write("a/src/lib.rs", "pub fn drive() { helper::run(); }");
    repo.write("b/Cargo.toml", manifest);
    repo.write("b/src/lib.rs", "pub fn other() {}");
    repo.write("helper/Cargo.toml", &manifest.replace("app", "helper"));
    repo.write("helper/src/lib.rs", "pub fn run() {}");
    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    assert_edge(
        &analysis.records,
        "app::app::drive",
        "helper::helper::run",
        "calls",
    );
}

#[test]
fn rust_resolves_renamed_imports_from_implicit_workspace_members() {
    let repo = TempRepository::new("verbatim-members");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"app\"]\nresolver = \"2\"\n",
    );
    repo.write(
        "app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrenamed-model = { package = \"model\", path = \"../model\" }\n",
    );
    repo.write("app/src/lib.rs", "pub use renamed_model::Member;");
    repo.write(
        "model/Cargo.toml",
        "[package]\nname = \"model\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\nname = \"model_api\"\n",
    );
    repo.write("model/src/lib.rs", "pub struct Member;");

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    assert_edge(
        &analysis.records,
        "app/src/lib.rs",
        "model::model_api::Member",
        "imports",
    );
}

#[test]
fn short_macro_calls_do_not_depend_on_byte_offset() {
    let repo = TempRepository::new("macro-offsets");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    let code = format!(
        "fn f()->i32 {{42}}\nfn start(){{ assert_eq!(f(),42); }}\nfn vector(){{ let _=vec![f()]; }}\n{}\nfn later(){{ assert_eq!(f(),42); }}\nfn last(){{ let _=vec![f()]; }}\n",
        " ".repeat(350)
    );
    repo.write("src/lib.rs", &code);
    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    for name in ["start", "vector", "later", "last"] {
        assert_edge(
            &analysis.records,
            &format!("demo::demo::{name}"),
            "demo::demo::f",
            "calls",
        );
    }
}

#[test]
fn rust_resolves_function_calls_inside_macro_token_trees_and_skips_stringify() {
    let repo = TempRepository::new("macro-body-calls");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        r#"
pub mod sub {
    pub fn build() -> i32 { 42 }
}

fn helper() -> i32 { 1 }
fn nested(x: i32) -> i32 { x + 1 }
fn ignored() -> i32 { 0 }
fn selected() -> i32 { 2 }
fn generic<T>() -> i32 { 3 }

mod types { pub mod helper {} }
mod m {
    pub fn choose() -> bool { false }
    pub mod sub { pub fn choose() -> bool { true } }
}
fn ordered() {
    assert!({ use m::choose as chosen; use m::sub as m; chosen() });
}
fn reversed() {
    assert!({ use m::sub as m; use m::choose as chosen; chosen() });
}
fn inner_import() {
    let f = ignored;
    { use crate::selected as f; assert!(f() == 2); }
}
fn same_block() {
    use crate::ignored as f;
    let f = selected;
    assert!(f() == 2);
}
fn expired() {
    { let selected = ignored; }
    assert!(selected() == 2);
}
fn inner_items() {
    let f = ignored;
    { fn f() -> i32 { 2 } assert!(f() == 2); }
    { const f: fn() -> i32 = selected; assert!(f() == 2); }
    { static f: fn() -> i32 = selected; assert!(f() == 2); }
}
mod actual { pub fn choose() -> bool { true } }
fn chained() {
    assert!({ use m::choose as chosen; use crate::actual as m; chosen() });
}
fn qualified() {
    assert!({ use crate::actual as m; matches!(m::choose(), true) });
}
fn module_only() {
    assert!({ use crate::types::helper; helper() == 1 });
}
fn enclosing() {
    use crate::actual as m;
    assert!(m::choose());
    let _ = format!("{}", m::choose());
}
fn same_name() {
    assert!({ use m::choose as m; !m() });
}
fn blocked() {
    assert!({
        mod m { pub fn choose() -> bool { true } }
        use m::choose as chosen;
        chosen() && crate::selected() == 2
    });
}
fn reassigned() {
    assert!({
        let mut f: fn() -> i32 = ignored;
        f = selected;
        f() == 2
    });
}

mod local {
    pub mod mem { pub fn drop(_: i32) {} }
}
fn absolute() {
    assert!({
        use crate::local as std;
        use ::std::mem::drop as discard;
        discard(1);
        true
    });
}
fn relative_path() {
    assert!({
        use crate::local as std;
        use std::mem::drop as discard;
        discard(1);
        true
    });
}
fn raw_name() {
    let f = ignored;
    assert!({ use crate::selected as r#f; f() == 2 });
    assert!({ let r#f = selected; f() == 2 });
    assert!({ let f = selected; r#f() == 2 });
}
fn raw_prefix() {
    assert!({ use crate::actual as r#m; m::choose() });
}
fn gated_import() {
    #[cfg(any())] use crate::ignored as selected;
    assert!(selected() == 2);
}
fn gated_alias() {
    #[cfg(any())] use crate::m as actual;
    assert!(actual::choose());
}
fn gated_items() {
    assert!({ #[cfg(any())] use crate::ignored as selected; selected() == 2 });
}
fn gated_local() {
    assert!({
        let f = selected;
        #[cfg(any())] let f = ignored;
        #[cfg(any())] ignored();
        f() == 2
    });
}
fn feature_alias() {
    #[cfg(feature = "alt")] use crate::m as actual;
    assert!(actual::choose() || crate::selected() == 2);
}
fn r#type() -> i32 { 2 }
fn direct_raw() { assert!(r#type() == 2); }
fn imported_raw() { assert!({use crate::r#type as f; f() == 2}); }
fn direct_alias() { assert!({use crate::selected as f; use f as g; g() == 2}); }
fn forward_alias() { assert!({use f as g; use crate::selected as f; g() == 2}); }
fn saved() {
    use crate::selected as ignored;
    let f = ignored;
    assert!(f() == 2);
}
fn saved_module() {
    use crate::actual as m;
    let f = m::choose;
    assert!(f());
}
fn optional_binding() {
    #[cfg(feature="alt")] let selected = ignored;
    assert!(selected() == if cfg!(feature="alt") {0} else {2});
}
fn commented_gate() { #[cfg(any(/*none*/))] assert!(ignored() == 1); }
fn copied_raw() {
    let ignored = ignored;
    let r#ignored = selected;
    let f = ignored;
    assert!(f() == 2);
}
fn copied_plain() {
    let r#ignored = ignored;
    let ignored = selected;
    let f = r#ignored;
    assert!(f() == 2);
}
fn ordinary_glob() { use crate::types::*; ignored(); crate::selected(); }
fn raw_stack() {
    let f = ignored;
    {let r#f = selected; assert!(f() == 2);}
    assert!(f() == 0);
}
fn factory() -> fn() -> i32 { selected }
fn from_result() {
    use crate::factory;
    let f = factory();
    assert!(f() == 2);
}
fn from_generic() {
    use crate::generic as build;
    let f = build::<i32>;
    assert!(f() == 3);
}
fn raw_plain() {
    assert!({ use crate::r#selected as f; f() == 2 });
}
fn plain_direct() { assert!(r#selected() == 2); }
fn conditional_import() {
    let f = ignored;
    {
        use crate::selected as f;
        #[cfg(feature = "alt")] let f = ignored;
        assert!(f() == if cfg!(feature="alt") {0} else {2});
    }
}
mod inner_factory { pub fn factory() -> fn() -> i32 { crate::selected } }
mod outer_factory {
    fn factory() -> fn() -> i32 { crate::ignored }
    pub fn maker() -> fn() -> i32 {
        use crate::inner_factory::factory;
        factory()
    }
    pub fn imported() {
        use crate::inner_factory::factory;
        let cb = factory();
        assert!(cb() == 2);
    }
}
fn renamed_factory() {
    use crate::inner_factory::factory as make;
    let cb = make();
    assert!(cb() == 2);
}
fn qualified_factory() {
    use crate::inner_factory as m;
    let cb = m::factory();
    assert!(cb() == 2);
}
fn from_summary() {
    let cb = outer_factory::maker();
    assert!(cb() == 2);
}
fn conditional_prefix() {
    use crate::actual as m;
    {
        #[cfg(feature = "alt")] use crate::m::sub as m;
        m::choose();
        helper();
        assert!(selected() == 2);
    }
}
fn ordinary_after() {}
fn named_struct() {
    assert!({ struct helper { x: bool } helper() == 1 });
}
fn wildcard() {
    assert!({ use std::fmt::*; crate::selected() == 2 });
}
fn grouped() {
    assert!({ use crate::{selected as chosen, sub::*}; chosen() == 2 });
}
fn cycle() {
    assert!({ use a::b as a; a::ignored(); crate::selected() == 2 });
}
fn shadow_scope() {
    assert!({ let helper = selected; { let helper = ignored; helper(); } helper() == 2 });
}

fn locally_bound() {
    let helper = selected;
    assert_eq!(helper(), 2);
}

pub fn caller() -> Vec<i32> {
    assert_eq!(nested(helper()), 2);
    let _s = stringify!(ignored());
    assert_eq!(stringify!(ignored()), "ignored()");
    assert_eq!(format!("{}", generic::<Vec<u8>>()), "3");
    assert!({ fn ignored() {} true });
    assert!({ let ignored = selected; ignored() == 2 });
    assert!([selected].iter().all(|ignored| ignored() == 2));
    assert!({ let (ignored,) = (selected,); ignored() == 2 });
    assert!(match Some(selected) { Some(ignored) => ignored() == 2, None => false });
    assert!(if let Some(ignored) = Some(selected) { ignored() == 2 } else { false });
    assert!({ for ignored in [selected] { ignored(); } true });
    assert!({ const ignored: fn() -> i32 = selected; ignored() == 2 });
    assert!({ static ignored: fn() -> i32 = selected; ignored() == 2 });
    vec![sub::build()]
}
"#,
    );

    let source = repo.0.join("src/lib.rs");
    let mut code = fs::read_to_string(&source).unwrap();
    code.push_str(&format!(
        "fn bounded() {{ {}ignored(){}; selected(); }}",
        "m!(".repeat(42),
        ")".repeat(42)
    ));
    code.push_str(
        "fn renamed() { assert!({ use crate::{selected as ignored}; ignored() == 2 }); }",
    );
    code.push_str(&format!(
        "fn many() {{ {} assert!(ignored() == 0); selected(); }}",
        "assert!(true);".repeat(256)
    ));
    code.push_str(&format!(
        "fn deep() {{ assert!({{ crate::selected(); let {}ignored{} = selected; ignored() == 2 }}); }}",
        "(".repeat(70),
        ",)".repeat(70)
    ));
    code.push_str(&format!(
        "fn fanout() {{ use crate::ordinary_after; assert!({{ {} ignored() == 0 }}); stringify!(ignored()); assert!(ignored() == 0); let cb = ordinary_after; cb(); {{ use crate::inner_factory::factory as late; late(); assert!(true); }} }}",
        "selected();".repeat(4096)
    ));
    code.push_str(&format!(
        "fn ordinary_depth() {{ use crate::{}ignored{}; crate::selected(); }}",
        "{".repeat(70),
        "}".repeat(70)
    ));
    code.push_str("fn ordinary_chain() { use crate::ignored as a0;");
    for i in 0..65 {
        code.push_str(&format!("use a{i} as a{};", i + 1));
    }
    code.push_str("crate::selected(); }");
    code.push_str(&format!(
        "fn ordinary_limit() {{ {} crate::selected(); }}",
        "use crate::ignored as _;".repeat(4097)
    ));
    repo.write("src/lib.rs", &code);
    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let skipped = node(&analysis.records, "demo::demo::ignored");
    for name in ["copied_raw", "copied_plain"] {
        let owner = format!("demo::demo::{name}");
        assert_edge(&analysis.records, &owner, "demo::demo::selected", "calls");
        assert_no_call_edge(&analysis.records, &owner, "demo::demo::ignored");
    }
    assert_edge(
        &analysis.records,
        "demo::demo::fanout",
        "demo::demo::ordinary_after",
        "calls",
    );
    for name in ["fanout", "outer_factory::maker"] {
        assert_edge(
            &analysis.records,
            &format!("demo::demo::{name}"),
            "demo::demo::inner_factory::factory",
            "calls",
        );
    }
    let caller = "demo::demo::from_summary";
    assert_edge(
        &analysis.records,
        caller,
        "demo::demo::selected",
        "possible-calls",
    );
    assert_no_call_edge(&analysis.records, caller, "demo::demo::ignored");
    assert_edge(
        &analysis.records,
        "demo::demo::conditional_prefix",
        "demo::demo::helper",
        "calls",
    );
    for name in ["actual", "m", "m::sub"] {
        assert_no_call_edge(
            &analysis.records,
            "demo::demo::conditional_prefix",
            &format!("demo::demo::{name}::choose"),
        );
    }
    for name in [
        "outer_factory::imported",
        "qualified_factory",
        "renamed_factory",
    ] {
        let owner = format!("demo::demo::{name}");
        assert_edge(
            &analysis.records,
            &owner,
            "demo::demo::inner_factory::factory",
            "calls",
        );
        assert_edge(
            &analysis.records,
            &owner,
            "demo::demo::selected",
            "possible-calls",
        );
        assert_no_call_edge(
            &analysis.records,
            &owner,
            "demo::demo::outer_factory::factory",
        );
        assert_no_call_edge(&analysis.records, &owner, "demo::demo::ignored");
    }
    let factory = node(&analysis.records, "demo::demo::factory");
    let owner = node(&analysis.records, "demo::demo::from_result");
    assert_eq!(
        analysis
            .records
            .iter()
            .filter(|r| matches!(r, FactRecord::Edge(e)
        if e.source == owner.id && e.target == factory.id && e.relation.ends_with("calls")))
            .count(),
        1
    );
    assert_edge(
        &analysis.records,
        "demo::demo::from_result",
        "demo::demo::selected",
        "possible-calls",
    );
    for name in ["raw_plain", "plain_direct"] {
        assert_edge(
            &analysis.records,
            &format!("demo::demo::{name}"),
            "demo::demo::selected",
            "calls",
        );
    }
    assert_edge(
        &analysis.records,
        "demo::demo::from_generic",
        "demo::demo::generic",
        "calls",
    );
    for target in ["ignored", "selected"] {
        assert_edge(
            &analysis.records,
            "demo::demo::conditional_import",
            &format!("demo::demo::{target}"),
            "possible-calls",
        );
    }
    for name in ["direct_raw", "imported_raw"] {
        assert_edge(
            &analysis.records,
            &format!("demo::demo::{name}"),
            "demo::demo::r#type",
            "calls",
        );
    }
    for name in ["direct_alias", "forward_alias", "saved"] {
        let owner = format!("demo::demo::{name}");
        assert_edge(&analysis.records, &owner, "demo::demo::selected", "calls");
        assert_no_call_edge(&analysis.records, &owner, "demo::demo::ignored");
    }
    for target in ["selected", "ignored"] {
        let target = format!("demo::demo::{target}");
        assert_edge(
            &analysis.records,
            "demo::demo::optional_binding",
            &target,
            "possible-calls",
        );
        assert_edge(&analysis.records, "demo::demo::raw_stack", &target, "calls");
    }
    assert_no_call_edge(
        &analysis.records,
        "demo::demo::commented_gate",
        "demo::demo::ignored",
    );
    assert_edge(
        &analysis.records,
        "demo::demo::saved_module",
        "demo::demo::actual::choose",
        "calls",
    );
    assert_no_call_edge(
        &analysis.records,
        "demo::demo::saved_module",
        "demo::demo::m::choose",
    );
    let ordinary = node(&analysis.records, "demo::demo::m::choose");
    let has_call = |caller: &str, target: &str| {
        let owner = node(&analysis.records, &format!("demo::demo::{caller}"));
        analysis.records.iter().any(|r| {
            matches!(r, FactRecord::Edge(edge)
           if edge.source == owner.id && edge.target == target && edge.relation.ends_with("calls"))
        })
    };
    for name in ["ordered", "reversed"] {
        assert!(has_call(
            name,
            &node(&analysis.records, "demo::demo::m::sub::choose").id
        ));
        assert!(!has_call(name, &ordinary.id));
    }
    for name in ["inner_import", "same_block", "expired"] {
        assert!(has_call(
            name,
            &node(&analysis.records, "demo::demo::selected").id
        ));
        assert!(!has_call(name, &skipped.id));
    }
    assert!(!has_call("inner_items", &skipped.id));
    let drop = node(&analysis.records, "demo::demo::local::mem::drop");
    assert!(!has_call("absolute", &drop.id));
    assert!(has_call("relative_path", &drop.id));
    for name in [
        "gated_local",
        "gated_items",
        "gated_import",
        "raw_name",
        "feature_alias",
    ] {
        assert!(
            has_call(name, &node(&analysis.records, "demo::demo::selected").id),
            "{name}"
        );
        assert!(!has_call(name, &skipped.id), "{name}");
    }
    assert!(!has_call("feature_alias", &ordinary.id));
    assert!(!has_call(
        "feature_alias",
        &node(&analysis.records, "demo::demo::actual::choose").id
    ));
    let fanout = node(&analysis.records, "demo::demo::fanout");
    assert_eq!(
        analysis
            .records
            .iter()
            .filter(|r| matches!(r, FactRecord::Unresolved(u)
        if u.source == fanout.id && u.reason == "incomplete-analysis" && u.span.is_some()))
            .count(),
        3
    );
    assert!(!has_call("blocked", &ordinary.id));
    assert!(!has_call("reassigned", &skipped.id));
    assert!(has_call("same_name", &ordinary.id));
    let same = node(&analysis.records, "demo::demo::same_name");
    assert!(
        !analysis
            .records
            .iter()
            .any(|r| matches!(r, FactRecord::Unresolved(u)
        if u.source == same.id && u.reason == "incomplete-analysis"))
    );
    for name in [
        "chained",
        "qualified",
        "enclosing",
        "gated_alias",
        "raw_prefix",
    ] {
        let caller = format!("demo::demo::{name}");
        assert_edge(
            &analysis.records,
            &caller,
            "demo::demo::actual::choose",
            "calls",
        );
        assert!(!has_call(name, &ordinary.id));
    }
    for name in ["module_only", "named_struct"] {
        assert_edge(
            &analysis.records,
            &format!("demo::demo::{name}"),
            "demo::demo::helper",
            "calls",
        );
    }
    for name in ["selected", "ignored"] {
        assert_edge(
            &analysis.records,
            "demo::demo::shadow_scope",
            &format!("demo::demo::{name}"),
            "calls",
        );
    }
    for name in [
        "bounded",
        "many",
        "deep",
        "renamed",
        "wildcard",
        "grouped",
        "cycle",
        "blocked",
        "fanout",
        "conditional_prefix",
        "ordinary_glob",
        "ordinary_depth",
        "ordinary_chain",
        "ordinary_limit",
    ] {
        let caller = format!("demo::demo::{name}");
        assert_edge(&analysis.records, &caller, "demo::demo::selected", "calls");
        let owner = node(&analysis.records, &caller);
        assert!(!analysis.records.iter().any(|r| matches!(r, FactRecord::Edge(edge)
            if edge.source == owner.id && edge.target == skipped.id && edge.relation.ends_with("calls"))));
        if name != "renamed" {
            assert!(
                analysis
                    .records
                    .iter()
                    .any(|r| matches!(r, FactRecord::Unresolved(u)
                if u.source == owner.id && u.reason == "incomplete-analysis" && u.span.is_some())),
                "{caller}"
            );
        }
    }
    assert_edge(
        &analysis.records,
        "demo::demo::caller",
        "demo::demo::helper",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "demo::demo::caller",
        "demo::demo::nested",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "demo::demo::caller",
        "demo::demo::sub::build",
        "calls",
    );

    assert_edge(
        &analysis.records,
        "demo::demo::caller",
        "demo::demo::generic",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "demo::demo::locally_bound",
        "demo::demo::selected",
        "calls",
    );
    assert_edge(
        &analysis.records,
        "demo::demo::caller",
        "demo::demo::selected",
        "calls",
    );
    assert_no_call_edge(
        &analysis.records,
        "demo::demo::locally_bound",
        "demo::demo::helper",
    );
    assert_no_call_edge(
        &analysis.records,
        "demo::demo::caller",
        "demo::demo::ignored",
    );
}

#[test]
fn rust_known_callback_invocations_emit_possible_calls_to_closures() {
    let repo = TempRepository::new("rust-callback-possible-calls");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        "fn helper(line: &str, entry: &str) -> bool { line == entry }\n\
         pub fn run(lines: &str, entry: &str) -> bool {\n\
        \x20   lines.lines().any(|line| helper(line, entry))\n\
         }\n\
         fn stored(lines: &str, entry: &str) -> impl Fn(&str) -> bool + '_ {\n\
        \x20   |line| helper(line, entry)\n\
         }\n",
    );
    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let run = node(&analysis.records, "demo::demo::run");
    let target_qn = |id: &str| {
        analysis
            .records
            .iter()
            .find_map(|record| match record {
                FactRecord::Node(node) if node.id == id => Some(node.qualified_name.as_str()),
                _ => None,
            })
            .unwrap_or("")
    };
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "possible-calls"
                && edge.source == run.id
                && target_qn(&edge.target).starts_with("demo::demo::run::closure@")
    )));
    assert!(!analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if matches!(edge.relation.as_str(), "calls" | "possible-calls")
                && target_qn(&edge.target).starts_with("demo::demo::stored::closure@")
    )));
}

#[test]
fn rust_same_named_library_and_binary_targets_keep_distinct_identities() {
    let repo = TempRepository::new("rust-same-named-targets");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/probe\", \"crates/consumer\", \"crates/control\"]\nresolver = \"2\"\n",
    );
    repo.write(
        "crates/probe/Cargo.toml",
        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("crates/probe/src/lib.rs", "pub fn answer() -> i32 { 42 }\n");
    repo.write("crates/probe/src/main.rs", "fn main() {}\n");
    repo.write(
        "crates/consumer/Cargo.toml",
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nprobe = { path = \"../probe\" }\n",
    );
    repo.write(
        "crates/consumer/src/lib.rs",
        "pub fn use_probe() -> i32 { probe::answer() }\n",
    );
    repo.write(
        "crates/control/Cargo.toml",
        "[package]\nname = \"control\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[bin]]\nname = \"control-cli\"\npath = \"src/main.rs\"\n",
    );
    repo.write("crates/control/src/lib.rs", "pub fn control() {}\n");
    repo.write("crates/control/src/main.rs", "fn main() {}\n");

    let canonical = repo.0.canonicalize().unwrap();
    let first = analyze_repository(canonical.clone(), 1, 1, 2);
    let second = analyze_repository(canonical, 1, 1, 2);
    assert_eq!(canonical_bytes(&first), canonical_bytes(&second));

    let target_nodes = |package: &str| -> Vec<&lexicon::NodeRecord> {
        first
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node)
                    if node.kind == "module"
                        && node.path == format!("crates/{package}/Cargo.toml") =>
                {
                    Some(node)
                }
                _ => None,
            })
            .collect()
    };
    fn target_kind(node: &lexicon::NodeRecord) -> Option<&str> {
        node.attributes
            .as_ref()
            .and_then(|attributes| attributes.get("target_kind"))
            .and_then(|kind| kind.as_str())
    }
    let file_node = |path: &str| -> &lexicon::NodeRecord {
        first
            .records
            .iter()
            .find_map(|record| match record {
                FactRecord::Node(node) if node.kind == "file" && node.path == path => Some(node),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing file node {path}"))
    };
    let contains =
        |source: &str, target: &str| -> bool {
            first.records.iter().any(|record| matches!(
            record,
            FactRecord::Edge(edge)
                if edge.source == source && edge.target == target && edge.relation == "contains"
        ))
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
    assert_ne!(probe_lib.id, probe_bin.id);
    assert_ne!(probe_lib.qualified_name, probe_bin.qualified_name);
    assert_eq!(probe_lib.qualified_name, "probe::probe");
    assert_eq!(probe_bin.name, "probe");
    let probe_lib_file = file_node("crates/probe/src/lib.rs");
    let probe_bin_file = file_node("crates/probe/src/main.rs");
    assert!(contains(&probe_lib.id, &probe_lib_file.id));
    assert!(contains(&probe_bin.id, &probe_bin_file.id));
    assert!(!contains(&probe_lib.id, &probe_bin_file.id));
    assert!(!contains(&probe_bin.id, &probe_lib_file.id));

    let answer = node(
        &first.records,
        &format!("{}::answer", probe_lib.qualified_name),
    );
    let main = node(
        &first.records,
        &format!("{}::main", probe_bin.qualified_name),
    );
    assert_ne!(answer.id, main.id);
    assert_ne!(answer.qualified_name, main.qualified_name);

    let consumer = node(&first.records, "consumer::consumer");
    let use_probe = node(&first.records, "consumer::consumer::use_probe");
    assert!(first.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "depends-on"
                && edge.source == consumer.id
                && edge.target == probe_lib.id
    )));
    assert!(!first.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "depends-on" && edge.target == probe_bin.id
    )));
    assert!(first.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "calls" && edge.source == use_probe.id && edge.target == answer.id
    )));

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
    assert_eq!(control_lib.qualified_name, "control::control");
    assert_eq!(control_bin.qualified_name, "control::control-cli");
    assert!(contains(
        &control_lib.id,
        &file_node("crates/control/src/lib.rs").id
    ));
    assert!(contains(
        &control_bin.id,
        &file_node("crates/control/src/main.rs").id
    ));
}

#[test]
fn rust_same_named_library_dependency_chain_stays_connected_through_library() {
    let repo = TempRepository::new("rust-same-named-dependency-chain");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/foo\", \"crates/bar\", \"crates/consumer\"]\nresolver = \"2\"\n",
    );
    repo.write(
        "crates/bar/Cargo.toml",
        "[package]\nname = \"bar\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write("crates/bar/src/lib.rs", "pub fn leaf() -> i32 { 1 }\n");
    repo.write(
        "crates/foo/Cargo.toml",
        "[package]\nname = \"foo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbar = { path = \"../bar\" }\n",
    );
    repo.write(
        "crates/foo/src/lib.rs",
        "pub fn mid() -> i32 { bar::leaf() }\n",
    );
    repo.write("crates/foo/src/main.rs", "fn main() {}\n");
    repo.write(
        "crates/consumer/Cargo.toml",
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nfoo = { path = \"../foo\" }\n",
    );
    repo.write(
        "crates/consumer/src/lib.rs",
        "pub fn top() -> i32 { foo::mid() }\n",
    );

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let target_nodes = |package: &str| -> Vec<&lexicon::NodeRecord> {
        analysis
            .records
            .iter()
            .filter_map(|record| match record {
                FactRecord::Node(node)
                    if node.kind == "module"
                        && node.path == format!("crates/{package}/Cargo.toml") =>
                {
                    Some(node)
                }
                _ => None,
            })
            .collect()
    };
    fn target_kind(node: &lexicon::NodeRecord) -> Option<&str> {
        node.attributes
            .as_ref()
            .and_then(|attributes| attributes.get("target_kind"))
            .and_then(|kind| kind.as_str())
    }
    let foo_targets = target_nodes("foo");
    assert_eq!(foo_targets.len(), 2);
    let foo_lib = foo_targets
        .iter()
        .find(|node| target_kind(node) == Some("lib"))
        .copied()
        .expect("missing foo library target");
    let foo_bin = foo_targets
        .iter()
        .find(|node| target_kind(node) == Some("bin"))
        .copied()
        .expect("missing foo binary target");
    assert_eq!(foo_lib.qualified_name, "foo::foo");
    assert_eq!(foo_bin.qualified_name, "foo::foo@bin");
    assert!(
        foo_bin.id < foo_lib.id,
        "fixture must sort the binary before the library by node id"
    );
    let bar_targets = target_nodes("bar");
    assert_eq!(bar_targets.len(), 1);
    let bar_lib = bar_targets[0];
    let consumer = node(&analysis.records, "consumer::consumer");
    let depends_on = |source: &str, target: &str| -> bool {
        analysis.records.iter().any(|record| {
            matches!(
                record,
                FactRecord::Edge(edge)
                    if edge.relation == "depends-on"
                        && edge.source == source
                        && edge.target == target
            )
        })
    };
    assert!(depends_on(&consumer.id, &foo_lib.id));
    assert!(depends_on(&foo_lib.id, &bar_lib.id));
    assert!(!analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "depends-on" && edge.source == foo_bin.id
    )));
}

#[test]
fn rust_cdylib_library_and_binary_targets_keep_library_base_identity() {
    let repo = TempRepository::new("rust-cdylib-targets");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"plugin\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n",
    );
    repo.write("src/lib.rs", "pub fn exported() {}\n");
    repo.write("src/main.rs", "fn main() {}\n");

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let targets: Vec<&lexicon::NodeRecord> = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) if node.kind == "module" && node.path == "Cargo.toml" => {
                Some(node)
            }
            _ => None,
        })
        .collect();
    assert_eq!(targets.len(), 2);
    fn target_kind(node: &lexicon::NodeRecord) -> Option<&str> {
        node.attributes
            .as_ref()
            .and_then(|attributes| attributes.get("target_kind"))
            .and_then(|kind| kind.as_str())
    }
    let library = targets
        .iter()
        .find(|node| target_kind(node) == Some("cdylib"))
        .copied()
        .expect("missing cdylib library target");
    let binary = targets
        .iter()
        .find(|node| target_kind(node) == Some("bin"))
        .copied()
        .expect("missing binary target");
    assert_eq!(library.qualified_name, "plugin::plugin");
    assert_eq!(binary.qualified_name, "plugin::plugin@bin");
    assert_ne!(library.id, binary.id);
    let contains = |source: &str, target: &str| -> bool {
        analysis.records.iter().any(|record| {
            matches!(
                record,
                FactRecord::Edge(edge)
                    if edge.relation == "contains"
                        && edge.source == source
                        && edge.target == target
            )
        })
    };
    let lib_file = node(&analysis.records, "src/lib.rs");
    let main_file = node(&analysis.records, "src/main.rs");
    assert!(contains(&library.id, &lib_file.id));
    assert!(contains(&binary.id, &main_file.id));
    assert!(!contains(&library.id, &main_file.id));
    assert!(!contains(&binary.id, &lib_file.id));
}

#[test]
fn rust_path_dependency_targets_only_the_importable_library() {
    let repo = TempRepository::new("rust-multi-target-dependency");
    repo.write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"widget\", \"consumer\"]\nresolver = \"2\"\n",
    );
    repo.write(
        "widget/Cargo.toml",
        "[package]\nname = \"sample-widget\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[test]]\nname = \"custom_tests\"\npath = \"checks/suite.rs\"\nrequired-features = [\"extras\"]\n\n[features]\nextras = []\n",
    );
    repo.write("widget/src/lib.rs", "pub mod math;");
    repo.write("widget/src/math.rs", "pub fn plus(x: i32) -> i32 { x + 1 }");
    repo.write(
        "widget/checks/suite.rs",
        "#[test] fn integration_check() { assert_eq!(sample_widget::math::plus(3), 4); }",
    );
    repo.write(
        "consumer/Cargo.toml",
        "[package]\nname = \"widget-consumer\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nsample-widget = { path = \"../widget\" }\n",
    );
    repo.write(
        "consumer/src/lib.rs",
        "pub fn use_it() -> i32 { sample_widget::math::plus(0) }",
    );

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let consumer = node(&analysis.records, "widget-consumer::widget_consumer");
    let library = node(&analysis.records, "sample-widget::sample_widget");
    let custom_tests = node(&analysis.records, "sample-widget::custom_tests");
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "depends-on"
                && edge.source == consumer.id
                && edge.target == library.id
                && edge.attributes.as_ref().and_then(|value| value.get("category"))
                    == Some(&serde_json::json!("runtime"))
    )));
    assert!(!analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "depends-on" && edge.target == custom_tests.id
    )));
}

#[test]
fn rust_module_dependencies_use_implementation_files_and_keep_declarations() {
    let repo = TempRepository::new("rust-module-dependencies");
    repo.write(
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    repo.write(
        "src/lib.rs",
        "use self::inline_target;\n\
         pub mod parent;\n\
         pub mod inline_owner;\n\
         pub mod consumer;\n\
         pub mod inline_target { pub mod nested {} }\n\
         #[path = \"relocated.rs\"]\n\
         pub mod relocated;\n",
    );
    repo.write(
        "src/parent/mod.rs",
        "pub mod a;\npub mod grouped;\npub mod direct;\npub mod aliased;\n",
    );
    repo.write("src/parent/a.rs", "pub struct Value;\n");
    repo.write(
        "src/parent/grouped.rs",
        "use crate::parent::{a, a::Value};\n",
    );
    repo.write("src/parent/direct.rs", "use crate::parent::a;\n");
    repo.write("src/parent/aliased.rs", "use super::a as sibling;\n");
    repo.write(
        "src/inline_owner.rs",
        "pub mod inner { use crate::parent::a; }\n",
    );
    repo.write(
        "src/consumer.rs",
        "use crate::inline_target;\nuse crate::relocated;\n",
    );
    repo.write("src/relocated.rs", "use crate::parent::a;\n");

    let analysis = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2);
    let node_path = |id: &str| {
        analysis.records.iter().find_map(|record| match record {
            FactRecord::Node(node) if node.id == id => {
                Some((node.kind.as_str(), node.path.as_str()))
            }
            _ => None,
        })
    };
    let local_dependencies: BTreeSet<(String, String)> = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Edge(edge)
                if edge.relation == "depends-on"
                    && edge
                        .attributes
                        .as_ref()
                        .and_then(|value| value.get("category"))
                        .and_then(serde_json::Value::as_str)
                        == Some("local") =>
            {
                let (source_kind, source_path) = node_path(&edge.source)?;
                let (target_kind, target_path) = node_path(&edge.target)?;
                assert_eq!(source_kind, "file");
                assert_eq!(target_kind, "file");
                Some((source_path.to_string(), target_path.to_string()))
            }
            _ => None,
        })
        .collect();
    let expected: BTreeSet<(String, String)> = [
        ("src/parent/grouped.rs", "src/parent/a.rs"),
        ("src/parent/direct.rs", "src/parent/a.rs"),
        ("src/parent/aliased.rs", "src/parent/a.rs"),
        ("src/inline_owner.rs", "src/parent/a.rs"),
        ("src/relocated.rs", "src/parent/a.rs"),
        ("src/consumer.rs", "src/lib.rs"),
        ("src/consumer.rs", "src/relocated.rs"),
    ]
    .into_iter()
    .map(|(source, target)| (source.to_string(), target.to_string()))
    .collect();
    assert_eq!(local_dependencies, expected);
    // Importing an inline module declared in the same file emits no self-edge.
    assert!(!local_dependencies.contains(&("src/lib.rs".to_string(), "src/lib.rs".to_string())));
    let lib_file = node(&analysis.records, "src/lib.rs");
    let inline_target = node(&analysis.records, "demo::demo::inline_target");
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "imports"
                && edge.source == lib_file.id
                && edge.target == inline_target.id
    )));

    let module_a = node(&analysis.records, "demo::demo::parent::a");
    assert_eq!(
        module_a.id,
        lexicon::node_id("rust", "module", "demo::demo::parent::a")
    );
    assert_eq!(module_a.path, "src/parent/mod.rs");
    let span = module_a.span.as_ref().expect("module declaration span");
    assert_eq!(span.path, "src/parent/mod.rs");
    assert_eq!(span.start_line, 1);

    let aliased_file = node(&analysis.records, "src/parent/aliased.rs");
    let grouped_file = node(&analysis.records, "src/parent/grouped.rs");
    let value = node(&analysis.records, "demo::demo::parent::a::Value");
    assert_eq!(value.path, "src/parent/a.rs");
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "imports"
                && edge.source == aliased_file.id
                && edge.target == module_a.id
    )));
    assert!(analysis.records.iter().any(|record| matches!(
        record,
        FactRecord::Edge(edge)
            if edge.relation == "imports"
                && edge.source == grouped_file.id
                && edge.target == value.id
    )));
}

#[test]
fn concrete_trait_calls_do_not_widen_to_other_receivers() {
    let repo = TempRepository::new("rust-trait-receivers");
    repo.write(
        "Cargo.toml",
        "[package]\nname=\"demo\"\nversion=\"0.1.0\"\nedition=\"2021\"\n",
    );
    repo.write(
        "src/a.rs",
        "pub struct A; impl crate::Worker for A { fn run(&self)->u8 {1} }",
    );
    repo.write(
        "src/caller.rs",
        r#"
use crate::Worker;
pub fn choose(value: &crate::a::A) -> u8 { value.run() }
pub fn qualified(value: &crate::a::A) -> u8 { <crate::a::A as Worker>::run(value) }
pub fn inherited(value: &crate::a::A) -> u8 { value.extra() }
pub fn dynamic(value: &dyn crate::Worker) -> u8 { value.run() }
"#,
    );
    let base =
        "pub trait Worker {fn run(&self)->u8;fn extra(&self)->u8{0}} pub mod a;pub mod caller;";
    for both in [false, true] {
        repo.write(
            "src/lib.rs",
            &format!("{base}{}", if both { "pub mod b;" } else { "" }),
        );
        if both {
            repo.write("src/b.rs","pub struct B; impl crate::Worker for B { fn run(&self)->u8 {2} fn extra(&self)->u8{3} }");
        }
        let records = analyze_repository(repo.0.canonicalize().unwrap(), 1, 1, 2).records;
        let calls = |name: &str| {
            let caller = node(&records, &format!("demo::demo::caller::{name}"));
            let mut calls = Vec::new();
            for record in &records {
                if let FactRecord::Edge(e) = record
                    && e.source == caller.id
                    && matches!(e.relation.as_str(), "calls" | "possible-calls")
                {
                    let target = records
                        .iter()
                        .find_map(|r| match r {
                            FactRecord::Node(n) if n.id == e.target => Some(n.path.as_str()),
                            _ => None,
                        })
                        .unwrap();
                    calls.push((e.relation.as_str(), target));
                }
            }
            calls.sort_unstable();
            calls
        };
        assert_eq!(calls("choose"), [("calls", "src/a.rs")]);
        assert_eq!(calls("qualified"), [("calls", "src/a.rs")]);
        assert_eq!(calls("inherited"), [("calls", "src/lib.rs")]);
        let mut expected = vec![("possible-calls", "src/a.rs")];
        if both {
            expected.push(("possible-calls", "src/b.rs"));
        }
        assert_eq!(calls("dynamic"), expected);
    }
}
