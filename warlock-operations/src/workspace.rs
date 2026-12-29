use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use same_file::Handle;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::catalog::{Arguments, Fields, Handler, operation};
use crate::{Error, Result, TOOLSET_VERSION, analysis, arcana, archivist, help, pitlord};
use ::arcana::publication::{self, Pin};

const MAX_DOCUMENT: u64 = 1_048_576;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Configuration {
    pub bundle: Option<PathBuf>,
    pub consumer_presets: Option<PathBuf>,
    pub embedding_endpoint: Option<String>,
    /// Set only by a host that runs this process and its children inside the
    /// caller's filesystem, process, environment and network restrictions.
    #[cfg(feature = "cerberus")]
    #[serde(skip)]
    pub cerberus_inherit_sandbox: bool,
    /// Trusted packaged Cerberus executable for embedded macOS hosts whose
    /// executable does not have a Cerberus sibling. Never set from a request.
    #[cfg(feature = "cerberus")]
    #[serde(skip)]
    pub cerberus_launcher: Option<PathBuf>,
}

pub(crate) struct GraphSelection {
    pub id: String,
    pub directory: PathBuf,
    pub pin: Option<Pin>,
}

pub struct Workspace {
    pub(crate) root: PathBuf,
    arcana_dir: PathBuf,
    pub(crate) data: PathBuf,
    pub(crate) configuration: Configuration,
    pub(crate) lock: Mutex<()>,
    pub(crate) watcher: Mutex<Option<analysis::Watcher>>,
    root_handle: Handle,
    profile_root: PathBuf,
    profile_handle: Handle,
    authorized: Box<dyn Fn() -> bool + Send + Sync>,
}

pub struct PreparedCall {
    operation: &'static crate::Operation,
    arguments: Fields,
    approval: Option<Value>,
    save: Option<pitlord::PolicySave>,
    #[cfg(feature = "cerberus")]
    edit: Option<cerberus::Prepared>,
    consumer_review: Option<Value>,
    workspace: Arc<Workspace>,
}

impl PreparedCall {
    pub fn approval(&self) -> Option<&Value> {
        self.approval.as_ref()
    }

    pub fn execute(self, approved: bool) -> Result<Value> {
        self.execute_with_cancel(approved, || false)
    }

    /// Check cancellation before dispatch and again once the workspace is available.
    pub fn execute_with_cancel(
        self,
        approved: bool,
        cancelled: impl Fn() -> bool,
    ) -> Result<Value> {
        #[cfg(feature = "cerberus")]
        if self.edit.is_some() {
            return self
                .dispatch(approved, cancelled)
                .map_err(Error::before_edit);
        }
        self.dispatch(approved, cancelled)
    }

    fn dispatch(self, approved: bool, cancelled: impl Fn() -> bool) -> Result<Value> {
        let check_cancel = || {
            if cancelled() {
                Err(Error::new(
                    "cancelled",
                    "Warlock was cancelled before execution.",
                ))
            } else {
                Ok(())
            }
        };
        check_cancel()?;
        if self.approval.is_some() && !approved {
            return Err(Error::new(
                "approval_required",
                "The operation requires approval.",
            ));
        }
        let workspace = Arc::clone(&self.workspace);
        workspace.check_grant()?;
        if self.operation.handler == Handler::Watch
            && self.operation.name == "warlock_arcana_watch_stop"
        {
            return analysis::watch(
                &workspace,
                &self.operation.name,
                &self.arguments,
                None,
                &cancelled,
            );
        }
        if self.operation.handler == Handler::Watch
            && self.operation.name == "warlock_arcana_watch_start"
        {
            // The startup worker rechecks the approval under the writer lock.
            // Do not wait for that lock while starting or cancelling a watcher.
            check_cancel()?;
            self.validate_consumers()?;
            return analysis::watch(
                &workspace,
                &self.operation.name,
                &self.arguments,
                self.consumer_review.as_ref(),
                &cancelled,
            );
        }
        let _guard = workspace
            .lock
            .lock()
            .map_err(|_| Error::new("local_error", "Warlock worker failed."))?;
        check_cancel()?;
        self.invoke(cancelled)
    }

