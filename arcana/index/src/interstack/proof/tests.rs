use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{AdapterHost, IndexBuilder, Store};

use super::*;

fn temp_repo(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("lexicon-interstack-proof-{label}-{nonce}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn scan(repository: &Path, adapters: &Path, previous: Option<&Store>) -> Store {
    let empty = Store::new(repository.parent().unwrap().join("index"));
    let store = previous.unwrap_or(&empty);
    let prepared = IndexBuilder {
        repository,
        host: &AdapterHost::new(adapters),
        store,
        enabled_languages: &["python".to_owned()],
    }
    .prepare(None, None, &|| false)
    .unwrap()
    .unwrap();
    prepared.confirm_inputs(repository, store.root()).unwrap();
    store.selected(&prepared.snapshot_id).unwrap()
}

#[test]
fn interstack_proof_reuses_on_comment_edit_and_refreshes_on_contract_edit() {
    let root = temp_repo("noop-and-contract");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n",
    )
    .unwrap();

    let store = scan(&repo, &adapters, None);
    let (initial_id, init_manifest) = store.current().unwrap();
    let init_interstack_id = init_manifest
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();
    assert!(!initial_id.is_empty());

    // Comment-only edit in a non-interstack file must prove no-op and reuse
    // the exact same immutable interstack object ID.
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n# trailing comment\n",
    )
    .unwrap();
    let store = scan(&repo, &adapters, Some(&store));
    let (_, after_comment) = store.current().unwrap();
    assert_eq!(
        after_comment
            .language("interstack")
            .unwrap()
            .shared_object_id,
        init_interstack_id
    );

    // Adding a real interstack contract (env config read) must fail closed
    // and publish a new interstack object containing the config contract.
    fs::write(
        repo.join("helper.py"),
        "import os\ndef compute(x):\n    mode = os.getenv('APP_MODE')\n    return x + 1\n",
    )
    .unwrap();
    let store = scan(&repo, &adapters, Some(&store));
    let (_, after_contract) = store.current().unwrap();
    let new_interstack_id = after_contract
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();
    assert_ne!(new_interstack_id, init_interstack_id);
    let obj = store.load_object(&new_interstack_id).unwrap();
    assert!(
        obj.records.iter().any(|record| matches!(
            record,
            crate::FactRecord::Edge(edge) if edge.relation == "reads-config"
        )),
        "expected reads-config edge after contract edit"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn interstack_proof_reuses_when_unchanged_signaling_dependent_is_reemitted() {
    let root = temp_repo("signaling-dependent");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n",
    )
    .unwrap();
    fs::write(
        repo.join("service.py"),
        "import os\nfrom helper import compute\n\ndef run(x):\n    mode = os.getenv('APP_MODE')\n    return compute(x)\n",
    )
    .unwrap();

    let store = scan(&repo, &adapters, None);
    let (_, init_manifest) = store.current().unwrap();
    let init_interstack_id = init_manifest
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();

    // Simulate `service.py` (which has interstack signals) having a new object_id
    // after reverse-dependent re-emission while its source content_id and nodes
    // are identical, alongside a comment edit in `helper.py`.
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n# harmless comment\n",
    )
    .unwrap();
    let store = scan(&repo, &adapters, Some(&store));
    let (_, after_edit) = store.current().unwrap();
    assert_eq!(
        after_edit.language("interstack").unwrap().shared_object_id,
        init_interstack_id
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn refresh_distinguishes_reuse_metadata_changes_and_oversized_deltas() {
    let root = temp_repo("refresh-scope");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    // One real signal gives the proof an immutable interstack object to bind to.
    fs::write(
        repo.join("config.py"),
        "import os\nmode = os.getenv('APP_MODE')\n",
    )
    .unwrap();
    for i in 0..16 {
        fs::write(repo.join(format!("unit{i}.py")), "def run(): pass\n").unwrap();
    }
    let store = &scan(&repo, &adapters, None);
    let (_, manifest) = store.current().unwrap();
    let previous = manifest.language("interstack").unwrap();
    let ordinary = std::slice::from_ref(manifest.language("python").unwrap());
    let refresh = || {
        try_incremental_refresh(
            store,
            &repo,
            previous,
            ordinary,
            &previous.adapter_fingerprint,
        )
        .unwrap()
    };
    let Some(IncrementalOutcome::Reuse {
        proof,
        checked_files: 0,
    }) = refresh()
    else {
        panic!("unchanged files should not require object reads");
    };

    // A missing object in the current manifest is an error, not a cache miss.
    let mut broken = ordinary[0].clone();
    broken.files.as_mut().unwrap()[0].object_id = crate::content_id(b"missing object");
    assert!(
        try_incremental_refresh(
            store,
            &repo,
            previous,
            &[broken],
            &previous.adapter_fingerprint,
        )
        .is_err()
    );

    // Simulate re-emission with different object IDs but identical sources and nodes.
    let object_id = &previous.shared_object_id;
    let mut stale = proof.clone();
    for file in stale.files.values_mut().take(16) {
        file.object_id = crate::content_id(b"prior object");
    }
    stale.clone().save(store, object_id);
    let Some(IncrementalOutcome::Reuse {
        proof: updated,
        checked_files: 16,
    }) = refresh()
    else {
        panic!("the small-repository limit should permit exactly 16 checks");
    };
    assert_eq!(updated, proof);

    for file in stale.files.values_mut() {
        file.object_id = crate::content_id(b"prior object");
    }
    stale.save(store, object_id);
    assert!(refresh().is_none(), "17 changes require full resolution");
    let _ = fs::remove_dir_all(root);
}
