mod support;

use std::process::Command;

use lexicon::{
    AdapterHost, AdapterRequest, Analysis, ArtifactFile, ArtifactInspectRequest, CapabilityLevel,
    FactRecord, NodeRecord, verification_capabilities,
};
use serde_json::Value;
use support::TestDirectory;

const LANGUAGES: &[&str] = &[
    "rust",
    "go",
    "c",
    "cpp",
    "c-family",
    "python",
    "csharp",
    "java",
    "kotlin",
    "javascript",
    "typescript",
    "svelte",
    "ruby",
    "gdscript",
    "lotusscript",
    "blood",
];

fn write(root: &TestDirectory, relative: &str, contents: &str) {
    let path = root.path.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn analyze(root: &TestDirectory, language: &str) -> Analysis {
    AdapterHost::new(root.path.join("adapters"))
        .analyze(&AdapterRequest {
            language: language.into(),
            repository: root.path.clone(),
            ..AdapterRequest::default()
        })
        .unwrap()
}

fn node<'a>(analysis: &'a Analysis, kind: &str, qualified: &str) -> &'a NodeRecord {
    analysis
        .records
        .iter()
        .find_map(|record| match record {
            FactRecord::Node(node) if node.kind == kind && node.qualified_name == qualified => {
                Some(node)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing {kind} {qualified}"))
}

fn declaration(node: &NodeRecord) -> &Value {
    node.attributes
        .as_ref()
        .and_then(|value| value.get("declaration"))
        .unwrap_or_else(|| panic!("missing declaration on {}", node.qualified_name))
}

fn declaration_at<'a>(analysis: &'a Analysis, kind: &str, qualified: &str) -> &'a Value {
    declaration(node(analysis, kind, qualified))
}

#[test]
fn rust_field_declarations_distinguish_type_visibility_and_optionality() {
    let root = TestDirectory::new("declaration-rust-fields");
    write(
        &root,
        "Cargo.toml",
        "[package]\nname = \"probe\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
    );
    write(
        &root,
        "src/lib.rs",
        r#"pub struct Probe {
    pub email_text: String,
    pub email_code: u32,
    pub email_opt: Option<String>,
    email: String,
}

pub async fn render(name: &str, count: u32) -> Result<String, std::fmt::Error> {
    Ok(name.repeat(count as usize))
}

impl Probe {
    pub fn email(&self) -> &str {
        &self.email
    }
}
"#,
    );

    let analysis = analyze(&root, "rust");

    let text = declaration_at(&analysis, "field", "probe::probe::Probe::email_text");
    assert_eq!(text["declared_type"], "String");
    assert_eq!(text["visibility"], "public");
    assert_eq!(text["visibility_raw"], "pub");
    assert!(text.get("optional").is_none());

    let code = declaration_at(&analysis, "field", "probe::probe::Probe::email_code");
    assert_eq!(code["declared_type"], "u32");

    let optional = declaration_at(&analysis, "field", "probe::probe::Probe::email_opt");
    assert_eq!(optional["declared_type"], "Option<String>");
    assert_eq!(optional["optional"], true);

    let private = declaration_at(&analysis, "field", "probe::probe::Probe::email");
    assert_eq!(private["declared_type"], "String");
    assert_eq!(private["visibility"], "private");
    assert!(private.get("visibility_raw").is_none());

    let signatures: Vec<_> = [&text, &code, &optional, &private]
        .iter()
        .map(|value| serde_json::to_string(value).unwrap())
        .collect();
    for (index, left) in signatures.iter().enumerate() {
        for right in &signatures[index + 1..] {
            assert_ne!(left, right, "distinct declaration payloads expected");
        }
    }

    let function = declaration_at(&analysis, "function", "probe::probe::render");
    assert_eq!(function["visibility"], "public");
    assert_eq!(function["return_type"], "Result<String,std::fmt::Error>");
    assert_eq!(function["modifiers"], serde_json::json!(["async"]));
    let parameters = function["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), 2);
    assert_eq!(parameters[0]["name"], "name");
    assert_eq!(parameters[0]["declared_type"], "&str");
    assert_eq!(parameters[1]["declared_type"], "u32");

    let method = declaration_at(&analysis, "method", "probe::probe::Probe::email");
    assert_eq!(method["visibility"], "public");
    assert_eq!(method["return_type"], "&str");
    let receiver = &method["parameters"].as_array().unwrap()[0];
    assert_eq!(receiver["mode"], "&self");
}

