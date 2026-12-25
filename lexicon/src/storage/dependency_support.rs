#[cfg(test)]
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
pub(super) type Graph = BTreeMap<String, BTreeSet<String>>;

/// Names under which an added source file could satisfy pending references
/// recorded in the dependency index. `None` means the adapter cannot name a
/// safe candidate set, which must force a full-language analysis.
pub(super) fn addition_candidates(language: &str, path: &str) -> Option<Vec<String>> {
    match language {
        "python" => python_module_candidate(path).map(|name| vec![name]),
        "rust" => rust_addition_candidates(path),
        "blood" => blood_addition_candidates(path),
        "go" => go_addition_candidates(path),
        "typescript" | "javascript" => script_addition_candidates(path),
        _ => None,
    }
}

fn python_module_candidate(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let stem = normalized.strip_suffix(".py")?;
    let mut parts = stem.split('/').collect::<Vec<_>>();
    if parts.last().copied() == Some("__init__") {
        parts.pop();
    }
    (!parts.is_empty()).then(|| parts.join("."))
}

fn rust_addition_candidates(path: &str) -> Option<Vec<String>> {
    let normalized = path.replace('\\', "/");
    let stem = normalized.strip_suffix(".rs")?;
    let name = stem.rsplit('/').next()?;
    if matches!(name, "lib" | "main") {
        // A new crate root rewrites the whole module graph.
        return None;
    }
    let module = if name == "mod" {
        stem.rsplit('/').nth(1)?
    } else {
        name
    };
    let mut candidates = vec![module.to_owned()];
    let qualified: Vec<&str> = stem
        .split('/')
        .filter(|part| !matches!(*part, "src" | "mod"))
        .collect();
    if qualified.len() > 1 {
        candidates.push(qualified.join("::"));
        candidates.push(qualified.join("."));
    }
    Some(candidates)
}

fn blood_addition_candidates(path: &str) -> Option<Vec<String>> {
    let normalized = path.replace('\\', "/");
    let stem = normalized.strip_suffix(".blood")?;
    let name = stem.rsplit('/').next()?;
    if matches!(name, "main" | "lib") {
        // A new package root rewrites the whole package graph.
        return None;
    }
    let module = if name == "mod" {
        stem.rsplit('/').nth(1)?
    } else {
        name
    };
    Some(vec![module.to_owned()])
}

fn go_addition_candidates(path: &str) -> Option<Vec<String>> {
    let normalized = path.replace('\\', "/");
    let stem = normalized.strip_suffix(".go")?;
    let mut parts: Vec<&str> = stem.split('/').collect();
    let file = parts.pop()?;
    let mut candidates = vec![file.to_owned()];
    if let Some(directory) = parts.last() {
        candidates.push((*directory).to_owned());
        candidates.push(parts.join("/"));
    }
    Some(candidates)
}

const SCRIPT_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];

fn script_addition_candidates(path: &str) -> Option<Vec<String>> {
    let normalized = path.replace('\\', "/");
    let stem = SCRIPT_EXTENSIONS
        .iter()
        .find_map(|ext| normalized.strip_suffix(ext))?;
    let name = stem.rsplit('/').next()?;
    let module = if name == "index" {
        stem.rsplit('/').nth(1).unwrap_or("index")
    } else {
        name
    };
    Some(vec![
        module.to_owned(),
        format!("./{module}"),
        stem.to_owned(),
    ])
}

