use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

use super::format::{
    HEADER_LEN, NODE_RECORD_LEN, RepositoryHeader, SectionKind, node_kind_from_code,
};
use super::{CompactNodeRecord, RepositoryStoreReadError, StoreFormatError, StringTableView};

/// Packed nodes and strings bound to a published repository-store header.
#[derive(Debug)]
pub struct PackedSymbols {
    nodes: Vec<u8>,
    strings: Vec<u8>,
    string_count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedSymbol<'a> {
    pub id: [u8; 32],
    pub name: &'a str,
    pub qualified_name: &'a str,
    pub path: &'a str,
    pub kind: &'a str,
}

impl PackedSymbols {
    /// Reads and verifies the two sections used by symbol lookup.
    pub fn open(path: &Path, header_digest: &[u8; 32]) -> io::Result<Self> {
        let mut file = File::open(path)?;
        let (header, digest) = read_header(&mut file)?;
        if &digest != header_digest {
            return Err(invalid_data("repository.arcana header checksum mismatch"));
        }
        let strings = read_section(&mut file, &header, SectionKind::Strings)?;
        let nodes = read_section(&mut file, &header, SectionKind::Nodes)?;
        Ok(Self {
            nodes,
            strings,
            string_count: header.section(SectionKind::Strings).record_count,
        })
    }

    /// Computes the binding for a repository store header at publication time.
    pub fn header_digest(path: &Path) -> io::Result<[u8; 32]> {
        let (_, digest) = read_header(&mut File::open(path)?)?;
        Ok(digest)
    }

    pub fn len(&self) -> usize {
        self.nodes.len() / NODE_RECORD_LEN as usize
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Looks up a dense node ID and borrows its strings from the verified bytes.
    pub fn get(&self, i: usize) -> io::Result<PackedSymbol<'_>> {
        let records = self.nodes.as_chunks::<{ NODE_RECORD_LEN as usize }>().0;
        let bytes = records
            .get(i)
            .ok_or_else(|| invalid_data("packed symbol index out of bounds"))?;
        let record = CompactNodeRecord::decode(bytes).map_err(invalid_data)?;
        let id = record
            .external_identity
            .ok_or_else(|| invalid_data("packed symbol has no external identity"))?
            .0;
        let kind = node_kind_from_code(record.kind_code)
            .ok_or_else(|| invalid_data(StoreFormatError::InvalidNodeKind(record.kind_code)))?;
        let strings =
            StringTableView::new(&self.strings, self.string_count).map_err(invalid_data)?;
        Ok(PackedSymbol {
            id,
            name: strings.get(record.name).map_err(invalid_data)?,
            qualified_name: strings.get(record.qualified_name).map_err(invalid_data)?,
            path: strings.get(record.path).map_err(invalid_data)?,
            kind: kind.as_str(),
        })
    }
}

fn read_header(file: &mut File) -> io::Result<(RepositoryHeader, [u8; 32])> {
    let mut bytes = [0; HEADER_LEN as usize];
    file.read_exact(&mut bytes)?;
    let header = RepositoryHeader::decode(&bytes).map_err(invalid_data)?;
    let actual = file.metadata()?.len();
    if actual != header.file_len {
        return Err(invalid_data(RepositoryStoreReadError::FileLength {
            expected: header.file_len,
            actual,
        }));
    }
    Ok((header, Sha256::digest(bytes).into()))
}

fn read_section(
    file: &mut File,
    header: &RepositoryHeader,
    kind: SectionKind,
) -> io::Result<Vec<u8>> {
    let descriptor = header.section(kind);
    let len = usize::try_from(descriptor.byte_len).map_err(invalid_data)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|error| io::Error::new(io::ErrorKind::OutOfMemory, error))?;
    file.seek(SeekFrom::Start(descriptor.offset))?;
    file.take(descriptor.byte_len).read_to_end(&mut bytes)?;
    if bytes.len() != len {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    if <[u8; 32]>::from(Sha256::digest(&bytes)) != descriptor.checksum {
        return Err(invalid_data(RepositoryStoreReadError::SectionChecksum(
            kind,
        )));
    }
    Ok(bytes)
}

fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
#[path = "packed_symbols_tests.rs"]
mod tests;