#[test]
fn inspect_artifact_rust_loose_file_and_unlinked_module() {
    let root = TestDirectory::new("declaration-inspect-rust");
    let host = AdapterHost::new(root.path.join("adapters"));

    let loose = host
        .inspect_artifact(&ArtifactInspectRequest {
            language: "rust".into(),
            files: vec![ArtifactFile {
                path: "probe.rs".into(),
                content: "pub fn answer() -> u32 { 42 }\n".into(),
            }],
            project_root: None,
        })
        .unwrap();
    assert_eq!(loose.schema, "lexicon.artifact-inspect.v1");
    assert_eq!(loose.language, "rust");
    assert_eq!(
        loose.capabilities.effective_exports,
        CapabilityLevel::Unknown
    );
    assert!(
        loose
            .context_notes
            .iter()
            .any(|note| note.contains("synthesized ephemeral Cargo.toml"))
    );
    assert!(
        loose
            .analysis
            .records
            .iter()
            .any(|record| matches!(record, FactRecord::Node(node) if node.name == "answer"))
    );

    let unlinked = host
        .inspect_artifact(&ArtifactInspectRequest {
            language: "rust".into(),
            files: vec![
                ArtifactFile {
                    path: "src/lib.rs".into(),
                    content: "pub fn linked() {}\n".into(),
                },
                ArtifactFile {
                    path: "src/orphan.rs".into(),
                    content: "pub fn detached() {}\n".into(),
                },
            ],
            project_root: None,
        })
        .unwrap();
    assert!(
        unlinked
            .context_notes
            .iter()
            .any(|note| note.contains("unlinked Rust module src/orphan.rs")),
        "expected unlinked-module context note, got {:?}",
        unlinked.context_notes
    );

    let traversal = host.inspect_artifact(&ArtifactInspectRequest {
        language: "rust".into(),
        files: vec![ArtifactFile {
            path: "../escape.rs".into(),
            content: String::new(),
        }],
        project_root: None,
    });
    assert!(traversal.is_err(), "path traversal must fail closed");
}

