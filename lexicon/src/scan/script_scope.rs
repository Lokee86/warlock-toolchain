use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const SCRIPT_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs"];

const SKIP_DIRECTORIES: &[&str] = &[
    ".git",
    ".lexicon",
    ".warlock",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
];

/// Stage the local relative-import closure of changed TypeScript/JavaScript
/// files: a scoped adapter can only re-derive an `imports` edge when the
/// imported file exists inside the temporary repository. The walk is
/// transitive because a staged local import has imports of its own, and the
/// visited set terminates on cycles.
pub(super) fn changed_context(
    source_root: &Path,
    changed_files: &[String],
) -> Result<Vec<String>, std::io::Error> {
    let mut selected = BTreeSet::new();
    let mut frontier: Vec<String> = Vec::new();
    for path in changed_files {
        let path = path.replace('\\', "/");
        if !path.is_empty() && selected.insert(path.clone()) {
            frontier.push(path);
        }
    }
    while let Some(path) = frontier.pop() {
        let absolute = source_root.join(path_from_slash(&path));
        if !absolute.is_file() {
            continue;
        }
        for specifier in relative_specifiers(&fs::read_to_string(&absolute)?) {
            for resolved in resolve_relative(source_root, &path, &specifier) {
                if selected.insert(resolved.clone()) {
                    frontier.push(resolved);
                }
            }
        }
    }
    Ok(selected.into_iter().collect())
}

/// Whether the repository defines TypeScript/JavaScript import aliases that
/// the dependency index cannot see: `compilerOptions.paths` in a
/// `tsconfig*.json`/`jsconfig*.json`, or `imports` in a `package.json`.
/// Additions in such a repository fail closed because an unresolved bare
/// specifier may be a mapped alias for the new file.
pub(super) fn has_import_aliases(source_root: &Path) -> bool {
    let mut stack = vec![source_root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() {
                if !SKIP_DIRECTORIES.contains(&name.as_ref()) {
                    stack.push(path);
                }
                continue;
            }
            let is_tsconfig = name.ends_with(".json")
                && (name.starts_with("tsconfig") || name.starts_with("jsconfig"));
            if is_tsconfig && config_has_paths(&path) {
                return true;
            }
            if name == "package.json" && package_has_imports(&path) {
                return true;
            }
        }
    }
    false
}

fn config_has_paths(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return text.contains("\"paths\"");
    };
    value
        .get("compilerOptions")
        .and_then(|options| options.get("paths"))
        .and_then(serde_json::Value::as_object)
        .is_some_and(|paths| !paths.is_empty())
}

fn package_has_imports(path: &Path) -> bool {
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return false;
    };
    value
        .get("imports")
        .and_then(serde_json::Value::as_object)
        .is_some_and(|imports| !imports.is_empty())
}

/// Relative specifiers (`./x`, `../x`) in `import`/`export ... from`,
/// `import("x")`, and `require("x")` positions. Scanning raw text may
/// over-include commented-out imports, which is safe: extra staged files
/// never change adapter output.
fn relative_specifiers(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        let quote = bytes[index];
        if !matches!(quote, b'\'' | b'"' | b'`') {
            index += 1;
            continue;
        }
        let start = index + 1;
        let mut end = start;
        while end < bytes.len() && bytes[end] != quote && bytes[end] != b'\n' {
            end += 1;
        }
        if end < bytes.len() && bytes[end] == quote && is_import_position(&text[..index]) {
            let specifier = &text[start..end];
            if specifier.starts_with('.') {
                found.push(specifier.to_owned());
            }
        }
        index = end + 1;
    }
    found
}

fn is_import_position(prefix: &str) -> bool {
    let tail = prefix.trim_end();
    if let Some(head) = tail.strip_suffix('(') {
        return ends_keyword(head.trim_end(), "import") || ends_keyword(head.trim_end(), "require");
    }
    ends_keyword(tail, "from") || ends_keyword(tail, "import")
}

fn ends_keyword(tail: &str, keyword: &str) -> bool {
    tail.strip_suffix(keyword).is_some_and(|before| {
        before
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '$'))
    })
}

