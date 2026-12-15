use std::path::{Path, PathBuf};

pub fn resolve_repository(explicit: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path) = explicit.filter(|value| !value.is_empty()) {
        return absolute_directory(Path::new(path));
    }
    let current = std::env::current_dir().map_err(|error| error.to_string())?;
    discover_repository(&current)?.ok_or_else(|| {
        format!(
            "Lexicon repository not found from {}. Use --repo or run lexicon init",
            current.display()
        )
    })
}

pub fn init_repository(explicit: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path) = explicit.filter(|value| !value.is_empty()) {
        return absolute_directory(Path::new(path));
    }
    let current = std::env::current_dir().map_err(|error| error.to_string())?;
    match discover_repository(&current)? {
        Some(root) => Ok(root),
        None => absolute_directory(&current),
    }
}

fn discover_repository(start: &Path) -> Result<Option<PathBuf>, String> {
    let start = absolute_directory(start)?;
    let mut selected = None;
    let fixed_store =
        std::env::var_os("LEXICON_STATE_DIR").is_some_and(|p| Path::new(&p).is_absolute());
    for root in start.ancestors() {
        let config = lexicon::config_path(root);
        if config
            .try_exists()
            .map_err(|error| format!("find Lexicon configuration: {error}"))?
        {
            if selected.is_some() {
                return Err("invalid Lexicon state selection: multiple configured repository roots. Use --repo to select the trusted checkout".into());
            }
            selected = Some(root.to_owned());
        }
        // An absolute override refers to the same file at every level.
        if fixed_store {
            break;
        }
    }
    Ok(selected)
}

fn absolute_directory(path: &Path) -> Result<PathBuf, String> {
    let value = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| error.to_string())?
            .join(path)
    };
    let value = value
        .canonicalize()
        .map_err(|error| format!("resolve repository {}: {error}", path.display()))?;
    if !value.is_dir() {
        return Err(format!(
            "repository is not a directory: {}",
            value.display()
        ));
    }
    Ok(value)
}
