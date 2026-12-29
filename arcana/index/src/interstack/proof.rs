use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use atomicwrites::{AllowOverwrite, AtomicFile};
use serde::{Deserialize, Serialize};

use crate::{FileEntry, LanguageEntry, ScanExecutionError, Store};

use super::http::HttpProducer;
use super::model::{Library, SourceFile, normalize_source_path};
use super::node_loading::{FileNodeSignatures, load_single_object_nodes, node_signatures};
use super::resolver::{
    FileInterstackContribution, ProofInputs, ResolveResult, extract_file_contribution,
    extract_file_providers, resolve_from_contributions,
};
use super::source::load_single_source;

const PROOF_VERSION: u32 = 3;
const MAX_INCREMENTAL_FILES: usize = 128;

pub(crate) enum IncrementalOutcome {
    Reuse {
        proof: InterstackProof,
        checked_files: usize,
    },
    Updated {
        result: ResolveResult,
        proof: InterstackProof,
        checked_files: usize,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct FileContributionProof {
    pub(crate) object_id: String,
    pub(crate) content_id: String,
    pub(crate) has_interstack_signals: bool,
    pub(crate) node_signature: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) callable_span_signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub(crate) struct InterstackProof {
    pub(crate) version: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    checksum: String,
    pub(crate) adapter_fingerprint: String,
    pub(crate) repository: String,
    pub(crate) shared_objects: BTreeMap<String, String>,
    pub(crate) files: BTreeMap<String, FileContributionProof>,
    pub(crate) global_constants: BTreeMap<String, Vec<String>>,
    pub(crate) global_http_providers: BTreeMap<String, Vec<HttpProducer>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) contributions: BTreeMap<String, FileInterstackContribution>,
    pub(crate) untracked_eligible_files: usize,
}

impl InterstackProof {
    fn remove_files(&mut self, keys: &[String]) -> bool {
        let mut changed = false;
        for key in keys {
            self.files.remove(key);
            if let Some(previous) = self.contributions.remove(key) {
                changed |= !previous.is_empty();
            }
        }
        changed
    }

