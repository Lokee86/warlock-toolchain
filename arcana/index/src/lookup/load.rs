use std::sync::Arc;
use std::thread;

use crate::storage::store::ObjectReader;
use crate::{FactRecord, LanguageEntry, NodeRecord, SnapshotManifest, StorageError, Store};

use super::{IndexSource, LookupError, LookupNode, SnapshotLookup, StoredEdge, StoredUnresolved};

const MAX_LOOKUP_WORKERS: usize = 16;

struct ObjectJob<'a> {
    entry: &'a LanguageEntry,
    object_id: &'a str,
    expected_file: Option<(&'a str, &'a str)>,
}

enum LoadedObject {
    Full {
        language: String,
        records: Vec<FactRecord>,
    },
    NodesOnly {
        language: String,
        nodes: Vec<NodeRecord>,
    },
}

fn object_jobs(languages: &[LanguageEntry]) -> Vec<ObjectJob<'_>> {
    let mut jobs = Vec::new();
    for entry in languages {
        if !entry.shared_object_id.is_empty() {
            jobs.push(ObjectJob {
                entry,
                object_id: &entry.shared_object_id,
                expected_file: None,
            });
        }
        for file in entry.files.as_deref().unwrap_or_default() {
            jobs.push(ObjectJob {
                entry,
                object_id: &file.object_id,
                expected_file: Some((&file.path, &file.content_id)),
            });
        }
    }

    jobs
}

impl SnapshotLookup {
    pub fn load(store: &impl IndexSource, snapshot: &str) -> Result<Self, LookupError> {
        Self::load_mode(&*store.select(snapshot)?, snapshot, true)
    }

    pub fn load_nodes(store: &impl IndexSource, snapshot: &str) -> Result<Self, LookupError> {
        Self::load_mode(&*store.select(snapshot)?, snapshot, false)
    }

    fn load_mode(
        store: &Store,
        snapshot: &str,
        relationships_loaded: bool,
    ) -> Result<Self, LookupError> {
        let (snapshot_id, manifest) = resolve_snapshot(store, snapshot)?;
        crate::reader::validate_manifest(&manifest)?;
        let languages = manifest.languages.unwrap_or_default();

        let jobs = object_jobs(&languages);
        if !relationships_loaded && let Some(cached) = super::cache::get(store.root(), &snapshot_id)
        {
            // Same verified manifest binds object identities and owners. A hit
            // saves decoding, never the integrity check of any underlying file.
            store.with_object_reader(|reader| {
                load_objects_parallel(&jobs, |job| {
                    reader.read(job.object_id)?;
                    Ok(())
                })
            })?;
            return Ok(cached);
        }
        let decoded = store.with_object_reader(|reader| {
            load_objects_parallel(&jobs, |job| load_one(reader, job, relationships_loaded))
        })?;
        let value = Self::assemble(snapshot_id, languages, decoded, relationships_loaded)?;
        if !relationships_loaded {
            super::cache::remember(store.root(), &value);
        }
        Ok(value)
    }

    fn assemble(
        snapshot_id: String,
        languages: Vec<LanguageEntry>,
        decoded: Vec<LoadedObject>,
        relationships_loaded: bool,
    ) -> Result<Self, LookupError> {
        let count = decoded
            .iter()
            .map(|object| match object {
                LoadedObject::Full { records, .. } => records
                    .iter()
                    .filter(|r| matches!(r, FactRecord::Node(_)))
                    .count(),
                LoadedObject::NodesOnly { nodes, .. } => nodes.len(),
            })
            .sum();
        let mut all_nodes = Vec::with_capacity(count);

        let mut value = Self {
            snapshot_id,
            nodes: Arc::default(),
            edges: Vec::new(),
            unresolved: Vec::new(),
            relationships_loaded,
            source_files: if relationships_loaded {
                languages
                    .into_iter()
                    .flat_map(|entry| entry.files.unwrap_or_default())
                    .map(|file| (file.path, file.content_id))
                    .collect()
            } else {
                Vec::new()
            },
        };
        for item in decoded {
            match item {
                LoadedObject::Full { language, records } => {
                    value.ingest(&language, records, &mut all_nodes)
                }
                LoadedObject::NodesOnly { language, nodes } => {
                    all_nodes.extend(nodes.into_iter().map(|node| LookupNode {
                        languages: vec![language.clone()],
                        node,
                    }))
                }
            }
        }
        value.nodes = sorted_nodes(all_nodes)?;
        if relationships_loaded {
            value.validate_sources()?;
            value.sort_evidence();
        }
        Ok(value)
    }

