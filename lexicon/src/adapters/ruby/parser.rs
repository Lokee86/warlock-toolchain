#![allow(clippy::collapsible_if)]

use super::ADAPTER_VERSION;
use crate::{
    AdapterError, AdapterMode, AdapterRequest, Analysis, EdgeRecord, FACT_SCHEMA_VERSION,
    FactHeader, FactRecord, NodeRecord, SourceSpan, UnresolvedRecord, content_id, node_id,
};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use tree_sitter::{Node, Parser};

const EXCLUDED: &[&str] = &[
    ".git",
    ".worktrees",
    ".workingtrees",
    ".ddocs",
    ".lexicon",
    ".arcana",
    ".grimoire",
    ".pitlord",
    ".cantrip",
    ".homunculus",
    ".incubus",
    ".ritual",
    ".warlock",
    ".bundle",
    "vendor",
    "node_modules",
    "target",
    "build",
    "dist",
    "tmp",
    "log",
    "coverage",
];

struct PendingSuperclass {
    source: String,
    scope: Vec<String>,
    base: String,
    span: SourceSpan,
}

#[derive(Default)]
pub(super) struct SemanticLines {
    pub(super) relative_imports: Vec<String>,
    digest: String,
    pub(super) blocks: BTreeMap<usize, Vec<usize>>,
    multiline_content: Vec<std::ops::Range<usize>>,
    control_ends: BTreeSet<usize>,
    interpolation_separators: Vec<usize>,
}

impl SemanticLines {
    pub(super) fn source(&self, path: &Path) -> Result<String, AdapterError> {
        let mut source = fs::read_to_string(path).map_err(AdapterError::from)?;
        if content_id(source.as_bytes()) != self.digest {
            return Err(AdapterError::new(format!(
                "Ruby source changed during analysis: {}",
                path.display()
            )));
        }
        // Mask only parser-confirmed control keywords. Keep byte offsets stable
        // for both passes, including several closers on one source line.
        for &start in &self.control_ends {
            source.replace_range(start..start + 3, "   ");
        }
        for range in &self.multiline_content {
            let masked = source[range.clone()]
                .bytes()
                .map(|byte| if byte == b'\n' { '\n' } else { ' ' })
                .collect::<String>();
            source.replace_range(range.clone(), &masked);
        }
        for &start in &self.interpolation_separators {
            source.replace_range(start..start + 1, ";");
        }
        Ok(source)
    }

    pub(super) fn block_ends(&self, row: usize) -> impl Iterator<Item = usize> + '_ {
        self.blocks.get(&row).into_iter().flatten().copied()
    }

    pub(super) fn code(raw: &str) -> &str {
        raw.trim_matches(|ch: char| ch.is_whitespace() || ch == ';')
    }
}

pub fn analyze(root: &Path, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
    let root = root
        .canonicalize()
        .map_err(|e| AdapterError::new(format!("open Ruby repository: {e}")))?;
    let repo = root
        .file_name()
        .and_then(|x| x.to_str())
        .unwrap_or("repository")
        .to_owned();
    let mut out = Vec::new();
    let mut files = Vec::new();
    let policy = crate::IgnorePolicy::load(&root)?;
    walk(&policy, &root, &mut files)?;
    files.sort();
    let repository_id = node_id("ruby", "repository", &repo);
    out.push(FactRecord::Node(NodeRecord {
        attributes: None,
        content_id: None,
        id: repository_id.clone(),
        kind: "repository".into(),
        name: repo.clone(),
        owner: None,
        path: ".".into(),
        qualified_name: repo.clone(),
        span: None,
    }));
    let mut directories = BTreeSet::new();
    for path in &files {
        if let Ok(relative) = path.strip_prefix(&root) {
            let mut current = String::new();
            for part in relative.parent().unwrap_or(Path::new(".")).components() {
                let part = part.as_os_str().to_string_lossy();
                if part == "." {
                    continue;
                }
                if current.is_empty() {
                    current = part.to_string();
                } else {
                    current.push('/');
                    current.push_str(&part);
                }
                directories.insert(current.clone());
            }
        }
    }
    for directory in directories {
        let id = node_id("ruby", "directory", &directory);
        out.push(FactRecord::Node(NodeRecord {
            attributes: None,
            content_id: None,
            id: id.clone(),
            kind: "directory".into(),
            name: directory.rsplit('/').next().unwrap_or(&directory).into(),
            owner: None,
            path: directory.clone(),
            qualified_name: directory.clone(),
            span: None,
        }));
        out.push(FactRecord::Edge(EdgeRecord {
            attributes: None,
            owner: None,
            relation: "contains".into(),
            source: repository_id.clone(),
            target: id,
            span: None,
        }));
    }
    let mut parsed = Vec::with_capacity(files.len());
    let mut pending_superclasses = Vec::new();
    for path in files
        .iter()
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("rb")))
    {
        let bytes = fs::read(path).map_err(AdapterError::from)?;
        let lines = parse_file(
            &root,
            &repo,
            path,
            &bytes,
            &mut out,
            &mut pending_superclasses,
        )?;
        if std::str::from_utf8(&bytes).is_ok() {
            parsed.push((path.clone(), lines));
        }
    }
    // A declaration edit can rebind an unchanged subclass, including a formerly
    // unresolved base. Keep those owners when the host filters incremental facts.
    let changed = (request.mode == AdapterMode::Incremental).then(|| {
        let mut paths = request.changed_files.clone();
        paths.extend(
            pending_superclasses
                .iter()
                .map(|item| item.span.path.clone()),
        );
        normalized(&paths)
    });
    resolve_superclasses(pending_superclasses, &mut out);
    super::dependencies::add(&root, &mut out, &parsed, &files);
    super::semantic::enrich(&root, &mut out, &parsed)?;
    let removed =
        (request.mode == AdapterMode::Incremental).then(|| normalized(&request.removed_files));
    Ok(Analysis::new(
        FactHeader {
            adapter_version: ADAPTER_VERSION.into(),
            changed_files: changed,
            language: "ruby".into(),
            mode: request.mode.then_some("incremental".into()),
            record: "lexicon".into(),
            removed_files: removed,
            repository: repo,
            schema_version: FACT_SCHEMA_VERSION,
            shared_complete: (request.mode == AdapterMode::Incremental).then_some(true),
        },
        out,
    ))
}

