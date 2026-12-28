use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::{AdapterMode, Analysis, IgnorePolicy};

use super::{
    ADAPTER_CONTRACT_VERSION, AdapterError, AdapterRequest, LanguageAdapter, blood::BloodAdapter,
    c_family::CFamilyAdapter, csharp::CSharpAdapter, fingerprint, gdscript::GdscriptAdapter,
    generic::GenericAdapter, go::GoAdapter, java::JavaAdapter, kotlin::KotlinAdapter,
    lotusscript::LotusScriptAdapter, python::PythonAdapter, ruby::RubyAdapter, rust::RustAdapter,
    typescript::TypeScriptAdapter,
};

pub struct AdapterHost {
    root: PathBuf,
    adapters: BTreeMap<String, Arc<dyn LanguageAdapter>>,
    generic: Arc<dyn LanguageAdapter>,
    builtin_python: bool,
}

impl AdapterHost {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let mut host = Self {
            root: root.clone(),
            adapters: BTreeMap::new(),
            generic: Arc::new(GenericAdapter),
            builtin_python: false,
        };
        host.register("blood", Arc::new(BloodAdapter::new()));
        host.register("c-family", Arc::new(CFamilyAdapter));
        host.register("csharp", Arc::new(CSharpAdapter::new(&root)));
        host.register("python", Arc::new(PythonAdapter));
        host.builtin_python = true;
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
        let language = language.into();
        if language == "python" {
            self.builtin_python = false;
        }
        self.adapters.insert(language, adapter);
    }

    /// Registered replacements must always receive their ordinary analysis request.
    pub fn builtin_python(&self) -> Option<PythonAdapter> {
        self.builtin_python.then_some(PythonAdapter)
    }

    pub fn register_generic(&mut self, adapter: Arc<dyn LanguageAdapter>) {
        self.generic = adapter;
    }

    pub fn has_adapter(&self, language: &str) -> bool {
        self.adapters.contains_key(language) || crate::languages::is_generic(language)
    }

    pub fn fingerprint(&self, language: &str) -> Result<String, AdapterError> {
        self.fingerprint_with_config(language, 1)
    }

    /// Include the caller’s analysis configuration version in the adapter identity.
    pub fn fingerprint_with_config(
        &self,
        language: &str,
        config_version: u64,
    ) -> Result<String, AdapterError> {
        let adapter = self.adapter(language)?;
        fingerprint::adapter_fingerprint(language, adapter.as_ref(), config_version)
    }

    pub fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
        self.analyze_with_cancel(request, &|| false)
    }

    pub fn analyze_with_cancel(
        &self,
        request: &AdapterRequest,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Analysis, AdapterError> {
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

        let mut analysis = adapter.analyze_with_cancel(request, cancelled)?;
        if cancelled() {
            return Err(AdapterError::new("adapter cancelled"));
        }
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
            // Full adapters can enumerate directories beyond the source inventory.
            let root = std::env::current_dir()?.join(&request.repository);
            let policy = IgnorePolicy::load(&root).map_err(|e| AdapterError::new(e.to_string()))?;
            analysis.exclude_directories(|path| policy.ignored(&root.join(path), true));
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
