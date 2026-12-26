//! Stateless read-only artifact inspection: `lexicon.artifact-inspect.v1`.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value, json};

use crate::{
    AdapterMode, AdapterRequest, Analysis, FactRecord, VerificationCapabilities,
    adapters::{AdapterError, AdapterHost, CapabilityLevel, verification_capabilities},
};

pub const ARTIFACT_INSPECT_SCHEMA: &str = "lexicon.artifact-inspect.v1";

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One in-memory source file to inspect, identified by a relative path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactFile {
    pub path: String,
    pub content: String,
}

/// Request for a stateless artifact inspection.
#[derive(Debug, Clone)]
pub struct ArtifactInspectRequest {
    pub language: String,
    pub files: Vec<ArtifactFile>,
    pub project_root: Option<PathBuf>,
}

/// Inspection result. `analysis` is the full adapter analysis; the report
/// adds the schema identity, honest verification capabilities, and
/// degradation/context notes.
#[derive(Debug)]
pub struct ArtifactInspectReport {
    pub schema: String,
    pub language: String,
    pub capabilities: VerificationCapabilities,
    pub context_notes: Vec<String>,
    pub analysis: Analysis,
}

impl ArtifactInspectReport {
    /// Compact `lexicon.artifact-inspect.v1` JSON view of the report.
    pub fn to_value(&self) -> Result<Value, String> {
        let records = self
            .analysis
            .records
            .iter()
            .map(crate::facts::tagged_record_value)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let mut object = Map::new();
        object.insert(
            "analysis".into(),
            json!({
                "header": self.analysis.header,
                "records": records,
            }),
        );
        object.insert(
            "capabilities".into(),
            serde_json::to_value(&self.capabilities).map_err(|error| error.to_string())?,
        );
        object.insert(
            "context_notes".into(),
            Value::Array(
                self.context_notes
                    .iter()
                    .map(|note| Value::String(note.clone()))
                    .collect(),
            ),
        );
        object.insert("language".into(), Value::String(self.language.clone()));
        object.insert("schema".into(), Value::String(self.schema.clone()));
        Ok(Value::Object(object))
    }
}

/// Temporary staging root, removed on drop. Never touches `.warlock/lexicon/`.
struct StagingDir {
    root: PathBuf,
}

impl StagingDir {
    fn create() -> Result<Self, AdapterError> {
        let nonce = STAGING_COUNTER.fetch_add(1, Ordering::Relaxed);
        let root =
            std::env::temp_dir().join(format!("lexicon-inspect-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root)
            .map_err(|error| AdapterError::new(format!("staging directory: {error}")))?;
        Ok(Self { root })
    }

    fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn validate_artifact_path(path: &str) -> Result<PathBuf, AdapterError> {
    let relative = Path::new(path);
    if relative.is_absolute() || path.starts_with('/') || path.starts_with('\\') {
        return Err(AdapterError::new(format!(
            "artifact path {path:?} must be relative"
        )));
    }
    for component in relative.components() {
        match component {
            Component::Normal(name) => {
                if matches!(name.to_str(), Some(".warlock" | ".lexicon")) {
                    return Err(AdapterError::new(format!(
                        "artifact path {path:?} may not stage Lexicon or Warlock state"
                    )));
                }
            }
            Component::CurDir => continue,
            _ => {
                return Err(AdapterError::new(format!(
                    "artifact path {path:?} must be a clean relative path"
                )));
            }
        }
    }
    if relative.as_os_str().is_empty() {
        return Err(AdapterError::new("artifact path must not be empty"));
    }
    Ok(relative.to_path_buf())
}

fn stage_files(staging: &StagingDir, request: &ArtifactInspectRequest) -> Result<(), AdapterError> {
    for file in &request.files {
        let relative = validate_artifact_path(&file.path)?;
        let destination = staging.path().join(relative);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| AdapterError::new(format!("staging {}: {error}", file.path)))?;
        }
        std::fs::write(&destination, &file.content)
            .map_err(|error| AdapterError::new(format!("staging {}: {error}", file.path)))?;
    }
    Ok(())
}

fn rust_target_paths(request: &ArtifactInspectRequest) -> Vec<String> {
    let mut paths: Vec<String> = request
        .files
        .iter()
        .filter(|file| file.path.ends_with(".rs"))
        .map(|file| file.path.replace('\\', "/"))
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn rust_lib_path(request: &ArtifactInspectRequest) -> String {
    let sources = rust_target_paths(request);
    if sources.len() == 1 {
        sources[0].clone()
    } else if sources.iter().any(|path| path == "src/lib.rs") {
        "src/lib.rs".into()
    } else {
        sources
            .first()
            .cloned()
            .unwrap_or_else(|| "src/lib.rs".into())
    }
}

fn synthesize_cargo_manifest(staging: &StagingDir, lib_path: &str) -> Result<(), AdapterError> {
    let manifest = format!(
        "[package]\nname = \"lexicon-artifact\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[lib]\npath = \"{lib_path}\"\n"
    );
    std::fs::write(staging.path().join("Cargo.toml"), manifest)
        .map_err(|error| AdapterError::new(format!("staging Cargo.toml: {error}")))
}

/// Supplied `.rs` paths unreachable from a crate root: every `mod`-linked
/// file is the `contains` target of a non-crate module node, and crate roots
/// come from `cargo metadata` (the manifest the adapter analyzed).
fn rust_unlinked_modules(
    request: &ArtifactInspectRequest,
    staging: &StagingDir,
    analysis: &Analysis,
) -> Vec<String> {
    let mut linked = rust_crate_roots(request, staging);
    let mut module_files = BTreeSet::new();
    // Crate nodes are emitted as `module` kind; they are identified by their
    // `target_kind` attribute and excluded, because both crate roots and
    // unreachable loose files receive `contains` edges from the crate node.
    let modules: BTreeSet<&str> = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node)
                if node.kind == "module"
                    && node
                        .attributes
                        .as_ref()
                        .and_then(|value| value.get("target_kind"))
                        .is_none() =>
            {
                Some(node.id.as_str())
            }
            _ => None,
        })
        .collect();
    let file_paths: std::collections::BTreeMap<&str, &str> = analysis
        .records
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) if node.kind == "file" => {
                Some((node.id.as_str(), node.path.as_str()))
            }
            _ => None,
        })
        .collect();
    for record in &analysis.records {
        let FactRecord::Edge(edge) = record else {
            continue;
        };
        if edge.relation != "contains" || !modules.contains(edge.source.as_str()) {
            continue;
        }
        if let Some(path) = file_paths.get(edge.target.as_str()) {
            module_files.insert(path.replace('\\', "/"));
        }
    }
    linked.extend(module_files);
    rust_target_paths(request)
        .into_iter()
        .filter(|path| !linked.contains(path))
        .collect()
}