    fn ingest(&mut self, language: &str, records: Vec<FactRecord>, nodes: &mut Vec<LookupNode>) {
        for record in records {
            match record {
                FactRecord::Node(node) => nodes.push(LookupNode {
                    languages: vec![language.to_owned()],
                    node,
                }),
                FactRecord::Edge(record) => self.edges.push(StoredEdge {
                    language: language.to_owned(),
                    record,
                }),
                FactRecord::Unresolved(record) => self.unresolved.push(StoredUnresolved {
                    language: language.to_owned(),
                    record,
                }),
            }
        }
    }
}

// Keep the original ID iteration order without duplicating each ID as a map key.
fn sorted_nodes(mut nodes: Vec<LookupNode>) -> Result<Arc<Vec<LookupNode>>, LookupError> {
    nodes.sort_unstable_by(|left, right| {
        left.node
            .id
            .cmp(&right.node.id)
            .then_with(|| left.languages.cmp(&right.languages))
    });
    let mut merged: Vec<LookupNode> = Vec::with_capacity(nodes.len());
    for entry in nodes {
        if let Some(last) = merged.last_mut()
            && last.node.id == entry.node.id
        {
            if last.node != entry.node {
                return Err(operation(format!(
                    "conflicting lookup node identity {}",
                    entry.node.id
                ))
                .into());
            }
            last.languages.extend(entry.languages);
            last.languages.sort_unstable();
            last.languages.dedup();
            continue;
        }
        merged.push(entry);
    }
    Ok(Arc::new(merged))
}

fn load_objects_parallel<T: Send>(
    jobs: &[ObjectJob<'_>],
    load: impl Fn(&ObjectJob<'_>) -> Result<T, LookupError> + Sync,
) -> Result<Vec<T>, LookupError> {
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    let workers = jobs
        .len()
        .min(
            thread::available_parallelism()
                .map(usize::from)
                .unwrap_or(1),
        )
        .clamp(1, MAX_LOOKUP_WORKERS);
    if workers == 1 {
        return jobs.iter().map(load).collect();
    }

    let mut buckets = (0..workers).map(|_| Vec::new()).collect::<Vec<_>>();
    for (index, job) in jobs.iter().enumerate() {
        buckets[index % workers].push((index, job));
    }

    let load = &load;
    thread::scope(|scope| {
        let handles = buckets
            .into_iter()
            .map(|bucket| {
                scope.spawn(move || {
                    bucket
                        .into_iter()
                        .map(|(index, job)| Ok((index, load(job)?)))
                        .collect::<Result<Vec<_>, LookupError>>()
                })
            })
            .collect::<Vec<_>>();

        let mut ordered: Vec<Option<T>> = (0..jobs.len()).map(|_| None).collect();
        for handle in handles {
            let results = handle
                .join()
                .map_err(|_| operation("lookup object loader worker panicked"))??;
            for (index, item) in results {
                ordered[index] = Some(item);
            }
        }
        ordered
            .into_iter()
            .map(|item| item.ok_or_else(|| operation("lookup object loader missing result").into()))
            .collect()
    })
}

fn load_one(
    reader: &ObjectReader<'_>,
    job: &ObjectJob<'_>,
    relationships_loaded: bool,
) -> Result<LoadedObject, LookupError> {
    let bytes = reader.read(job.object_id)?;
    if relationships_loaded {
        let object = crate::storage::decode_object(&bytes)?;
        job.entry
            .validate_object_owner(&object, job.expected_file)?;
        Ok(LoadedObject::Full {
            language: job.entry.language.clone(),
            records: object.records,
        })
    } else {
        let (object, nodes) = crate::storage::decode_node_facts(&bytes)?;
        job.entry
            .validate_object_owner(&object, job.expected_file)?;
        Ok(LoadedObject::NodesOnly {
            language: job.entry.language.clone(),
            nodes,
        })
    }
}

fn resolve_snapshot(
    store: &Store,
    snapshot: &str,
) -> Result<(String, SnapshotManifest), StorageError> {
    if snapshot.trim().is_empty() || snapshot.eq_ignore_ascii_case("CURRENT") {
        return store.current();
    }
    store
        .load_snapshot(snapshot)
        .map(|manifest| (snapshot.to_owned(), manifest))
}

fn operation(message: impl Into<String>) -> StorageError {
    StorageError::Operation(message.into())
}
