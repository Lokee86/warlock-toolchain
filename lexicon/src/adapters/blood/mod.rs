//! Native Blood language adapter.
//!
//! Blood is the statically-typed service language parsed by the vendored
//! `tree-sitter-blood` grammar (ABI 15). The adapter discovers packages from
//! `package.blood` manifests, parses `.blood` sources in partitioned parallel
//! shards, freezes a symbol index, resolves references/calls/dataflow in a
//! parallel read-only pass, and merges records deterministically.

mod dataflow;
mod discovery;
mod extract;
mod facts;
mod manifest;
mod model;
mod parser;
mod paths;
mod resolve;
mod semantic;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::repository::IgnorePolicy;
use crate::{
    AdapterError, AdapterMode, AdapterRequest, Analysis, FACT_SCHEMA_VERSION, FactHeader,
    LanguageAdapter,
};

pub const ADAPTER_VERSION: &str = "0.1.0";

#[derive(Debug, Default)]
pub struct BloodAdapter;

impl BloodAdapter {
    pub fn new() -> Self {
        Self
    }
}

impl LanguageAdapter for BloodAdapter {
    fn implementation_version(&self) -> &'static str {
        ADAPTER_VERSION
    }

    fn implementation_fingerprint(&self) -> String {
        super::fingerprint::source_fingerprint(
            ADAPTER_VERSION,
            &[
                ("mod.rs", include_bytes!("mod.rs")),
                ("dataflow.rs", include_bytes!("dataflow.rs")),
                ("discovery.rs", include_bytes!("discovery.rs")),
                ("extract.rs", include_bytes!("extract.rs")),
                ("facts.rs", include_bytes!("facts.rs")),
                ("manifest.rs", include_bytes!("manifest.rs")),
                ("model.rs", include_bytes!("model.rs")),
                ("parser.rs", include_bytes!("parser.rs")),
                ("paths.rs", include_bytes!("paths.rs")),
                ("resolve.rs", include_bytes!("resolve.rs")),
                ("semantic.rs", include_bytes!("semantic.rs")),
                // Pinned upstream revision of the vendored tree-sitter-blood C
                // grammar, so grammar updates change the fingerprint.
                ("UPSTREAM_REV", tree_sitter_blood::UPSTREAM_REV.as_bytes()),
            ],
        )
    }

    fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
        if request.language != "blood" {
            return Err(AdapterError::new(format!(
                "Blood adapter received language {:?}",
                request.language
            )));
        }
        let repository = request.repository.canonicalize().map_err(|error| {
            AdapterError::new(format!(
                "cannot resolve repository {}: {error}",
                request.repository.display()
            ))
        })?;
        analyze(&repository, request).map_err(|error| AdapterError::new(error.to_string()))
    }
}

fn analyze(repo: &Path, request: &AdapterRequest) -> anyhow::Result<Analysis> {
    let policy = IgnorePolicy::load(repo)?;
    let discovery = discovery::discover(repo, &policy)?;
    let mut sources = parser::parse_sources(
        repo,
        &discovery.sources,
        request.workers,
        request.shards,
        request.merge_fan_in,
    )?;

    // Content hashes for every discovered file (sources reuse their parse-time
    // digest; manifests and lockfiles are hashed here).
    let mut file_content_ids = BTreeMap::new();
    for (path, relative) in &discovery.relative {
        let content_id = sources
            .get(path)
            .map(|file| file.content_id.clone())
            .or_else(|| fs::read(path).ok().map(|bytes| crate::content_id(&bytes)));
        if let Some(content_id) = content_id {
            file_content_ids.insert(relative.clone(), content_id);
        }
    }

    let mut facts = facts::Facts::new();
    discovery::emit_structure(&mut facts, &discovery, &file_content_ids);
    let mut index = resolve::declare(&mut facts, &discovery, &sources);
    resolve::finalize_links(&mut facts, &mut index, &discovery, &sources);
    let file_scopes = resolve::collect_scopes(&discovery, &mut sources, &index);
    let resolved = resolve::resolve(&index, &file_scopes, request.workers, request.shards)?;
    facts.merge(resolved);

    let incremental = request.mode == AdapterMode::Incremental;
    Ok(Analysis::new(
        FactHeader {
            adapter_version: ADAPTER_VERSION.into(),
            changed_files: incremental.then(|| normalized(&request.changed_files)),
            language: "blood".into(),
            mode: incremental.then(|| "incremental".into()),
            record: "lexicon".into(),
            removed_files: incremental.then(|| normalized(&request.removed_files)),
            repository: discovery.repository.clone(),
            schema_version: FACT_SCHEMA_VERSION,
            shared_complete: incremental.then_some(true),
        },
        facts.into_records(),
    ))
}

fn normalized(paths: &[String]) -> Vec<String> {
    let mut values = paths
        .iter()
        .map(|path| path.replace('\\', "/"))
        .collect::<Vec<_>>();
    values.sort();
    values.dedup();
    values
}
