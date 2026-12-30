//! One manifest object ordinal per packed node. Original text is stored only
//! where graph normalization would change lookup semantics.
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io;
use std::path::Path;

use arcana_graph::repository_store::PackedSymbols;
use arcana_index::config::reject_symlink_path;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::manifest::Manifest;
use super::state::{Head, invalid, read_limited, sync_directory};

const LIMIT: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Original {
    pub kind: String,
    pub path: String,
}

#[derive(Default)]
pub(crate) struct Locations {
    pub objects: Vec<u32>,
    pub original: BTreeMap<usize, Original>,
    pub duplicates: bool,
    pub languages: BTreeMap<usize, Vec<String>>,
}

#[derive(Serialize)]
struct LocationsRecordRef<'a> {
    duplicates: bool,
    original: &'a BTreeMap<usize, Original>,
    languages: &'a BTreeMap<usize, Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct LocationsRecord {
    duplicates: bool,
    original: BTreeMap<usize, Original>,
    #[serde(default)]
    languages: BTreeMap<usize, Vec<String>>,
}

#[derive(Serialize, Deserialize, Debug)]
pub(super) struct Binding {
    pub header: [u8; 32],
    locations: [u8; 32],
}

impl Locations {
    pub(super) fn publish(&self, stage: &Path) -> io::Result<Binding> {
        let index = stage.join("index");
        let count =
            u32::try_from(self.objects.len()).map_err(|_| invalid("too many packed symbols"))?;
        let mut bytes = count.to_le_bytes().to_vec();
        bytes.reserve(self.objects.len() * 4);
        for entry in &self.objects {
            bytes.extend_from_slice(&entry.to_le_bytes());
        }
        serde_json::to_writer(
            &mut bytes,
            &LocationsRecordRef {
                duplicates: self.duplicates,
                original: &self.original,
                languages: &self.languages,
            },
        )?;
        if bytes.len() as u64 > LIMIT {
            return Err(invalid("Arcana lookup map exceeds size limit"));
        }
        let path = index.join("lookup.bin");
        fs::write(&path, &bytes)?;
        File::options().write(true).open(&path)?.sync_all()?;
        sync_directory(&index)?;
        Ok(Binding {
            header: PackedSymbols::header_digest(&stage.join("graph/repository.arcana"))?,
            locations: Sha256::digest(&bytes).into(),
        })
    }
}

impl Binding {
    pub(super) fn verified_bytes(&self, dir: &Path) -> io::Result<Vec<u8>> {
        let bytes = read_limited(&dir.join("index/lookup.bin"), LIMIT)?;
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != self.locations {
            return Err(invalid("Arcana lookup map checksum mismatch"));
        }
        Ok(bytes)
    }

    fn read(&self, dir: &Path) -> io::Result<Locations> {
        let bytes = self.verified_bytes(dir)?;
        let (count, data) = bytes
            .split_first_chunk::<4>()
            .ok_or_else(|| invalid("missing lookup count"))?;
        let length = u32::from_le_bytes(*count) as u64 * 4;
        if length > data.len() as u64 {
            return Err(invalid("truncated lookup map"));
        }
        let (rows, extra) = data.split_at(length as usize);
        let record = decode_record(extra)?;
        let objects = rows
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        Ok(Locations {
            objects,
            original: record.original,
            duplicates: record.duplicates,
            languages: record.languages,
        })
    }

    pub(super) fn open(&self, dir: &Path) -> io::Result<(Locations, PackedSymbols)> {
        let rows = self.read(dir)?;
        let file = dir.join("graph/repository.arcana");
        reject_symlink_path(&file)?;
        let symbols = PackedSymbols::open(&file, &self.header)?;
        if symbols.len() != rows.objects.len() {
            return Err(invalid("lookup map and packed nodes disagree"));
        }
        Ok((rows, symbols))
    }
}

fn decode_record(extra: &[u8]) -> io::Result<LocationsRecord> {
    let value: serde_json::Value = serde_json::from_slice(extra)?;
    if matches!(value, serde_json::Value::Object(_)) {
        return Ok(serde_json::from_value(value)?);
    }
    let serde_json::Value::Array(mut fields) = value else {
        return Err(invalid("invalid Arcana lookup map metadata"));
    };
    if fields.len() != 3 {
        return Err(invalid("invalid Arcana lookup map metadata"));
    }
    let conflicts: Vec<usize> = serde_json::from_value(fields.remove(2))?;
    if !conflicts.is_empty() {
        return Err(invalid(
            "Arcana lookup map requires rebuild for shared language labels",
        ));
    }
    Ok(LocationsRecord {
        duplicates: serde_json::from_value(fields.remove(0))?,
        original: serde_json::from_value(fields.remove(0))?,
        languages: BTreeMap::new(),
    })
}

impl Head {
    pub(crate) fn locations(&self) -> io::Result<Locations> {
        let dir = self
            .graph
            .parent()
            .ok_or_else(|| invalid("missing generation directory"))?;
        Manifest::read(dir, &self.generation)?.binding()?.read(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_current_and_legacy_lookup_metadata() {
        let current = decode_record(
            br#"{"duplicates":true,"original":{},"languages":{"1":["gdscript","typescript"]}}"#,
        )
        .unwrap();
        assert!(current.duplicates);
        assert_eq!(
            current.languages.get(&1).unwrap(),
            &vec!["gdscript".to_owned(), "typescript".to_owned()]
        );
        let legacy = decode_record(br#"[false,{},[]]"#).unwrap();
        assert!(!legacy.duplicates);
        assert!(legacy.languages.is_empty());
        let error = decode_record(br#"[true,{},[3]]"#).unwrap_err();
        assert!(error.to_string().contains("requires rebuild"));
    }
}
