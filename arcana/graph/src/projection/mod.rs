//! Two-pass conversion of source records into a full store or an owned-file delta.
use std::fmt;

use crate::repository_store::{RepositoryStoreReadError, RepositoryStoreWriteError};

mod identity;
mod stream_compact;
mod stream_compact_convert;
mod stream_compact_node;
mod views;

#[cfg(test)]
mod stream_compact_node_tests;

pub use identity::SourceIdentity;
pub use stream_compact::CompactPass;
pub use views::{EdgeRef, NodeRef, NodeReference, RecordCounts, SpanRef, UnresolvedRef};

#[derive(Debug)]
pub enum ProjectionError {
    RepositoryStore(RepositoryStoreWriteError),
    RepositoryStoreRead(RepositoryStoreReadError),
    InvalidId(String),
    InvalidPath { field: &'static str, path: String },
    Malformed(&'static str),
    UnknownRelationshipNode,
    ConflictingNode(String),
}

impl fmt::Display for ProjectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RepositoryStore(e) => e.fmt(f),
            Self::RepositoryStoreRead(e) => e.fmt(f),
            Self::InvalidId(id) => write!(f, "invalid source ID {id:?}"),
            Self::InvalidPath { field, path } => write!(f, "invalid {field} path {path:?}"),
            Self::UnknownRelationshipNode => f.write_str("unknown relationship node"),
            Self::Malformed(reason) => write!(f, "malformed graph input: {reason}"),
            Self::ConflictingNode(id) => write!(f, "conflicting definition for {id}"),
        }
    }
}

impl std::error::Error for ProjectionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::RepositoryStore(e) => Some(e),
            Self::RepositoryStoreRead(e) => Some(e),
            _ => None,
        }
    }
}

impl From<RepositoryStoreWriteError> for ProjectionError {
    fn from(value: RepositoryStoreWriteError) -> Self {
        Self::RepositoryStore(value)
    }
}

impl From<RepositoryStoreReadError> for ProjectionError {
    fn from(value: RepositoryStoreReadError) -> Self {
        Self::RepositoryStoreRead(value)
    }
}
