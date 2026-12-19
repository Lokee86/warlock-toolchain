use crate::repository::{
    NodeKind, RelationKind, UnresolvedReason, edge_kind_to_relation, relation_to_edge_kind,
};
use crate::synthetic::EdgeKind;

use super::UNKNOWN_REASON_CODE;

pub fn node_kind_code(kind: &NodeKind) -> u16 {
    match kind {
        NodeKind::Repository => 1,
        NodeKind::Directory => 2,
        NodeKind::File => 3,
        NodeKind::Module => 4,
        NodeKind::Namespace => 5,
        NodeKind::Symbol => 6,
        NodeKind::Type => 7,
        NodeKind::Interface => 8,
        NodeKind::Trait => 9,
        NodeKind::Function => 10,
        NodeKind::Method => 11,
        NodeKind::Constructor => 12,
        NodeKind::Field => 13,
        NodeKind::Variable => 14,
        NodeKind::Constant => 15,
        NodeKind::Signal => 16,
        NodeKind::Parameter => 17,
        NodeKind::Import => 18,
        NodeKind::Export => 19,
        NodeKind::Test => 20,
        NodeKind::HttpEndpoint => 21,
        NodeKind::MessageChannel => 22,
        NodeKind::ConfigKey => 23,
        NodeKind::Process => 24,
        NodeKind::CliCommand => 25,
        NodeKind::Protocol => 26,
        NodeKind::StatePath => 27,
    }
}

pub fn node_kind_from_code(code: u16) -> Option<NodeKind> {
    Some(match code {
        1 => NodeKind::Repository,
        2 => NodeKind::Directory,
        3 => NodeKind::File,
        4 => NodeKind::Module,
        5 => NodeKind::Namespace,
        6 => NodeKind::Symbol,
        7 => NodeKind::Type,
        8 => NodeKind::Interface,
        9 => NodeKind::Trait,
        10 => NodeKind::Function,
        11 => NodeKind::Method,
        12 => NodeKind::Constructor,
        13 => NodeKind::Field,
        14 => NodeKind::Variable,
        15 => NodeKind::Constant,
        16 => NodeKind::Signal,
        17 => NodeKind::Parameter,
        18 => NodeKind::Import,
        19 => NodeKind::Export,
        20 => NodeKind::Test,
        21 => NodeKind::HttpEndpoint,
        22 => NodeKind::MessageChannel,
        23 => NodeKind::ConfigKey,
        24 => NodeKind::Process,
        25 => NodeKind::CliCommand,
        26 => NodeKind::Protocol,
        27 => NodeKind::StatePath,
        _ => return None,
    })
}

pub fn relation_code(relation: &RelationKind) -> u16 {
    relation_to_edge_kind(relation).0
}

pub fn relation_from_code(code: u16) -> Option<RelationKind> {
    edge_kind_to_relation(EdgeKind(code))
}

// Existing readers understand codes 1..=15 and the string sentinel. Recognizing
// another Lexicon label must not silently extend the packed store format.
const PACKED_REASONS: &[(UnresolvedReason, &str)] = UnresolvedReason::KNOWN.split_at(15).0;

pub fn unresolved_reason_code(reason: &UnresolvedReason) -> u16 {
    PACKED_REASONS
        .iter()
        .position(|(known, _)| known == reason)
        .map_or(UNKNOWN_REASON_CODE, |index| index as u16 + 1)
}

pub fn unresolved_reason_from_code(code: u16) -> Option<UnresolvedReason> {
    PACKED_REASONS
        .get(usize::from(code.checked_sub(1)?))
        .map(|(reason, _)| reason.clone())
}
