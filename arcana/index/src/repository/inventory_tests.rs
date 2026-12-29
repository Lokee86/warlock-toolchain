#[path = "../../../../lexicon/tests/support/mod.rs"]
mod support;

use std::fs;
use std::path::PathBuf;

use super::SourceState;

use support::TestDirectory;

#[test]
fn inventory_tracks_only_relevant_visible_files_and_removes_stale_entries() {
    let source = TestDirectory::new("mirror-source");
    fs::create_dir_all(source.path.join("src")).unwrap();
    fs::create_dir_all(source.path.join("node_modules")).unwrap();
    fs::create_dir_all(source.path.join("ignored")).unwrap();
    fs::write(source.path.join("src").join("main.py"), b"value = 1\n").unwrap();
    fs::write(
        source.path.join("src").join("app.ts"),
        b"export const x = 1;\n",
    )
    .unwrap();
    fs::write(source.path.join("README.md"), b"not semantic source\n").unwrap();
    fs::write(
        source.path.join("node_modules").join("lib.js"),
        b"ignored\n",
    )
    .unwrap();
    fs::write(source.path.join(".lexiconignore"), b"ignored/\n").unwrap();
    fs::write(
        source.path.join("ignored").join("skip.go"),
        b"package ignored\n",
    )
    .unwrap();
    let first = SourceState::scan(&source.path, None).unwrap();
    assert_eq!(
        first.state.entries.keys().collect::<Vec<_>>(),
        ["src/app.ts", "src/main.py"]
    );
    fs::write(source.path.join("src/main.py"), b"value = 2\n").unwrap();
    fs::remove_file(source.path.join("src/app.ts")).unwrap();
    let next = SourceState::scan(&source.path, Some(&first.state)).unwrap();
    assert_eq!(
        next.state.entries.keys().collect::<Vec<_>>(),
        ["src/main.py"]
    );
    assert_ne!(
        next.state.entries["src/main.py"].content_id,
        first.state.entries["src/main.py"].content_id
    );
}

#[test]
fn path_notifications_refresh_directory_scope_and_remove_missing_or_irrelevant_files() {
    let source = TestDirectory::new("mirror-paths-source");
    fs::create_dir_all(source.path.join("src").join("nested")).unwrap();
    fs::write(source.path.join("src").join("a.py"), b"a = 1\n").unwrap();
    fs::write(
        source.path.join("src").join("nested").join("b.go"),
        b"package b\n",
    )
    .unwrap();

    let first = SourceState::scan(&source.path, None).unwrap();
    fs::write(source.path.join("src/a.py"), b"a = 2\n").unwrap();
    fs::remove_file(source.path.join("src/nested/b.go")).unwrap();
    fs::write(source.path.join("src/notes.md"), b"irrelevant\n").unwrap();
    let next =
        SourceState::scan_paths(&source.path, Some(&first.state), &[PathBuf::from("src")]).unwrap();
    assert_eq!(next.state.entries.keys().collect::<Vec<_>>(), ["src/a.py"]);
    assert_ne!(
        next.state.entries["src/a.py"].content_id,
        first.state.entries["src/a.py"].content_id
    );
    fs::remove_file(source.path.join("src/a.py")).unwrap();
    let last = SourceState::scan_paths(
        &source.path,
        Some(&next.state),
        &[PathBuf::from("src/a.py")],
    )
    .unwrap();
    assert!(last.state.entries.is_empty());
}
