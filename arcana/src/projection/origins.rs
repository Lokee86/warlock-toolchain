//! Capture fact provenance during the existing node pass. Graph ownership is
//! not a partition key, especially for modules and shared adapter records.
use std::collections::{BTreeMap, BTreeSet};
use std::io;

use arcana_graph::projection::{ProjectionError, SourceIdentity};
use arcana_index::{
    NodeRecord,
    reader::{Event, Pass, SnapshotMetadata},
};

use crate::publication::{
    Head,
    locations::{Locations, Original},
};
use crate::repository::{NodeKey, NodeKind, normalize_repository_path};
use crate::repository_store::RepositoryStoreFile;

#[derive(Default)]
pub(super) struct Metadata {
    pub languages: BTreeMap<String, String>,
    pub origins: Origins,
}

#[derive(Default)]
pub(super) struct Origins {
    rows: Vec<(NodeKey, u32)>,
    original: BTreeMap<NodeKey, Original>,
}

impl Origins {
    pub fn record(&mut self, ordinal: usize, node: &NodeRecord) -> Result<(), ProjectionError> {
        let key = SourceIdentity::parse(&node.id)?.node_key();
        let object = u32::try_from(ordinal)
            .map_err(|_| ProjectionError::Malformed("too many fact objects"))?;
        self.rows.push((key, object));
        if NodeKind::parse(&node.kind).as_ref().map(NodeKind::as_str) != Some(node.kind.as_str())
            || normalize_repository_path(&node.path).as_deref() != Ok(node.path.as_str())
        {
            self.original.insert(
                key,
                Original {
                    kind: node.kind.clone(),
                    path: node.path.clone(),
                },
            );
        }
        Ok(())
    }

    pub fn finish(mut self, input: &SnapshotMetadata) -> io::Result<Locations> {
        self.rows.sort_unstable();
        let languages = input
            .objects()
            .map(|o| o.language.language.as_str())
            .collect::<Vec<_>>();
        let mut locations = Locations::default();
        let mut previous: Option<(NodeKey, usize, &str)> = None;
        for (key, ordinal) in self.rows {
            let language = languages[ordinal as usize];
            if let Some((last, row, first_language)) = previous
                && key == last
            {
                if first_language != language {
                    let labels = locations
                        .languages
                        .entry(row)
                        .or_insert_with(|| vec![first_language.to_owned()]);
                    if !labels.iter().any(|label| label == language) {
                        labels.push(language.to_owned());
                    }
                }
                locations.duplicates = true;
                continue;
            }
            if let Some(original) = self.original.remove(&key) {
                locations.original.insert(locations.objects.len(), original);
            }
            let row = locations.objects.len();
            locations.objects.push(ordinal);
            previous = Some((key, row, language));
        }
        for labels in locations.languages.values_mut() {
            labels.sort_unstable();
        }
        Ok(locations)
    }

    /// Accepted overlays preserve the exact ordered node set. Rebind only
    /// changed file rows, unless the object roster or duplicate ownership moved.
    pub fn overlay(
        self,
        head: &Head,
        input: &SnapshotMetadata,
        prior: &SnapshotMetadata,
        changed: &[String],
        base: &mut RepositoryStoreFile,
    ) -> io::Result<Locations> {
        let mut old = head.locations()?;
        if old.objects.len() != base.node_count() as usize {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "lookup map and base nodes disagree",
            ));
        }
        let keys = |source: arcana_index::reader::ObjectSource<'_>| {
            (
                source.language.language.clone(),
                source.file.map(|file| file.path.clone()),
            )
        };
        if old.duplicates || !input.objects().map(keys).eq(prior.objects().map(keys)) {
            return Self::rebuild(input);
        }
        let selected = input
            .objects()
            .enumerate()
            .filter_map(|(i, o)| {
                o.file
                    .filter(|f| changed.binary_search(&f.path).is_ok())
                    .map(|_| i as u32)
            })
            .collect::<BTreeSet<_>>();
        let mut remaining = old.objects.iter().filter(|o| selected.contains(o)).count();
        let mut seen = BTreeSet::new();
        for (key, ordinal) in self.rows {
            let row = base
                .node_id(key)
                .map_err(io::Error::other)?
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing overlay node"))?
                .0 as usize;
            if !seen.insert(row) || !selected.contains(&old.objects[row]) {
                return Self::rebuild(input);
            }
            remaining -= 1;
            old.objects[row] = ordinal;
            old.original.remove(&row);
            if let Some(raw) = self.original.get(&key) {
                old.original.insert(row, raw.clone());
            }
        }
        if remaining != 0 {
            return Self::rebuild(input);
        }
        Ok(old)
    }

    fn rebuild(input: &SnapshotMetadata) -> io::Result<Locations> {
        let mut all = Self::default();
        input.visit_indexed(Pass::Nodes, None, |i, event| {
            if let Event::Record(arcana_index::FactRecord::Node(record)) = event {
                all.record(i, &record)?;
            }
            Ok::<_, super::input::InputError>(())
        })?;
        all.finish(input)
    }
}
