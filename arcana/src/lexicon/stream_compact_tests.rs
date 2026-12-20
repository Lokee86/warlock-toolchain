use super::{CompactPass, RecordCounts};
use crate::lexicon::identity::LexiconIdentity;
use crate::lexicon::object::NodeReference;
use crate::repository_store::{Sha256Identity, TempNodeRecord, TempStringId};

#[test]
fn identity_resolution_uses_canonical_staging() {
    let mut pass = CompactPass::new();
    let identity = LexiconIdentity::from_digest([7; 32]);
    let key = identity.node_key();
    pass.assembler.push_node(TempNodeRecord {
        key,
        external_identity: Sha256Identity(identity.digest()),
        signature_digest: [9; 32],
        content_id: None,
        owner: None,
        kind_code: 1,
        path: TempStringId(0),
        name: TempStringId(0),
        qualified_name: TempStringId(0),
        span: None,
    });
    pass.assembler.canonicalize_nodes().unwrap();

    assert_eq!(
        pass.resolve(NodeReference::Identity(identity)).unwrap(),
        key
    );

    let unknown = LexiconIdentity::from_digest([8; 32]);
    assert!(pass.resolve(NodeReference::Identity(unknown)).is_none());
    assert!(
        pass.resolve(NodeReference::Key(unknown.node_key()))
            .is_none()
    );
    assert_eq!(pass.resolve(NodeReference::Key(key)), Some(key));
}

#[test]
fn relation_capacity_is_planned_during_nodes_and_reserved_during_relations() {
    let mut pass = CompactPass::new();
    let first = RecordCounts {
        nodes: 3,
        edges: 5,
        unresolved: 7,
    };
    let second = RecordCounts {
        nodes: 2,
        edges: 11,
        unresolved: 13,
    };

    pass.reserve_object(first).unwrap();
    pass.reserve_object(second).unwrap();
    let (nodes, edges, unresolved) = pass.assembler.capacities();
    assert!(nodes >= 5);
    assert_eq!(edges, 0);
    assert_eq!(unresolved, 0);

    pass.finish_node_pass().unwrap();
    let (_, edges, unresolved) = pass.assembler.capacities();
    assert_eq!(edges, 0);
    assert_eq!(unresolved, 0);

    pass.reserve_relation_object(first).unwrap();
    let (_, edges, unresolved) = pass.assembler.capacities();
    assert!(edges >= 5);
    assert!(unresolved >= 7);

    pass.reserve_relation_object(second).unwrap();
    let (_, edges, unresolved) = pass.assembler.capacities();
    assert!(edges >= 16);
    assert!(unresolved >= 20);
}
