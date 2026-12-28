use crate::{EdgeRecord, FactRecord, NodeRecord, node_id};
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
};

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
    "target",
    "node_modules",
    "build",
    "dist",
    "tmp",
    "log",
    "coverage",
];

pub(super) fn add(
    root: &Path,
    records: &mut Vec<FactRecord>,
    parsed: &[(PathBuf, super::parser::SemanticLines)],
) {
    let mut files = Vec::new();
    collect(root, root, &mut files);
    files.sort();

    for path in &files {
        let relative = rel(root, path);
        let source_id = ensure_file(records, path, &relative);

        if path.file_name().is_some_and(|n| n == "Gemfile")
            || path.extension().is_some_and(|e| e == "gemspec")
        {
            let Ok(source) = fs::read_to_string(path) else {
                continue;
            };
            for (name, constraint, category) in gems(&source, &relative) {
                let normalized = name.replace('/', "::");
                let target = dependency_node(records, &normalized);
                add_dependency(
                    records,
                    &source_id,
                    &target,
                    &constraint,
                    &category,
                    &relative,
                    None,
                );
            }
        }

        if let Ok(i) = parsed.binary_search_by(|(source, _)| source.cmp(path)) {
            for target in &parsed[i].1.relative_imports {
                if let Some(local_path) = resolve_local(&relative, target)
                    && files.binary_search(&root.join(&local_path)).is_ok()
                {
                    let target_id = node_id("ruby", "file", &local_path);
                    add_dependency(
                        records,
                        &source_id,
                        &target_id,
                        "",
                        "local",
                        &relative,
                        Some(&local_path),
                    );
                }
            }
        }
    }
}

fn ensure_file(records: &mut Vec<FactRecord>, path: &Path, relative: &str) -> String {
    let id = node_id("ruby", "file", relative);
    if !records
        .iter()
        .any(|r| matches!(r, FactRecord::Node(n) if n.id == id))
    {
        records.push(FactRecord::Node(NodeRecord {
            attributes: None,
            content_id: fs::read(path).ok().map(|b| crate::content_id(&b)),
            id: id.clone(),
            kind: "file".into(),
            name: relative.rsplit('/').next().unwrap_or(relative).into(),
            owner: None,
            path: relative.into(),
            qualified_name: relative.into(),
            span: None,
        }));
    }
    id
}

fn dependency_node(records: &mut Vec<FactRecord>, name: &str) -> String {
    let qualified = format!("dependency:ruby:{name}");
    let id = node_id("ruby", "module", &qualified);
    if !records
        .iter()
        .any(|r| matches!(r, FactRecord::Node(n) if n.id == id))
    {
        records.push(FactRecord::Node(NodeRecord {
            attributes: Some(json!({"dependency":true,"ecosystem":"ruby"})),
            content_id: None,
            id: id.clone(),
            kind: "module".into(),
            name: name.into(),
            owner: None,
            path: format!("@dependencies/ruby/{name}"),
            qualified_name: qualified,
            span: None,
        }));
    }
    id
}

fn add_dependency(
    records: &mut Vec<FactRecord>,
    source: &str,
    target: &str,
    constraint: &str,
    category: &str,
    manifest_path: &str,
    local_path: Option<&str>,
) {
    if records.iter().any(|r| {
        matches!(r, FactRecord::Edge(e)
        if e.source == source && e.target == target && e.relation == "depends-on")
    }) {
        return;
    }
    let mut attrs = json!({
        "build": category == "build",
        "constraint": constraint,
        "category": category,
        "dev": matches!(category, "development" | "test"),
        "optional": category == "optional",
        "peer": category == "peer",
        "path": manifest_path,
    });
    if let Some(path) = local_path {
        attrs["path"] = json!(path);
    }
    records.push(FactRecord::Edge(EdgeRecord {
        attributes: Some(attrs),
        owner: None,
        relation: "depends-on".into(),
        source: source.into(),
        target: target.into(),
        span: None,
    }));
}

fn gems(source: &str, path: &str) -> Vec<(String, String, String)> {
    let mut result = Vec::new();
    let mut group = "runtime";
    let gemspec = path.ends_with(".gemspec");
    for raw in source.lines() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if let Some(category) = group_category(line) {
            group = category;
            continue;
        }
        if line == "end" {
            group = "runtime";
            continue;
        }
        let (category, rest) = if gemspec {
            match dependency_call_tail(line) {
                Some((development, tail)) => (
                    if development {
                        "development"
                    } else {
                        "runtime"
                    },
                    tail,
                ),
                None => continue,
            }
        } else {
            match gem_call_tail(line) {
                Some(tail) => (group, tail),
                None => continue,
            }
        };
        let Some((name, tail)) = quoted_token(rest) else {
            continue;
        };
        if name == "name" {
            continue;
        }
        let constraint = quoted_token(tail).map_or(String::new(), |(value, _)| value);
        result.push((name, constraint, category.into()));
    }
    result
}

fn group_category(line: &str) -> Option<&'static str> {
    let rest = line.strip_prefix("group")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let args = rest.trim_start();
    if args.is_empty() || args.starts_with('{') || (!args.contains('{') && !args.contains("do")) {
        return None;
    }
    ["development", "test", "build", "optional", "peer"]
        .iter()
        .filter_map(|name| line.find(&format!(":{name}")).map(|pos| (pos, *name)))
        .min_by_key(|(pos, _)| *pos)
        .map(|(_, name)| name)
}

fn gem_call_tail(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("gem")?;
    rest.starts_with(char::is_whitespace).then_some(rest)
}

fn dependency_call_tail(line: &str) -> Option<(bool, &str)> {
    for (marker, development) in [
        ("add_development_dependency", true),
        ("add_runtime_dependency", false),
        ("add_dependency", false),
    ] {
        if let Some(pos) = line.find(marker) {
            let bounded =
                pos == 0 || !line[..pos].ends_with(|c: char| c.is_alphanumeric() || c == '_');
            let rest = &line[pos + marker.len()..];
            if bounded && rest.starts_with(char::is_whitespace) {
                return Some((development, rest));
            }
        }
    }
    None
}

fn quoted_token(text: &str) -> Option<(String, &str)> {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(|b| matches!(b, b'"' | b'\''))?;
    let quote = bytes[start];
    let end = text[start + 1..]
        .find(|c| ['"', '\''].contains(&c))
        .map(|offset| start + 1 + offset)?;
    if end == start + 1 || bytes[end] != quote {
        return None;
    }
    Some((text[start + 1..end].to_owned(), &text[end + 1..]))
}

fn resolve_local(source_path: &str, target: &str) -> Option<String> {
    use std::path::Component;
    let mut candidate = PathBuf::from(source_path).parent()?.to_owned();
    for part in Path::new(target).components() {
        match part {
            Component::Normal(name) => candidate.push(name),
            Component::CurDir => (),
            Component::ParentDir if candidate.pop() => (),
            _ => return None,
        }
    }
    if candidate.extension().is_none() {
        candidate.set_extension("rb");
    }
    Some(candidate.to_string_lossy().replace('\\', "/"))
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Use the parser's directory boundary. Following directory symlinks here
        // can introduce dependencies from outside the scan or recurse in cycles.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() && path.is_dir() {
            continue;
        }
        if kind.is_dir() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !EXCLUDED.contains(&name.as_str()) {
                collect(root, &path, out);
            }
        } else if path.file_name().is_some_and(|n| n == "Gemfile")
            || path
                .extension()
                .is_some_and(|e| e == "gemspec" || e.eq_ignore_ascii_case("rb"))
        {
            out.push(path);
        }
    }
    let _ = root;
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