#[test]
fn go_struct_fields_emit_declaration_facts() {
    if Command::new("go").arg("version").output().is_err() {
        eprintln!("skipping: go toolchain not on PATH");
        return;
    }
    let root = TestDirectory::new("declaration-go-fields");
    let adapter_root = root.path.join("adapters");
    let helper_dir = adapter_root.join("go-semantic");
    std::fs::create_dir_all(&helper_dir).unwrap();
    let helper = helper_dir.join(format!(
        "lexicon-go-semantic{}",
        std::env::consts::EXE_SUFFIX
    ));
    let source = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("adapters/go-semantic");
    let output = Command::new("go")
        .args(["build", "-trimpath", "-buildvcs=false", "-o"])
        .arg(&helper)
        .arg(".")
        .current_dir(&source)
        .output()
        .expect("build go semantic helper");
    assert!(
        output.status.success(),
        "helper build failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let repository = root.path.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    std::fs::write(
        repository.join("go.mod"),
        "module example.com/probe\n\ngo 1.22\n",
    )
    .unwrap();
    std::fs::write(
        repository.join("model.go"),
        r#"package probe

type Account struct {
    Email    string
    internal int
    Embedded
}

type Embedded struct{}

func Lookup(name string, limit int) (*Account, error) {
    return nil, nil
}
"#,
    )
    .unwrap();

    let analysis = AdapterHost::new(&adapter_root)
        .analyze(&AdapterRequest {
            language: "go".into(),
            repository,
            ..AdapterRequest::default()
        })
        .unwrap();

    let field = node(&analysis, "field", "model.go::internal");
    let facts = declaration(field);
    assert_eq!(facts["declared_type"], "int");
    assert_eq!(facts["visibility"], "private");

    let exported = declaration_at(&analysis, "field", "model.go::Email");
    assert_eq!(exported["declared_type"], "string");
    assert_eq!(exported["visibility"], "public");

    let function = declaration_at(&analysis, "function", "model.go::Lookup");
    assert_eq!(function["visibility"], "public");
    assert_eq!(function["return_type"], "(*Account, error)");
    let parameters = function["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), 2);
    assert_eq!(parameters[0]["declared_type"], "string");
}

#[test]
fn c_family_declarations_carry_type_pointer_depth_modifiers_and_access() {
    let root = TestDirectory::new("declaration-c-family");
    write(
        &root,
        "probe.c",
        r#"struct record {
    char email;
    char *pointer_email;
    const char *const_email;
};

int fetch(const char *name, int limit);
static int hidden(void) { return 1; }
"#,
    );
    write(
        &root,
        "probe.cpp",
        r#"class Widget {
public:
    char *name;
    int size() const { return 1; }
protected:
    int handle;
private:
    int secret;
};
"#,
    );

    let analysis = analyze(&root, "c-family");

    let plain = declaration_at(&analysis, "field", "record::email");
    assert_eq!(plain["declared_type"], "char");
    assert!(plain.get("pointer_depth").is_none());

    let pointer = declaration_at(&analysis, "field", "record::pointer_email");
    assert_eq!(pointer["declared_type"], "char *");
    assert_eq!(pointer["pointer_depth"], 1);

    let constant = declaration_at(&analysis, "field", "record::const_email");
    assert_eq!(constant["declared_type"], "const char *");
    assert_eq!(constant["pointer_depth"], 1);
    assert_eq!(constant["modifiers"], serde_json::json!(["const"]));

    let signatures: Vec<_> = [&plain, &pointer, &constant]
        .iter()
        .map(|value| serde_json::to_string(value).unwrap())
        .collect();
    for (index, left) in signatures.iter().enumerate() {
        for right in &signatures[index + 1..] {
            assert_ne!(left, right, "distinct declaration payloads expected");
        }
    }

    let function = declaration_at(&analysis, "function", "fetch");
    assert_eq!(function["return_type"], "int");
    assert_eq!(function["visibility"], "public");
    let parameters = function["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), 2);
    assert_eq!(parameters[0]["name"], "name");
    assert_eq!(parameters[0]["declared_type"], "const char *");
    assert_eq!(parameters[1]["declared_type"], "int");

    let hidden = declaration_at(&analysis, "function", "hidden");
    assert_eq!(hidden["visibility"], "private");
    assert_eq!(hidden["modifiers"], serde_json::json!(["static"]));

    assert_eq!(
        declaration_at(&analysis, "field", "Widget::name")["visibility"],
        "public"
    );
    assert_eq!(
        declaration_at(&analysis, "field", "Widget::handle")["visibility"],
        "protected"
    );
    assert_eq!(
        declaration_at(&analysis, "field", "Widget::secret")["visibility"],
        "private"
    );

    let method = declaration_at(&analysis, "method", "Widget::size");
    assert_eq!(method["return_type"], "int");
    assert_eq!(method["visibility"], "public");
    assert_eq!(method["modifiers"], serde_json::json!(["const"]));
}

#[test]
fn verification_capabilities_cover_all_supported_languages() {
    for language in LANGUAGES {
        let capabilities = verification_capabilities(language);
        assert_ne!(
            capabilities.declarations,
            CapabilityLevel::Unsupported,
            "{language} should resolve to a supported adapter"
        );
    }
    assert_eq!(
        verification_capabilities("rust").declarations,
        CapabilityLevel::Complete
    );
    assert_eq!(verification_capabilities("cpp").language, "c-family");
    assert_eq!(
        verification_capabilities("cobol").declarations,
        CapabilityLevel::Unsupported
    );
}
