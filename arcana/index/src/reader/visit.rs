use super::{FactRecord, FileEntry, LanguageEntry, StorageError, Store, check_owner};
use crate::storage::binary::{MAGIC_V2, decode_object, v2_read};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Nodes,
    Relations,
}

/// Announce each object's section sizes before any records reach the receiver.
/// The callback consumes the inline record immediately without a heap allocation.
#[allow(clippy::large_enum_variant)]
pub enum Event {
    Counts {
        nodes: usize,
        edges: usize,
        unresolved: usize,
    },
    Record(FactRecord),
}

pub(super) fn object<E: From<StorageError>>(
    store: &Store,
    language: &LanguageEntry,
    file: Option<&FileEntry>,
    pass: Pass,
    emit: &mut impl FnMut(Event) -> Result<(), E>,
) -> Result<bool, E> {
    let id = file.map_or(&language.shared_object_id, |f| &f.object_id);
    let bytes = store.load_verified_object_bytes(id)?;
    if bytes.starts_with(MAGIC_V2) {
        let parts = v2_read::parts(&bytes)?;
        check_owner(&parts.object, language, file)?;
        let [nodes, edges, unresolved] = parts.counts()?;
        emit(Event::Counts {
            nodes,
            edges,
            unresolved,
        })?;
        match pass {
            Pass::Nodes => parts.nodes(|record| emit(Event::Record(FactRecord::Node(record))))?,
            Pass::Relations => {
                let mut ids = Vec::new();
                parts.nodes(|node| {
                    ids.push(node.id);
                    Ok::<_, StorageError>(())
                })?;
                parts.visit_relations(&ids, &mut |record| emit(Event::Record(record)))?;
            }
        }
        return Ok(true);
    }
    visit_legacy(&bytes, language, file, pass, emit)?;
    Ok(false)
}

fn visit_legacy<E: From<StorageError>>(
    bytes: &[u8],
    language: &LanguageEntry,
    file: Option<&FileEntry>,
    pass: Pass,
    emit: &mut impl FnMut(Event) -> Result<(), E>,
) -> Result<(), E> {
    let object = decode_object(bytes)?;
    check_owner(&object, language, file)?;
    let mut nodes = 0;
    let mut edges = 0;
    let mut unresolved = 0;
    for record in &object.records {
        match record {
            FactRecord::Node(_) => nodes += 1,
            FactRecord::Edge(_) => edges += 1,
            FactRecord::Unresolved(_) => unresolved += 1,
        }
    }
    emit(Event::Counts {
        nodes,
        edges,
        unresolved,
    })?;
    for record in object.records {
        if matches!(record, FactRecord::Node(_)) == (pass == Pass::Nodes) {
            emit(Event::Record(record))?;
        }
    }
    Ok(())
}
