use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::{PackedSymbol, PackedSymbols};
use crate::repository_store::format::{HEADER_LEN, RepositoryHeader, SectionKind};
use crate::repository_store::writer_test_support::sample_facts;
use crate::repository_store::{RepositoryStore, write_repository_store};

#[test]
fn packed_symbols_borrow_fields_from_the_existing_store() {
    let (_root, path, digest) = fixture();
    let symbols = PackedSymbols::open(&path, &digest).unwrap();
    assert_eq!(symbols.len(), 4);
    assert_eq!(
        symbols.get(2).unwrap(),
        PackedSymbol {
            id: [0xab; 32],
            name: "odd\tname\n☃",
            qualified_name: "crate::a::odd\tname\n☃",
            path: "src/a.rs",
            kind: "function",
        }
    );
    assert!(symbols.get(usize::MAX).is_err());
}

#[test]
fn packed_symbols_reject_a_changed_header() {
    let (_root, path, digest) = fixture();
    let mut bytes = fs::read(&path).unwrap();
    bytes[32] ^= 1; // Payload checksum changes without changing section layout.
    fs::write(&path, bytes).unwrap();
    assert_ne!(PackedSymbols::header_digest(&path).unwrap(), digest);
    let error = PackedSymbols::open(&path, &digest).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        error.to_string(),
        "repository.arcana header checksum mismatch"
    );
}

#[test]
fn packed_symbols_reject_corrupted_strings_or_nodes() {
    for kind in [SectionKind::Strings, SectionKind::Nodes] {
        let (_root, path, digest) = fixture();
        tamper_section(&path, kind);
        let error = PackedSymbols::open(&path, &digest).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            error.to_string(),
            format!("repository.arcana {kind:?} checksum mismatch")
        );
    }
}

#[test]
fn packed_symbols_only_verify_the_sections_used_for_lookup() {
    let (_root, path, digest) = fixture();
    tamper_section(&path, SectionKind::Edges);
    assert!(PackedSymbols::open(&path, &digest).is_ok());
    assert!(RepositoryStore::open(&path).is_err());
}

#[test]
fn packed_symbols_reject_a_truncated_file() {
    let (_root, path, digest) = fixture();
    let mut bytes = fs::read(&path).unwrap();
    bytes.pop();
    fs::write(&path, bytes).unwrap();
    let error = PackedSymbols::open(&path, &digest).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
}

fn fixture() -> (TempDir, PathBuf, [u8; 32]) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("repository.arcana");
    let mut facts = sample_facts();
    for node in &mut facts.nodes {
        if node.external_identity.is_none() {
            node.external_identity = Some(format!("sha256:{:064x}", node.key.as_u64()));
        }
    }
    write_repository_store(&path, &facts).unwrap();
    let digest = PackedSymbols::header_digest(&path).unwrap();
    (root, path, digest)
}

fn tamper_section(path: &Path, kind: SectionKind) {
    let mut bytes = fs::read(path).unwrap();
    let header = RepositoryHeader::decode(&bytes[..HEADER_LEN as usize]).unwrap();
    let offset = header.section(kind).offset as usize;
    bytes[offset] ^= 1;
    fs::write(path, bytes).unwrap();
}
