//! Prepare, review and apply edits with caller-selected verification.

mod checkout;
mod checks;
mod outcome;
mod request;

use std::path::Path;
use std::time::Duration;

use checkout::{Checkout, Original, Pass};
pub use outcome::Failure;
use outcome::{Result, receipt};
pub use request::MAX_REQUEST_BYTES;
use request::{Edit, Request};
use serde_json::{Value, json};

pub const CHECK_TIMEOUT: Duration = Duration::from_secs(300);

struct Target {
    path: String,
    original: Option<Original>,
    text: String,
}

/// One reviewed, single-use batch bound to its checkout.
pub struct Prepared {
    checkout: Checkout,
    request: Request,
    targets: Vec<Target>,
    #[cfg(target_os = "macos")]
    launcher: Option<checks::Launcher>,
}

pub fn prepare(root: &Path, request: &Value) -> Result<Prepared> {
    let bytes = serde_json::to_vec(request).map_err(|_| Failure::invalid("Invalid JSON."))?;
    prepare_bytes(root, &bytes)
}

pub fn prepare_bytes(root: &Path, bytes: &[u8]) -> Result<Prepared> {
    prepare_inner(root, bytes, None)
}

/// Select a trusted launcher for an embedded macOS host. Never derive this
/// path from an agent request or an untrusted checkout.
pub fn prepare_with_launcher(root: &Path, request: &Value, launcher: &Path) -> Result<Prepared> {
    let bytes = serde_json::to_vec(request).map_err(|_| Failure::invalid("Invalid JSON."))?;
    prepare_inner(root, &bytes, Some(launcher))
}

pub fn prepare_bytes_with_launcher(root: &Path, bytes: &[u8], launcher: &Path) -> Result<Prepared> {
    prepare_inner(root, bytes, Some(launcher))
}

fn prepare_inner(root: &Path, bytes: &[u8], launcher: Option<&Path>) -> Result<Prepared> {
    #[cfg(not(target_os = "macos"))]
    let _ = launcher;
    let request = Request::parse(bytes)?;
    let checkout = Checkout::open(root)?;
    let mut call = Prepared {
        checkout,
        request,
        targets: Vec::new(),
        #[cfg(target_os = "macos")]
        launcher: None,
    };
    call.prepare_edits()?;
    call.check_directories(Pass::Prepare)?;
    #[cfg(target_os = "linux")]
    if call.runs_commands() {
        call.checkout.pin_cwd(".")?;
    }
    #[cfg(target_os = "macos")]
    if call.runs_commands() {
        call.launcher = Some(checks::Launcher::new(launcher, &call.checkout.path)?);
    }
    Ok(call)
}

impl Prepared {
    fn prepare_edits(&mut self) -> Result<()> {
        let edits = self.request.edits();
        let mut seen = std::collections::BTreeSet::new();
        let mut total = 0;
        for edit in edits {
            let path = edit.path();
            if self.targets.iter().any(|file| file.path == path) {
                continue;
            }
            let changes: Vec<_> = edits.iter().filter(|e| e.path() == path).collect();
            let (original, text) = match self.checkout.inspect(path, Pass::Prepare)? {
                None => {
                    let [Edit::Create { create, .. }] = changes.as_slice() else {
                        return Err(Failure::conflict(
                            path,
                            "Missing target or duplicate creation",
                        ));
                    };
                    (None, create.clone())
                }
                Some((_, original, _)) if !seen.insert(original.id) => {
                    return Err(Failure::conflict(path, "Two paths name the same file"));
                }
                Some((_, original, text)) => (Some(original), replace(path, &text, &changes)?),
            };
            total += text.len();
            if text.len() > 16 * 1024 * 1024 || total > 64 * 1024 * 1024 {
                return Err(Failure::invalid(
                    "Limit output to 16 MiB per file and 64 MiB per batch.",
                ));
            }
            self.targets.push(Target {
                path: path.to_owned(),
                original,
                text,
            });
        }
        Ok(())
    }

    fn check_directories(&mut self, pass: Pass<'_>) -> Result<()> {
        for check in self.request.checks() {
            let prefix = format!("{}/", check.cwd);
            let planned = self
                .targets
                .iter()
                .any(|file| file.path.starts_with(&prefix));
            self.checkout.cwd(&check.cwd, pass, planned)?;
        }
        Ok(())
    }

    pub fn runs_commands(&self) -> bool {
        !self.request.checks().is_empty()
    }

    pub fn review(&self) -> Value {
        let mut review = json!(&self.request);
        review["checkout"] = json!(self.checkout.path);
        review["targets"] = Value::Array(
            self.targets
                .iter()
                .map(|file| {
                    json!({"path":file.path,"before_sha256":file.original.as_ref().map(|o| &o.hash),
                "after_sha256":checkout::hash(&file.text)})
                })
                .collect(),
        );
        review
    }

    /// The host must approve this exact review and enforce its sandbox for the
    /// entire operation, including child processes. Recheck its live grant often.
    pub fn execute(
        self,
        authorized: impl Fn() -> bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        self.execute_with_timeout(authorized, cancelled, CHECK_TIMEOUT)
    }