/// Crate root files (`[lib]`/`[[bin]]`/… `src_path`s) per `cargo metadata`,
/// falling back to the synthesized library path when metadata is absent or
/// fails (the analysis itself already failed in that case).
fn rust_crate_roots(request: &ArtifactInspectRequest, staging: &StagingDir) -> BTreeSet<String> {
    let manifest = staging.path().join("Cargo.toml");
    let mut roots = BTreeSet::new();
    if manifest.is_file()
        && let Ok(metadata) = cargo_metadata::MetadataCommand::new()
            .manifest_path(&manifest)
            .no_deps()
            .exec()
    {
        for package in metadata.packages {
            for target in package.targets {
                if let Ok(relative) = target.src_path.strip_prefix(staging.path()) {
                    roots.insert(relative.as_str().replace('\\', "/"));
                }
            }
        }
    }
    if roots.is_empty() {
        roots.insert(rust_lib_path(request));
    }
    roots
}

impl AdapterHost {
    /// Inspect loose artifact files without touching repository state.
    ///
    /// The files are staged into an ephemeral directory, analyzed in `Full`
    /// mode, and the staging root is removed when the call returns.
    pub fn inspect_artifact(
        &self,
        request: &ArtifactInspectRequest,
    ) -> Result<ArtifactInspectReport, AdapterError> {
        let language = canonical_adapter_language(&request.language).ok_or_else(|| {
            AdapterError::new(format!("no adapter registered for {:?}", request.language))
        })?;
        let mut capabilities = verification_capabilities(language);
        let staging = StagingDir::create()?;
        stage_files(&staging, request)?;
        let mut context_notes = Vec::new();
        if language == "rust"
            && !request
                .files
                .iter()
                .any(|file| file.path.replace('\\', "/") == "Cargo.toml")
        {
            let lib_path = rust_lib_path(request);
            synthesize_cargo_manifest(&staging, &lib_path)?;
            context_notes
                .push("synthesized ephemeral Cargo.toml for standalone Rust artifact".to_owned());
            capabilities.effective_exports = CapabilityLevel::Unknown;
        }
        let analysis = self.analyze(&AdapterRequest {
            language: language.into(),
            mode: AdapterMode::Full,
            repository: staging.path().to_path_buf(),
            ..AdapterRequest::default()
        })?;
        if language == "rust" {
            for path in rust_unlinked_modules(request, &staging, &analysis) {
                context_notes.push(format!(
                    "unlinked Rust module {path} is not reachable from crate root"
                ));
            }
        }
        Ok(ArtifactInspectReport {
            schema: ARTIFACT_INSPECT_SCHEMA.into(),
            language: language.into(),
            capabilities,
            context_notes,
            analysis,
        })
    }
}

fn canonical_adapter_language(language: &str) -> Option<&'static str> {
    match language.to_ascii_lowercase().as_str() {
        "rust" => Some("rust"),
        "go" | "golang" => Some("go"),
        "c" | "cpp" | "c++" | "cxx" | "c-family" => Some("c-family"),
        "typescript" | "javascript" | "js" | "ts" | "tsx" | "jsx" | "svelte" => Some("typescript"),
        "csharp" | "c#" => Some("csharp"),
        "gdscript" => Some("gdscript"),
        "java" => Some("java"),
        "kotlin" => Some("kotlin"),
        "lotusscript" => Some("lotusscript"),
        "python" => Some("python"),
        "ruby" => Some("ruby"),
        "blood" => Some("blood"),
        _ => None,
    }
}
