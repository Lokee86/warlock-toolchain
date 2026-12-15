use archivist_core::*;
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "archivist-review-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap()
        ));
        fs::create_dir(&root).unwrap();
        let case = Self(root);
        fs::create_dir(case.repo()).unwrap();
        fs::create_dir(case.0.join("sibling")).unwrap();
        fs::write(case.0.join("sibling/member.md"), "# Member").unwrap();
        case
    }
    fn repo(&self) -> PathBuf {
        self.0.join("repo")
    }
    fn linked() -> Self {
        let case = Self::new();
        let link = case.repo().join("docs");
        let target = case.0.join("sibling");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).unwrap();
        #[cfg(windows)]
        {
            let status = std::process::Command::new("pwsh.exe")
                .args(["-NoProfile","-NonInteractive","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:TEST_ARCHIVIST_LINK -Target $env:TEST_ARCHIVIST_TARGET | Out-Null"])
                .env("TEST_ARCHIVIST_LINK",&link).env("TEST_ARCHIVIST_TARGET",&target).status().unwrap();
            assert!(status.success(), "failed to create test junction");
        }
        assert!(link.join("member.md").is_file());
        case
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.repo().join("docs").is_dir() {
            let _ = fs::remove_dir(self.repo().join("docs"));
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn update(p: &str, s: &str) -> FileUpdate {
    FileUpdate {
        path: p.into(),
        old_text: None,
        new_text: s.into(),
    }
}
#[test]
fn batch_no_partial_commit() {
    let case = Fixture::new();
    let r = case.repo();
    apply_updates(
        &r,
        &[
            update("first.md", "first"),
            update("first.md/next.md", "second"),
        ],
    )
    .unwrap_err();
    assert!(
        !r.join("first.md").exists(),
        "first file committed even though batch returned an error"
    );
}
#[test]
fn duplicate_destination_rejected() {
    let case = Fixture::new();
    let r = case.repo();
    let changes = [update("same.md", "1"), update("./same.md", "2")];
    assert!(
        apply_updates(&r, &changes).is_err() && !r.join("same.md").exists(),
        "duplicate accepted and committed"
    );
}
#[test]
fn reject_junction_for_updates() {
    let case = Fixture::linked();
    let r = case.repo();
    assert!(
        verify_no_symlink_components(&r, &r.join("docs/future.md")).is_err(),
        "junction not refused"
    );
}
#[test]
fn reject_state_ancestor() {
    let case = Fixture::linked();
    let r = case.repo();
    assert!(
        reject_symlink_path(&r.join("docs/custom/state")).is_err(),
        "state ancestor junction not refused"
    );
}
#[test]
fn scan_skip_links() {
    let case = Fixture::linked();
    let r = case.repo();
    let i = IgnoreMatcher::from_patterns(&[]).unwrap();
    let folders = scan_docs_tree(&r, &Config::default(), &i);
    assert!(
        !folders.is_ok_and(|d| d.folders.values().any(|f| !f.direct_files.is_empty())),
        "scanned linked sibling docs"
    );
}
#[test]
fn scan_confine_to_root() {
    let case = Fixture::new();
    let r = case.repo();
    let i = IgnoreMatcher::from_patterns(&[]).unwrap();
    let c = Config {
        docs_root: "../sibling".into(),
        ..Config::default()
    };
    let folders = scan_docs_tree(&r, &c, &i);
    assert!(
        !folders.is_ok_and(|d| d.folders.values().any(|f| !f.direct_files.is_empty())),
        "scanned outside root"
    );
}
#[test]
fn heading_fragments_unique() {
    let d = parse_markdown("# A\n# A-1\n# A\n", "fallback");
    let ids: std::collections::HashSet<_> = d.headings.iter().map(|h| &h.slug).collect();
    assert_eq!(ids.len(), 3, "collision {:?}", ids);
}
#[test]
fn rule_for_directory_does_not_match_file() {
    let i = IgnoreMatcher::from_patterns(&["cache/".into()]).unwrap();
    assert!(!i.is_ignored("docs/cache", false));
}