    pub(crate) fn build(
        adapter_fingerprint: String,
        repository: String,
        ordinary: &[LanguageEntry],
        per_language_signatures: &BTreeMap<String, BTreeMap<String, FileNodeSignatures>>,
        mut inputs: ProofInputs,
    ) -> Self {
        let mut shared_objects = BTreeMap::new();
        let mut files = BTreeMap::new();
        let mut contributions = BTreeMap::new();
        let mut tracked_paths = HashSet::new();

        for entry in ordinary {
            shared_objects.insert(entry.language.clone(), entry.shared_object_id.clone());
            let sigs = per_language_signatures.get(&entry.language);
            for file in entry.files.as_deref().unwrap_or_default() {
                let normalized = normalize_source_path(&file.path);
                tracked_paths.insert(normalized.clone());
                let key = file_key(&entry.language, &file.path);
                let has_interstack_signals = inputs.signal_files.contains(&normalized);
                if let Some(contrib) = inputs.file_contributions.remove(&normalized)
                    && !contrib.is_empty()
                {
                    contributions.insert(key.clone(), contrib);
                }
                let file_sigs = sigs.and_then(|map| map.get(&file.path));
                let node_signature = file_sigs.map(|s| s.identity.clone()).unwrap_or_default();
                let callable_span_signature = if has_interstack_signals {
                    file_sigs
                        .map(|s| s.callable_spans.clone())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                files.insert(
                    key,
                    FileContributionProof {
                        object_id: file.object_id.clone(),
                        content_id: file.content_id.clone(),
                        has_interstack_signals,
                        node_signature,
                        callable_span_signature,
                    },
                );
            }
        }

        let untracked_eligible_files = inputs
            .eligible_files
            .iter()
            .filter(|path| !tracked_paths.contains(*path))
            .count();

        let global_constants = inputs
            .constants
            .into_iter()
            .map(|(k, v)| {
                let mut sorted: Vec<String> = v.into_iter().collect();
                sorted.sort();
                (k, sorted)
            })
            .collect();
        let global_http_providers = inputs.http_providers.into_iter().collect();

        Self {
            version: PROOF_VERSION,
            checksum: String::new(),
            adapter_fingerprint,
            repository,
            shared_objects,
            files,
            global_constants,
            global_http_providers,
            contributions,
            untracked_eligible_files,
        }
    }

    // Bind the complete contribution set to its derived object. Valid JSON
    // alone cannot distinguish an empty contribution from a lost one.
    fn checksum(&self, object_id: &str) -> Option<String> {
        let data = serde_json::to_vec(&(object_id, self)).ok()?;
        Some(crate::content_id(&data))
    }

    pub(crate) fn save(mut self, store: &Store, interstack_object_id: &str) {
        let Some(path) = proof_path(store, interstack_object_id) else {
            return;
        };
        if let Some(parent) = path.parent()
            && fs::create_dir_all(parent).is_err()
        {
            return;
        }
        let Some(checksum) = self.checksum(interstack_object_id) else {
            return;
        };
        self.checksum = checksum;
        let Ok(encoded) = serde_json::to_vec(&self) else {
            return;
        };
        let _ = AtomicFile::new(path, AllowOverwrite).write(|file| file.write_all(&encoded));
    }

    pub(crate) fn load(store: &Store, interstack_object_id: &str) -> Option<Self> {
        let path = proof_path(store, interstack_object_id)?;
        let data = fs::read(path).ok()?;
        let mut parsed: Self = serde_json::from_slice(&data).ok()?;
        let checksum = std::mem::take(&mut parsed.checksum);
        (parsed.version == PROOF_VERSION && checksum == parsed.checksum(interstack_object_id)?)
            .then_some(parsed)
    }
}

/// Attempts either a verified no-op reuse or a scoped incremental interstack
/// refresh from the previous generation's proof.
/// Fails closed (`Ok(None)`) on any missing/corrupt proof, adapter drift,
/// shared-object change, global-callable invalidation, or oversized delta.
pub(crate) fn try_incremental_refresh(
    store: &Store,
    source_root: &Path,
    prev_interstack: &LanguageEntry,
    ordinary: &[LanguageEntry],
    expected_fingerprint: &str,
) -> Result<Option<IncrementalOutcome>, ScanExecutionError> {
    let Some(mut proof) = compatible_proof(store, prev_interstack, ordinary, expected_fingerprint)
    else {
        return Ok(None);
    };
    let mut refresh = Refresh::new(store, source_root)?;
    let Some(delta) = refresh.delta(ordinary, &proof)? else {
        return Ok(None);
    };
    if delta.is_empty() {
        return Ok(Some(IncrementalOutcome::Reuse {
            proof,
            checked_files: 0,
        }));
    }
    let Some(mut reextract) = refresh.classify(&mut proof, &delta)? else {
        return Ok(None);
    };
    let mut changed = proof.remove_files(&delta.removed);
    if !delta.removed.is_empty() || !reextract.is_empty() {
        refresh.update_globals(&mut proof, &mut reextract)?;
        if reextract.len() > MAX_INCREMENTAL_FILES {
            return Ok(None);
        }
        let Some(updated) = refresh.update_contributions(&mut proof, &reextract)? else {
            return Ok(None);
        };
        changed |= updated;
    }

    let checked_files = refresh.objects.len();
    if !changed {
        return Ok(Some(IncrementalOutcome::Reuse {
            proof,
            checked_files,
        }));
    }

    let result = resolve_from_contributions(proof.repository.clone(), &proof.contributions);
    Ok(Some(IncrementalOutcome::Updated {
        result,
        proof,
        checked_files,
    }))
}

fn compatible_proof(
    store: &Store,
    prev_interstack: &LanguageEntry,
    ordinary: &[LanguageEntry],
    expected_fingerprint: &str,
) -> Option<InterstackProof> {
    if prev_interstack.shared_object_id.is_empty()
        || prev_interstack.adapter_fingerprint != expected_fingerprint
        || prev_interstack.adapter_version != super::ADAPTER_VERSION
        || prev_interstack.schema_version != 1
    {
        return None;
    }
    let proof = InterstackProof::load(store, &prev_interstack.shared_object_id)?;
    if proof.adapter_fingerprint != expected_fingerprint || proof.untracked_eligible_files > 0 {
        return None;
    }

    // Verify language set and shared objects are identical.
    let current_shared: BTreeMap<String, String> = ordinary
        .iter()
        .map(|entry| (entry.language.clone(), entry.shared_object_id.clone()))
        .collect();
    if current_shared != proof.shared_objects {
        return None;
    }

    // Verify repository identity still matches.
    let current_repo = ordinary
        .iter()
        .find_map(|entry| (!entry.repository.is_empty()).then(|| entry.repository.clone()))
        .unwrap_or_default();
    if !current_repo.is_empty() && !proof.repository.is_empty() && current_repo != proof.repository
    {
        return None;
    }

    Some(proof)
}

struct FileDelta {
    added: Vec<String>,
    changed: Vec<String>,
    removed: Vec<String>,
}

impl FileDelta {
    fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

// Scratch data lives only for this attempt. A fallback discards the working
// proof and these caches together, without publishing a partial update.
struct Refresh<'a> {
    store: &'a Store,
    source_root: &'a Path,
    policy: crate::IgnorePolicy,
    languages: HashSet<String>,
    files: HashMap<String, (&'a LanguageEntry, &'a FileEntry)>,
    objects: HashMap<String, (Library, FileNodeSignatures)>,
    sources: HashMap<String, Option<SourceFile>>,
}

impl<'a> Refresh<'a> {
    fn new(store: &'a Store, source_root: &'a Path) -> Result<Self, ScanExecutionError> {
        Ok(Self {
            store,
            source_root,
            policy: crate::IgnorePolicy::load(source_root)?,
            languages: HashSet::new(),
            files: HashMap::new(),
            objects: HashMap::new(),
            sources: HashMap::new(),
        })
    }

