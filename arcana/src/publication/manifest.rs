//! The digest of this record is G. The immutable fact manifest is bound by S.
//! Paths are derived from these identifiers and the fixed layout, never supplied
//! by the journal, the repository or an untrusted manifest.
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::Path;

use arcana_index::config::reject_symlink_path;
use arcana_index::reader::SnapshotMetadata;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::locations::{Binding, Locations};
use super::state::{Head, digest, generation_dir, index, invalid, read_limited, sync_directory};
use arcana_graph::repository::{RepositoryQuerySnapshot, RepositorySnapshotManifest};

const VERSION: u32 = 2;
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;
// Builder 3 binds the packed node and string sections plus lookup map.
pub(super) const BUILDER: u32 = 3;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub version: u32,
    pub builder: u32,
    pub transaction: String,
    pub snapshot_id: String,
    pub repository_sha256: String,
    pub languages_sha256: String,
    #[serde(default)]
    pub lookup: Option<Binding>,
    pub warnings: Vec<String>,
}

impl Manifest {
    pub(super) fn binding(&self) -> io::Result<&Binding> {
        self.lookup
            .as_ref()
            .ok_or_else(|| invalid("missing packed lookup binding; run arcana rebuild"))
    }

    pub(super) fn create(
        stage: &Path,
        transaction: String,
        input: &SnapshotMetadata,
        warnings: Vec<String>,
        languages: &BTreeMap<String, String>,
        locations: &Locations,
    ) -> io::Result<String> {
        let languages = write_languages(stage, languages)?;
        let graph = stage.join("graph");
        fs::write(graph.join("lexicon.snapshot"), format!("{}\n", input.id()))?;
        let record = Self {
            lookup: Some(locations.publish(stage)?),
            version: VERSION,
            builder: BUILDER,
            transaction,
            snapshot_id: input.id().to_owned(),
            repository_sha256: repository_hash(&graph)?,
            languages_sha256: format!("sha256:{:x}", Sha256::digest(&languages)),
            warnings,
        };
        validate_graph(&graph, &record)?;
        sync_graph(&graph)?;
        let bytes = serde_json::to_vec(&record)?;
        if bytes.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(invalid("Arcana generation record exceeds size limit"));
        }
        let path = stage.join("manifest.json");
        fs::write(&path, &bytes)?;
        File::options().write(true).open(&path)?.sync_all()?;
        sync_directory(stage)?;
        Ok(identity(&bytes))
    }

    pub(super) fn read(directory: &Path, generation: &str) -> io::Result<Self> {
        let record = Self::read_for_rebuild(directory, generation)?;
        if record.builder != BUILDER {
            return Err(invalid(
                "unsupported Arcana graph builder; run arcana rebuild",
            ));
        }
        Ok(record)
    }

    pub(super) fn read_for_rebuild(directory: &Path, generation: &str) -> io::Result<Self> {
        let bytes = read_limited(&directory.join("manifest.json"), MAX_MANIFEST_BYTES)?;
        if identity(&bytes) != generation {
            return Err(invalid("Arcana generation checksum mismatch"));
        }
        let record: Self = serde_json::from_slice(&bytes)?;
        if record.version != VERSION {
            return Err(invalid(
                "unsupported Arcana generation format or builder; rebuild the repository",
            ));
        }
        digest(&record.snapshot_id)?;
        Ok(record)
    }
}

fn write_languages(stage: &Path, languages: &BTreeMap<String, String>) -> io::Result<Vec<u8>> {
    let index = stage.join("index");
    fs::create_dir(&index)?;
    let languages = serde_json::to_vec(languages)?;
    if languages.len() as u64 > MAX_LANGUAGE_BYTES {
        return Err(invalid("source language map exceeds size limit"));
    }
    let path = index.join("languages.json");
    fs::write(&path, &languages)?;
    File::options().write(true).open(path)?.sync_all()?;
    sync_directory(&index)?;
    Ok(languages)
}

fn sync_graph(graph: &Path) -> io::Result<()> {
    // The graph always includes its own packed base and store. A clone or
    // overlay is therefore independent of all earlier generation paths.
    for file in fs::read_dir(graph)? {
        let file = file?;
        if !file.file_type()?.is_file() {
            return Err(invalid("unexpected directory in graph staging"));
        }
        File::options().write(true).open(file.path())?.sync_all()?;
    }
    sync_directory(graph)
}

