use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use atomicwrites::{AllowOverwrite, AtomicFile};
use serde::{Deserialize, Serialize};

use crate::{FileEntry, LanguageEntry, ScanExecutionError, Store};

use super::http::HttpProducer;
use super::model::{Library, Node, SourceFile, normalize_source_path};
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
    if prev_interstack.shared_object_id.is_empty()
        || prev_interstack.adapter_fingerprint != expected_fingerprint
        || prev_interstack.adapter_version != super::ADAPTER_VERSION
        || prev_interstack.schema_version != 1
    {
        return Ok(None);
    }
    let Some(mut proof) = InterstackProof::load(store, &prev_interstack.shared_object_id) else {
        return Ok(None);
    };
    if proof.adapter_fingerprint != expected_fingerprint || proof.untracked_eligible_files > 0 {
        return Ok(None);
    }

    // Verify language set and shared objects are identical.
    let current_shared: BTreeMap<String, String> = ordinary
        .iter()
        .map(|entry| (entry.language.clone(), entry.shared_object_id.clone()))
        .collect();
    if current_shared != proof.shared_objects {
        return Ok(None);
    }

    // Verify repository identity still matches.
    let current_repo = ordinary
        .iter()
        .find_map(|entry| (!entry.repository.is_empty()).then(|| entry.repository.clone()))
        .unwrap_or_default();
    if !current_repo.is_empty() && !proof.repository.is_empty() && current_repo != proof.repository
    {
        return Ok(None);
    }

    let mut current_files: HashMap<String, (&LanguageEntry, &FileEntry)> = HashMap::new();
    let mut added: Vec<String> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    for entry in ordinary {
        for file in entry.files.as_deref().unwrap_or_default() {
            let key = file_key(&entry.language, &file.path);
            current_files.insert(key.clone(), (entry, file));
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
    let allowed_languages: HashSet<String> = ordinary
        .iter()
        .map(|entry| entry.language.clone())
        .collect();
    let tracked_paths = current_files
        .values()
        .map(|(_, file)| normalize_source_path(&file.path))
        .collect();
    if super::source::has_untracked_sources(source_root, &allowed_languages, &tracked_paths)? {
        return Ok(None);
    }
    let removed: Vec<String> = proof
        .files
        .keys()
        .filter(|key| !current_files.contains_key(*key))
        .cloned()
        .collect();

    if added.is_empty() && removed.is_empty() && changed.is_empty() {
        return Ok(Some(IncrementalOutcome::Reuse {
            proof,
            checked_files: 0,
        }));
    }

    let total_delta = added.len() + removed.len() + changed.len();
    let delta_limit = (current_files.len() / 4).clamp(16, MAX_INCREMENTAL_FILES);
    if total_delta > delta_limit {
        return Ok(None);
    }

    let has_global_callable_users = proof
        .contributions
        .values()
        .any(|contrib| contrib.uses_global_callables);
    if has_global_callable_users && (!added.is_empty() || !removed.is_empty()) {
        return Ok(None);
    }

    let mut loaded_nodes: HashMap<String, (Vec<Node>, FileNodeSignatures)> = HashMap::new();
    let mut reextract_keys: BTreeSet<String> = BTreeSet::new();
    let mut metadata_only_keys: Vec<String> = Vec::new();

    for key in &changed {
        let (_, file) = current_files[key];
        let nodes = load_single_object_nodes(store, &file.object_id)?;
        let sigs = node_signatures(&nodes);
        let old = &proof.files[key];
        let source_changed = old.content_id != file.content_id;

        if has_global_callable_users
            && (sigs.identity != old.node_signature
                || proof
                    .contributions
                    .get(key)
                    .is_some_and(|c| c.uses_global_callables))
        {
            return Ok(None);
        }

        let needs_reextract = if !source_changed && sigs.identity == old.node_signature {
            old.has_interstack_signals && sigs.callable_spans != old.callable_span_signature
        } else {
            true
        };
        loaded_nodes.insert(key.clone(), (nodes, sigs));
        if needs_reextract {
            reextract_keys.insert(key.clone());
        } else {
            metadata_only_keys.push(key.clone());
        }
    }

    for key in &added {
        let (_, file) = current_files[key];
        let nodes = load_single_object_nodes(store, &file.object_id)?;
        let sigs = node_signatures(&nodes);
        loaded_nodes.insert(key.clone(), (nodes, sigs));
        reextract_keys.insert(key.clone());
    }

    if removed.is_empty() && reextract_keys.is_empty() {
        for key in &metadata_only_keys {
            let (_, file) = current_files[key];
            if let Some(slot) = proof.files.get_mut(key) {
                slot.object_id = file.object_id.clone();
                slot.content_id = file.content_id.clone();
            }
        }
        return Ok(Some(IncrementalOutcome::Reuse {
            proof,
            checked_files: metadata_only_keys.len(),
        }));
    }

    let mut loaded_sources: HashMap<String, Option<SourceFile>> = HashMap::new();
    let mut new_file_constants: HashMap<String, BTreeMap<String, Vec<String>>> = HashMap::new();
    let mut new_file_providers: HashMap<String, BTreeMap<String, Vec<HttpProducer>>> =
        HashMap::new();

    for key in &reextract_keys {
        let (entry, file) = current_files[key];
        let source = load_single_source(
            source_root,
            &file.path,
            &file.content_id,
            &allowed_languages,
        )?;
        if let Some(source_file) = &source {
            let (nodes, _) = &loaded_nodes[key];
            let library = Library {
                language: entry.language.clone(),
                repository: entry.repository.clone(),
                nodes: nodes.clone(),
            };
            let (consts, providers) = extract_file_providers(source_file, &library);
            if !consts.is_empty() {
                new_file_constants.insert(key.clone(), consts);
            }
            if !providers.is_empty() {
                new_file_providers.insert(key.clone(), providers);
            }
        }
        loaded_sources.insert(key.clone(), source);
    }

    let removed_set: HashSet<&str> = removed.iter().map(String::as_str).collect();
    let (new_global_constants_btree, new_global_providers_btree) = rebuild_globals(
        &proof.contributions,
        &removed_set,
        &reextract_keys,
        &new_file_constants,
        &new_file_providers,
    );

    let changed_constants = diff_map_keys(&proof.global_constants, &new_global_constants_btree);
    let changed_providers =
        diff_map_keys(&proof.global_http_providers, &new_global_providers_btree);

    let mut affected_consumers: BTreeSet<String> = BTreeSet::new();
    if !changed_constants.is_empty() || !changed_providers.is_empty() {
        for (key, contrib) in &proof.contributions {
            if removed_set.contains(key.as_str()) || reextract_keys.contains(key) {
                continue;
            }
            if contrib
                .used_constants
                .iter()
                .any(|name| changed_constants.contains(name))
                || contrib
                    .used_http_providers
                    .iter()
                    .any(|name| changed_providers.contains(name))
            {
                affected_consumers.insert(key.clone());
            }
        }
    }

    let mut all_reextract: BTreeSet<String> = reextract_keys.clone();
    all_reextract.extend(affected_consumers);
    if all_reextract.len() > MAX_INCREMENTAL_FILES {
        return Ok(None);
    }

    let global_constants_map: HashMap<String, HashSet<String>> = new_global_constants_btree
        .iter()
        .map(|(k, v)| (k.clone(), v.iter().cloned().collect()))
        .collect();
    let global_providers_map: HashMap<String, Vec<HttpProducer>> = new_global_providers_btree
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    let mut any_contribution_changed = removed
        .iter()
        .any(|key| proof.contributions.get(key).is_some_and(|c| !c.is_empty()));

    let mut updated_contribs: HashMap<String, FileInterstackContribution> = HashMap::new();
    for key in &all_reextract {
        let (entry, file) = current_files[key];
        if !loaded_nodes.contains_key(key) {
            let nodes = load_single_object_nodes(store, &file.object_id)?;
            let sigs = node_signatures(&nodes);
            loaded_nodes.insert(key.clone(), (nodes, sigs));
        }
        if !loaded_sources.contains_key(key) {
            let source = load_single_source(
                source_root,
                &file.path,
                &file.content_id,
                &allowed_languages,
            )?;
            loaded_sources.insert(key.clone(), source);
        }
        let new_contrib = if let Some(source_file) = loaded_sources[key].as_ref() {
            let (nodes, _) = &loaded_nodes[key];
            let library = Library {
                language: entry.language.clone(),
                repository: entry.repository.clone(),
                nodes: nodes.clone(),
            };
            extract_file_contribution(
                source_file,
                &library,
                &global_constants_map,
                &global_providers_map,
            )
        } else {
            FileInterstackContribution::default()
        };
        if new_contrib.uses_global_callables {
            return Ok(None);
        }
        let prev_empty = FileInterstackContribution::default();
        let prev_contrib = proof.contributions.get(key).unwrap_or(&prev_empty);
        if &new_contrib != prev_contrib {
            any_contribution_changed = true;
        }
        updated_contribs.insert(key.clone(), new_contrib);
    }

    // Apply all proof updates.
    for key in &removed {
        proof.contributions.remove(key);
        proof.files.remove(key);
    }
    for key in &metadata_only_keys {
        let (_, file) = current_files[key];
        if let Some(slot) = proof.files.get_mut(key) {
            slot.object_id = file.object_id.clone();
            slot.content_id = file.content_id.clone();
        }
    }
    for (key, new_contrib) in updated_contribs {
        let (_, file) = current_files[&key];
        let (_, sigs) = &loaded_nodes[&key];
        let has_interstack_signals = new_contrib.has_signals();
        if new_contrib.is_empty() {
            proof.contributions.remove(&key);
        } else {
            proof.contributions.insert(key.clone(), new_contrib);
        }
        proof.files.insert(
            key,
            FileContributionProof {
                object_id: file.object_id.clone(),
                content_id: file.content_id.clone(),
                has_interstack_signals,
                node_signature: sigs.identity.clone(),
                callable_span_signature: if has_interstack_signals {
                    sigs.callable_spans.clone()
                } else {
                    String::new()
                },
            },
        );
    }
    proof.global_constants = new_global_constants_btree;
    proof.global_http_providers = new_global_providers_btree;

    let checked_files = loaded_nodes.len();
    if !any_contribution_changed {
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

fn rebuild_globals(
    existing: &BTreeMap<String, FileInterstackContribution>,
    removed: &HashSet<&str>,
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
        if removed.contains(key.as_str()) || reextracted.contains(key) {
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
