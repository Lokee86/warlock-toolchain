use std::path::{Path, PathBuf};

pub fn find_adapter_root(repository: &Path, explicit: Option<&Path>) -> Result<PathBuf, String> {
    let executable = std::env::current_exe().ok();
    find_adapter_root_from(
        repository,
        explicit,
        std::env::var_os("LEXICON_ADAPTERS")
            .map(PathBuf::from)
            .as_deref(),
        executable.as_deref(),
        None,
    )
}

pub fn find_adapter_root_from(
    _repository: &Path,
    explicit: Option<&Path>,
    environment: Option<&Path>,
    executable: Option<&Path>,
    _current: Option<&Path>,
) -> Result<PathBuf, String> {
    if let Some(path) = explicit.or_else(|| environment.filter(|path| !path.as_os_str().is_empty()))
    {
        // Resolve native components before validating. A symlink followed by
        // ".." need not identify the lexically cleaned directory.
        if !path.as_os_str().is_empty()
            && let Ok(resolved) = path.canonicalize()
            && is_adapter_root(&resolved)
        {
            if resolved.to_str().is_none() {
                return Err("adapter root cannot be stored as UTF-8".into());
            }
            return Ok(resolved);
        }
        return Err(format!(
            "adapter root not found at {}; use --adapters or LEXICON_ADAPTERS",
            path.display()
        ));
    }
    // Never authorize external helpers from the checkout or working directory.
    let bin = executable
        .filter(|path| path.is_absolute())
        .and_then(Path::parent)
        .ok_or_else(|| {
            "cannot locate Lexicon executable; use --adapters or LEXICON_ADAPTERS".to_string()
        })?;
    let adjacent = bin.join("adapters");
    let sibling = super::path::clean_path(&bin.join("../adapters"));
    if !is_adapter_root(&adjacent) && is_adapter_root(&sibling) {
        return Ok(sibling);
    }
    // Native analysis needs no payload. Keep the trusted install path for
    // later scans, even if helpers have not been installed yet.
    Ok(adjacent)
}

fn is_adapter_root(path: &Path) -> bool {
    path.is_dir()
        && (path.join("python").is_dir()
            || path.join("csharp").is_dir()
            || path.join("go-semantic").is_dir()
            || path.join("typescript").is_dir())
}
