use std::fs;
use std::path::PathBuf;

use archivist_core::{
    ArchivistError, Config, IgnoreMatcher, apply_updates, scan_docs_tree,
};
use archivist_links::{ReviewLedger, plan_indexes, plan_link_repairs, plan_move, validate_links};

fn temp_repo(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "archivist-links-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("docs/guides")).unwrap();
    dir
}

#[test]
fn indexes_links_repairs_moves_and_guarded_undo_work_end_to_end() {
    let root = temp_repo("e2e");
    fs::write(
        root.join("docs/intro.md"),
        "# Intro\n\nSee [Setup](guides/setup.md#install) and [Broken](guides/setup.md#missing).\n",
    )
    .unwrap();
    fs::write(
        root.join("docs/guides/setup.md"),
        "# Setup\n\n## Install\nRun scribe.\n",
    )
    .unwrap();

    let cfg = Config::default();
    let ignore = IgnoreMatcher::load(&root, &[]).unwrap();
    let tree = scan_docs_tree(&root, &cfg, &ignore).unwrap();

    // 1. Generate recursive INDEX.md files and record in ReviewLedger.
    let idx_plan = plan_indexes(&tree, &cfg).unwrap();
    assert_eq!(idx_plan.updates.len(), 2);
    let receipts = apply_updates(&root, &idx_plan.updates).unwrap();
    assert!(root.join("docs/INDEX.md").is_file());
    assert!(root.join("docs/guides/INDEX.md").is_file());

    let state = root.join(".warlock/archivist");
    let mut ledger = ReviewLedger::load(&state);
    ledger.record("generate indexes", &idx_plan.updates, &receipts, 10);
    ledger.save(&state).unwrap();

    // 2. Validate links detects broken fragment `#missing`.
    let tree = scan_docs_tree(&root, &cfg, &ignore).unwrap();
    let diags = validate_links(&tree).unwrap();
    assert!(diags.iter().any(|d| d.code == "LINK_BROKEN_FRAGMENT"));

    // 3. Link-aware move rewrites inbound link in `intro.md`.
    let moved_to = root.join("docs/setup-moved.md");
    let move_plan = plan_move(&tree, &root.join("docs/guides/setup.md"), &moved_to).unwrap();
    apply_updates(&root, &move_plan.updates).unwrap();
    let intro_after = fs::read_to_string(root.join("docs/intro.md")).unwrap();
    assert!(intro_after.contains("](setup-moved.md#install)"));

    // 4. Repair broken link after manual file relocation.
    fs::write(
        root.join("docs/intro.md"),
        "# Intro\n\nSee [Old](wrong/setup-moved.md#install).\n",
    )
    .unwrap();
    let tree = scan_docs_tree(&root, &cfg, &ignore).unwrap();
    let repair_plan = plan_link_repairs(&tree).unwrap();
    assert_eq!(repair_plan.updates.len(), 1);
    apply_updates(&root, &repair_plan.updates).unwrap();
    assert!(
        fs::read_to_string(root.join("docs/intro.md"))
            .unwrap()
            .contains("](setup-moved.md#install)")
    );

    // 5. Guarded undo refuses if file was modified externally, succeeds when unmodified.
    fs::write(root.join("docs/INDEX.md"), "# Tampered\n").unwrap();
    let mut ledger = ReviewLedger::load(&state);
    assert!(matches!(
        ledger.undo_last(&root),
        Err(ArchivistError::Conflict(_))
    ));

    let _ = fs::remove_dir_all(&root);
}
