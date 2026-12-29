use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use rustpython_parser::{Mode, Parse, Tok, ast, lexer::lex};

use super::discovery::module_name;
use super::resolve::imports::absolute_module;

pub(super) fn module_suffixes(name: &str) -> impl Iterator<Item = &str> {
    std::iter::once(name).chain(name.match_indices('.').map(|(i, _)| &name[i + 1..]))
}

/// Stage all local import candidates, including tied suffixes and package
/// initializers. Resolving against just one candidate can invent a binding.
pub fn expand_context(
    root: &Path,
    available: &BTreeSet<String>,
    selected: &mut BTreeSet<String>,
) -> std::io::Result<()> {
    let repository = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("repository");
    let mut modules: HashMap<String, Vec<&String>> = HashMap::new();
    for path in available {
        let name = module_name(repository, path);
        for suffix in module_suffixes(&name) {
            modules.entry(suffix.to_owned()).or_default().push(path);
        }
    }
    let mut pending: Vec<_> = available.intersection(selected).cloned().collect();
    while let Some(path) = pending.pop() {
        let mut include = |candidate: &str| {
            if available.contains(candidate) && selected.insert(candidate.to_owned()) {
                pending.push(candidate.to_owned());
            }
        };
        for parent in Path::new(&path).ancestors().skip(1) {
            let init = parent.join("__init__.py");
            include(&init.to_string_lossy().replace('\\', "/"));
        }
        let bytes = fs::read(root.join(&path))?;
        let Ok(source) = std::str::from_utf8(&bytes) else {
            continue;
        };
        let module = module_name(repository, &path);
        let is_package = path == "__init__.py" || path.ends_with("/__init__.py");
        for name in imported_modules(source, &module, is_package) {
            if let Some(matches) = modules.get(&name) {
                for candidate in matches {
                    include(candidate);
                }
            }
        }
    }
    Ok(())
}

// Let RustPython recognize strings, continuations and logical line endings.
// Parse only imports here. The extractor handles the rest of each source file.
fn imported_modules(source: &str, module: &str, is_package: bool) -> BTreeSet<String> {
    let mut modules = BTreeSet::new();
    if !source.contains("import") {
        return modules;
    }
    let mut start = None;
    for token in lex(source, Mode::Module) {
        let Ok((token, range)) = token else { break };
        match token {
            Tok::From | Tok::Import if start.is_none() => start = Some(range.start().to_usize()),
            Tok::Semi | Tok::Newline | Tok::EndOfFile => {
                let Some(first) = start.take() else { continue };
                let statement = &source[first..range.start().to_usize().min(source.len())];
                match ast::Stmt::parse(statement, module) {
                    Ok(ast::Stmt::Import(value)) => {
                        modules.extend(value.names.into_iter().map(|alias| alias.name.to_string()));
                    }
                    Ok(ast::Stmt::ImportFrom(value)) => {
                        let target = value.module.as_deref().unwrap_or_default();
                        let level = value.level.map_or(0, |level| level.to_u32());
                        let base = absolute_module(module, is_package, level, target);
                        for alias in value.names {
                            if alias.name.as_str() != "*" {
                                modules.insert(if base.is_empty() {
                                    alias.name.to_string()
                                } else {
                                    format!("{base}.{}", alias.name)
                                });
                            }
                        }
                        if !base.is_empty() {
                            modules.insert(base);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    modules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_import_modules() {
        let modules = imported_modules("from .b import x\nfrom ..b import y", "pkg.sub.a", false);
        assert_eq!(
            modules,
            ["pkg.sub.b", "pkg.sub.b.x", "pkg.b", "pkg.b.y"]
                .map(String::from)
                .into()
        );
    }
}
