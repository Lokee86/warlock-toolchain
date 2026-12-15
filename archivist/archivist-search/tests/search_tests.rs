use std::fs;
use std::path::Path;

use archivist_core::{Config, IgnoreMatcher};
use archivist_search::{SearchIndex, read_lines};

#[test]
fn bm25_ranks_best_section_per_document_refreshes_incrementally_and_reads_bounded_lines() {
    let dir = std::env::temp_dir().join(format!("archivist-search-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("docs/guides")).unwrap();

    fs::write(
        dir.join("docs/guides/caching.md"),
        r#"# Caching Architecture

## Overview
General notes on throughput.

## Invalidation Policy
Cache invalidation uses exact snapshot fingerprints and mtime checks to avoid stale reads.
"#,
    )
    .unwrap();
    fs::write(
        dir.join("docs/guides/install.md"),
        "# Installation\n\nRun cargo build to install binaries.\n",
    )
    .unwrap();

    let cfg = Config::default();
    let ignore = IgnoreMatcher::load(&dir, &[]).unwrap();
    let state = dir.join(".warlock/archivist");

    let mut index = SearchIndex::load(&state);
    let stats = index.refresh(&dir, &cfg, &ignore).unwrap();
    assert_eq!(stats.documents, 2);
    assert_eq!(stats.reindexed, 2);
    index.save(&state).unwrap();

    // Unchanged refresh reindexes 0 files.
    let mut reloaded = SearchIndex::load(&state);
    let stats2 = reloaded.refresh(&dir, &cfg, &ignore).unwrap();
    assert_eq!(stats2.reindexed, 0);

    // Query ranks caching.md at its Invalidation Policy section.
    let hits = reloaded.search("snapshot fingerprint invalidation", 5);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "docs/guides/caching.md");
    assert_eq!(hits[0].heading, "Caching Architecture > Invalidation Policy");
    assert!(hits[0].snippet.contains("fingerprint"));

    // Bounded line-range reader returns exact lines and rejects escapes.
    let slice = read_lines(&dir, Path::new("docs/guides/caching.md"), 6, 2).unwrap();
    assert_eq!(slice.from_line, 6);
    assert_eq!(slice.lines.len(), 2);
    assert_eq!(slice.lines[0], "## Invalidation Policy");
    assert!(read_lines(&dir, Path::new("../outside.md"), 1, 5).is_err());

    let _ = fs::remove_dir_all(&dir);
}