    fn validate_consumers(&self) -> Result<()> {
        let workspace = &self.workspace;
        workspace.check()?;
        let name = &self.operation.name;
        let args = &self.arguments;
        if analysis::review(workspace, name, args)? != self.consumer_review {
            return Err(Error::new(
                "approval_required",
                "The consumer definitions changed. Review and approve the updated operation.",
            ));
        }
        Ok(())
    }

    fn invoke(self, cancelled: impl Fn() -> bool) -> Result<Value> {
        let workspace = &self.workspace;
        #[cfg(feature = "cerberus")]
        if let Some(edit) = self.edit {
            return edit
                .execute(|| workspace.check_grant().is_ok(), cancelled)
                .map_err(Into::into);
        }
        self.validate_consumers()?;
        let name = &self.operation.name;
        let args = &self.arguments;
        match self.operation.handler {
            #[cfg(feature = "cerberus")]
            Handler::Cerberus => unreachable!("missing prepared edit"),
            Handler::Status => workspace.status(),
            Handler::Help => help(&Value::Object(args.clone())),
            Handler::Analysis => analysis::run(
                workspace,
                name,
                args,
                self.consumer_review.as_ref(),
                &cancelled,
            ),
            Handler::Lookup => analysis::lookup(workspace, name, args),
            Handler::Graph => arcana::query(workspace, name, args),
            Handler::Arcana => arcana::run(workspace, name, args),
            Handler::Consumer => analysis::consumer(
                workspace,
                name,
                args,
                self.consumer_review.as_ref(),
                &cancelled,
            ),
            Handler::Watch => analysis::watch(
                workspace,
                name,
                args,
                self.consumer_review.as_ref(),
                &cancelled,
            ),
            Handler::Pitlord => pitlord::run(workspace, name, args),
            Handler::Save => {
                pitlord::save(workspace, args, self.save.expect("prepared policy review"))
            }
            Handler::Archivist => archivist::run(workspace, name, args),
        }
    }
}

impl Workspace {
    /// Binds one explicitly selected checkout and host profile. Opening does not write state.
    pub fn open(
        checkout: &Path,
        profile: &Path,
        configuration: Configuration,
    ) -> Result<Arc<Self>> {
        Self::open_with_access(checkout, profile, configuration, || true)
    }

