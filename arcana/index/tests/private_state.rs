mod support;

use std::fs;
use std::path::Path;

use arcana_index::{
    AdapterHost, IndexBuilder, PreparedScan, Store,
    repository::{SOURCE_STATE_FILE, source_digest},
};
use support::TestDirectory;

fn prepare(repository: &Path, store: &Store) -> PreparedScan {
    IndexBuilder {
        repository,
        host: &AdapterHost::new(store.root().join("adapters")),
        store,
        enabled_languages: &["python".into()],
    }
    .prepare(None, None, &|| false)
    .unwrap()
    .unwrap()
}

#[test]
fn source_state_is_reopenable_without_git_or_a_private_checkout() {
    let root = TestDirectory::new("source-inventory");
    let repo = root.path.join("repo");
    let index = root.path.join("index");
    let store = Store::new(&index);
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::write(repo.join(".git/index"), b"user staging data").unwrap();
    fs::write(repo.join("main.py"), b"value = 1\n").unwrap();
    let first = prepare(&repo, &store);
    assert!(first.changed.is_empty());
    first.confirm_inputs(&repo, &index).unwrap();
    let state = index.join(SOURCE_STATE_FILE);
    let digest = source_digest(&state).unwrap();
    let reopened = Store::new(&index).selected(&first.snapshot_id).unwrap();
    assert_eq!(reopened.current().unwrap().1.state_commit, digest);

    fs::write(repo.join("main.py"), b"value = 2\n").unwrap();
    let next = prepare(&repo, &reopened);
    assert_eq!(next.changed.len(), 1);
    assert_eq!(next.changed[0].status, "M");
    assert_eq!(next.changed[0].new, "main.py");
    next.confirm_inputs(&repo, &index).unwrap();
    assert_ne!(source_digest(&state).unwrap(), digest);
    assert_eq!(
        fs::read(repo.join(".git/index")).unwrap(),
        b"user staging data"
    );
    for path in [".git", "source", "CURRENT", "PENDING"] {
        assert!(!index.join(path).exists());
    }
}

#[test]
fn source_race_leaves_previous_inventory_and_selection_unchanged() {
    let root = TestDirectory::new("source-race");
    let repo = root.path.join("repo");
    let store = Store::new(root.path.join("index"));
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join("old.py"), "value = 1\n").unwrap();
    let first = prepare(&repo, &store);
    first.confirm_inputs(&repo, store.root()).unwrap();
    let previous = store.selected(&first.snapshot_id).unwrap();
    let state = store.root().join(SOURCE_STATE_FILE);
    let before = fs::read(&state).unwrap();
    fs::rename(repo.join("old.py"), repo.join("new.py")).unwrap();
    let next = prepare(&repo, &previous);
    assert_eq!(next.changed.len(), 1);
    assert!(next.changed[0].status.starts_with('R'));
    assert_eq!(next.changed[0].old, "old.py");
    assert_eq!(next.changed[0].new, "new.py");
    fs::write(repo.join("new.py"), "value = 999\n").unwrap();
    assert!(next.confirm_inputs(&repo, store.root()).is_err());
    assert_eq!(fs::read(state).unwrap(), before);
    assert_eq!(previous.current().unwrap().0, first.snapshot_id);
}