    fn delta(
        &mut self,
        ordinary: &'a [LanguageEntry],
        proof: &InterstackProof,
    ) -> Result<Option<FileDelta>, ScanExecutionError> {
        let mut added: Vec<String> = Vec::new();
        let mut changed: Vec<String> = Vec::new();
        for entry in ordinary {
            self.languages.insert(entry.language.clone());
            for file in entry.files.as_deref().unwrap_or_default() {
                let key = file_key(&entry.language, &file.path);
                self.files.insert(key.clone(), (entry, file));
                match proof.files.get(&key) {
                    None => added.push(key),
                    Some(old)
                        if old.object_id != file.object_id || old.content_id != file.content_id =>
                    {
                        changed.push(key);
                    }
                    Some(_) => {}
                }
            }
        }
        let tracked_paths = self
            .files
            .values()
            .map(|(_, file)| normalize_source_path(&file.path))
            .collect();
        if super::source::has_untracked_sources(self.source_root, &self.languages, &tracked_paths)?
        {
            return Ok(None);
        }
        let removed: Vec<String> = proof
            .files
            .keys()
            .filter(|key| !self.files.contains_key(*key))
            .cloned()
            .collect();

        let limit = (self.files.len() / 4).clamp(16, MAX_INCREMENTAL_FILES);
        if added.len() + changed.len() + removed.len() > limit {
            return Ok(None);
        }
        Ok(Some(FileDelta {
            added,
            changed,
            removed,
        }))
    }

    fn load_object(&mut self, key: &str) -> Result<(), ScanExecutionError> {
        if !self.objects.contains_key(key) {
            let (entry, file) = self.files[key];
            let nodes = load_single_object_nodes(self.store, &file.object_id)?;
            let sigs = node_signatures(&nodes);
            let library = Library {
                language: entry.language.clone(),
                repository: entry.repository.clone(),
                nodes,
            };
            self.objects.insert(key.to_owned(), (library, sigs));
        }
        Ok(())
    }