    /// The host's live grant is checked for tool calls and background watcher work.
    pub fn open_with_access(
        checkout: &Path,
        profile: &Path,
        configuration: Configuration,
        authorized: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Arc<Self>> {
        Self::open_at(
            checkout,
            &profile.join("warlock"),
            configuration,
            authorized,
        )
    }

    /// Binds the artifact directory to an existing parent without creating it.
    pub fn open_at(
        checkout: &Path,
        data_dir: &Path,
        configuration: Configuration,
        authorized: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<Arc<Self>> {
        let root = directory(checkout, "Select an accessible Warlock checkout.")?;
        if !root.join(".git").exists()
            && root
                .ancestors()
                .skip(1)
                .any(|parent| parent.join(".git").exists())
        {
            return Err(Error::new(
                "setup_required",
                "Select the checkout root to authorize repository analysis.",
            ));
        }
        let data_name = data_dir.file_name().ok_or_else(|| {
            Error::new(
                "setup_required",
                "Select an absolute Warlock data directory.",
            )
        })?;
        let profile_root = directory(
            data_dir.parent().unwrap_or(Path::new("")),
            "Select an absolute Warlock data directory with an existing parent.",
        )?;
        let data = confined(&profile_root, Path::new(data_name))?;
        if data == root || data.exists() && !data.is_dir() {
            return Err(Error::new(
                "setup_required",
                "Choose a separate directory for Warlock artifacts.",
            ));
        }
        let root_handle = Handle::from_path(&root)?;
        let profile_handle = Handle::from_path(&profile_root)?;
        let workspace = Arc::new(Self {
            arcana_dir: PathBuf::from(".warlock/arcana/v2"),
            root,
            data,
            configuration,
            lock: Mutex::new(()),
            watcher: Mutex::new(None),
            root_handle,
            profile_root,
            profile_handle,
            authorized: Box::new(authorized),
        });
        workspace.check()?;
        Ok(workspace)
    }

    pub fn matches(&self, checkout: &Path, configuration: &Configuration) -> bool {
        checkout.canonicalize().is_ok_and(|root| root == self.root)
            && &self.configuration == configuration
            && self.check_identity().is_ok()
    }

    #[cfg(feature = "cerberus")]
    fn prepare_edit(
        self: &Arc<Self>,
        operation: &'static crate::Operation,
        arguments: &Value,
    ) -> Result<PreparedCall> {
        operation.validate(arguments)?;
        self.check_grant()?;
        if !self.configuration.cerberus_inherit_sandbox {
            return Err(Error::new(
                "sandbox_required",
                "The host must enforce the caller's sandbox for Cerberus and its child processes.",
            ));
        }
        #[cfg(target_os = "macos")]
        let bundled_launcher = self
            .configuration
            .bundle
            .as_ref()
            .map(|bundle| bundle.join("bin/cerberus"))
            .filter(|path| path.is_file());
        #[cfg(target_os = "macos")]
        let launcher = self
            .configuration
            .cerberus_launcher
            .as_ref()
            .or(bundled_launcher.as_ref());
        #[cfg(not(target_os = "macos"))]
        let launcher = self.configuration.cerberus_launcher.as_ref();
        let edit = match launcher {
            Some(path) => cerberus::prepare_with_launcher(&self.root, arguments, path)?,
            None => cerberus::prepare(&self.root, arguments)?,
        };
        let mut effects = vec![operation.effect.as_deref().expect("Cerberus edit effect")];
        effects.push(if edit.runs_commands() {
            "execute the listed commands, which may run repository code and have side effects"
        } else {
            "verify saved bytes without running commands"
        });
        let approval =
            json!({"checkout": self.root, "effects": effects, "arguments": edit.review()});
        Ok(PreparedCall {
            operation,
            arguments: Fields::new(),
            approval: Some(approval),
            save: None,
            edit: Some(edit),
            consumer_review: None,
            workspace: Arc::clone(self),
        })
    }

    fn effects(&self, operation: &crate::Operation, fields: &Fields) -> Result<Vec<String>> {
        let name = operation.name.as_str();
        let mut effects = operation.effect.iter().cloned().collect::<Vec<_>>();
        if fields.enabled("save_report") {
            effects.push("write a report artifact to the profile".into());
        }
        if name == "warlock_pitlord_scan" && pitlord::uses_clippy(fields) {
            effects.push("run Cargo Clippy in this checkout".into());
        }
        if name == "warlock_archivist_review" && fields.word("action") == Some("clear") {
            effects.push("clear the Archivist ambiguous-link review queue".into());
        }
        if matches!(
            name,
            "warlock_arcana_vectorize" | "warlock_arcana_semantic_query"
        ) {
            effects.push(format!("send the request to {}", self.endpoint()?));
        }
        Ok(effects)
    }

    pub fn prepare(self: &Arc<Self>, name: &str, arguments: &Value) -> Result<PreparedCall> {
        let operation = operation(name)?;
        #[cfg(feature = "cerberus")]
        if operation.handler == Handler::Cerberus {
            return self
                .prepare_edit(operation, arguments)
                .map_err(Error::before_edit);
        }
        let name = operation.name.as_str();
        let fields = operation.validate(arguments)?;
        // Joining a watcher needs the original grant, even if its state layout changed.
        if operation.handler == Handler::Watch && name == "warlock_arcana_watch_stop" {
            self.check_grant()?;
        } else {
            self.check()?;
        }
        let save = (operation.handler == Handler::Save)
            .then(|| pitlord::prepare_save(self, &fields))
            .transpose()?;
        let effects = self.effects(operation, &fields)?;
        let consumer_review = analysis::review(self, name, &fields)?;
        let approval = (!effects.is_empty()).then(|| {
            let mut arguments = fields.clone();
            arguments.remove("document");
            let mut value = json!({
                "checkout": self.root,
                "effects": effects,
                "arguments": arguments,
            });
            if name == "warlock_arcana_gc_apply" {
                value["target"] = json!(self.arcana_root());
            }
            if let Some(consumers) = &consumer_review {
                value["consumers"] = consumers.clone();
            }
            if let Some(save) = &save {
                value["target"] = json!(save.target);
                value["candidate_sha256"] = json!(digest(&save.candidate));
                value["candidate"] = fields["document"].clone();
            }
            value
        });
        Ok(PreparedCall {
            operation,
            arguments: fields,
            approval,
            save,
            #[cfg(feature = "cerberus")]
            edit: None,
            consumer_review,
            workspace: Arc::clone(self),
        })
    }

    fn status(&self) -> Result<Value> {
        let analysis = analysis_status(&self.root)?;
        let setup = match analysis["freshness"].as_str() {
            Some("current") => "Arcana is current.",
            Some("stale") => "Run warlock_arcana_scan to include recent edits.",
            _ => "Run warlock_arcana_init to publish the first generation.",
        };
        let adapters = self.adapters();
        Ok(json!({
            "schema":"warlock.mcp.status.v2", "repo": self.root,
            "versions": component_versions(),
            "expected_warlock": option_env!("WARLOCK_MCP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")),
            "toolset_version": TOOLSET_VERSION,
            "analysis":analysis,
            "adapter_root": adapters.as_ref().ok(),
            "adapters_present": adapters.is_ok(),
            "embedding_configured": self.configuration.embedding_endpoint.is_some(),
            "setup": setup
        }))
    }

    pub(crate) fn arcana_base(&self) -> PathBuf {
        self.root.join(".warlock/arcana")
    }

    pub(crate) fn arcana_root(&self) -> PathBuf {
        self.root.join(&self.arcana_dir)
    }

    pub(crate) fn pin(&self, requested: Option<&str>) -> Result<Pin> {
        self.pin_inner(requested, false)
    }

    fn pin_inner(&self, requested: Option<&str>, query: bool) -> Result<Pin> {
        self.select_generation(
            requested,
            if query {
                publication::pin_repository_for_query
            } else {
                publication::pin_repository
            },
        )
    }

    pub(crate) fn symbols(&self, requested: Option<&str>) -> Result<publication::SymbolLookup> {
        self.select_generation(requested, publication::pin_repository_symbols)
    }

    fn select_generation<T>(
        &self,
        requested: Option<&str>,
        select: fn(&Path, &Path, Option<&str>) -> std::io::Result<T>,
    ) -> Result<T> {
        if let Some(generation) = requested {
            snapshot_digest(generation)?;
        }
        let root = self.arcana_root();
        if !root.join("CURRENT").try_exists()? {
            return Err(Error::new(
                "needs_index",
                "Run warlock_arcana_init to publish the first generation.",
            ));
        }
        let pin = select(&self.root, &root, requested);
        pin.map_err(|e| {
            let code = if requested.is_some() && e.kind() == std::io::ErrorKind::NotFound {
                "missing_snapshot"
            } else {
                "invalid_state"
            };
            Error::new(code, e)
        })
    }

    pub(crate) fn graph_snapshot(&self, requested: Option<&str>) -> Result<GraphSelection> {
        self.graph_snapshot_inner(requested, false)
    }

    pub(crate) fn graph_snapshot_for_query(
        &self,
        requested: Option<&str>,
    ) -> Result<GraphSelection> {
        self.graph_snapshot_inner(requested, true)
    }

    fn graph_snapshot_inner(&self, requested: Option<&str>, query: bool) -> Result<GraphSelection> {
        if let Some(id) = requested
            && let Some(artifact) = id.strip_prefix("artifact:")
        {
            if !artifact.starts_with("graph-") || artifact.contains('/') {
                return Err(Error::new(
                    "invalid_snapshot",
                    "Use the standalone graph ID returned by Warlock.",
                ));
            }
            let path = confined(
                &self.data,
                &Path::new("artifacts")
                    .join(relative(artifact)?)
                    .join("snapshot/repository.manifest"),
            )?;
            if !path.is_file() {
                return Err(Error::new(
                    "missing_snapshot",
                    format!("Graph artifact unavailable: {id}"),
                ));
            }
            return Ok(GraphSelection {
                id: id.to_owned(),
                directory: path.parent().expect("manifest parent").to_owned(),
                pin: None,
            });
        }
        let pin = self.pin_inner(requested, query)?;
        Ok(GraphSelection {
            id: pin.generation.clone(),
            directory: pin.graph.clone(),
            pin: Some(pin),
        })
    }

    pub(crate) fn file(&self, value: &str) -> Result<PathBuf> {
        let path = if let Some(id) = value.strip_prefix("artifact:") {
            confined(&self.data, &Path::new("artifacts").join(relative(id)?))?
        } else {
            confined(&self.root, relative(value)?)?
        };
        if !path.is_file() {
            return Err(Error::new(
                "missing_file",
                format!("File is missing: {value}"),
            ));
        }
        Ok(path)
    }

    pub(crate) fn artifact_dir(&self, prefix: &str) -> Result<tempfile::TempDir> {
        let root = confined(&self.data, Path::new("artifacts"))?;
        fs::create_dir_all(&root)?;
        Ok(tempfile::Builder::new().prefix(prefix).tempdir_in(root)?)
    }

    pub(crate) fn artifact(&self, path: &Path) -> Value {
        let relative = path
            .strip_prefix(self.data.join("artifacts"))
            .expect("owned artifact");
        json!({"id": format!("artifact:{}", relative.to_string_lossy().replace('\\', "/")), "path": path})
    }

    pub(crate) fn adapters(&self) -> Result<PathBuf> {
        let root = self.configuration.bundle.as_deref().ok_or_else(|| {
            Error::new(
                "setup_required",
                "Set the profile's Warlock bundle directory.",
            )
        })?;
        let root = directory(root, "Select an installed Warlock bundle.")?;
        directory(
            &confined(&root, Path::new("adapters"))?,
            "The Warlock bundle has no adapters directory.",
        )
    }

    pub(crate) fn endpoint(&self) -> Result<&str> {
        let configured = self
            .configuration
            .embedding_endpoint
            .as_deref()
            .ok_or_else(|| {
                Error::new(
                    "setup_required",
                    "Configure an embedding endpoint in the Warlock profile settings.",
                )
            })?;
        let url = url::Url::parse(configured).map_err(|e| Error::new("invalid_config", e))?;
        if !matches!(url.scheme(), "http" | "https")
            || !url.username().is_empty()
            || url.password().is_some()
            || url.fragment().is_some()
            || url.query().is_some()
        {
            return Err(Error::new(
                "invalid_config",
                "Use an HTTP or HTTPS embedding endpoint without credentials, query, or fragment.",
            ));
        }
        Ok(configured)
    }

    pub(crate) fn check_grant(&self) -> Result<()> {
        self.check_identity()?;
        if !(self.authorized)() {
            return Err(Error::new(
                "approval_required",
                "The host revoked this Warlock checkout grant.",
            ));
        }
        Ok(())
    }

    pub(crate) fn check(&self) -> Result<()> {
        self.check_grant()?;
        let data_name = self
            .data
            .file_name()
            .expect("validated Warlock data directory");
        confined(&self.profile_root, &Path::new(data_name).join("artifacts"))?;
        confined(&self.root, &self.arcana_dir)?;
        confined(&self.root, Path::new(".gitignore"))?;
        for name in [
            "config.json",
            "CURRENT",
            "LOCK",
            "snapshots",
            "objects",
            "topology",
            "consumers",
            "consumer-state",
            "tmp",
            "repo",
            "source-state-v1",
            "interstack-proofs",
            "consumer-locks",
            "consumer-pending",
            "generations",
            "history",
            "staging",
            "vectors",
            "vector-cache",
            "pending",
            "READERS",
        ] {
            confined(&self.root, &self.arcana_dir.join(name))?;
        }
        Ok(())
    }

    fn check_identity(&self) -> Result<()> {
        for (path, handle) in [
            (&self.root, &self.root_handle),
            (&self.profile_root, &self.profile_handle),
        ] {
            if !Handle::from_path(path).is_ok_and(|live| &live == handle) {
                return Err(Error::new(
                    "changed_workspace",
                    "The approved checkout or profile directory was replaced.",
                ));
            }
        }
        Ok(())
    }
}

fn component_versions() -> Value {
    json!({
        "arcana": ::arcana::PROJECT_VERSION,
        "pitlord": option_env!("PITLORD_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")),
        "archivist": option_env!("SCRIBE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION")),
    })
}