pub(super) fn load(root: &Path, generation: &str) -> io::Result<(Head, SnapshotMetadata)> {
    let (head, input, _) = load_pinned(root, generation)?;
    Ok((head, input))
}

pub(super) fn load_pinned(
    root: &Path,
    generation: &str,
) -> io::Result<(Head, SnapshotMetadata, RepositoryQuerySnapshot)> {
    let dir = generation_dir(root, generation)?;
    let record = Manifest::read(&dir, generation)?;
    let input = index(root, &record.snapshot_id)?;
    language_bytes(&dir, &record)?;
    record.binding()?.verified_bytes(&dir)?;
    let graph = dir.join("graph");
    let query = validate_graph(&graph, &record)?;
    Ok((
        Head {
            generation: generation.to_owned(),
            snapshot_id: record.snapshot_id,
            graph,
            warnings: record.warnings,
        },
        input,
        query,
    ))
}

const MAX_LANGUAGE_BYTES: u64 = 256 * 1024 * 1024;

fn language_bytes(directory: &Path, record: &Manifest) -> io::Result<Vec<u8>> {
    let bytes = read_limited(&directory.join("index/languages.json"), MAX_LANGUAGE_BYTES)?;
    if format!("sha256:{:x}", Sha256::digest(&bytes)) != record.languages_sha256 {
        return Err(invalid("Arcana source language map checksum mismatch"));
    }
    Ok(bytes)
}

impl Head {
    /// Selected source languages, including any concrete labels recorded on
    /// file facts. Ambiguous and unindexed paths have no entry.
    pub fn source_languages(&self) -> io::Result<BTreeMap<String, String>> {
        let directory = self
            .graph
            .parent()
            .ok_or_else(|| invalid("missing generation directory"))?;
        let record = Manifest::read(directory, &self.generation)?;
        Ok(serde_json::from_slice(&language_bytes(
            directory, &record,
        )?)?)
    }
}

pub(super) fn identity(bytes: &[u8]) -> String {
    let mut hash = Sha256::new();
    hash.update(b"arcana:generation:v2\0");
    hash.update(bytes);
    format!("sha256:{:x}", hash.finalize())
}

fn repository_hash(graph: &Path) -> io::Result<String> {
    let data = read_limited(&graph.join("repository.manifest"), 64 * 1024)?;
    Ok(format!("sha256:{:x}", Sha256::digest(data)))
}

fn validate_graph(dir: &Path, record: &Manifest) -> io::Result<RepositoryQuerySnapshot> {
    let identity = read_limited(&dir.join("lexicon.snapshot"), 128)?;
    if identity != format!("{}\n", record.snapshot_id).as_bytes()
        || repository_hash(dir)? != record.repository_sha256
    {
        return Err(invalid("Arcana graph and fact identities differ"));
    }
    for file in [
        "graph.manifest",
        "graph.arcana",
        "overlay.arcana",
        "repository.arcana",
    ] {
        reject_symlink_path(&dir.join(file))?;
    }
    validate_graph_manifests(dir, record)?;
    RepositoryQuerySnapshot::open(dir.join("repository.manifest")).map_err(io::Error::other)
}

fn validate_graph_manifests(dir: &Path, record: &Manifest) -> io::Result<()> {
    let path = dir.join("repository.manifest");
    let repository = RepositorySnapshotManifest::decode(&fs::read_to_string(&path)?)
        .map_err(io::Error::other)?;
    let graph = arcana_graph::snapshot::read_manifest(dir.join("graph.manifest"))
        .map_err(io::Error::other)?;
    if repository.adapter_name != "arcana-index"
        || repository.adapter_version != record.snapshot_id
        || repository.graph_manifest_file != Path::new("graph.manifest")
        || repository.repository_store_file != Path::new("repository.arcana")
        || graph.base_file != Path::new("graph.arcana")
        || graph
            .overlay_file
            .as_deref()
            .is_some_and(|p| p != Path::new("overlay.arcana"))
    {
        return Err(invalid("invalid managed graph identity or component path"));
    }
    Ok(())
}
