mod fingerprint;
#[cfg(test)]
mod tests;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{AdapterError, AdapterMode, AdapterRequest, Analysis, LanguageAdapter};

pub const ADAPTER_VERSION: &str = "0.3.0";

const EXECUTABLE_ENVIRONMENT: &str = "LEXICON_CSHARP_ADAPTER";

#[derive(Debug, Clone)]
pub struct CSharpAdapter {
    executable: PathBuf,
}

impl CSharpAdapter {
    pub(crate) fn new(adapter_root: &Path) -> Self {
        let executable = std::env::var_os(EXECUTABLE_ENVIRONMENT)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| adapter_root.join("csharp").join(packaged_executable_name()));
        Self { executable }
    }

    pub fn with_executable(executable: impl Into<PathBuf>) -> Self {
        Self {
            executable: executable.into(),
        }
    }

    fn selected_executable(&self) -> PathBuf {
        if self.executable.is_file()
            && let Ok(path) = std::path::absolute(&self.executable)
        {
            return path;
        }
        super::fingerprint::find_executable(&self.executable)
            .unwrap_or_else(|| self.executable.clone())
    }

    fn verify_executable(&self) -> Result<PathBuf, AdapterError> {
        let executable = self.selected_executable();
        if !executable.is_file() {
            return Err(AdapterError::new(format!(
                "C# adapter executable not found: {}; build/install the packaged adapter or set {EXECUTABLE_ENVIRONMENT}",
                self.executable.display()
            )));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let metadata = std::fs::metadata(&executable).map_err(|error| {
                AdapterError::new(format!(
                    "inspect C# adapter executable {}: {error}",
                    self.executable.display()
                ))
            })?;
            if metadata.permissions().mode() & 0o111 == 0 {
                return Err(AdapterError::new(format!(
                    "C# adapter executable is not executable: {}; rebuild/reinstall the packaged adapter or set {EXECUTABLE_ENVIRONMENT}",
                    self.executable.display()
                )));
            }
        }
        Ok(executable)
    }

    fn command_arguments(&self, request: &AdapterRequest) -> Vec<OsString> {
        let mut arguments = vec![
            OsString::from("--repo"),
            request.repository.as_os_str().to_owned(),
            OsString::from("--output"),
            OsString::from("-"),
        ];
        if request.mode == AdapterMode::Incremental {
            for path in &request.changed_files {
                arguments.push(OsString::from("--changed-file"));
                arguments.push(OsString::from(normalize_path(path)));
            }
            for path in &request.removed_files {
                arguments.push(OsString::from("--removed-file"));
                arguments.push(OsString::from(normalize_path(path)));
            }
        }
        arguments
    }
}

pub fn verify_runtime_helper(adapter_root: &Path) -> Result<(), AdapterError> {
    CSharpAdapter::new(adapter_root)
        .verify_executable()
        .map(|_| ())
}

impl LanguageAdapter for CSharpAdapter {
    fn implementation_version(&self) -> &'static str {
        ADAPTER_VERSION
    }

    fn implementation_fingerprint(&self) -> String {
        fingerprint::implementation_fingerprint(ADAPTER_VERSION)
    }

    fn frontend_fingerprint(&self) -> Result<Option<String>, AdapterError> {
        let executable = self.selected_executable();
        let assembly = executable.with_extension("dll");
        let dependencies = executable.with_extension("deps.json");
        let runtime = executable.with_extension("runtimeconfig.json");
        super::fingerprint::frontend_files([
            ("executable", Some(executable.as_path())),
            ("assembly", Some(assembly.as_path())),
            ("dependencies", Some(dependencies.as_path())),
            ("runtime-config", Some(runtime.as_path())),
        ])
    }

    fn analyze(&self, request: &AdapterRequest) -> Result<Analysis, AdapterError> {
        self.analyze_with_cancel(request, &|| false)
    }

    fn analyze_with_cancel(
        &self,
        request: &AdapterRequest,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Analysis, AdapterError> {
        if request.language != "csharp" {
            return Err(AdapterError::new("C# adapter received another language"));
        }
        let executable = self.verify_executable()?;
        let mut command = Command::new(&executable);
        command
            .args(self.command_arguments(request))
            .current_dir(&request.repository);
        let inventory = source_inventory(&request.repository)?;
        command.arg("--inventory-stdin");
        let output =
            super::frontend::process::output_with_input(command, Some(inventory), cancelled)
                .map_err(|error| {
                    AdapterError::new(format!("start C# adapter {:?}: {error}", self.executable))
                })?;
        if !output.status.success() {
            return Err(AdapterError::new(format!(
                "C# adapter exited with {}{}",
                output.status,
                stderr_suffix(&output.stderr)
            )));
        }
        let stdout = String::from_utf8(output.stdout).map_err(|error| {
            AdapterError::new(format!("C# adapter output is not UTF-8: {error}"))
        })?;
        decode_output(&stdout)
    }
}

// Resolve Git-style exclusions once in Rust. Send paths over the existing
// frontend pipe instead of translating ignore patterns to a second dialect.
fn source_inventory(repo: &Path) -> Result<Vec<u8>, AdapterError> {
    let root = repo.canonicalize()?;
    let policy = crate::IgnorePolicy::load(&root)?;
    let mut pending = vec![root.clone()];
    let mut paths = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in policy.entries(&dir)? {
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            }
            if kind.is_dir()
                || (kind.is_file()
                    && entry.path().extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("cs") || e.eq_ignore_ascii_case("csproj")
                    }))
            {
                let path = entry.path();
                paths.push(normalize_path(
                    &path
                        .strip_prefix(&root)
                        .expect("walked repository")
                        .to_string_lossy(),
                ));
            }
        }
    }
    serde_json::to_vec(&paths).map_err(|e| AdapterError::new(e.to_string()))
}

fn packaged_executable_name() -> &'static str {
    if cfg!(windows) {
        "lexicon-csharp.exe"
    } else {
        "lexicon-csharp"
    }
}

fn decode_output(stdout: &str) -> Result<Analysis, AdapterError> {
    Analysis::parse_unvalidated(stdout)
        .map_err(|error| AdapterError::new(format!("decode C# adapter output: {error}")))
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/")
}

fn stderr_suffix(stderr: &[u8]) -> String {
    if stderr.is_empty() {
        return String::new();
    }
    const LIMIT: usize = 16 * 1024;
    let start = stderr.len().saturating_sub(LIMIT);
    let text = String::from_utf8_lossy(&stderr[start..]);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!(": {trimmed}")
    }
}