/// Shared read-only checkout probe for native operations and MCP doctor.
pub fn analysis_status(repo: &Path) -> Result<Value> {
    let root = repo.canonicalize()?;
    let state = ::arcana::config::selected_state_root(&root, Some(&root.join(".warlock/arcana")))
        .map_err(|e| Error::new("unsafe_state", e))?;
    let report = ::arcana::operator::ArcanaStatus::read(&::arcana::operator::StatusCommand {
        repo: root,
        state,
        json: true,
    })
    .map_err(|e| Error::new("invalid_state", e))?;
    let initialized = report.generation.is_some();
    let freshness = if !initialized {
        "uninitialized"
    } else if report.stale {
        "stale"
    } else {
        "current"
    };
    Ok(
        json!({"initialized":initialized, "generation":report.generation,"snapshot_id":report.snapshot_id,
        "freshness":freshness,"warnings":report.warnings,"enabled_languages":report.enabled_languages,
        "detected_languages":report.detected_languages,"registered_consumers":report.registered_consumers,
        "recovery_pending":report.recovery_pending}),
    )
}

fn directory(path: &Path, message: &str) -> Result<PathBuf> {
    if path.is_absolute()
        && let Ok(path) = path.canonicalize()
        && path.is_dir()
    {
        return Ok(path);
    }
    Err(Error::new("setup_required", message))
}

