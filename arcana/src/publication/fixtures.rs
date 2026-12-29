use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

pub(super) fn node(id: &str, kind: &str, path: &str, name: &str) -> Value {
    json!({
        "record": "node",
        "id": id,
        "kind": kind,
        "path": path,
        "name": name,
        "qualified_name": name
    })
}

pub(super) fn edge(source: &str, target: &str) -> Value {
    json!({
        "record": "edge",
        "relation": "calls",
        "source": source,
        "target": target
    })
}

pub(super) fn write_object(
    root: &Path,
    owner: Option<&str>,
    content_id: Option<&str>,
    records: Vec<Value>,
) -> String {
    let bytes = serde_json::to_vec(&json!({
        "version": 1,
        "language": "go",
        "owner": owner.unwrap_or_default(),
        "source_content_id": content_id.unwrap_or_default(),
        "adapter_version": "1",
        "schema_version": 1,
        "analysis_config_id": sha_id("config"),
        "records": records
    }))
    .unwrap();
    let id = domain_id("lexicon:fact-object:v1\0", &bytes);
    let digest = id.strip_prefix("sha256:").unwrap();
    let directory = root.join("objects").join(&digest[..2]);
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(&digest[2..]), bytes).unwrap();
    id
}

pub(super) fn write_snapshot(
    root: &Path,
    state: &str,
    shared: &str,
    content_id: &str,
    object_id: &str,
) -> String {
    write_multi_file_snapshot(root, state, shared, &[("src/a.go", content_id, object_id)])
}

fn domain_id(domain: &str, bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(domain.as_bytes());
    hasher.update(bytes);
    format!("sha256:{:x}", hasher.finalize())
}

pub(super) fn sha_id(value: &str) -> String {
    format!("sha256:{:x}", Sha256::digest(value.as_bytes()))
}

pub(super) fn write_multi_file_snapshot(
    root: &Path,
    state: &str,
    shared: &str,
    files: &[(&str, &str, &str)],
) -> String {
    let entries: Vec<Value> = files
        .iter()
        .map(|(path, content_id, object_id)| {
            json!({
                "path": path,
                "language": "go",
                "content_id": content_id,
                "object_id": object_id
            })
        })
        .collect();
    let bytes = serde_json::to_vec(&json!({
        "version": 1,
        "state_commit": state,
        "languages": [{
            "language": "go",
            "adapter_version": "1",
            "schema_version": 1,
            "repository": "repo",
            "analysis_config_id": sha_id("config"),
            "shared_object_id": shared,
            "files": entries
        }]
    }))
    .unwrap();
    let id = domain_id("lexicon:snapshot:v1\0", &bytes);
    let digest = id.strip_prefix("sha256:").unwrap();
    fs::create_dir_all(root.join("snapshots")).unwrap();
    fs::write(root.join("snapshots").join(format!("{digest}.json")), bytes).unwrap();
    id
}
