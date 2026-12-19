use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{AdapterMode, Analysis, FactRecord, IgnorePolicy};

use super::{
    ADAPTER_CONTRACT_VERSION, AdapterError, AdapterRequest, LanguageAdapter,
    c_family::CFamilyAdapter, csharp::CSharpAdapter, fingerprint, gdscript::GdscriptAdapter,
    generic::GenericAdapter, go::GoAdapter, java::JavaAdapter, kotlin::KotlinAdapter,
    lotusscript::LotusScriptAdapter, python::PythonAdapter, ruby::RubyAdapter, rust::RustAdapter,
    typescript::TypeScriptAdapter,
};

pub struct AdapterHost {
    root: PathBuf,
    adapters: BTreeMap<String, Arc<dyn LanguageAdapter>>,
    generic: Arc<dyn LanguageAdapter>,
}

impl AdapterHost {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let mut host = Self {
            root: root.clone(),
            adapters: BTreeMap::new(),
            generic: Arc::new(GenericAdapter),
        };
        host.register("c-family", Arc::new(CFamilyAdapter));
        host.register("csharp", Arc::new(CSharpAdapter::new(&root)));
        host.register("python", Arc::new(PythonAdapter));
        host.register("gdscript", Arc::new(GdscriptAdapter));
        host.register("go", Arc::new(GoAdapter::new(&root)));
        host.register("java", Arc::new(JavaAdapter));
        host.register("lotusscript", Arc::new(LotusScriptAdapter));
        host.register("kotlin", Arc::new(KotlinAdapter));
        host.register("rust", Arc::new(RustAdapter));
        host.register("ruby", Arc::new(RubyAdapter));
        host.register("typescript", Arc::new(TypeScriptAdapter::new(&root)));
        host
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn register(&mut self, language: impl Into<String>, adapter: Arc<dyn LanguageAdapter>) {
        self.adapters.insert(language.into(), adapter);
    }

    pub fn register_generic(&mut self, adapter: Arc<dyn LanguageAdapter>) {
        self.generic = adapter;
    }

    pub fn has_adapter(&self, language: &str) -> bool {
        self.adapters.contains_key(language) || crate::languages::is_generic(language)
    }

    pub fn fingerprint(&self, language: &str) -> Result<String, AdapterError> {
        let adapter = self.adapter(language)?;
        fingerprint::adapter_fingerprint(language, adapter.as_ref())
    }

    pub fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
        let adapter = self.adapter(&request.language)?;

        let contract = adapter.contract();
        if contract.version != ADAPTER_CONTRACT_VERSION {
            return Err(AdapterError::new(format!(
                "{} adapter contract version {} is unsupported; expected {}",
                request.language, contract.version, ADAPTER_CONTRACT_VERSION
            )));
        }
        if contract.fact_schema_version != crate::FACT_SCHEMA_VERSION {
            return Err(AdapterError::new(format!(
                "{} adapter fact schema version {} is unsupported; expected {}",
                request.language,
                contract.fact_schema_version,
                crate::FACT_SCHEMA_VERSION
            )));
        }

        let mut analysis = adapter.analyze(request)?;
        analysis.restrict_incremental_ownership();
        let canonical_started = crate::perf::start();
        analysis
            .canonicalize()
            .map_err(|error| AdapterError::new(error.to_string()))?;
        if let Some(canonical_started) = canonical_started {
            crate::perf::emit(
                &format!("{}.lexicon.canonicalization", request.language),
                canonical_started.elapsed(),
                &[("fact_count", analysis.records.len() as u64)],
            );
        }
        let validation_started = crate::perf::start();
        analysis
            .validate()
            .map_err(|error| AdapterError::new(error.to_string()))?;
        if let Some(validation_started) = validation_started {
            crate::perf::emit(
                &format!("{}.validation", request.language),
                validation_started.elapsed(),
                &[("fact_count", analysis.records.len() as u64)],
            );
        }
        if analysis.header.language != request.language {
            return Err(AdapterError::new(format!(
                "{} adapter emitted language {:?}",
                request.language, analysis.header.language
            )));
        }
        if request.mode == AdapterMode::Full {
            exclude_ignored_directories(&mut analysis, &request.repository)?;
        }
        Ok(analysis)
    }

    fn adapter(&self, language: &str) -> Result<&Arc<dyn LanguageAdapter>, AdapterError> {
        if let Some(adapter) = self.adapters.get(language) {
            return Ok(adapter);
        }
        if crate::languages::is_generic(language) {
            return Ok(&self.generic);
        }
        Err(AdapterError::new(format!(
            "no adapter registered for {language:?}"
        )))
    }
}

// Full adapters walk the real checkout. Some emit directory facts even when
// the input inventory contains no files under those directories.
fn exclude_ignored_directories(
    analysis: &mut Analysis,
    repository: &Path,
) -> Result<(), AdapterError> {
    let root = std::env::current_dir()?.join(repository);
    let policy = IgnorePolicy::load(&root).map_err(|error| AdapterError::new(error.to_string()))?;
    let mut excluded = BTreeSet::new();
    for record in &analysis.records {
        if let FactRecord::Node(node) = record
            && node.kind == "directory"
            && policy.ignored(&root.join(&node.path), true)
        {
            excluded.insert(node.id.clone());
        }
    }
    if !excluded.is_empty() {
        analysis.records.retain(|record| match record {
            FactRecord::Node(node) => !excluded.contains(&node.id),
            FactRecord::Edge(edge) => {
                !excluded.contains(&edge.source) && !excluded.contains(&edge.target)
            }
            FactRecord::Unresolved(record) => !excluded.contains(&record.source),
        });
    }
    Ok(())
}