    pub fn execute_with_timeout(
        mut self,
        authorized: impl Fn() -> bool,
        cancelled: impl Fn() -> bool,
        timeout: Duration,
    ) -> Result<Value> {
        if self.runs_commands() && timeout.is_zero() {
            return Err(Failure::invalid("A positive check timeout is required."));
        }
        let guard = || {
            if cancelled() {
                Err(Failure::new("cancelled", "Call cancelled.".into()))
            } else if !authorized() {
                Err(Failure::new(
                    "access_denied",
                    "Authorization missing or revoked.".into(),
                ))
            } else {
                Ok(())
            }
        };
        let count = self.targets.len();
        let checks = self.request.checks().len();
        self.validate(&guard)
            .map_err(|e| self.write_failure(e, 0, false, "validate"))?;
        for (idx, target) in self.targets.iter().enumerate() {
            let mut file = guard()
                .and_then(|_| target.open(&mut self.checkout, &guard))
                .map_err(|e| self.write_failure(e, idx, false, "apply"))?;
            let created = target.original.is_none();
            checkout::prepare_write(&target.path, &mut file)
                .map_err(|e| self.write_failure(e, idx, created, "apply"))?;
            // Callback-free check: do not invoke authorized() here so a final
            // grant callback cannot clobber an intervening save.
            if !created && cancelled() {
                return Err(self.write_failure(
                    Failure::new("cancelled", "Call cancelled.".into()),
                    idx,
                    false,
                    "apply",
                ));
            }
            checkout::write(&target.path, file, &target.text)
                .map_err(|e| self.write_failure(e, idx, true, "apply"))?;
        }
        if checks == 0 {
            return self.verify_write(&guard);
        }
        checks::run(
            &mut self.checkout,
            self.request.checks(),
            &guard,
            timeout,
            receipt(count, checks, "passed"),
            #[cfg(target_os = "macos")]
            self.launcher.as_ref().expect("prepared launcher"),
        )
    }

    fn validate(&mut self, guard: &dyn Fn() -> Result<()>) -> Result<()> {
        guard()?;
        #[cfg(target_os = "macos")]
        if let Some(launcher) = &self.launcher {
            launcher.verify().map_err(|_| Failure::stale("launcher"))?;
        }
        self.check_directories(Pass::Validate)?;
        for target in &self.targets {
            target.current(&mut self.checkout, Pass::Validate)?;
        }
        Ok(())
    }

    fn write_failure(
        &self,
        mut e: Failure,
        complete: usize,
        uncertain: bool,
        phase: &str,
    ) -> Failure {
        e.result = receipt(complete, self.request.checks().len(), "not_run");
        e.result["phase"] = json!(phase);
        if complete != 0 || uncertain {
            e.result["write"] = json!("partial");
            e.result["outcomes"] = Value::Array(
                self.targets
                    .iter()
                    .enumerate()
                    .map(|(i, file)| {
                        let status = if i < complete {
                            "written"
                        } else if i == complete && uncertain {
                            "uncertain"
                        } else {
                            "untouched"
                        };
                        json!({"path":file.path,"status":status})
                    })
                    .collect(),
            );
        }
        e
    }

    fn verify_write(&mut self, guard: &dyn Fn() -> Result<()>) -> Result<Value> {
        let count = self.targets.len();
        for target in &self.targets {
            let same = guard()
                .and_then(|_| self.checkout.matches(&target.path, &target.text))
                .map_err(|mut e| {
                    e.result = receipt(count, 0, "error");
                    e.result["phase"] = json!("verify");
                    e
                })?;
            if !same {
                let mut result = receipt(count, 0, "failed");
                result["diagnostic"] = json!(format!("Write mismatch in {}", target.path));
                return Ok(result);
            }
        }
        Ok(receipt(count, 0, "written"))
    }
}

impl Target {
    fn current(
        &self,
        checkout: &mut Checkout,
        pass: Pass<'_>,
    ) -> Result<Option<cap_std::fs::File>> {
        let current = checkout.inspect(&self.path, pass)?;
        if current.as_ref().map(|(_, original, _)| original) != self.original.as_ref() {
            return Err(Failure::stale(&self.path));
        }
        Ok(current.map(|(handle, _, _)| handle))
    }

    fn open(
        &self,
        checkout: &mut Checkout,
        guard: &dyn Fn() -> Result<()>,
    ) -> Result<cap_std::fs::File> {
        match &self.original {
            Some(_) => self
                .current(checkout, Pass::Replace(guard))?
                .ok_or_else(|| Failure::stale(&self.path)),
            None => checkout.create(&self.path, guard),
        }
    }
}

fn replace(path: &str, text: &str, changes: &[&Edit]) -> Result<String> {
    let mut spans = Vec::with_capacity(changes.len());
    for change in changes {
        let Edit::Replace { old, new, .. } = change else {
            return Err(Failure::conflict(path, "Cannot create an existing file"));
        };
        let Some(start) = text.find(old) else {
            return Err(Failure::conflict(path, "Original text was not found"));
        };
        if let Some(first) = text[start..].chars().next()
            && text[start + first.len_utf8()..].contains(old)
        {
            return Err(Failure::conflict(path, "Original text is ambiguous"));
        }
        spans.push((start, start + old.len(), new));
    }
    spans.sort_unstable_by_key(|span| span.0);
    let mut output = String::new();
    let mut cursor = 0;
    for (start, end, replacement) in spans {
        if start < cursor || text.is_empty() && changes.len() > 1 {
            return Err(Failure::conflict(path, "Overlapping edits"));
        }
        output.push_str(&text[cursor..start]);
        output.push_str(replacement);
        cursor = end;
    }
    output.push_str(&text[cursor..]);
    Ok(output)
}
