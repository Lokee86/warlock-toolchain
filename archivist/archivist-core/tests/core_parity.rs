use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use archivist_core::{
    ArchivistError, Config, FileUpdate, IgnoreMatcher, apply_updates, create_state_dir_all,
    parse_markdown, scan_docs_tree, state_root, verify_no_symlink_components,
};

struct TempRepo(PathBuf);

impl TempRepo {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "archivist-core-{label}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn parses_demon_docs_toml_and_prefers_archivist_toml() {
    let repo = TempRepo::new("config");
    fs::write(
        repo.path().join("demon-docs.toml"),
        r#"
docs_root = "docs"
index_file = "INDEX.md"

[parent_link]
folder_indexes = true
indexed_files = true

[files]
include_patterns = ["**/*.md", "**/*.sh"]

[frontmatter]
enabled = true
default_format = "yaml"
default_author = "brian"
unknown_fields = "remove"

[frontmatter.fields.document_id]
type = "uuid"
required = true
immutable = true
generated = true

[[frontmatter.rules]]
when_field = "policy_exempt"
equals = true
require = "policy_exempt_reason"
"#,
    )
    .unwrap();

    let (cfg, path) = Config::load(repo.path()).unwrap();
    assert_eq!(path.unwrap().file_name().unwrap(), "demon-docs.toml");
    assert_eq!(cfg.docs_root, "docs");
    assert!(cfg.frontmatter.enabled);
    assert_eq!(cfg.frontmatter.default_author, "brian");
    assert_eq!(cfg.frontmatter.fields["document_id"].field_type, "uuid");
    assert_eq!(cfg.frontmatter.rules.len(), 1);
    assert_eq!(cfg.frontmatter.rules[0].require, "policy_exempt_reason");

    // `archivist.toml` takes precedence over `demon-docs.toml`.
    fs::write(
        repo.path().join("archivist.toml"),
        "docs_root = \"documentation\"\n",
    )
    .unwrap();
    let (cfg2, path2) = Config::load(repo.path()).unwrap();
    assert_eq!(path2.unwrap().file_name().unwrap(), "archivist.toml");
    assert_eq!(cfg2.docs_root, "documentation");
}