    fn inputs(&mut self, key: &str) -> Result<Option<(&SourceFile, &Library)>, ScanExecutionError> {
        self.load_object(key)?;
        if !self.sources.contains_key(key) {
            let (_, file) = self.files[key];
            let source = load_single_source(
                self.source_root,
                &self.policy,
                &file.path,
                &file.content_id,
                &self.languages,
            )?;
            self.sources.insert(key.to_owned(), source);
        }
        Ok(self.sources[key]
            .as_ref()
            .map(|source| (source, &self.objects[key].0)))
    }

    fn classify(
        &mut self,
        proof: &mut InterstackProof,
        delta: &FileDelta,
    ) -> Result<Option<BTreeSet<String>>, ScanExecutionError> {
        let global = proof
            .contributions
            .values()
            .any(|c| c.uses_global_callables);
        if global && (!delta.added.is_empty() || !delta.removed.is_empty()) {
            return Ok(None);
        }
        let mut reextract = BTreeSet::new();
        for key in &delta.changed {
            self.load_object(key)?;
            let sigs = &self.objects[key].1;
            let Some(old) = proof.files.get_mut(key) else {
                return Ok(None);
            };
            if global
                && (sigs.identity != old.node_signature
                    || proof
                        .contributions
                        .get(key)
                        .is_some_and(|c| c.uses_global_callables))
            {
                return Ok(None);
            }
            if old.needs_extraction(self.files[key].1, sigs) {
                reextract.insert(key.clone());
            } else {
                old.object_id.clone_from(&self.files[key].1.object_id);
            }
        }
        for key in &delta.added {
            self.load_object(key)?;
            reextract.insert(key.clone());
        }
        Ok(Some(reextract))
    }

    fn update_globals(
        &mut self,
        proof: &mut InterstackProof,
        reextract: &mut BTreeSet<String>,
    ) -> Result<(), ScanExecutionError> {
        let mut new_constants = HashMap::new();
        let mut new_providers = HashMap::new();
        for key in reextract.iter() {
            if let Some((source, library)) = self.inputs(key)? {
                let (constants, providers) = extract_file_providers(source, library);
                if !constants.is_empty() {
                    new_constants.insert(key.clone(), constants);
                }
                if !providers.is_empty() {
                    new_providers.insert(key.clone(), providers);
                }
            }
        }
        let (constants, providers) = rebuild_globals(
            &proof.contributions,
            reextract,
            &new_constants,
            &new_providers,
        );
        let changed_constants = diff_map_keys(&proof.global_constants, &constants);
        let changed_providers = diff_map_keys(&proof.global_http_providers, &providers);
        proof.global_constants = constants;
        proof.global_http_providers = providers;

        if !changed_constants.is_empty() || !changed_providers.is_empty() {
            for (key, contrib) in &proof.contributions {
                if contrib
                    .used_constants
                    .iter()
                    .any(|name| changed_constants.contains(name))
                    || contrib
                        .used_http_providers
                        .iter()
                        .any(|name| changed_providers.contains(name))
                {
                    reextract.insert(key.clone());
                }
            }
        }
        Ok(())
    }

