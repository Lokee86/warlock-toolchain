use std::cmp::Ordering;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::PathBuf;

use crate::repository::{NodeKey, NodeKind};
use crate::storage::StableHasher;
use crate::synthetic::NodeId;

use super::build_indexes::{compare_edges, compare_unresolved};
use super::format::{EDGE_RECORD_LEN, NODE_RECORD_LEN, SectionKind, UNRESOLVED_RECORD_LEN};
use super::rewrite::ChangedRecords;
use super::rewrite_io::{FixedMap, FixedSectionReader, RewriteWorkspace};
use super::rewrite_record_remap::{
    next_base_edge, next_base_unresolved, next_delta_edge, next_delta_unresolved, remap_base_node,
    remap_delta_node,
};
use super::rewrite_strings::RewriteStrings;
use super::{
    CompactEdgeRecord, CompactNodeRecord, CompactRepositoryDelta, CompactUnresolvedRecord,
    RepositoryStoreFile, RepositoryStoreWriteError, StringId,
};

pub(super) struct StagedRecords {
    pub(super) nodes: NodeStage,
    pub(super) edges: RecordStage,
    pub(super) unresolved: RecordStage,
}

pub(super) struct NodeStage {
    pub(super) path: PathBuf,
    pub(super) count: u64,
    pub(super) node_key_checksum: u64,
    pub(super) repository_key: Option<NodeKey>,
    pub(super) delta_node_ids: Vec<NodeId>,
    pub(super) index_keys: Option<Vec<[StringId; 2]>>,
    pub(super) content_only: bool,
}

pub(super) struct RecordStage {
    pub(super) path: PathBuf,
    pub(super) count: u64,
    pub(super) base_map: FixedMap,
    pub(super) delta_map: Vec<u64>,
}

pub(super) fn stage_nodes(
    base: &RepositoryStoreFile,
    delta: &CompactRepositoryDelta,
    changed: &ChangedRecords,
    strings: &mut RewriteStrings,
    work: &RewriteWorkspace,
) -> Result<NodeStage, RepositoryStoreWriteError> {
    let path = work.path("nodes.bin");
    let mut writer = BufWriter::new(File::create(&path)?);
    let mut reader =
        FixedSectionReader::<{ NODE_RECORD_LEN as usize }>::open(base, SectionKind::Nodes)?;
    let mut index_keys = work.buffer(base.header.section(SectionKind::Nodes).record_count);
    let mut content_only = true;
    let mut delta_node_ids = vec![NodeId(u32::MAX); delta.nodes().len()];
    let mut hasher = StableHasher::new();
    let repository_kind = super::format::node_kind_code(&NodeKind::Repository);
    let mut repository_key = None;
    let mut repository_ambiguous = false;
    let mut count = 0_u64;

    while let Some((index, bytes)) = reader.next()? {
        let base_record = CompactNodeRecord::decode(&bytes)?;
        let record = if changed.nodes.contains(&index) {
            remap_replacement_node(
                base_record.key,
                index,
                delta.nodes(),
                &mut delta_node_ids,
                strings,
            )?
        } else {
            remap_base_node(base_record, strings)?
        };
        if let Some(keys) = &mut index_keys {
            keys.push([record.name, record.path]);
        }
        content_only &= record
            == CompactNodeRecord {
                content_id: record.content_id,
                ..base_record
            };
        if record.kind_code == repository_kind {
            repository_ambiguous |= repository_key.replace(record.key).is_some();
        }
        hasher.update(&record.key.0.to_le_bytes());
        writer.write_all(&record.encode())?;
        count += 1;
    }
    writer.flush()?;

    if delta_node_ids.iter().any(|id| id.0 == u32::MAX) {
        return Err(RepositoryStoreWriteError::ReplacementNodeSetMismatch);
    }

    Ok(NodeStage {
        path,
        count,
        node_key_checksum: hasher.finish(),
        repository_key: (!repository_ambiguous).then_some(repository_key).flatten(),
        delta_node_ids,
        index_keys,
        content_only,
    })
}

fn remap_replacement_node(
    key: NodeKey,
    base_index: u64,
    delta_nodes: &[CompactNodeRecord],
    delta_node_ids: &mut [NodeId],
    strings: &mut RewriteStrings,
) -> Result<CompactNodeRecord, RepositoryStoreWriteError> {
    let delta_index = delta_nodes
        .binary_search_by_key(&key, |record| record.key)
        .map_err(|_| RepositoryStoreWriteError::ReplacementNodeSetMismatch)?;
    let node_id = u32::try_from(base_index)
        .map(NodeId)
        .map_err(|_| RepositoryStoreWriteError::TooManyNodes)?;
    delta_node_ids[delta_index] = node_id;
    remap_delta_node(delta_nodes[delta_index], strings)
}

