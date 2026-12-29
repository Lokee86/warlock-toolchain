use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::dependency_index_model::{FileTopology, IndexRoot, shard};
use super::dependency_support::{
    addition_candidates, go_addition_matches, script_addition_matches,
};
use super::{IncrementalScope, LanguageEntry, StorageError, Store};

pub(super) struct IndexReader<'a> {
    store: &'a Store,
    root: IndexRoot,
    files: BTreeMap<u8, BTreeMap<String, FileTopology>>,
    candidates: BTreeMap<u8, BTreeMap<String, BTreeSet<String>>>,
    loaded: u64,
}

impl<'a> IndexReader<'a> {
    pub(super) fn open(
        store: &'a Store,
        entry: &LanguageEntry,
        index_id: &str,
    ) -> Result<Self, StorageError> {
        Ok(Self {
            store,
            root: store.validated_index(index_id, entry)?,
            files: BTreeMap::new(),
            candidates: BTreeMap::new(),
            loaded: 0,
        })
    }

    fn file(&mut self, path: &str) -> Result<Option<FileTopology>, StorageError> {
        let group = shard(path);
        if !self.files.contains_key(&group) {
            let values = match self.root.files.get(&group) {
                Some(id) => {
                    self.loaded += 1;
                    self.store.load_index_object(id)?
                }
                None => BTreeMap::new(),
            };
            self.files.insert(group, values);
        }
        Ok(self
            .files
            .get(&group)
            .and_then(|group| group.get(path))
            .cloned())
    }

    fn unresolved_shard(
        &mut self,
        group: u8,
    ) -> Result<&BTreeMap<String, BTreeSet<String>>, StorageError> {
        if !self.candidates.contains_key(&group) {
            let values = match self.root.unresolved.get(&group) {
                Some(id) => {
                    self.loaded += 1;
                    self.store.load_index_object(id)?
                }
                None => BTreeMap::new(),
            };
            self.candidates.insert(group, values);
        }
        Ok(self
            .candidates
            .get(&group)
            .expect("unresolved shard cached"))
    }

    fn candidate_present(&mut self, name: &str) -> Result<bool, StorageError> {
        let group = shard(name);
        Ok(self.unresolved_shard(group)?.contains_key(name))
    }

    /// Whether an added source file could satisfy a pending unresolved
    /// reference recorded in the dependency index. `true` fails closed to a
    /// full-language analysis.
    pub(super) fn addition_hits_unresolved(
        &mut self,
        language: &str,
        added_path: &str,
    ) -> Result<bool, StorageError> {
        match language {
            "go" => self.unresolved_addition_matches(added_path, go_addition_matches),
            "typescript" | "javascript" => {
                self.unresolved_addition_matches(added_path, script_addition_matches)
            }
            _ => {
                let Some(candidates) = addition_candidates(language, added_path) else {
                    return Ok(true);
                };
                for candidate in candidates {
                    if self.candidate_present(&candidate)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    /// Keep emission separate from the inputs needed for resolution.
    /// Python infers parameter types from callers, including callers of
    /// callers. Go and JS/TS follow transitive imports in the other direction.
    fn expand_context(
        &mut self,
        language: &str,
        emit: &BTreeSet<String>,
    ) -> Result<BTreeSet<String>, StorageError> {
        let mut context = emit.clone();
        let forward = matches!(language, "go" | "typescript" | "javascript");
        if forward || language == "python" {
            let mut frontier: VecDeque<String> = emit.iter().cloned().collect();
            while let Some(file) = frontier.pop_front() {
                if let Some(entry) = self.file(&file)? {
                    let neighbors = if forward {
                        entry.forward
                    } else {
                        entry.reverse
                    };
                    for target in neighbors {
                        if context.insert(target.clone()) {
                            frontier.push_back(target);
                        }
                    }
                }
            }
        }
        if !forward {
            for file in emit {
                if let Some(entry) = self.file(file)? {
                    context.extend(entry.forward);
                }
            }
        }
        Ok(context)
    }

    fn unresolved_addition_matches(
        &mut self,
        added_path: &str,
        matches: impl Fn(&str, &BTreeSet<String>, &str) -> bool,
    ) -> Result<bool, StorageError> {
        if self.root.unresolved.is_empty() {
            return Ok(false);
        }
        let groups: Vec<u8> = self.root.unresolved.keys().copied().collect();
        for group in groups {
            for (candidate, importers) in self.unresolved_shard(group)? {
                if matches(candidate, importers, added_path) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub(super) fn scope(
        &mut self,
        language: &str,
        roots: &[String],
        additions: &[String],
    ) -> Result<IncrementalScope, StorageError> {
        let started = crate::perf::start();
        let roots = roots.iter().cloned().collect::<BTreeSet<_>>();
        let mut emit = roots.clone();
        let mut missing = false;
        for root in &roots {
            match self.file(root)? {
                Some(entry) => {
                    emit.extend(entry.reverse);
                    if language == "go" {
                        // The Go frontend attributes reference artifacts to
                        // the declaring file (e.g. interface/capture
                        // variables created while a symbol is referenced),
                        // so a touched referrer must re-emit its targets.
                        emit.extend(entry.forward);
                    }
                }
                None => missing = true,
            }
        }
        let context = self.expand_context(language, &emit)?;
        let mut full_required = missing;
        for path in additions {
            if self.addition_hits_unresolved(language, path)? {
                full_required = true;
                break;
            }
        }
        if let Some(started) = started {
            crate::perf::emit(
                "scan.dependency_index_query",
                started.elapsed(),
                &[
                    ("roots", roots.len() as u64),
                    ("emit_files", emit.len() as u64),
                    ("context_files", context.len() as u64),
                    ("loaded_partitions", self.loaded),
                    ("fact_object_reads", 0),
                    ("full_required", u64::from(full_required)),
                ],
            );
        }
        Ok(IncrementalScope {
            full_required,
            emit: emit.into_iter().collect(),
            context: context.into_iter().collect(),
        })
    }
}
