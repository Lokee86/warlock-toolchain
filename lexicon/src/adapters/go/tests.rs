use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::{AdapterHost, AdapterRequest, LanguageAdapter};

use super::{GoAdapter, helper_arguments, helper_environment};
use crate::adapters::frontend::FrontendRunner;

#[test]
fn adapter_host_registers_go() {
    let root = TempDirectory::new("host");
    let host = AdapterHost::new(&root.path);
    assert!(host.has_adapter("go"));
    assert!(host.fingerprint("go").unwrap().starts_with("sha256:"));
}

#[test]
fn local_type_conversion_materializes_a_distinct_target() {
    use crate::FactRecord;

    let root = TempDirectory::new("local-type-conversion");
    fs::write(
        root.path.join("go.mod"),
        "module example.com/app\n\ngo 1.22\n",
    )
    .unwrap();
    let package = root.path.join("pkg/types");
    fs::create_dir_all(&package).unwrap();
    let source = "package types\ntype Item struct{}\nfunc (i Item) Convert() any {\n type alias Item\n return alias(i)\n}\n";
    fs::write(package.join("types.go"), source).unwrap();

    let analysis = GoAdapter::with_frontend(real_helper())
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap();
    let target = analysis
        .records
        .iter()
        .find_map(|record| match record {
            FactRecord::Node(node)
                if node.kind == "type"
                    && node.name == "alias"
                    && node.owner.as_deref() == Some("pkg/types/types.go") =>
            {
                Some(&node.id)
            }
            _ => None,
        })
        .expect("file-owned local type");
    assert!(analysis.records.iter().any(|record| matches!(record,
        FactRecord::Edge(edge) if edge.relation == "converts-to" && &edge.target == target
    )));
}