fn resolve_superclasses(pending: Vec<PendingSuperclass>, out: &mut Vec<FactRecord>) {
    if pending.is_empty() {
        return;
    }
    let declared_types: BTreeSet<String> = out
        .iter()
        .filter_map(|record| match record {
            FactRecord::Node(node) if node.kind == "type" => Some(node.id.clone()),
            _ => None,
        })
        .collect();

    for item in pending {
        let matched = resolve_superclass_target(&item.scope, &item.base, &declared_types);
        if let Some(target) = matched {
            out.push(FactRecord::Edge(EdgeRecord {
                attributes: None,
                owner: None,
                relation: "extends".into(),
                source: item.source,
                target,
                span: Some(item.span),
            }));
        } else {
            let trimmed = item.base.trim_start_matches("::");
            let (candidate_namespace, candidate_name) = match trimmed.rsplit_once("::") {
                Some((ns, name)) => (Some(ns.to_owned()), name.to_owned()),
                None => (None, trimmed.to_owned()),
            };
            out.push(FactRecord::Unresolved(UnresolvedRecord {
                attributes: None,
                candidate_name: (!candidate_name.is_empty()).then_some(candidate_name),
                candidate_namespace,
                expression: item.base,
                owner: None,
                reason: "missing-target".into(),
                relation: "extends".into(),
                source: item.source,
                span: Some(item.span),
            }));
        }
    }
}

fn resolve_superclass_target(
    scope: &[String],
    base: &str,
    declared_types: &BTreeSet<String>,
) -> Option<String> {
    if let Some(absolute) = base.strip_prefix("::") {
        let candidate = node_id("ruby", "type", absolute);
        return declared_types.contains(&candidate).then_some(candidate);
    }
    let namespaces = scope.get(1..).unwrap_or(&[]);
    for depth in (0..=namespaces.len()).rev() {
        let qualified = if depth == 0 {
            base.to_owned()
        } else {
            format!("{}::{}", namespaces[..depth].join("::"), base)
        };
        let candidate = node_id("ruby", "type", &qualified);
        if declared_types.contains(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn walk(
    policy: &crate::IgnorePolicy,
    dir: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), AdapterError> {
    for e in policy.entries(dir)? {
        let p = e.path();
        let n = e.file_name().to_string_lossy().to_string();
        let kind = e.file_type().map_err(AdapterError::from)?;
        if kind.is_symlink() && p.is_dir() {
            continue;
        }
        if kind.is_dir() {
            if !EXCLUDED.contains(&n.as_str()) {
                walk(policy, &p, files)?;
            }
        } else if n == "Gemfile"
            || p.extension()
                .is_some_and(|x| x == "gemspec" || x.eq_ignore_ascii_case("rb"))
        {
            files.push(p);
        }
    }
    Ok(())
}

fn parse_file(
    root: &Path,
    repo: &str,
    path: &Path,
    bytes: &[u8],
    out: &mut Vec<FactRecord>,
    pending_superclasses: &mut Vec<PendingSuperclass>,
) -> Result<SemanticLines, AdapterError> {
    let source = String::from_utf8_lossy(bytes);
    let rel = path
        .strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let last_line = source.lines().last().unwrap_or("");
    let span = SourceSpan {
        path: rel.clone(),
        start_line: 1,
        start_column: 1,
        end_line: source.lines().count().max(1) as u64,
        end_column: last_line.len() as u64,
    };
    let fid = node_id("ruby", "file", &rel);
    let digest = content_id(bytes);
    out.push(FactRecord::Node(NodeRecord {
        attributes: None,
        content_id: Some(digest.clone()),
        id: fid.clone(),
        kind: "file".into(),
        name: rel.rsplit('/').next().unwrap_or(&rel).into(),
        owner: None,
        path: rel.clone(),
        qualified_name: rel.clone(),
        span: Some(span.clone()),
    }));
    if let Some(parent) = Path::new(&rel)
        .parent()
        .filter(|p| !p.as_os_str().is_empty() && *p != Path::new("."))
    {
        let parent = parent.to_string_lossy().replace('\\', "/");
        out.push(FactRecord::Edge(EdgeRecord {
            attributes: None,
            owner: None,
            relation: "contains".into(),
            source: node_id("ruby", "directory", &parent),
            target: fid.clone(),
            span: None,
        }));
    }
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_ruby::LANGUAGE.into())
        .map_err(|e| AdapterError::new(format!("Ruby parser: {e}")))?;
    let tree = parser
        .parse(source.as_bytes(), None)
        .ok_or_else(|| AdapterError::new("Ruby parser returned no tree"))?;
    let mut lines = SemanticLines {
        digest,
        ..Default::default()
    };
    visit(
        tree.root_node(),
        &RubySource {
            bytes: source.as_bytes(),
            path: &rel,
            file: &fid,
        },
        vec![repo.to_owned()],
        out,
        &mut lines,
        pending_superclasses,
    );
    emit_semantic_facts(tree.root_node(), &rel, source.as_bytes(), out);
    Ok(lines)
}

include!("parser_visit.rs");
include!("parser_support.rs");
include!("semantic_facts.rs");
