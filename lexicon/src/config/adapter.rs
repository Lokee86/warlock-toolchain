use std::path::{Path, PathBuf};

pub fn find_adapter_root(repository: &Path, explicit: Option<&Path>) -> Result<PathBuf, String> {
    let executable = std::env::current_exe().ok();
    let current = std::env::current_dir().ok();
    find_adapter_root_from(
        repository,
        explicit,
        std::env::var_os("LEXICON_ADAPTERS")
            .map(PathBuf::from)
            .as_deref(),
        executable.as_deref(),
        current.as_deref(),
    )
}

pub fn find_adapter_root_from(
    repository: &Path,
    explicit: Option<&Path>,
    environment: Option<&Path>,
    executable: Option<&Path>,
    current: Option<&Path>,
) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    push_candidate(&mut candidates, explicit);
    push_candidate(&mut candidates, environment);
    if let Some(executable) = executable.and_then(Path::parent) {
        candidates.push(executable.join("adapters"));
        candidates.push(executable.join("..").join("adapters"));
        candidates.push(
            executable
                .join("..")
                .join("..")
                .join("lexicon")
                .join("adapters"),
        );
    }
    candidates.push(repository.join("adapters"));
    candidates.push(repository.join("lexicon").join("adapters"));
    if let Some(current) = current {
        candidates.push(current.join("adapters"));
        candidates.push(current.join("lexicon").join("adapters"));
    }
    if let Some(data_dir) = user_warlock_adapters_dir() {
        candidates.push(data_dir);
    }

    for candidate in candidates {
        let absolute = absolute(&candidate)?;
        if is_adapter_root(&absolute) {
            return Ok(absolute);
        }
    }
    if let Some(explicit) = explicit
        && !explicit.as_os_str().is_empty()
    {
        return Err(format!(
            "adapter root not found at {}; use --adapters or LEXICON_ADAPTERS",
            explicit.display()
        ));
    }
    // Built-in Rust adapters (Python, Rust, Java, Kotlin, GDScript, Ruby, C/C++)
    // do not require an external adapter directory.
    Ok(repository.join(".warlock").join("lexicon").join("adapters"))
}

fn is_adapter_root(path: &Path) -> bool {
    path.is_dir()
        && (path.join("python").is_dir()
            || path.join("csharp").is_dir()
            || path.join("go-semantic").is_dir()
            || path.join("typescript").is_dir())
}

fn user_warlock_adapters_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join("warlock").join("adapters"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".local").join("share"))
            })
            .map(|dir| dir.join("warlock").join("adapters"))
    }
}

fn push_candidate(candidates: &mut Vec<PathBuf>, value: Option<&Path>) {
    if let Some(value) = value
        && !value.as_os_str().is_empty()
    {
        candidates.push(value.to_path_buf());
    }
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(super::path::clean_path(path));
    }
    std::env::current_dir()
        .map(|current| super::path::clean_path(&current.join(path)))
        .map_err(|error| error.to_string())
}
