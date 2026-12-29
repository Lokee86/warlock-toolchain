use std::path::{Path, PathBuf};

use crate::managed::config::selected_state_root;

pub fn resolve_repository(
    explicit: Option<&str>,
    base: Option<&str>,
) -> Result<(PathBuf, PathBuf), String> {
    let (root, state) = locate(explicit, base, false)?;
    if state.join("config.json").is_file() {
        crate::managed::config::verify_repository(&root, &state).map_err(|e| e.to_string())?;
    }
    Ok((root, state))
}

pub fn init_repository(
    explicit: Option<&str>,
    base: Option<&str>,
) -> Result<(PathBuf, PathBuf), String> {
    locate(explicit, base, true)
}

fn locate(
    explicit: Option<&str>,
    base: Option<&str>,
    init: bool,
) -> Result<(PathBuf, PathBuf), String> {
    let selected = base.map(Path::new);
    let resolve = |dir: &Path| {
        let root = absolute_directory(dir)?;
        let state = selected_state_root(&root, selected)?;
        Ok((root, state))
    };
    if let Some(path) = explicit.filter(|v| !v.is_empty()) {
        return resolve(Path::new(path));
    }
    let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
    if selected.is_some() || std::env::var_os("ARCANA_STATE_DIR").is_some_and(|v| !v.is_empty()) {
        return resolve(&cwd);
    }
    let mut configured = None;
    for root in cwd.ancestors() {
        let path = crate::managed::config_path(root);
        if path
            .try_exists()
            .map_err(|error| format!("find Arcana configuration: {error}"))?
            && configured.replace(root).is_some()
        {
            return Err("invalid Arcana state selection: multiple configured repository roots. Use --repo to select the trusted checkout".into());
        }
    }
    match configured {
        Some(root) => resolve(root),
        None if init => resolve(&cwd),
        None => Err(format!(
            "Arcana repository not found from {}. Use --repo or run arcana init",
            cwd.display()
        )),
    }
}

pub fn repo_only(command: &str, args: &[String]) -> Result<(PathBuf, PathBuf), String> {
    let mut parser = super::args::Parser::new(args);
    let mut repository = None;
    while let Some(arg) = parser.next() {
        match arg {
            "repo" => repository = Some(parser.value("--repo")?),
            "state" => parser.set_state()?,
            _ => return Err(format!("unknown {command} option {arg:?}")),
        }
    }
    parser.finish()?;
    resolve_repository(repository, parser.state)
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
