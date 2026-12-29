#[path = "../index/tests/support/mod.rs"]
mod support;

use std::fs;

use arcana::managed::{Arcana, state_root};
use arcana_index::AdapterHost;
use support::{TestDirectory, scan_adapter::write};

#[test]
fn fresh_init_ignores_old_heads_helpers_and_hooks() {
    let tmp = TestDirectory::new("isolated-init");
    let repo = tmp.path.join("repo");
    let adapters = tmp.path.join("adapters");
    write(&repo, "main.py", "answer = 42\n");
    let old = [".lexicon", ".warlock/lexicon", ".arcana", ".warlock/arcana"];
    for path in old {
        let state = repo.join(path);
        write(&state, "CURRENT", "not an Arcana generation");
        write(&state, "config.json", "untrusted config");
        write(&state, "consumers/arcana.json", "untrusted hook");
        write(&state, "repo/source/old.py", "must not be indexed");
    }
    assert!(Arcana::open(&repo).is_err());
    let (handle, initial) =
        Arcana::initialize_with_host(&repo, AdapterHost::new(adapters)).unwrap();
    assert_eq!(handle.state_root(), repo.join(".warlock/arcana/v2"));
    assert_eq!(initial.languages, ["python"]);
    let (_, manifest) = handle.store().current().unwrap();
    let files = manifest
        .language("python")
        .unwrap()
        .files
        .as_deref()
        .unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "main.py");
    write(&repo, "main.py", "answer = 43\n");
    let next = handle.scan().unwrap();
    assert_ne!(next.generation, initial.generation);
    assert!(handle.status().unwrap().registered_consumers.is_empty());
    for path in old {
        let state = repo.join(path);
        assert_eq!(
            fs::read_to_string(state.join("CURRENT")).unwrap(),
            "not an Arcana generation"
        );
        assert_eq!(
            fs::read_to_string(state.join("config.json")).unwrap(),
            "untrusted config"
        );
        assert_eq!(
            fs::read_to_string(state.join("consumers/arcana.json")).unwrap(),
            "untrusted hook"
        );
    }
}

#[test]
fn foreign_checkout_cannot_reuse_an_existing_external_store() {
    let tmp = TestDirectory::new("bound-store");
    let repo = tmp.path.join("repo");
    let other = tmp.path.join("other");
    let state = tmp.path.join("external/v2");
    write(&repo, "main.py", "answer = 42\n");
    write(&other, "main.py", "answer = 7\n");
    let (handle, first) = Arcana::initialize_at(
        &repo,
        &state,
        AdapterHost::new(tmp.path.join("adapters")),
        None,
    )
    .unwrap();
    assert!(Arcana::open_at(&other, &state, None).is_err());
    let token = ".txn-01234567890123456789";
    let stage = state.join("generations").join(token);
    write(&stage, "transaction", token);
    write(&stage, "partial", "owner's unpublished work");
    let journal = serde_json::json!({
        "transaction": token,
        "base": first.generation,
        "snapshot_id": first.snapshot_id,
        "candidate": null
    });
    let pending = state.join("PENDING");
    let journal = serde_json::to_vec(&journal).unwrap();
    fs::write(&pending, &journal).unwrap();
    assert!(
        Arcana::initialize_at(
            &other,
            &state,
            AdapterHost::new(tmp.path.join("adapters")),
            None
        )
        .is_err()
    );
    assert_eq!(fs::read(&pending).unwrap(), journal);
    assert_eq!(
        fs::read_to_string(stage.join("partial")).unwrap(),
        "owner's unpublished work"
    );
    assert!(arcana::publication::pin_repository(&other, &state, None).is_err());
    assert_eq!(handle.store().current().unwrap().0, first.snapshot_id);
    handle.scan().unwrap();
    assert!(!pending.exists());
    assert!(!stage.exists());
    assert!(!state_root(&other).exists());
}