pub(super) fn normalize_owner(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

#[cfg(test)]
pub(super) fn one_hop_closure(seeds: &BTreeSet<String>, graph: &Graph) -> Vec<String> {
    let mut selected = seeds.clone();
    for seed in seeds {
        if let Some(next) = graph.get(seed) {
            selected.extend(next.iter().cloned());
        }
    }
    selected.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::{Graph, addition_candidates, one_hop_closure, python_module_candidate};
    use std::collections::BTreeSet;

    #[test]
    fn dependency_scope_is_one_hop() {
        let graph = Graph::from([
            ("a.py".into(), BTreeSet::from(["b.py".into()])),
            ("b.py".into(), BTreeSet::from(["c.py".into()])),
        ]);
        let seeds = BTreeSet::from(["a.py".into()]);
        assert_eq!(one_hop_closure(&seeds, &graph), vec!["a.py", "b.py"]);
    }

    #[test]
    fn python_addition_module_candidates_match_import_names() {
        assert_eq!(
            python_module_candidate("pkg/new.py").as_deref(),
            Some("pkg.new")
        );
        assert_eq!(
            python_module_candidate("pkg/new/__init__.py").as_deref(),
            Some("pkg.new")
        );
        assert_eq!(python_module_candidate("README.md"), None);
    }

    #[test]
    fn python_addition_candidates_cover_module_names() {
        assert_eq!(
            addition_candidates("python", "pkg/new.py"),
            Some(vec!["pkg.new".to_string()])
        );
        assert_eq!(
            addition_candidates("python", "pkg/new/__init__.py"),
            Some(vec!["pkg.new".to_string()])
        );
        assert_eq!(addition_candidates("python", "README.md"), None);
    }

    #[test]
    fn rust_addition_candidates_cover_module_stems() {
        assert_eq!(
            addition_candidates("rust", "src/foo.rs"),
            Some(vec!["foo".to_string()])
        );
        assert_eq!(
            addition_candidates("rust", "src/foo/mod.rs"),
            Some(vec!["foo".to_string()])
        );
        assert_eq!(
            addition_candidates("rust", "src/a/b.rs"),
            Some(vec!["b".to_string(), "a::b".to_string(), "a.b".to_string()])
        );
        assert_eq!(addition_candidates("rust", "src/lib.rs"), None);
        assert_eq!(addition_candidates("rust", "src/main.rs"), None);
        assert_eq!(addition_candidates("rust", "Cargo.toml"), None);
    }

    #[test]
    fn blood_addition_candidates_cover_module_stems() {
        assert_eq!(
            addition_candidates("blood", "src/foo.blood"),
            Some(vec!["foo".to_string()])
        );
        assert_eq!(
            addition_candidates("blood", "src/foo/mod.blood"),
            Some(vec!["foo".to_string()])
        );
        assert_eq!(addition_candidates("blood", "src/lib.blood"), None);
        assert_eq!(addition_candidates("blood", "src/main.blood"), None);
    }

    #[test]
    fn go_addition_candidates_cover_package_and_file_names() {
        assert_eq!(
            addition_candidates("go", "pkg/sub/new.go"),
            Some(vec![
                "new".to_string(),
                "sub".to_string(),
                "pkg/sub".to_string()
            ])
        );
        assert_eq!(
            addition_candidates("go", "main.go"),
            Some(vec!["main".to_string()])
        );
        assert_eq!(addition_candidates("go", "go.mod"), None);
    }

    #[test]
    fn script_addition_candidates_cover_stems_and_index_directories() {
        assert_eq!(
            addition_candidates("typescript", "src/utils/foo.ts"),
            Some(vec![
                "foo".to_string(),
                "./foo".to_string(),
                "src/utils/foo".to_string()
            ])
        );
        assert_eq!(
            addition_candidates("javascript", "src/utils/index.js"),
            Some(vec![
                "utils".to_string(),
                "./utils".to_string(),
                "src/utils/index".to_string()
            ])
        );
        assert_eq!(
            addition_candidates("typescript", "index.ts"),
            Some(vec![
                "index".to_string(),
                "./index".to_string(),
                "index".to_string()
            ])
        );
        assert_eq!(addition_candidates("typescript", "package.json"), None);
    }

    #[test]
    fn addition_candidates_fail_closed_for_other_languages() {
        assert_eq!(addition_candidates("csharp", "src/App.cs"), None);
        assert_eq!(addition_candidates("java", "src/App.java"), None);
        assert_eq!(addition_candidates("ruby", "app/models/user.rb"), None);
    }
}