pub(crate) fn relative(value: &str) -> Result<&Path> {
    let path = Path::new(value);
    if value.is_empty()
        || value.contains([':', '\\'])
        || !path
            .components()
            .all(|piece| matches!(piece, Component::Normal(_) | Component::CurDir))
    {
        return Err(Error::new(
            "invalid_path",
            "Use a checkout-relative path with forward slashes.",
        ));
    }
    Ok(path)
}

/// Checks each existing prefix so intermediate symlinks and reparse points are rejected.
pub(crate) fn confined(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut candidate = root.to_owned();
    for component in relative.components() {
        match component {
            Component::Normal(piece) => candidate.push(piece),
            Component::CurDir => continue,
            _ => {
                return Err(Error::new(
                    "invalid_path",
                    "Path is outside the approved root.",
                ));
            }
        }
        match fs::symlink_metadata(&candidate) {
            Ok(info) if info.file_type().is_symlink() || candidate.canonicalize()? != candidate => {
                return Err(Error::new(
                    "invalid_path",
                    format!(
                        "Path redirects outside its expected location: {}",
                        candidate.display()
                    ),
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(candidate)
}

pub(crate) fn snapshot_digest(id: &str) -> Result<&str> {
    id.strip_prefix("sha256:")
        .filter(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .ok_or_else(|| Error::new("invalid_snapshot", "Use a published sha256 snapshot ID."))
}

pub(crate) fn small_file(path: &Path) -> Result<Vec<u8>> {
    let file_error = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::new("missing_file", e)
        } else {
            e.into()
        }
    };
    if !fs::metadata(path).map_err(file_error)?.is_file() {
        return Err(Error::new("invalid_path", "Expected a regular file."));
    }
    let open = File::open(path).map_err(file_error)?;
    if !open.metadata()?.is_file() {
        return Err(Error::new("invalid_path", "Expected a regular file."));
    }
    let mut data = Vec::new();
    open.take(MAX_DOCUMENT + 1).read_to_end(&mut data)?;
    check_document(data)
}

pub(crate) fn check_document(data: Vec<u8>) -> Result<Vec<u8>> {
    if data.len() as u64 > MAX_DOCUMENT {
        return Err(Error::new(
            "limit_exceeded",
            "The document exceeds the 1 MiB limit.",
        ));
    }
    Ok(data)
}

pub(crate) fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[cfg(test)]
mod version_tests {
    use super::component_versions;

    #[test]
    fn status_versions_follow_executable_release_overrides() {
        let versions = component_versions();
        assert_eq!(versions["arcana"], ::arcana::PROJECT_VERSION);
        assert_eq!(
            versions["pitlord"],
            option_env!("PITLORD_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            versions["archivist"],
            option_env!("SCRIBE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
        );
    }
}
