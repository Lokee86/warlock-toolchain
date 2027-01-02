use std::collections::BTreeSet;

#[cfg(test)]
use std::collections::BTreeMap;

#[cfg(test)]
pub(super) type Graph = BTreeMap<String, BTreeSet<String>>;

/// Names under which an added source file could satisfy pending references
/// recorded in the dependency index. `None` means the adapter cannot name a
/// safe candidate set, which must force a full-language analysis.
///
/// `go`, `typescript`, and `javascript` additions instead consult
/// [`go_addition_matches`] / [`script_addition_matches`], which evaluate the
/// recorded unresolved candidates directly.
pub(super) fn addition_candidates(language: &str, path: &str) -> Option<Vec<String>> {
    match language {
        "python" => {
            // From-imports record the parent as their unresolved candidate.
            let module = python_module_candidate(path)?;
            let parent = module.rsplit_once('.').map(|(base, _)| base);
            Some(
                std::iter::once(module.as_str())
                    .chain(parent)
                    .flat_map(lexicon::adapters::python::module_suffixes)
                    .map(str::to_owned)
                    .collect(),
            )
        }
        "rust" => rust_addition_candidates(path),
        "blood" => blood_addition_candidates(path),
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

pub(super) fn normalize_owner(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

/// Go: an added file satisfies an unresolved import when the recorded
/// candidate names its package directory or the file stem. Import paths end
/// in the package directory (`example.com/repo/internal/newpkg` ->
/// `internal/newpkg/foo.go`), so suffix matching on `/` boundaries is exact
/// enough to stay incremental for unrelated additions.
pub(super) fn go_addition_matches(
    candidate: &str,
    _importers: &BTreeSet<String>,
    added_path: &str,
) -> bool {
    let normalized = added_path.replace('\\', "/");
    let file = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
    let stem = file.strip_suffix(".go").unwrap_or(file);
    let pkg_dir = normalized
        .rsplit_once('/')
        .map(|(dir, _)| dir)
        .unwrap_or_default();
    (!pkg_dir.is_empty() && (candidate == pkg_dir || candidate.ends_with(&format!("/{pkg_dir}"))))
        || candidate == stem
}

const SCRIPT_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];

fn script_extless(path: &str) -> &str {
    SCRIPT_EXTENSIONS
        .iter()
        .find_map(|extension| path.strip_suffix(extension))
        .unwrap_or(path)
}

/// TypeScript/JavaScript: a recorded unresolved specifier hits the added file
/// when a relative specifier resolves to it from any importing file, or when
/// a bare/alias specifier (`@/utils/foo`) suffix-matches the added path.
/// External packages (`react`, `lodash`) share no `/`-boundary suffix with
/// repository paths, so they never force a full scan.
pub(super) fn script_addition_matches(
    candidate: &str,
    importers: &BTreeSet<String>,
    added_path: &str,
) -> bool {
    let added = added_path.replace('\\', "/");
    let specifier = strip_specifier_decorations(candidate);
    if specifier.starts_with('.') {
        importers.iter().any(|importer| {
            relative_specifier_matches(&resolve_relative(importer, specifier), &added)
        })
    } else {
        bare_specifier_matches(specifier, &added)
    }
}

/// Strip query/fragment and named-import decorations from a recorded
/// specifier. A leading `#` is a Node subpath-import sigil (`#config`), not
/// a fragment marker, so only `#...` after a real specifier is dropped.
/// Adapters record named-import candidates as `<specifier>:<name>`
/// (`./new:run`, `@/utils/foo:use`); the module specifier precedes `:`.
fn strip_specifier_decorations(candidate: &str) -> &str {
    let specifier = candidate.split('?').next().unwrap_or(candidate);
    let specifier = specifier
        .find('#')
        .filter(|index| *index > 0)
        .map(|index| &specifier[..index])
        .unwrap_or(specifier);
    let specifier = specifier.trim_end_matches('/');
    specifier.split(':').next().unwrap_or(specifier)
}

fn resolve_relative(importer: &str, specifier: &str) -> String {
    let mut parts: Vec<&str> = match importer.rsplit_once('/') {
        Some((dir, _)) => dir.split('/').collect(),
        None => Vec::new(),
    };
    for part in specifier.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn relative_specifier_matches(resolved: &str, added: &str) -> bool {
    let resolved_extless = script_extless(resolved);
    let added_extless = script_extless(added);
    resolved == added
        || resolved_extless == added_extless
        || added_extless == format!("{resolved_extless}/index")
}

fn bare_specifier_matches(specifier: &str, added: &str) -> bool {
    let added_extless = script_extless(added);
    let stem = added_extless.rsplit('/').next().unwrap_or(added_extless);
    // `src/utils/index.ts` also satisfies `@/utils` through its directory.
    let index_dir = (stem == "index").then(|| {
        added_extless
            .rsplit_once('/')
            .map(|(dir, _)| dir)
            .unwrap_or_default()
    });
    let suffix_match = |value: &str, tail: &str| {
        !tail.is_empty() && (value == tail || value.ends_with(&format!("/{tail}")))
    };
    let matches = |tail: &str| {
        suffix_match(added_extless, tail) || index_dir.is_some_and(|dir| suffix_match(dir, tail))
    };
    if matches(specifier) {
        return true;
    }
    // Alias roots resolve through tsconfig paths invisible to the index;
    // retry with the leading alias segment removed (`@/utils/foo` ->
    // `utils/foo`).
    if let Some((_, tail)) = specifier.split_once('/')
        && matches(tail)
    {
        return true;
    }
    // Subpath-import and paths-alias sigils (`#config`, `~/lib/x`, `@/x`,
    // `@config`) mark mappings whose residue must suffix-match the added
    // path. `@scope/pkg` is a scoped npm package and stays covered by the
    // `split_once` tail rule above.
    if let Some(residue) = alias_residue(specifier)
        && (matches(residue) || residue == stem)
    {
        return true;
    }
    specifier == stem
}

fn alias_residue(specifier: &str) -> Option<&str> {
    for prefix in ["#", "~/", "@/", "/"] {
        if let Some(rest) = specifier.strip_prefix(prefix) {
            return (!rest.is_empty()).then_some(rest);
        }
    }
    specifier
        .strip_prefix('@')
        .filter(|rest| !rest.is_empty() && !rest.contains('/'))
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
    use super::{
        Graph, addition_candidates, go_addition_matches, one_hop_closure, python_module_candidate,
        script_addition_matches,
    };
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
            Some(vec!["pkg.new".to_string(), "new".into(), "pkg".into()])
        );
        assert_eq!(
            addition_candidates("python", "pkg/new/__init__.py"),
            Some(vec!["pkg.new".to_string(), "new".into(), "pkg".into()])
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
    fn addition_candidates_fail_closed_for_unscoped_languages() {
        // `go`, `typescript`, and `javascript` do not use name-derived
        // candidate sets; `IndexReader::addition_hits_unresolved` evaluates
        // recorded unresolved candidates for them instead. Remaining
        // languages fail closed to a full-language scan.
        assert_eq!(addition_candidates("go", "pkg/sub/new.go"), None);
        assert_eq!(addition_candidates("typescript", "src/utils/foo.ts"), None);
        assert_eq!(
            addition_candidates("javascript", "src/utils/index.js"),
            None
        );
        assert_eq!(addition_candidates("csharp", "src/App.cs"), None);
        assert_eq!(addition_candidates("java", "src/App.java"), None);
        assert_eq!(addition_candidates("ruby", "app/models/user.rb"), None);
    }

    #[test]
    fn go_addition_matches_package_directory_suffix() {
        let no_importers = BTreeSet::new();
        let hit = |candidate: &str| {
            go_addition_matches(candidate, &no_importers, "internal/newpkg/foo.go")
        };
        assert!(hit("internal/newpkg"));
        assert!(hit("example.com/repo/internal/newpkg"));
        assert!(hit("foo"));
        assert!(!hit("example.com/repo/internal/otherpkg"));
        assert!(!hit("internal/newpkg-deep"));
        assert!(!hit("newpkg/sub"));
        // Root-level additions only match the file stem, never every package.
        let root_hit = |candidate: &str| go_addition_matches(candidate, &no_importers, "main.go");
        assert!(root_hit("main"));
        assert!(!root_hit("example.com/repo"));
    }

    #[test]
    fn script_addition_matches_relative_specifiers() {
        let importers = BTreeSet::from(["src/feature/app.ts".to_string()]);
        let hit =
            |candidate: &str| script_addition_matches(candidate, &importers, "src/shared/util.ts");
        assert!(hit("../shared/util"));
        assert!(hit("../shared/util.js"));
        assert!(hit("../shared/util.ts"));
        assert!(!hit("./util"));
        assert!(!hit("../other/util"));
        // Importer-relative resolution must anchor on each importer's dir.
        let deep = BTreeSet::from(["src/ui/pages/home.ts".to_string()]);
        assert!(script_addition_matches(
            "../../shared/util",
            &deep,
            "src/shared/util.ts"
        ));
        assert!(!script_addition_matches(
            "../shared/util",
            &deep,
            "src/shared/util.ts"
        ));
    }

    #[test]
    fn script_addition_matches_directory_index_and_js_mapping() {
        let importers = BTreeSet::from(["src/app.ts".to_string()]);
        let added = "src/dir/index.ts";
        assert!(script_addition_matches("./dir", &importers, added));
        assert!(script_addition_matches("./dir/", &importers, added));
        assert!(script_addition_matches("./dir/index", &importers, added));
        assert!(script_addition_matches("./dir/index.js", &importers, added));
        assert!(!script_addition_matches("./dir/other", &importers, added));
    }

    #[test]
    fn script_addition_matches_alias_sigils() {
        let importers = BTreeSet::new();
        // Node subpath imports and tsconfig alias prefixes keep their sigil
        // and suffix-match the added path.
        assert!(script_addition_matches(
            "#config",
            &importers,
            "src/config.ts"
        ));
        assert!(script_addition_matches(
            "@config",
            &importers,
            "src/config.ts"
        ));
        assert!(script_addition_matches(
            "~/lib/fmt",
            &importers,
            "src/lib/fmt.ts"
        ));
        assert!(script_addition_matches(
            "#/lib/fmt",
            &importers,
            "src/lib/fmt.ts"
        ));
        // Named-import decoration still applies after the sigil.
        assert!(script_addition_matches(
            "#config:load",
            &importers,
            "src/config.ts"
        ));
        // Queries/fragments strip; a leading `#` survives.
        assert!(script_addition_matches(
            "#config?x=1",
            &importers,
            "src/config.ts"
        ));
        assert!(!script_addition_matches(
            "#config",
            &importers,
            "src/other.ts"
        ));
        // Scoped npm names keep the conservative `/`-tail behavior.
        assert!(script_addition_matches(
            "@scope/pkg",
            &importers,
            "src/pkg.ts"
        ));
        assert!(!script_addition_matches(
            "@scope/pkg",
            &importers,
            "src/other.ts"
        ));
    }

    #[test]
    fn script_addition_matches_bare_aliases_but_not_packages() {
        let importers = BTreeSet::from(["src/app.ts".to_string()]);
        let added = "src/utils/foo.ts";
        assert!(script_addition_matches("@/utils/foo", &importers, added));
        assert!(script_addition_matches("utils/foo", &importers, added));
        assert!(script_addition_matches("foo", &importers, added));
        assert!(!script_addition_matches("react", &importers, added));
        assert!(!script_addition_matches("lodash", &importers, added));
        assert!(!script_addition_matches("@/utils/bar", &importers, added));
        assert!(!script_addition_matches("src", &importers, added));
        // Directory-index additions satisfy aliases for the directory.
        assert!(script_addition_matches(
            "@/utils",
            &importers,
            "src/utils/index.ts"
        ));
        assert!(!script_addition_matches(
            "utils",
            &importers,
            "src/utils/helper.ts"
        ));
        // Query/hash suffixes are stripped before matching.
        assert!(!script_addition_matches(
            "react?dev",
            &importers,
            "src/feature/widget.ts"
        ));
    }
}
