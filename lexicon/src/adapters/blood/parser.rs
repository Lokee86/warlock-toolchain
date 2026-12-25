//! Partitioned parallel source parsing for the Blood adapter.
//!
//! Mirrors the Rust adapter's scheme: the sorted file list is split into
//! contiguous shard ranges (weighted by byte size), shards are bucketed across
//! `workers` scoped threads, each worker parses its files and extracts a compact
//! [`ParsedFile`] IR (dropping the tree-sitter `Tree` immediately), then the
//! shard fragments merge with bounded fan-in in deterministic path order.

use std::collections::BTreeMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::thread;

use anyhow::{Context as AnyhowContext, Result, anyhow};
use tree_sitter::Parser;

use super::extract::extract;
use super::model::ParsedFile;

pub(crate) fn parse_sources(
    repo: &Path,
    paths: &[PathBuf],
    workers: usize,
    shards: usize,
    merge_fan_in: usize,
) -> Result<BTreeMap<PathBuf, ParsedFile>> {
    if paths.is_empty() {
        return Ok(BTreeMap::new());
    }

    let ranges = partition_ranges(paths, shards.max(1))?;
    let worker_count = workers.max(1).min(ranges.len());
    let mut buckets = (0..worker_count).map(|_| Vec::new()).collect::<Vec<_>>();
    for (index, range) in ranges.iter().cloned().enumerate() {
        buckets[index % worker_count].push((index, range));
    }

    let paths_ref = paths;
    let mut fragments = if worker_count == 1 {
        parse_bucket(repo, paths_ref, buckets.pop().expect("one worker bucket"))?
    } else {
        thread::scope(|scope| {
            let handles = buckets
                .into_iter()
                .map(|bucket| scope.spawn(move || parse_bucket(repo, paths_ref, bucket)))
                .collect::<Vec<_>>();
            let mut fragments = Vec::with_capacity(ranges.len());
            for handle in handles {
                let mut values = handle
                    .join()
                    .map_err(|_| anyhow!("Blood source parsing worker panicked"))??;
                fragments.append(&mut values);
            }
            Ok::<_, anyhow::Error>(fragments)
        })?
    };

    // File-level results are retained until this point so worker completion
    // order cannot change which path's error is reported first.
    fragments.sort_by_key(|(index, _)| *index);
    let mut current = fragments
        .into_iter()
        .map(|(_, files)| files)
        .collect::<Vec<_>>();
    let fan_in = merge_fan_in.max(2);
    while current.len() > 1 {
        let mut next = Vec::with_capacity(current.len().div_ceil(fan_in));
        let mut values = current.into_iter();
        while let Some(mut fragment) = values.next() {
            for _ in 1..fan_in {
                let Some(mut following) = values.next() else {
                    break;
                };
                fragment.append(&mut following);
            }
            next.push(fragment);
        }
        current = next;
    }

    // Paths were sorted before contiguous partitioning, and fan-in only joins
    // adjacent shard fragments, so this vector is already in lexical path order.
    let parsed = current.pop().unwrap_or_default();
    let mut sources = BTreeMap::new();
    for (path, result) in parsed {
        sources.insert(path, result?);
    }
    Ok(sources)
}

type ParsedResult = (PathBuf, Result<ParsedFile>);

fn parse_bucket(
    repo: &Path,
    paths: &[PathBuf],
    bucket: Vec<(usize, Range<usize>)>,
) -> Result<Vec<(usize, Vec<ParsedResult>)>> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_blood::LANGUAGE.into())
        .context("cannot initialize Tree-sitter Blood grammar")?;
    Ok(bucket
        .into_iter()
        .map(|(index, range)| {
            let files = range
                .map(|path_index| {
                    let path = &paths[path_index];
                    (path.clone(), parse_file(repo, path, &mut parser))
                })
                .collect();
            (index, files)
        })
        .collect())
}

fn parse_file(repo: &Path, path: &Path, parser: &mut Parser) -> Result<ParsedFile> {
    let text = fs::read_to_string(path)
        .with_context(|| format!("cannot read Blood source as UTF-8: {}", path.display()))?;
    let tree = parser
        .parse(&text, None)
        .ok_or_else(|| anyhow!("Tree-sitter did not return a syntax tree"))
        .with_context(|| format!("cannot parse Blood source {}", path.display()))?;
    let relative = super::paths::relative_path(repo, path);
    let (namespace, has_error, items) = extract(&text, &tree, &relative);
    // `tree` (and the borrow on `text` it requires) is dropped here; only the
    // compact IR survives across worker boundaries.
    Ok(ParsedFile {
        relative,
        content_id: super::facts::content_id(text.as_bytes()),
        namespace,
        has_error,
        generated: super::semantic::is_generated(&text),
        items,
    })
}

fn partition_ranges(paths: &[PathBuf], count: usize) -> Result<Vec<Range<usize>>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let count = count.max(1).min(paths.len());
    if count == 1 {
        return Ok(std::iter::once(0..paths.len()).collect());
    }
    let weights = paths
        .iter()
        .map(|path| {
            fs::metadata(path)
                .with_context(|| format!("cannot inspect Blood source {}", path.display()))
                .map(|metadata| metadata.len().max(1))
        })
        .collect::<Result<Vec<_>>>()?;
    let total = weights.iter().sum::<u64>();
    let target = total.div_ceil(count as u64).max(1);
    let mut ranges = Vec::with_capacity(count);
    let mut start = 0;
    let mut weight = 0_u64;
    for (index, file_weight) in weights.into_iter().enumerate() {
        let remaining_files = paths.len() - index;
        let remaining_ranges = count - ranges.len();
        if index > start
            && ranges.len() < count - 1
            && weight + file_weight > target
            && remaining_files >= remaining_ranges
        {
            ranges.push(start..index);
            start = index;
            weight = 0;
        }
        weight += file_weight;
    }
    ranges.push(start..paths.len());
    Ok(ranges)
}
