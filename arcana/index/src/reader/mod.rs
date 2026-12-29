//! Verified, immutable inputs for graph projection. Every open takes an explicit
//! content ID. Reading the repository head belongs to the Arcana facade.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::{
    FactObject, FactRecord, FileEntry, LanguageEntry, SnapshotManifest, StorageError, Store,
};

mod visit;
pub use visit::{Event, Pass};

/// An object ordinal is local to a single validated snapshot manifest. Shared
/// objects have no file, even when individual facts have a source path.
#[derive(Clone, Copy)]
pub struct ObjectSource<'a> {
    pub language: &'a LanguageEntry,
    pub file: Option<&'a FileEntry>,
}

impl ObjectSource<'_> {
    pub fn load_nodes(&self, store: &Store) -> Result<Vec<crate::NodeRecord>, StorageError> {
        let id = self
            .file
            .map_or(&self.language.shared_object_id, |f| &f.object_id);
        let (object, nodes) = store.load_node_facts(id)?;
        check_owner(&object, self.language, self.file)?;
        Ok(nodes)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotMetadata {
    root: PathBuf,
    id: String,
    manifest: SnapshotManifest,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct PathChanges {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

impl SnapshotMetadata {
    pub fn load(root: impl AsRef<Path>, id: &str) -> Result<Self, StorageError> {
        let root = root.as_ref();
        let manifest = Store::new(root).load_snapshot(id)?;
        validate_manifest(&manifest)?;
        Ok(Self {
            root: root.to_owned(),
            id: id.to_owned(),
            manifest,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn indexed_sources(
        root: &Path,
        id: &str,
    ) -> Result<impl Iterator<Item = (String, String)>, StorageError> {
        let manifest = Self::load(root, id)?.manifest;
        Ok(manifest
            .languages
            .into_iter()
            .flatten()
            .flat_map(|language| language.files.into_iter().flatten())
            .map(|file| (file.path, file.content_id)))
    }

    /// Return the selected adapter for each unambiguous source path. Shared
    /// and multi-language records without a unique owner remain unlabeled.
    pub fn source_languages(&self) -> BTreeMap<String, String> {
        let mut languages = BTreeMap::new();
        for file in self
            .languages()
            .iter()
            .flat_map(|entry| entry.files.iter().flatten())
        {
            languages
                .entry(file.path.clone())
                .and_modify(|label: &mut String| {
                    if label != &file.language {
                        label.clear();
                    }
                })
                .or_insert_with(|| file.language.clone());
        }
        languages.retain(|_, label| !label.is_empty());
        languages
    }

    pub fn languages(&self) -> &[LanguageEntry] {
        self.manifest.languages.as_deref().unwrap_or_default()
    }

    pub fn objects(&self) -> impl Iterator<Item = ObjectSource<'_>> {
        self.languages().iter().flat_map(|language| {
            let shared = (!language.shared_object_id.is_empty()).then_some(None);
            shared
                .into_iter()
                .chain(language.files.iter().flatten().map(Some))
                .map(move |file| ObjectSource { language, file })
        })
    }

    pub fn shared_objects_changed(&self, other: &Self) -> bool {
        self.languages()
            .iter()
            .map(shared)
            .ne(other.languages().iter().map(shared))
    }

    fn files(&self) -> BTreeMap<(&str, &str), &FileEntry> {
        self.languages()
            .iter()
            .flat_map(|entry| entry.files.iter().flatten())
            .map(|file| ((file.language.as_str(), file.path.as_str()), file))
            .collect()
    }

    pub fn changed_paths(&self, previous: &Self) -> PathChanges {
        let old = previous.files();
        let current = self.files();
        let mut changes = PathChanges::default();
        for (&key, &id) in &current {
            match old.get(&key) {
                None => changes.added.push(key.1.to_owned()),
                Some(previous) if *previous != id => changes.changed.push(key.1.to_owned()),
                _ => {}
            }
        }
        for key in old.keys() {
            if !current.contains_key(key) {
                changes.removed.push(key.1.to_owned());
            }
        }
        for paths in [
            &mut changes.added,
            &mut changes.changed,
            &mut changes.removed,
        ] {
            paths.sort_unstable();
            paths.dedup();
        }
        changes
    }

    /// Visit at most one authenticated object at a time. A subset is a file
    /// delta, so shared objects belong only to the full traversal.
    pub fn visit<E: From<StorageError>>(
        &self,
        pass: Pass,
        selected: Option<&BTreeSet<String>>,
        mut emit: impl FnMut(Event) -> Result<(), E>,
    ) -> Result<bool, E> {
        self.visit_indexed(pass, selected, |_, event| emit(event))
    }

    /// Keep ordinals stable when visiting only a subset of this manifest.
    pub fn visit_indexed<E: From<StorageError>>(
        &self,
        pass: Pass,
        selected: Option<&BTreeSet<String>>,
        mut emit: impl FnMut(usize, Event) -> Result<(), E>,
    ) -> Result<bool, E> {
        let store = Store::new(&self.root);
        let mut all_v2 = true;
        for (i, source) in self.objects().enumerate() {
            if selected
                .is_none_or(|paths| source.file.is_some_and(|file| paths.contains(&file.path)))
            {
                all_v2 &= visit::object(&store, source.language, source.file, pass, &mut |e| {
                    emit(i, e)
                })?;
            }
        }
        Ok(all_v2)
    }

    /// A graph owner can differ from the index partition. Replay unchanged shared
    /// records separately so a file delta can retain those owned by its paths.
    pub fn visit_shared<E: From<StorageError>>(
        &self,
        pass: Pass,
        mut emit: impl FnMut(FactRecord) -> Result<(), E>,
    ) -> Result<(), E> {
        let store = Store::new(&self.root);
        for language in self.languages() {
            if !language.shared_object_id.is_empty() {
                visit::object(&store, language, None, pass, &mut |event| match event {
                    Event::Record(record) => emit(record),
                    Event::Counts { .. } => Ok(()),
                })?;
            }
        }
        Ok(())
    }

    /// A no-op may only reuse a pair if every referenced object still authenticates.
    pub fn verify_objects(&self) -> Result<(), StorageError> {
        Store::new(&self.root).verify_indexes(&self.manifest)?;
        self.verify_unchanged(&BTreeSet::new())
    }

    /// Files outside an incremental projection still need an integrity check.
    /// Their previously validated owners are unchanged and need no decoding.
    pub fn verify_unchanged(&self, selected: &BTreeSet<String>) -> Result<(), StorageError> {
        let store = Store::new(&self.root);
        for entry in self.languages() {
            if !entry.shared_object_id.is_empty() {
                store.load_verified_object_bytes(&entry.shared_object_id)?;
            }
            for file in entry.files.iter().flatten() {
                if !selected.contains(&file.path) {
                    store.load_verified_object_bytes(&file.object_id)?;
                }
            }
        }
        Ok(())
    }
}

fn shared(entry: &LanguageEntry) -> (&str, &str, &str, &str, &str, &str) {
    (
        &entry.language,
        &entry.shared_object_id,
        &entry.repository,
        &entry.analysis_config_id,
        &entry.adapter_version,
        &entry.adapter_fingerprint,
    )
}

fn id(s: &str) -> Result<(), StorageError> {
    crate::validate_sha256_id(s).map_err(|_| StorageError::InvalidId(s.to_owned()))
}

pub(crate) fn validate_manifest(manifest: &SnapshotManifest) -> Result<(), StorageError> {
    if manifest.state_commit.is_empty() {
        return Err(StorageError::InvalidObject("state_commit"));
    }
    let entries = manifest.languages.as_deref().unwrap_or_default();
    if entries.windows(2).any(|p| p[0].language >= p[1].language) {
        return Err(StorageError::InvalidObject("language ordering"));
    }
    for entry in entries {
        validate_entry(entry)?;
    }
    Ok(())
}

fn validate_entry(entry: &LanguageEntry) -> Result<(), StorageError> {
    if entry.language.is_empty()
        || entry.adapter_version.is_empty()
        || entry.repository.is_empty()
        || entry.schema_version != u64::from(crate::FACT_SCHEMA_VERSION)
    {
        return Err(StorageError::InvalidObject("language metadata"));
    }
    id(&entry.analysis_config_id)?;
    for optional in [
        &entry.shared_object_id,
        &entry.dependency_index_id,
        &entry.adapter_fingerprint,
    ] {
        if !optional.is_empty() {
            id(optional)?;
        }
    }
    let files = entry.files.as_deref().unwrap_or_default();
    if files.windows(2).any(|p| p[0].path >= p[1].path) {
        return Err(StorageError::InvalidObject("file ordering"));
    }
    for file in files {
        validate_file(file, &entry.language)?;
    }
    Ok(())
}

fn validate_file(file: &FileEntry, language: &str) -> Result<(), StorageError> {
    id(&file.content_id)?;
    id(&file.object_id)?;
    if file.language != language
        || file.path.contains(['\\', '\0'])
        || file.path.as_bytes().get(1) == Some(&b':')
        || file.path.split('/').any(|c| matches!(c, "" | "." | ".."))
    {
        return Err(StorageError::InvalidObject("file metadata"));
    }
    Ok(())
}

fn check_owner(
    object: &FactObject,
    language: &LanguageEntry,
    file: Option<&FileEntry>,
) -> Result<(), StorageError> {
    language.validate_object_owner(
        object,
        file.map(|f| (f.path.as_str(), f.content_id.as_str())),
    )
}