pub(super) fn stage_edges(
    base: &RepositoryStoreFile,
    delta: &CompactRepositoryDelta,
    changed: &ChangedRecords,
    strings: &mut RewriteStrings,
    work: &RewriteWorkspace,
) -> Result<RecordStage, RepositoryStoreWriteError> {
    let path = work.path("edges.bin");
    let writer = BufWriter::new(File::create(&path)?);
    let base_count = base.header.section(SectionKind::Edges).record_count;
    let base_map = FixedMap::create(work, "base-edge-map.bin", base_count, 8)?;
    let delta_map = vec![0_u64; delta.edges().len()];
    let mut reader =
        FixedSectionReader::<{ EDGE_RECORD_LEN as usize }>::open(base, SectionKind::Edges)?;
    stage_ordered_records(
        writer,
        RecordStage {
            path,
            count: 0,
            base_map,
            delta_map,
        },
        strings,
        |strings| next_base_edge(&mut reader, &changed.edges, strings),
        |index, strings| next_delta_edge(delta, index, strings),
        compare_edges,
        CompactEdgeRecord::encode,
    )
}

pub(super) fn stage_unresolved(
    base: &RepositoryStoreFile,
    delta: &CompactRepositoryDelta,
    changed: &ChangedRecords,
    strings: &mut RewriteStrings,
    work: &RewriteWorkspace,
) -> Result<RecordStage, RepositoryStoreWriteError> {
    let path = work.path("unresolved.bin");
    let writer = BufWriter::new(File::create(&path)?);
    let base_count = base.header.section(SectionKind::Unresolved).record_count;
    let base_map = FixedMap::create(work, "base-unresolved-map.bin", base_count, 8)?;
    let delta_map = vec![0_u64; delta.unresolved().len()];
    let mut reader = FixedSectionReader::<{ UNRESOLVED_RECORD_LEN as usize }>::open(
        base,
        SectionKind::Unresolved,
    )?;
    stage_ordered_records(
        writer,
        RecordStage {
            path,
            count: 0,
            base_map,
            delta_map,
        },
        strings,
        |strings| next_base_unresolved(&mut reader, &changed.unresolved, strings),
        |index, strings| next_delta_unresolved(delta, index, strings),
        compare_unresolved,
        CompactUnresolvedRecord::encode,
    )
}

fn stage_ordered_records<T: Copy, const N: usize>(
    mut writer: BufWriter<File>,
    mut stage: RecordStage,
    strings: &mut RewriteStrings,
    mut next_base: impl FnMut(
        &mut RewriteStrings,
    ) -> Result<Option<(u64, T)>, RepositoryStoreWriteError>,
    next_delta: impl Fn(usize, &RewriteStrings) -> Result<Option<T>, RepositoryStoreWriteError>,
    compare: impl Fn(&T, &T) -> Ordering,
    encode: impl Fn(T) -> [u8; N],
) -> Result<RecordStage, RepositoryStoreWriteError> {
    let mut delta_index = 0;
    let mut base_next = next_base(strings)?;
    let mut delta_next = next_delta(delta_index, strings)?;

    while let Some((record, base_index, advance_delta)) =
        select_record(base_next.as_ref(), delta_next.as_ref(), &compare)
    {
        writer.write_all(&encode(*record))?;
        let mapped_index = stage.count + 1;
        if let Some(index) = base_index {
            stage.base_map.set_u64(index, mapped_index)?;
        }
        if advance_delta {
            stage.delta_map[delta_index] = mapped_index;
        }
        if base_index.is_some() {
            base_next = next_base(strings)?;
        }
        if advance_delta {
            delta_index += 1;
            delta_next = next_delta(delta_index, strings)?;
        }
        stage.count = mapped_index;
    }
    writer.flush()?;
    Ok(stage)
}

fn select_record<'a, T>(
    base: Option<&'a (u64, T)>,
    delta: Option<&'a T>,
    compare: &impl Fn(&T, &T) -> Ordering,
) -> Option<(&'a T, Option<u64>, bool)> {
    match (base, delta) {
        (Some((index, base)), Some(delta)) => match compare(base, delta) {
            Ordering::Less => Some((base, Some(*index), false)),
            Ordering::Equal => Some((base, Some(*index), true)),
            Ordering::Greater => Some((delta, None, true)),
        },
        (Some((index, base)), None) => Some((base, Some(*index), false)),
        (None, Some(delta)) => Some((delta, None, true)),
        (None, None) => None,
    }
}