    fn update_contributions(
        &mut self,
        proof: &mut InterstackProof,
        reextract: &BTreeSet<String>,
    ) -> Result<Option<bool>, ScanExecutionError> {
        let global_constants_map: HashMap<String, HashSet<String>> = proof
            .global_constants
            .iter()
            .map(|(k, v)| (k.clone(), v.iter().cloned().collect()))
            .collect();
        let global_providers_map: HashMap<String, Vec<HttpProducer>> = proof
            .global_http_providers
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let mut changed = false;
        for key in reextract {
            let contribution = if let Some((source, library)) = self.inputs(key)? {
                extract_file_contribution(
                    source,
                    library,
                    &global_constants_map,
                    &global_providers_map,
                )
            } else {
                FileInterstackContribution::default()
            };
            if contribution.uses_global_callables {
                return Ok(None);
            }
            let previous = proof.contributions.remove(key).unwrap_or_default();
            changed |= contribution != previous;
            let signals = contribution.has_signals();
            if !contribution.is_empty() {
                proof.contributions.insert(key.clone(), contribution);
            }
            let (_, file) = self.files[key];
            let (_, sigs) = &self.objects[key];
            proof.files.insert(
                key.clone(),
                FileContributionProof {
                    object_id: file.object_id.clone(),
                    content_id: file.content_id.clone(),
                    has_interstack_signals: signals,
                    node_signature: sigs.identity.clone(),
                    callable_span_signature: if signals {
                        sigs.callable_spans.clone()
                    } else {
                        String::new()
                    },
                },
            );
        }
        Ok(Some(changed))
    }
}

impl FileContributionProof {
    fn needs_extraction(&self, file: &FileEntry, sigs: &FileNodeSignatures) -> bool {
        self.content_id != file.content_id
            || self.node_signature != sigs.identity
            || (self.has_interstack_signals && self.callable_span_signature != sigs.callable_spans)
    }
}

fn rebuild_globals(
    existing: &BTreeMap<String, FileInterstackContribution>,
    reextracted: &BTreeSet<String>,
    new_constants: &HashMap<String, BTreeMap<String, Vec<String>>>,
    new_providers: &HashMap<String, BTreeMap<String, Vec<HttpProducer>>>,
) -> (
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Vec<HttpProducer>>,
) {
    let mut constants: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut providers_by_path: Vec<(&str, &BTreeMap<String, Vec<HttpProducer>>)> = Vec::new();

    for (key, contrib) in existing {
        if reextracted.contains(key) {
            continue;
        }
        for (name, values) in &contrib.constants {
            constants
                .entry(name.clone())
                .or_default()
                .extend(values.iter().cloned());
        }
        if !contrib.http_providers.is_empty() {
            let path = key.split_once(':').map(|(_, p)| p).unwrap_or(key.as_str());
            providers_by_path.push((path, &contrib.http_providers));
        }
    }
    for consts in new_constants.values() {
        for (name, values) in consts {
            constants
                .entry(name.clone())
                .or_default()
                .extend(values.iter().cloned());
        }
    }
    for (key, providers) in new_providers {
        let path = key.split_once(':').map(|(_, p)| p).unwrap_or(key.as_str());
        providers_by_path.push((path, providers));
    }
    providers_by_path.sort_by(|left, right| left.0.cmp(right.0));

    let mut http_providers: BTreeMap<String, Vec<HttpProducer>> = BTreeMap::new();
    for (_, map) in providers_by_path {
        for (name, entries) in map {
            http_providers
                .entry(name.clone())
                .or_default()
                .extend(entries.iter().cloned());
        }
    }

    let constants_vec = constants
        .into_iter()
        .map(|(name, set)| (name, set.into_iter().collect()))
        .collect();
    (constants_vec, http_providers)
}

fn diff_map_keys<V: PartialEq>(
    old: &BTreeMap<String, V>,
    new: &BTreeMap<String, V>,
) -> HashSet<String> {
    let mut changed = HashSet::new();
    for (k, v) in old {
        if new.get(k) != Some(v) {
            changed.insert(k.clone());
        }
    }
    for (k, v) in new {
        if old.get(k) != Some(v) {
            changed.insert(k.clone());
        }
    }
    changed
}

fn file_key(language: &str, path: &str) -> String {
    format!("{language}:{path}")
}

fn proof_path(store: &Store, object_id: &str) -> Option<PathBuf> {
    crate::validate_sha256_id(object_id).ok()?;
    let hex = object_id.strip_prefix("sha256:")?;
    Some(
        store
            .root()
            .join("interstack-proofs")
            .join(format!("{hex}.json")),
    )
}

#[cfg(test)]
mod tests;