#[test]
fn markdown_parser_extracts_headings_unique_slugs_links_and_section_chunks() {
    let doc = parse_markdown(
        r#"---
title: Architecture Guide
---
# Overview

See [Install](installation.md#quick-start) and ![Diagram](diagram.png).

```bash
# Not a heading
[not](a-link.md)
```

## Setup

First setup section.

### Setup

Duplicate slug gets `-1`.
"#,
        "fallback",
    );

    assert_eq!(doc.title, "Architecture Guide");
    assert_eq!(doc.headings.len(), 3);
    assert_eq!(doc.headings[0].slug, "overview");
    assert_eq!(doc.headings[1].slug, "setup");
    assert_eq!(doc.headings[2].slug, "setup-1");

    assert_eq!(doc.links.len(), 2);
    assert_eq!(doc.links[0].target, "installation.md");
    assert_eq!(doc.links[0].fragment.as_deref(), Some("quick-start"));
    assert!(!doc.links[0].is_image);
    assert!(doc.links[1].is_image);

    assert_eq!(doc.chunks.len(), 3);
    assert_eq!(doc.chunks[0].heading_path, "Overview");
    assert_eq!(doc.chunks[1].heading_path, "Overview > Setup");
    assert_eq!(doc.chunks[2].heading_path, "Overview > Setup > Setup");
    assert!(doc.chunks[1].body.contains("First setup section."));
}

#[test]
fn docignore_and_tree_scanner_order_folders_and_classify_stubs() {
    let repo = TempRepo::new("scan");
    fs::create_dir_all(repo.path().join("docs/guides")).unwrap();
    fs::create_dir_all(repo.path().join("docs/stubs")).unwrap();
    fs::create_dir_all(repo.path().join("docs/ignored")).unwrap();

    fs::write(repo.path().join(".docignore"), "docs/ignored/\n").unwrap();
    fs::write(repo.path().join("docs/INDEX.md"), "# Index\n").unwrap();
    fs::write(repo.path().join("docs/intro.md"), "# Intro\n").unwrap();
    fs::write(repo.path().join("docs/guides/b.md"), "# B\n").unwrap();
    fs::write(repo.path().join("docs/guides/a.md"), "# A\n").unwrap();
    fs::write(repo.path().join("docs/stubs/todo.md"), "# Todo\n").unwrap();
    fs::write(repo.path().join("docs/ignored/skip.md"), "# Skip\n").unwrap();

    let config = Config::default();
    let ignore = IgnoreMatcher::load(repo.path(), &config.files.exclude_patterns).unwrap();
    assert!(ignore.is_ignored("docs/ignored", true));
    assert!(ignore.is_ignored(".warlock/archivist/cache.json", false));
    assert!(!ignore.is_ignored("docs/guides/a.md", false));

    let tree = scan_docs_tree(repo.path(), &config, &ignore).unwrap();
    assert!(!tree.folders.contains_key(&repo.path().join("docs/ignored")));

    let guides = &tree.folders[&repo.path().join("docs/guides")];
    assert_eq!(
        guides.direct_files,
        vec![
            repo.path().join("docs/guides/a.md"),
            repo.path().join("docs/guides/b.md"),
        ]
    );
    let stubs = &tree.folders[&repo.path().join("docs/stubs")];
    assert!(stubs.is_stubs);
    assert_eq!(
        stubs.stub_files,
        vec![repo.path().join("docs/stubs/todo.md")]
    );
}

#[test]
fn state_root_defaults_to_warlock_falls_back_to_legacy_and_rejects_escapes() {
    let repo = TempRepo::new("state");
    assert_eq!(
        state_root(repo.path()),
        repo.path().join(".warlock").join("archivist")
    );

    // Creating .warlock/archivist succeeds and auto-ignores `/.warlock/` in .gitignore.
    let state = state_root(repo.path());
    create_state_dir_all(&state).unwrap();
    assert!(state.is_dir());
    archivist_core::ensure_state_dir_ignored(repo.path(), &state).unwrap();
    assert!(
        fs::read_to_string(repo.path().join(".gitignore"))
            .unwrap()
            .contains("/.warlock/")
    );

    // Parent-dir escape is refused.
    assert!(verify_no_symlink_components(repo.path(), Path::new("../outside.md")).is_err());

    // Standalone `.archivist` fallback when `.warlock/archivist` does not exist,
    // and auto-ignores `/.archivist/` in .gitignore.
    let standalone_repo = TempRepo::new("standalone-state");
    fs::create_dir_all(standalone_repo.path().join(".archivist")).unwrap();
    let standalone_state = state_root(standalone_repo.path());
    assert_eq!(standalone_state, standalone_repo.path().join(".archivist"));
    archivist_core::ensure_state_dir_ignored(standalone_repo.path(), &standalone_state).unwrap();
    assert!(
        fs::read_to_string(standalone_repo.path().join(".gitignore"))
            .unwrap()
            .contains("/.archivist/")
    );

    // Common metadata/agent folders are ignored by default.
    let matcher = IgnoreMatcher::load(repo.path(), &[]).unwrap();
    for dir in [
        ".git",
        ".warlock",
        ".archivist",
        ".obsidian",
        ".claude",
        ".cursor",
        ".codex",
        ".vscode",
    ] {
        assert!(
            matcher.is_ignored(dir, true),
            "expected {dir} to be ignored"
        );
    }
}

#[test]
fn filetxn_commits_atomically_and_aborts_entire_batch_on_conflict() {
    let repo = TempRepo::new("txn");
    let a = repo.path().join("docs/a.md");
    let b = repo.path().join("docs/b.md");
    fs::create_dir_all(repo.path().join("docs")).unwrap();
    fs::write(&a, "old-a\n").unwrap();
    fs::write(&b, "old-b\n").unwrap();

    // Batch where `b` drifted on disk: neither `a` nor `b` may be modified.
    let err = apply_updates(
        repo.path(),
        &[
            FileUpdate {
                path: a.clone(),
                old_text: Some("old-a\n".to_owned()),
                new_text: "new-a\n".to_owned(),
            },
            FileUpdate {
                path: b.clone(),
                old_text: Some("stale-b\n".to_owned()),
                new_text: "new-b\n".to_owned(),
            },
        ],
    )
    .unwrap_err();
    assert!(matches!(err, ArchivistError::Conflict(_)));
    assert_eq!(fs::read_to_string(&a).unwrap(), "old-a\n");
    assert_eq!(fs::read_to_string(&b).unwrap(), "old-b\n");

    // Valid batch commits both and returns receipts.
    let receipts = apply_updates(
        repo.path(),
        &[
            FileUpdate {
                path: a.clone(),
                old_text: Some("old-a\n".to_owned()),
                new_text: "new-a\n".to_owned(),
            },
            FileUpdate {
                path: b.clone(),
                old_text: Some("old-b\n".to_owned()),
                new_text: "new-b\n".to_owned(),
            },
        ],
    )
    .unwrap();
    assert_eq!(receipts.len(), 2);
    assert_eq!(fs::read_to_string(&a).unwrap(), "new-a\n");
    assert_eq!(fs::read_to_string(&b).unwrap(), "new-b\n");
}

#[test]
fn markdown_masks_inline_code_spans_and_extracts_reference_and_html_links() {
    let doc = parse_markdown(
        r#"# Links

Inline `[ignored](nope.md)` in backticks must be skipped.
See [Ref Guide][guide] and <a href="api.md#auth">API</a>.

[guide]: guides/start.md#step-1
"#,
        "links",
    );
    assert!(!doc.links.iter().any(|l| l.target == "nope.md"));
    assert!(doc.links.iter().any(|l| {
        l.target == "guides/start.md"
            && l.fragment.as_deref() == Some("step-1")
            && l.kind == archivist_core::LinkKind::Reference
    }));
    assert!(doc.links.iter().any(|l| {
        l.target == "api.md"
            && l.fragment.as_deref() == Some("auth")
            && l.kind == archivist_core::LinkKind::Html
    }));
}

#[test]
fn state_lock_is_exclusive_across_holders() {
    let repo = TempRepo::new("lock");
    let state = state_root(repo.path());
    let first = archivist_core::StateLock::acquire(&state).unwrap();
    assert!(archivist_core::StateLock::acquire(&state).is_err());
    drop(first);
    let _second = archivist_core::StateLock::acquire(&state).unwrap();
}
