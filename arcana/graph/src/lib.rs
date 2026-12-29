//! Build and query graph artifacts. The caller selects and pins their lifetime.

pub mod benchmark;
pub mod projection;
pub mod protocol;
pub mod repository;
pub mod repository_store;
pub mod snapshot;
pub mod storage;
pub mod synthetic;
pub mod traversal;
pub mod vector;

pub use synthetic::{Edge, EdgeKind, GraphDataset, NodeId};

#[cfg(test)]
mod traversal_tests;
