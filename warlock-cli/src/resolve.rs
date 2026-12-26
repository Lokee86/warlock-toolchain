use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[derive(Debug, Clone, Default)]
pub struct ToolResolver {
    pub bundle: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTool {
    pub name: &'static str,
    pub path: PathBuf,
}

impl ToolResolver {
    pub fn new(bundle: Option<PathBuf>) -> Self {
        let bundle = bundle.or_else(|| {
            env::var_os("WARLOCK_BUNDLE")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        });
        Self { bundle }
    }

    pub fn resolve(&self, tool: &'static str) -> Result<ResolvedTool, String> {
        let file = executable_name(tool);
        if let Some(bundle) = &self.bundle {
            for candidate in [bundle.join("bin").join(&file), bundle.join(&file)] {
                if candidate.is_file() {
                    return Ok(ResolvedTool {
                        name: tool,
                        path: candidate,
                    });
                }
            }
            return Err(format!(
                "missing bundled `{tool}` under `{}` (checked `bin/{file}` and `{file}`)",
                bundle.display()
            ));
        }

        if let Ok(current) = env::current_exe()
            && let Some(dir) = current.parent()
        {
            let sibling = dir.join(&file);
            if sibling.is_file() {
                return Ok(ResolvedTool {
                    name: tool,
                    path: sibling,
                });
            }
        }

        if let Some(found) = find_on_path(&file) {
            return Ok(ResolvedTool {
                name: tool,
                path: found,
            });
        }

        Err(format!(
            "could not locate `{tool}` alongside `warlock` or on PATH; pass `--bundle <path>` or run `warlock doctor`"
        ))
    }

    pub fn run_inherit(&self, tool: &'static str, args: &[OsString]) -> Result<i32, String> {
        let resolved = self.resolve(tool)?;
        let status = Command::new(&resolved.path)
            .args(args)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .status()
            .map_err(|err| format!("failed to launch `{}`: {err}", resolved.path.display()))?;
        Ok(status.code().unwrap_or(1))
    }

    pub fn run_capture(&self, tool: &'static str, args: &[OsString]) -> Result<Output, String> {
        let resolved = self.resolve(tool)?;
        Command::new(&resolved.path)
            .args(args)
            // Captured children must not draw their own progress: `warlock`
            // renders step progress on stderr for captured subprocesses.
            .env("WARLOCK_NO_PROGRESS", "1")
            .output()
            .map_err(|err| format!("failed to launch `{}`: {err}", resolved.path.display()))
    }
}

pub fn executable_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    }
}

fn find_on_path(file: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn detect_pitlord_policy(repo: &Path) -> Option<PathBuf> {
    let candidates = [
        repo.join("tools").join("pitlord").join("policy.json"),
        repo.join("tools").join("pitlord").join("policy.toml"),
        repo.join(".warlock").join("pitlord").join("policy.json"),
        repo.join(".warlock").join("pitlord").join("policy.toml"),
        repo.join("pitlord.json"),
        repo.join("pitlord.toml"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}
