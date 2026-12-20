use std::fs;
use std::path::PathBuf;

use archivist_core::{ArchivistError, Config, IgnoreMatcher, apply_updates, scan_docs_tree};
use archivist_links::{ReviewLedger, plan_indexes, plan_link_repairs, plan_move, validate_links};

fn temp_repo(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("archivist-links-{label}-{}", std::process::id()));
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
    let mut ledger = ReviewLedger::load(&state).unwrap();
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
    let mut ledger = ReviewLedger::load(&state).unwrap();
    assert!(matches!(
        ledger.undo_last(&root),
        Err(ArchivistError::Conflict(_))
    ));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn preserves_index_prose_and_descriptions_rewrites_ref_html_links_and_queues_ambiguity() {
    let root = temp_repo("parity");
    fs::create_dir_all(root.join("docs/a")).unwrap();
    fs::create_dir_all(root.join("docs/b")).unwrap();
    fs::write(root.join("docs/a/dup.md"), "# Dup A\n").unwrap();
    fs::write(root.join("docs/b/dup.md"), "# Dup B\n").unwrap();
    fs::write(
        root.join("docs/intro.md"),
        "# Intro\n\nSee [Guide][g] and <a href=\"guides/setup.md\">HTML</a> and [Ambig](missing/dup.md).\n\n[g]: guides/setup.md\n",
    )
    .unwrap();
    fs::write(root.join("docs/guides/setup.md"), "# Setup Guide\n").unwrap();
    // Pre-existing INDEX.md with custom prose outside markers + custom description.
    fs::write(
        root.join("docs/INDEX.md"),
        "# Custom Docs Header\n\nHand-written intro paragraph.\n\n## Files\n\n<!-- demon-docs:files:start -->\n- [Intro](intro.md) - Keeps this custom summary\n<!-- demon-docs:files:end -->\n\nHand-written footer.\n",
    )
    .unwrap();

    let cfg = Config::default();
    let ignore = IgnoreMatcher::load(&root, &[]).unwrap();
    let tree = scan_docs_tree(&root, &cfg, &ignore).unwrap();

    // Marker-preserving index update keeps prose and entry description.
    let idx_plan = plan_indexes(&tree, &cfg).unwrap();
    apply_updates(&root, &idx_plan.updates).unwrap();
    let index_after = fs::read_to_string(root.join("docs/INDEX.md")).unwrap();
    assert!(index_after.contains("Hand-written intro paragraph."));
    assert!(index_after.contains("Hand-written footer."));
    assert!(index_after.contains("- [Intro](intro.md) - Keeps this custom summary"));

    // Link-aware move rewrites both reference-style `[g]:` and HTML `<a href>` links.
    let move_plan = plan_move(
        &tree,
        &root.join("docs/guides/setup.md"),
        &root.join("docs/moved-setup.md"),
    )
    .unwrap();
    apply_updates(&root, &move_plan.updates).unwrap();
    let intro_after = fs::read_to_string(root.join("docs/intro.md")).unwrap();
    assert!(intro_after.contains("[g]: moved-setup.md"));
    assert!(intro_after.contains("href=\"moved-setup.md\""));

    // Ambiguous broken link (`missing/dup.md` matches 2 files) is queued for review.
    let tree = scan_docs_tree(&root, &cfg, &ignore).unwrap();
    let queue = archivist_links::ReviewQueue::collect_ambiguous_links(&tree).unwrap();
    assert_eq!(queue.items.len(), 1);
    assert_eq!(queue.items[0].candidates.len(), 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn move_checks_both_paths_and_only_rewrites_parsed_destinations() {
    let root = temp_repo("safe-move");
    let from = root.join("docs/source.md");
    let to = root.join("docs/guides/new.md");
    let outside = root.join("outside.md");
    fs::write(&outside, "private").unwrap();
    fs::write(&from, "[self](source.md#heading)").unwrap();
    let doc = root.join("docs/notes.md");
    let example = "\x60[code](source.md)\x60\n\x60\x60\x60\n[code](source.md)\n\x60\x60\x60\n";
    fs::write(
        &doc,
        format!("É [x](source.md \"title\") [y](source.md) {example}"),
    )
    .unwrap();
    let cfg = Config::default();
    let tree = scan_docs_tree(&root, &cfg, &IgnoreMatcher::load(&root, &[]).unwrap()).unwrap();
    assert!(plan_move(&tree, &outside, &to).is_err());
    assert!(plan_move(&tree, &from, &root.join("elsewhere.md")).is_err());
    assert!(plan_move(&tree, &from, &doc).is_err());
    let plan = plan_move(&tree, &from, &to).unwrap();
    apply_updates(&root, &plan.updates).unwrap();
    assert_eq!(fs::read_to_string(to).unwrap(), "[self](new.md#heading)");
    assert_eq!(
        fs::read_to_string(doc).unwrap(),
        format!("É [x](guides/new.md \"title\") [y](guides/new.md) {example}")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn index_and_undo_respect_ownership() {
    let root = temp_repo("ownership");
    let index = root.join("docs/INDEX.md");
    fs::write(&index, "# Custom\nKeep this page.\n").unwrap();
    let cfg = Config::default();
    let tree = scan_docs_tree(&root, &cfg, &IgnoreMatcher::load(&root, &[]).unwrap()).unwrap();
    let plan = plan_indexes(&tree, &cfg).unwrap();
    assert!(!plan.updates.iter().any(|u| u.path == index));
    let receipts = apply_updates(&root, &plan.updates).unwrap();
    let mut ledger = ReviewLedger::default();
    ledger.record("add index", &plan.updates, &receipts, 10);
    assert!(ledger.undo_last(&root.join("docs/other")).is_err());
    assert!(root.join("docs/guides/INDEX.md").is_file());
    assert!(ledger.undo_last(&root).unwrap().is_some());
    assert!(!root.join("docs/guides/INDEX.md").exists());
    fs::remove_dir_all(root).unwrap();
}
