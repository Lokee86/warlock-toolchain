use std::fs;
use std::path::Path;

use serde_json::json;
use sha2::{Digest, Sha256};

use super::{ProjectionError, SnapshotMetadata, input};
use crate::repository::{
    IncrementalError, NodeFact, NodeKey, NodeKind, RepositoryFacts,
    compile_compact_repository_graph, compile_repository_graph,
    verify_compact_delta_node_set_from_store,
};
use crate::repository_store::{
    RepositoryStore, RepositoryStoreFile, write_repository_store, write_repository_store_compact,
};
use arcana_index::StorageError;
use arcana_index::reader::Pass;

mod delta;
mod mixed;
mod wire;

fn write_object(root: &Path, bytes: &[u8]) -> String {
    let id = domain_id("lexicon:fact-object:v1\0", bytes);
    let hex = id.strip_prefix("sha256:").unwrap();
    let directory = root.join("objects").join(&hex[..2]);
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(&hex[2..]), bytes).unwrap();
    id
}

fn write_snapshot(root: &Path, value: &serde_json::Value) -> String {
    let bytes = serde_json::to_vec(value).unwrap();
    let id = domain_id("lexicon:snapshot:v1\0", &bytes);
    let hex = id.strip_prefix("sha256:").unwrap();
    fs::write(root.join("snapshots").join(format!("{hex}.json")), bytes).unwrap();
    id
}

fn domain_id(domain: &str, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(domain.as_bytes());
    hasher.update(bytes);
    format!("sha256:{:x}", hasher.finalize())
}

fn sha_id(value: &str) -> String {
    format!("sha256:{:x}", Sha256::digest(value.as_bytes()))
}

fn write_json_object(
    root: &Path,
    language: &str,
    owner: Option<&str>,
    content_id: Option<&str>,
    config: &str,
    records: serde_json::Value,
) -> String {
    let bytes = serde_json::to_vec(&json!({
        "version": 1,
        "language": language,
        "owner": owner.unwrap_or_default(),
        "source_content_id": content_id.unwrap_or_default(),
        "adapter_version": "1",
        "schema_version": 1,
        "analysis_config_id": config,
        "records": records,
    }))
    .unwrap();
    write_object(root, &bytes)
}

fn node_record(id: &str, path: &str, name: &str) -> serde_json::Value {
    json!({
        "record": "node",
        "id": id,
        "kind": "function",
        "path": path,
        "name": name,
        "qualified_name": name,
        "owner": null,
        "content_id": null
    })
}

fn edge_record(source: &str, target: &str) -> serde_json::Value {
    json!({
        "record": "edge",
        "relation": "calls",
        "source": source,
        "target": target,
        "owner": null
    })
}

fn one_file_manifest(state: &str, config: &str, content: &str, object: &str) -> serde_json::Value {
    json!({
        "version": 1,
        "state_commit": state,
        "languages": [{
            "language": "go",
            "adapter_version": "1",
            "adapter_fingerprint": "",
            "schema_version": 1,
            "repository": "repo",
            "analysis_config_id": config,
            "shared_object_id": "",
            "files": [{
                "path": "src/a.go",
                "language": "go",
                "content_id": content,
                "object_id": object
            }]
        }]
    })
}

fn two_file_manifest(
    state: &str,
    config: &str,
    source_content: &str,
    source_object: &str,
    target_content: &str,
    target_object: &str,
) -> serde_json::Value {
    json!({
        "version": 1,
        "state_commit": state,
        "languages": [{
            "language": "go",
            "adapter_version": "1",
            "adapter_fingerprint": "",
            "schema_version": 1,
            "repository": "repo",
            "analysis_config_id": config,
            "shared_object_id": "",
            "files": [
                {
                    "path": "src/a.go",
                    "language": "go",
                    "content_id": source_content,
                    "object_id": source_object
                },
                {
                    "path": "src/b.go",
                    "language": "go",
                    "content_id": target_content,
                    "object_id": target_object
                }
            ]
        }]
    })
}

fn remove_object(root: &Path, id: &str) {
    let hex = id.strip_prefix("sha256:").unwrap();
    fs::remove_file(root.join("objects").join(&hex[..2]).join(&hex[2..])).unwrap();
}
