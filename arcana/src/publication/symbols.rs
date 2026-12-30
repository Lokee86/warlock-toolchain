//! Select a committed generation without opening graph topology. The index
//! manifest, packed sections and lookup map are authenticated before ranking.
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;

use arcana_graph::projection::SourceIdentity;
use arcana_graph::repository_store::PackedSymbols;
use arcana_index::lookup::{FindCandidate, FindMatches};
use arcana_index::reader::{ObjectSource, SnapshotMetadata};
use arcana_index::{FindFilter, LookupError, LookupNode, StorageError, Store};

use super::locations::Locations;
use super::manifest::Manifest;
use super::state::{
    Pin, check_history, damaged_if_missing, generation_dir, index, invalid, no_current, pointer,
    reader_lease,
};

pub struct SymbolLookup {
    generation: String,
    _lease: File,
    store: Store,
    input: SnapshotMetadata,
    symbols: PackedSymbols,
    locations: Locations,
}

impl SymbolLookup {
    pub fn generation(&self) -> &str {
        &self.generation
    }
    pub fn snapshot_id(&self) -> &str {
        self.input.id()
    }

    pub(super) fn open(root: &Path, requested: Option<&str>) -> io::Result<Self> {
        let lease = reader_lease(root)?;
        let current = pointer(root)?;
        let generation = requested.or(current.as_deref()).ok_or_else(no_current)?;
        let historical = (current.as_deref() != Some(generation))
            .then(|| check_history(root, generation))
            .transpose()?;
        let lookup = Self::read(root, generation, lease).map_err(damaged_if_missing)?;
        if historical.is_some_and(|id| id != lookup.snapshot_id()) {
            return Err(invalid(
                "history record does not match the selected generation",
            ));
        }
        Ok(lookup)
    }

    pub(crate) fn from_pin(pin: &Pin) -> io::Result<Self> {
        Self::read(pin.root(), &pin.generation, pin._lease.try_clone()?).map_err(damaged_if_missing)
    }

    pub(super) fn read(root: &Path, generation: &str, lease: File) -> io::Result<Self> {
        let dir = generation_dir(root, generation)?;
        let record = Manifest::read(&dir, generation)?;
        let input = index(root, &record.snapshot_id)?;
        let (locations, symbols) = record.binding()?.open(&dir)?;
        Ok(Self {
            generation: generation.to_owned(),
            _lease: lease,
            store: Store::new(root),
            input,
            symbols,
            locations,
        })
    }

    fn sources(&self) -> Vec<ObjectSource<'_>> {
        self.input.objects().collect()
    }

    fn languages<'a>(
        &'a self,
        sources: &[ObjectSource<'a>],
        row: usize,
    ) -> io::Result<&'a [String]> {
        if let Some(labels) = self.locations.languages.get(&row) {
            return Ok(labels);
        }
        let source = self.source(sources, row)?;
        let language = &source.language.language;
        Ok(std::slice::from_ref(language))
    }

    fn source<'a>(&self, sources: &[ObjectSource<'a>], row: usize) -> io::Result<ObjectSource<'a>> {
        sources
            .get(self.locations.objects[row] as usize)
            .copied()
            .ok_or_else(|| invalid("invalid lookup source ordinal"))
    }

    fn candidate<'a>(
        &'a self,
        sources: &[ObjectSource<'a>],
        row: usize,
    ) -> io::Result<FindCandidate<'a, [u8; 32]>> {
        let symbol = self.symbols.get(row)?;
        let raw = self.locations.original.get(&row);
        Ok(FindCandidate {
            index: row,
            id: symbol.id,
            languages: self.languages(sources, row)?,
            kind: raw.map_or(symbol.kind, |r| &r.kind),
            path: raw.map_or(symbol.path, |r| &r.path),
            name: symbol.name,
            qualified_name: symbol.qualified_name,
        })
    }

    pub fn find_filtered(
        &self,
        query: &str,
        filter: &FindFilter,
        limit: usize,
    ) -> Result<Vec<LookupNode>, LookupError> {
        let sources = self.sources();
        let mut matches = FindMatches::new(query, filter, limit);
        for i in 0..self.symbols.len() {
            matches.consider(self.candidate(&sources, i).map_err(StorageError::from)?);
        }
        self.hydrate(&sources, matches.into_indices())
    }

    pub fn resolve(&self, selector: &str) -> Result<LookupNode, LookupError> {
        let sources = self.sources();
        let mut matches = BTreeMap::new();
        let id = SourceIdentity::parse(selector).ok().map(|s| s.digest());
        for i in 0..self.symbols.len() {
            let row = self.candidate(&sources, i).map_err(StorageError::from)?;
            if Some(row.id) == id {
                return self.one(&sources, i);
            }
            if row.name == selector || row.path == selector || row.qualified_name == selector {
                matches.insert(row.id, i);
            }
        }
        match matches.len() {
            0 => Err(LookupError::NotFound(selector.into())),
            1 => self.one(&sources, *matches.first_key_value().unwrap().1),
            _ => Err(LookupError::Ambiguous {
                selector: selector.into(),
                candidates: matches
                    .into_keys()
                    .map(|id| SourceIdentity::from_digest(id).canonical_string())
                    .collect(),
            }),
        }
    }

    fn one<'a>(
        &'a self,
        sources: &[ObjectSource<'a>],
        row: usize,
    ) -> Result<LookupNode, LookupError> {
        self.hydrate(sources, vec![row])?
            .pop()
            .ok_or_else(|| StorageError::InvalidObject("missing packed result").into())
    }

    // Read each winning fact object once and restore the caller's rank order.
    fn hydrate<'a>(
        &'a self,
        sources: &[ObjectSource<'a>],
        rows: Vec<usize>,
    ) -> Result<Vec<LookupNode>, LookupError> {
        let mut groups = BTreeMap::<u32, BTreeMap<String, (usize, usize)>>::new();
        let mut result = vec![None; rows.len()];
        for (rank, row) in rows.into_iter().enumerate() {
            let id = self.symbols.get(row).map_err(StorageError::from)?.id;
            groups
                .entry(self.locations.objects[row])
                .or_default()
                .insert(
                    SourceIdentity::from_digest(id).canonical_string(),
                    (rank, row),
                );
        }
        for (ordinal, mut winners) in groups {
            let source = sources[ordinal as usize];
            for node in source.load_nodes(&self.store)? {
                if let Some((rank, row)) = winners.remove(&node.id) {
                    result[rank] = Some(LookupNode {
                        languages: self
                            .languages(sources, row)
                            .map_err(StorageError::from)?
                            .to_vec(),
                        node,
                    });
                }
            }
        }
        result
            .into_iter()
            .map(|n| {
                n.ok_or_else(|| {
                    StorageError::InvalidObject("packed symbol absent from its fact object").into()
                })
            })
            .collect()
    }
}