fn resolve_relative(source_root: &Path, importer: &str, specifier: &str) -> Vec<String> {
    let mut parts: Vec<&str> = importer
        .rsplit_once('/')
        .map(|(dir, _)| dir.split('/').collect())
        .unwrap_or_default();
    for part in specifier.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    let base = parts.join("/");
    if base.is_empty() {
        return Vec::new();
    }
    let mut candidates = vec![base.clone()];
    // ESM `.js`-style specifiers map onto TypeScript source extensions.
    for (mapped, ts) in [
        (".js", ".ts"),
        (".jsx", ".tsx"),
        (".mjs", ".mts"),
        (".cjs", ".cts"),
    ] {
        if let Some(stem) = base.strip_suffix(mapped) {
            candidates.push(format!("{stem}{ts}"));
        }
    }
    let stem = script_extless(&base);
    for ext in SCRIPT_EXTENSIONS {
        candidates.push(format!("{stem}{ext}"));
    }
    for ext in SCRIPT_EXTENSIONS {
        candidates.push(format!("{base}/index{ext}"));
        if stem != base {
            candidates.push(format!("{stem}/index{ext}"));
        }
    }
    candidates
        .into_iter()
        .filter(|candidate| source_root.join(path_from_slash(candidate)).is_file())
        .collect()
}

fn script_extless(path: &str) -> &str {
    SCRIPT_EXTENSIONS
        .iter()
        .find_map(|extension| path.strip_suffix(extension))
        .unwrap_or(path)
}

fn path_from_slash(value: &str) -> PathBuf {
    value.split('/').collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDirectory {
        path: PathBuf,
    }

    impl TempDirectory {
        fn new(name: &str) -> Self {
            static SEQUENCE: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "lexicon-script-scope-{name}-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn write(&self, relative: &str, content: &str) {
            let path = self
                .path
                .join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }

    impl Drop for TempDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn changed_context_stages_transitive_relative_imports() {
        let directory = TempDirectory::new("script-scope");
        let root = directory.path.clone();
        fs::create_dir_all(root.join("src/lib")).unwrap();
        directory.write("src/util.ts", "export const u = 1;\n");
        directory.write("src/lib/leaf.ts", "export const l = 2;\n");
        directory.write("src/unrelated.ts", "export const n = 3;\n");

        // Neither file exists yet, so nothing new is staged.
        let context = changed_context(
            &root,
            &["src/app.ts".to_owned(), "src/widget.ts".to_owned()],
        )
        .unwrap();
        assert_eq!(context, vec!["src/app.ts", "src/widget.ts"]);

        // `import ... from` and `require` positions resolve relative files
        // and follow their own imports transitively.
        directory.write(
            "src/widget.ts",
            "import { u } from './util';\nconst l = require('./lib/leaf');\nexport const w = u + l;\n",
        );
        directory.write(
            "src/util.ts",
            "import { l } from './lib/leaf';\nexport const u = l;\n",
        );
        let context = changed_context(&root, &["src/widget.ts".to_owned()]).unwrap();
        assert_eq!(
            context,
            vec!["src/lib/leaf.ts", "src/util.ts", "src/widget.ts"]
        );

        // `.js` specifiers resolve onto `.ts` sources.
        directory.write(
            "src/app.ts",
            "import { u } from './util.js';\nexport const a = u;\n",
        );
        let context = changed_context(&root, &["src/app.ts".to_owned()]).unwrap();
        assert_eq!(
            context,
            vec!["src/app.ts", "src/lib/leaf.ts", "src/util.ts"]
        );

        // `./dir` resolves to `dir/index.<ext>` and cycles terminate.
        fs::create_dir_all(root.join("src/dir")).unwrap();
        directory.write(
            "src/dir/index.ts",
            "import { u } from '../util';\nexport const d = u;\n",
        );
        directory.write("src/app.ts", "export * from './dir';\n");
        let context = changed_context(&root, &["src/app.ts".to_owned()]).unwrap();
        assert_eq!(
            context,
            vec![
                "src/app.ts",
                "src/dir/index.ts",
                "src/lib/leaf.ts",
                "src/util.ts"
            ]
        );
    }

    #[test]
    fn has_import_aliases_detects_tsconfig_paths_and_package_imports() {
        let directory = TempDirectory::new("script-aliases");
        let root = directory.path.clone();
        assert!(!has_import_aliases(&root));

        directory.write("package.json", "{}");
        directory.write("tsconfig.json", r#"{"compilerOptions": {"strict": true}}"#);
        assert!(!has_import_aliases(&root));

        directory.write(
            "tsconfig.json",
            r#"{"compilerOptions": {"paths": {"@/*": ["src/*"]}}}"#,
        );
        assert!(has_import_aliases(&root));

        directory.write("tsconfig.json", r#"{"compilerOptions": {}}"#);
        directory.write(
            "package.json",
            r##"{"imports": {"#config": "./src/config.js"}}"##,
        );
        assert!(has_import_aliases(&root));
    }
}
