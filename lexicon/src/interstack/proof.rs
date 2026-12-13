use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use atomicwrites::{AllowOverwrite, AtomicFile};
use serde::{Deserialize, Serialize};

use crate::{LanguageEntry, ScanExecutionError, Store};

use super::http::HttpProducer;
use super::model::{Library, normalize_source_path};
use super::node_loading::{FileNodeSignatures, load_single_object_nodes, node_signatures};
use super::resolver::{ProofInputs, probe_single_file};
use super::source::load_single_source;

const PROOF_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct FileContributionProof {
    pub(crate) object_id: String,
    pub(crate) content_id: String,
    pub(crate) has_interstack_signals: bool,
    pub(crate) node_signature: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) callable_span_signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct InterstackProof {
    pub(crate) version: u32,
    pub(crate) adapter_fingerprint: String,
    pub(crate) repository: String,
    pub(crate) shared_objects: BTreeMap<String, String>,
    pub(crate) files: BTreeMap<String, FileContributionProof>,
    pub(crate) global_constants: BTreeMap<String, Vec<String>>,
    pub(crate) global_http_providers: BTreeMap<String, Vec<HttpProducer>>,
    pub(crate) untracked_eligible_files: usize,
}

impl InterstackProof {
    pub(crate) fn build(
        adapter_fingerprint: String,
        repository: String,
        ordinary: &[LanguageEntry],
        per_language_signatures: &BTreeMap<String, BTreeMap<String, FileNodeSignatures>>,
        inputs: ProofInputs,
    ) -> Self {
        let mut shared_objects = BTreeMap::new();
        let mut files = BTreeMap::new();
        let mut tracked_paths = HashSet::new();

        for entry in ordinary {
            shared_objects.insert(entry.language.clone(), entry.shared_object_id.clone());
            let sigs = per_language_signatures.get(&entry.language);
            for file in entry.files.as_deref().unwrap_or_default() {
                let normalized = normalize_source_path(&file.path);
                tracked_paths.insert(normalized.clone());
                let key = file_key(&entry.language, &file.path);
                let has_interstack_signals = inputs.signal_files.contains(&normalized);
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
            adapter_fingerprint,
            repository,
            shared_objects,
            files,
            global_constants,
            global_http_providers,
            untracked_eligible_files,
        }
    }

    pub(crate) fn save(&self, store: &Store, interstack_object_id: &str) {
        let Some(path) = proof_path(store, interstack_object_id) else {
            return;
        };
        if let Some(parent) = path.parent()
            && fs::create_dir_all(parent).is_err()
        {
            return;
        }
        let Ok(encoded) = serde_json::to_vec(self) else {
            return;
        };
        let _ = AtomicFile::new(path, AllowOverwrite).write(|file| file.write_all(&encoded));
    }

    pub(crate) fn load(store: &Store, interstack_object_id: &str) -> Option<Self> {
        let path = proof_path(store, interstack_object_id)?;
        let data = fs::read(path).ok()?;
        let parsed: Self = serde_json::from_slice(&data).ok()?;
        (parsed.version == PROOF_VERSION).then_some(parsed)
    }
}

/// Attempts to prove that none of the changed files between the previous
/// interstack snapshot and `ordinary` can alter interstack output.
/// Fails closed (`Ok(None)`) on any missing/corrupt proof, structural change,
/// shared-object change, node-identity drift, or interstack signal match.
pub(crate) fn try_verify_noop(
    store: &Store,
    source_root: &Path,
    prev_interstack: &LanguageEntry,
    ordinary: &[LanguageEntry],
    expected_fingerprint: &str,
) -> Result<Option<(InterstackProof, usize)>, ScanExecutionError> {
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

    // Verify file set is identical (no additions/removals) and collect changed files.
    let mut total_files = 0usize;
    let mut changed: Vec<(&LanguageEntry, &crate::FileEntry, String)> = Vec::new();
    for entry in ordinary {
        for file in entry.files.as_deref().unwrap_or_default() {
            total_files += 1;
            let key = file_key(&entry.language, &file.path);
            let Some(old) = proof.files.get(&key) else {
                // Added file -> fail closed.
                return Ok(None);
            };
            if old.object_id != file.object_id || old.content_id != file.content_id {
                if old.has_interstack_signals && old.content_id != file.content_id {
                    // Edited source of a file that previously contributed interstack
                    // signals -> fail closed and perform full refresh.
                    return Ok(None);
                }
                changed.push((entry, file, key));
            }
        }
    }
    if total_files != proof.files.len() {
        // Removed file -> fail closed.
        return Ok(None);
    }

    if changed.is_empty() {
        return Ok(Some((proof, 0)));
    }

    let allowed_languages: HashSet<String> = ordinary
        .iter()
        .map(|entry| entry.language.clone())
        .collect();
    let global_constants: HashMap<String, HashSet<String>> = proof
        .global_constants
        .iter()
        .map(|(k, v)| (k.clone(), v.iter().cloned().collect()))
        .collect();
    let global_http_providers: HashMap<String, Vec<HttpProducer>> = proof
        .global_http_providers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();

    let checked_count = changed.len();
    for (entry, file, key) in changed {
        let nodes = load_single_object_nodes(store, &file.object_id)?;
        let sigs = node_signatures(&nodes);
        let old = proof.files.get(&key).expect("key verified present above");
        if sigs.identity != old.node_signature {
            // Callable/file node identity or symbol set changed -> fail closed.
            return Ok(None);
        }
        let source_changed = old.content_id != file.content_id;
        if old.has_interstack_signals {
            // Source bytes are unchanged (`!source_changed` checked above). Verify
            // callable spans are also unchanged so `SourceIndex::owner_at` is exact.
            if sigs.callable_spans != old.callable_span_signature {
                return Ok(None);
            }
        } else if source_changed
            && let Some(source_file) =
                load_single_source(source_root, &file.path, &allowed_languages)?
        {
            let library = Library {
                language: entry.language.clone(),
                repository: entry.repository.clone(),
                nodes,
            };
            if probe_single_file(
                &source_file,
                &library,
                &global_constants,
                &global_http_providers,
            ) {
                // Edited file now triggers an interstack detector -> full refresh.
                return Ok(None);
            }
        }
        if let Some(slot) = proof.files.get_mut(&key) {
            slot.object_id = file.object_id.clone();
            slot.content_id = file.content_id.clone();
        }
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

    Ok(Some((proof, checked_count)))
}

fn file_key(language: &str, path: &str) -> String {
    format!("{language}:{path}")
}

fn proof_path(store: &Store, object_id: &str) -> Option<PathBuf> {
    let hex = object_id.strip_prefix("sha256:")?;
    if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(
        store
            .root()
            .join("interstack-proofs")
            .join(format!("{hex}.json")),
    )
}

#[cfg(test)]
mod tests;