#[test]
fn go_test_naming_rule_classifies_lowercase_helpers_as_functions() {
    use crate::FactRecord;

    let root = TempDirectory::new("go-test-naming");
    fs::write(
        root.path.join("go.mod"),
        "module example.com/math\n\ngo 1.22\n",
    )
    .unwrap();
    fs::write(
        root.path.join("math.go"),
        "package math\nfunc Add(a, b int) int { return a + b }\n",
    )
    .unwrap();
    fs::write(
        root.path.join("math_test.go"),
        "package math\n\nimport \"testing\"\n\nfunc TestPlus(t *testing.T) {}\nfunc Testhelper() {}\nfunc Test\u{00e9}() {}\nfunc Test\u{0394}() {}\n",
    )
    .unwrap();

    let analysis = GoAdapter::with_frontend(real_helper())
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap();
    analysis.validate().unwrap();

    let kind = |name: &str| {
        analysis
            .records
            .iter()
            .find_map(|record| match record {
                FactRecord::Node(node)
                    if node.name == name && node.owner.as_deref() == Some("math_test.go") =>
                {
                    Some(node.kind.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing test-file node {name}"))
    };

    assert_eq!(kind("TestPlus"), "test");
    assert_eq!(kind("TestΔ"), "test");
    assert_eq!(kind("Testhelper"), "function");
    assert_eq!(kind("Testé"), "function");
}

#[test]
fn minimal_helper_response_produces_valid_native_analysis() {
    let root = TempDirectory::new("analysis");
    fs::write(
        root.path.join("go.mod"),
        "module example.com/phase2\n\ngo 1.22\n",
    )
    .unwrap();
    let helper = synthetic_helper(&root.path, r#"{"protocol_version":3,"observations":[]}"#);
    let adapter = GoAdapter::with_frontend(helper);
    let request = AdapterRequest {
        language: "go".into(),
        repository: root.path.clone(),
        workers: 4,
        shards: 8,
        merge_fan_in: 4,
        ..AdapterRequest::default()
    };

    let analysis = adapter.analyze(&request).unwrap();
    analysis.validate().unwrap();
    assert_eq!(analysis.header.language, "go");
    assert_eq!(analysis.header.adapter_version, "0.2.0");
    assert_eq!(analysis.header.repository, "example.com/phase2");
    assert!(!analysis.records.is_empty());
}

#[test]
fn structured_helper_diagnostics_do_not_change_fact_materialization() {
    let root = TempDirectory::new("diagnostic");
    fs::write(
        root.path.join("go.mod"),
        "module example.com/diagnostic\n\ngo 1.22\n",
    )
    .unwrap();
    let helper = synthetic_helper(
        &root.path,
        r#"{"protocol_version":3,"observations":[{"observation":"diagnostic","severity":"error","code":"go-package","message":"type-check failed"}]}"#,
    );
    let adapter = GoAdapter::with_frontend(helper);
    let analysis = adapter
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap();

    analysis.validate().unwrap();
    assert_eq!(analysis.header.repository, "example.com/diagnostic");
    assert!(!analysis.records.is_empty());
}

#[test]
fn helper_handshake_rejects_protocol_mismatch() {
    let root = TempDirectory::new("mismatch");
    fs::write(root.path.join("go.mod"), "module example.com/mismatch\n").unwrap();
    let helper = synthetic_helper(&root.path, r#"{"protocol_version":1,"observations":[]}"#);
    let adapter = GoAdapter::with_frontend(helper);
    let request = AdapterRequest {
        language: "go".into(),
        repository: root.path.clone(),
        ..AdapterRequest::default()
    };

    let error = adapter.analyze(&request).unwrap_err().to_string();
    assert!(error.contains("protocol mismatch"), "{error}");
}

#[test]
fn semantic_request_preserves_execution_plan() {
    let repository = fixture("parallel");
    let inventory = super::discovery::discover(&repository).unwrap();
    let request = AdapterRequest {
        language: "go".into(),
        repository: repository.clone(),
        workers: 3,
        shards: 6,
        merge_fan_in: 8,
        ..AdapterRequest::default()
    };
    let wire = super::semantic_request(&repository, &inventory, &request).unwrap();
    assert_eq!(wire.execution.workers, 3);
    assert_eq!(wire.execution.shards, 6);
    assert_eq!(wire.execution.merge_fan_in, 8);
}

#[test]
fn helper_invocation_is_deterministic() {
    assert_eq!(
        helper_arguments(),
        vec![
            OsString::from("--protocol-version"),
            OsString::from("3"),
            OsString::from("--helper-version"),
            OsString::from(super::protocol::HELPER_VERSION),
        ]
    );
    assert_eq!(
        helper_environment().into_iter().collect::<Vec<_>>(),
        vec![
            (OsString::from("LEXICON_HELPER"), OsString::from("go")),
            (
                OsString::from("LEXICON_HELPER_PROTOCOL"),
                OsString::from("3")
            ),
        ]
    );
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/go_oracle/repositories")
        .join(name)
}

pub(super) fn real_helper() -> FrontendRunner {
    static BINARY: OnceLock<PathBuf> = OnceLock::new();
    let binary = BINARY.get_or_init(|| {
        let directory =
            std::env::temp_dir().join(format!("lexicon-go-semantic-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let binary = directory.join(format!(
            "lexicon-go-semantic{}",
            std::env::consts::EXE_SUFFIX
        ));
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("adapters/go-semantic");
        let status = Command::new("go")
            .args(["build", "-o"])
            .arg(&binary)
            .arg(".")
            .current_dir(source)
            .status()
            .expect("build Go semantic helper");
        assert!(status.success(), "Go semantic helper build failed");
        binary
    });
    FrontendRunner::explicit(binary.clone(), Vec::new())
}

pub(super) fn synthetic_helper(root: &Path, response: &str) -> FrontendRunner {
    #[cfg(windows)]
    {
        let script = root.join("helper.ps1");
        fs::write(
            &script,
            format!(
                "$null = [Console]::In.ReadLine()\n[Console]::Out.WriteLine('{}')\n",
                response.replace('\'', "''")
            ),
        )
        .unwrap();
        let system_root = std::env::var_os("SystemRoot").unwrap();
        let program = PathBuf::from(system_root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        FrontendRunner::explicit(
            program,
            vec![
                OsString::from("-NoProfile"),
                OsString::from("-ExecutionPolicy"),
                OsString::from("Bypass"),
                OsString::from("-File"),
                script.into_os_string(),
            ],
        )
    }
    #[cfg(not(windows))]
    {
        let script = root.join("helper.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nIFS= read -r request\nprintf '%s\\n' '{}'\n",
                response.replace('\'', "'\\''")
            ),
        )
        .unwrap();
        FrontendRunner::explicit(PathBuf::from("/bin/sh"), vec![script.into_os_string()])
    }
}

pub(super) struct TempDirectory {
    pub(super) path: PathBuf,
}

impl TempDirectory {
    pub(super) fn new(name: &str) -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "lexicon-go-phase2-{name}-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
