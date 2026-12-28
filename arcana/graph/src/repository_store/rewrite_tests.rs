use std::fs;

use crate::repository::{ContentId, NodeKey, NodeKind, RelationKind, RepositoryFacts};

use super::format::node_kind_code;
use super::rewrite_test_support::{delta, facts, moved_delta, moved_facts};
use super::writer_test_support::{cleanup, temp_path};
use super::*;

#[test]
fn streaming_rewrite_is_byte_identical_to_clean_canonical_store() {
    let base = facts(false);
    let current = facts(true);
    let delta = delta();
    let base_path = temp_path("rewrite-base");
    let rewritten_path = temp_path("rewrite-output");
    let clean_path = temp_path("rewrite-clean");

    write_repository_store(&base_path, &base).unwrap();
    let mut base_file = RepositoryStoreFile::open(&base_path).unwrap();
    let rewritten = rewrite_repository_store(
        &rewritten_path,
        &mut base_file,
        &["src/a.rs".to_owned()],
        &delta,
    )
    .unwrap();
    let clean = write_repository_store(&clean_path, &current).unwrap();

    assert_eq!(rewritten.write, clean);
    assert_eq!(
        fs::read(&rewritten_path).unwrap(),
        fs::read(&clean_path).unwrap()
    );
    cleanup(&[&base_path, &rewritten_path, &clean_path]);
}

#[test]
fn streaming_rewrite_moves_owner_path_and_preserves_owner_fallbacks() {
    let base = moved_facts("src/a.rs");
    let current = moved_facts("src/c.rs");
    let delta = moved_delta("src/c.rs");
    let base_path = temp_path("rewrite-move-base");
    let rewritten_path = temp_path("rewrite-move-output");
    let clean_path = temp_path("rewrite-move-clean");

    write_repository_store(&base_path, &base).unwrap();
    let mut base_file = RepositoryStoreFile::open(&base_path).unwrap();
    rewrite_repository_store(
        &rewritten_path,
        &mut base_file,
        &["src/a.rs".to_owned(), "src/c.rs".to_owned()],
        &delta,
    )
    .unwrap();
    write_repository_store(&clean_path, &current).unwrap();

    assert_eq!(
        fs::read(&rewritten_path).unwrap(),
        fs::read(&clean_path).unwrap()
    );
    let mut rewritten = RepositoryStoreFile::open(&rewritten_path).unwrap();
    assert!(
        rewritten
            .owned_facts(&["src/a.rs".to_owned()])
            .unwrap()
            .nodes
            .is_empty()
    );
    let moved = rewritten.owned_facts(&["src/c.rs".to_owned()]).unwrap();
    assert_eq!(moved.nodes.len(), 1);
    assert_eq!(moved.edges.len(), 2);

    cleanup(&[&base_path, &rewritten_path, &clean_path]);
}

#[test]
fn streaming_rewrite_rejects_changed_owned_node_set() {
    let base = facts(false);
    let base_path = temp_path("rewrite-node-set");
    let output = temp_path("rewrite-node-set-output");
    write_repository_store(&base_path, &base).unwrap();
    let mut base_file = RepositoryStoreFile::open(&base_path).unwrap();

    let mut assembler = CompactRepositoryAssembler::with_capacity(1, 0, 0);
    let path = assembler.intern("src/a.rs").unwrap();
    let name = assembler.intern("replacement").unwrap();
    let qualified = assembler.intern("crate::replacement").unwrap();
    assembler.push_node(TempNodeRecord {
        key: NodeKey::from_u64(99),
        external_identity: Sha256Identity([99; 32]),
        signature_digest: [99; 32],
        content_id: None,
        owner: None,
        kind_code: node_kind_code(&NodeKind::Function),
        path,
        name,
        qualified_name: qualified,
        span: None,
    });
    let delta = assembler.finish_delta().unwrap();

    assert!(matches!(
        rewrite_repository_store(&output, &mut base_file, &["src/a.rs".to_owned()], &delta),
        Err(RepositoryStoreWriteError::ReplacementNodeSetMismatch)
    ));
    cleanup(&[&base_path, &output]);
}

fn check_rewrite(base: RepositoryFacts, disk_only: bool, content_only: bool) {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("base");
    let output = dir.path().join("rewrite");
    let clean = dir.path().join("clean");
    write_repository_store(&original, &base).unwrap();
    let old_bytes = fs::read(&original).unwrap();
    let mut file = RepositoryStoreFile::open(&original).unwrap();
    let work = rewrite_io::RewriteWorkspace::new(&output).unwrap();
    if disk_only {
        work.force_disk();
    }

    let rewritten = rewrite::stage_rewrite(
        &output,
        &mut file,
        &["src/a.rs".to_owned()],
        &delta(),
        &work,
    )
    .unwrap();
    assert_eq!(work.path("base-string-map.bin").exists(), disk_only);
    assert_eq!(work.path("name-index.bin").exists(), !content_only);
    assert_eq!(work.path("edges.bin").exists(), !content_only);
    assert_eq!(
        rewritten.write,
        write_repository_store(&clean, &facts(true)).unwrap()
    );
    assert_eq!(fs::read(output).unwrap(), fs::read(clean).unwrap());
    assert_eq!(fs::read(original).unwrap(), old_bytes);
}

#[test]
fn disk_backed_rewrite_matches_clean_store() {
    check_rewrite(facts(false), true, false);
}

#[test]
fn content_update_reuses_only_unchanged_sections() {
    let mut base = facts(true);
    base.nodes[1].content_id = Some(ContentId::from_bytes(b"before"));
    check_rewrite(base, false, true);
}

#[test]
fn unchanged_node_ids_do_not_hide_changed_facts() {
    let mut base = facts(true);
    base.edges[0].relation = RelationKind::Calls;
    check_rewrite(base, false, false);

    let mut base = facts(true);
    base.unresolved[0].span.as_mut().unwrap().end_column += 1;
    check_rewrite(base, false, false);

    // Same number and ordering of strings, but a different value.
    let mut base = facts(true);
    base.nodes[1].name = "a-old".into();
    check_rewrite(base, false, false);
}
