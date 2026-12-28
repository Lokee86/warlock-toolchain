use std::path::{Path, PathBuf};

use arcana_index::AdapterHost;

use crate::managed::{
    config::{
        Config, clean_path, load_at, normalize_enabled_languages, reject_symlink_path, save_at,
        validated_state_root, verify_repository, writable_state_root,
    },
    gc::GcResult,
    report::ScanReport,
    scan::{Completion, ScanEngine},
    store::Store,
};

use super::error::ArcanaError;

pub struct Arcana {
    pub(super) repository: PathBuf,
    pub(super) state_root: PathBuf,
    adapter_root: PathBuf,
    pub(super) registered_consumers: bool,
    pub(super) engine: ScanEngine,
}

impl Arcana {
    pub fn open(repository: impl AsRef<Path>) -> Result<Self, ArcanaError> {
        Self::open_configured(repository.as_ref(), None, None)
    }

    pub fn open_with_host(
        repository: impl AsRef<Path>,
        host: AdapterHost,
    ) -> Result<Self, ArcanaError> {
        Self::open_configured(repository.as_ref(), None, Some(host))
    }

    /// Open the validated, versioned state directory selected by the caller.
    pub fn open_at(
        repository: &Path,
        state: &Path,
        host: Option<AdapterHost>,
    ) -> Result<Self, ArcanaError> {
        Self::open_configured(repository, Some(state), host)
    }

    fn open_configured(
        repository: &Path,
        state: Option<&Path>,
        host: Option<AdapterHost>,
    ) -> Result<Self, ArcanaError> {
        let repository = absolute(repository)?;
        let state_root = selected_state(&repository, state)?;
        verify_repository(&repository, &state_root)?;
        let config = load_at(&state_root).map_err(ArcanaError::new)?;
        let host = host.unwrap_or_else(|| AdapterHost::new(&config.adapter_root));
        let adapter_root = host.root().to_path_buf();
        let engine = ScanEngine::configured(&repository, Store::new(&state_root), host, config);
        Ok(Self {
            repository,
            state_root,
            adapter_root,
            registered_consumers: true,
            engine,
        })
    }

    pub fn initialize(
        repository: impl AsRef<Path>,
        adapter_root: impl AsRef<Path>,
    ) -> Result<(Self, ScanReport), ArcanaError> {
        let repository = absolute(repository.as_ref())?;
        let adapter_root = absolute(adapter_root.as_ref())?;
        let host = AdapterHost::new(adapter_root);
        Self::initialize_with_host(repository, host)
    }

    pub fn initialize_with_languages(
        repository: impl AsRef<Path>,
        adapter_root: impl AsRef<Path>,
        enabled_languages: &[String],
    ) -> Result<(Self, ScanReport), ArcanaError> {
        let repository = absolute(repository.as_ref())?;
        let adapter_root = absolute(adapter_root.as_ref())?;
        let host = AdapterHost::new(adapter_root);
        Self::initialize_with_host_and_languages(repository, host, enabled_languages)
    }

    pub fn initialize_with_host(
        repository: impl AsRef<Path>,
        host: AdapterHost,
    ) -> Result<(Self, ScanReport), ArcanaError> {
        Self::initialize_configured(repository.as_ref(), None, host, None, false)
    }

    pub fn initialize_with_host_and_languages(
        repository: impl AsRef<Path>,
        host: AdapterHost,
        enabled_languages: &[String],
    ) -> Result<(Self, ScanReport), ArcanaError> {
        Self::initialize_configured(
            repository.as_ref(),
            None,
            host,
            Some(enabled_languages),
            false,
        )
    }

    /// Initialize one fresh versioned directory without consulting older stores.
    pub fn initialize_at(
        repository: &Path,
        state: &Path,
        host: AdapterHost,
        enabled_languages: Option<&[String]>,
    ) -> Result<(Self, ScanReport), ArcanaError> {
        Self::initialize_configured(repository, Some(state), host, enabled_languages, false)
    }

    pub fn initialize_at_with_policy(
        repository: &Path,
        state: &Path,
        host: AdapterHost,
        enabled_languages: Option<&[String]>,
        fail_on_warnings: bool,
    ) -> Result<(Self, ScanReport), ArcanaError> {
        Self::initialize_configured(
            repository,
            Some(state),
            host,
            enabled_languages,
            fail_on_warnings,
        )
    }

    fn initialize_configured(
        repository: &Path,
        state: Option<&Path>,
        host: AdapterHost,
        enabled_languages: Option<&[String]>,
        fail_on_warnings: bool,
    ) -> Result<(Self, ScanReport), ArcanaError> {
        let repository = absolute(repository)?;
        let state_root = selected_state(&repository, state)?;
        Self::initialize_at_with_cancel(
            &repository,
            &state_root,
            host,
            enabled_languages,
            fail_on_warnings,
            &|| false,
        )?
        .ok_or_else(|| ArcanaError::new("Arcana initialization cancelled"))
    }

    /// Initialize a checkout with cancellation up to the single commit point.
    /// A cancellation before commit returns None. A committed generation always
    /// returns a report, even if cancellation arrives during final cleanup.
    pub fn initialize_at_with_cancel(
        repository: &Path,
        state: &Path,
        host: AdapterHost,
        enabled_languages: Option<&[String]>,
        fail_on_warnings: bool,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<(Self, ScanReport)>, ArcanaError> {
        if cancelled() {
            return Ok(None);
        }
        let repository = absolute(repository)?;
        let state_root = selected_state(&repository, Some(state))?;
        // Validate any existing owner before creating the lock, then recheck under it.
        verify_existing_config(&repository, &state_root)?;
        let store = Store::new(&state_root);
        let _guard = store.lock()?;
        let (had_config, recovered) = check_initial_state(&repository, &state_root)?;
        let config = initial_config(
            &repository,
            &state_root,
            host.root(),
            enabled_languages,
            had_config,
        )?;
        let adapter_root = PathBuf::from(&config.adapter_root);
        let mut engine = ScanEngine::configured(&repository, store, host, config);
        engine.fail_on_warnings = fail_on_warnings;
        let publication = engine.run_locked(None, Some(&[]), cancelled, recovered);
        if !had_config && !matches!(publication, Ok(Completion::Committed(..))) {
            remove_unpublished_config(&state_root)?;
        }
        let report = match publication? {
            Completion::Committed(report, _) => report,
            Completion::Cancelled(_) => return Ok(None),
        };
        let value = Self {
            repository,
            state_root,
            adapter_root,
            registered_consumers: true,
            engine,
        };
        Ok(Some((value, report)))
    }

    pub fn with_warning_policy(mut self, fail_on_warnings: bool) -> Self {
        self.engine.fail_on_warnings = fail_on_warnings;
        self
    }

    /// Suppresses automatic subprocess dispatch for hosts that approve each consumer separately.
    pub fn without_registered_consumers(mut self) -> Self {
        self.registered_consumers = false;
        self
    }

    pub fn repository(&self) -> &Path {
        &self.repository
    }

    pub fn state_root(&self) -> &Path {
        &self.state_root
    }

    pub fn adapter_root(&self) -> &Path {
        &self.adapter_root
    }

    pub fn export(
        &self,
        snapshot: &str,
        destination: impl AsRef<Path>,
        languages: &[String],
    ) -> Result<(), ArcanaError> {
        self.engine
            .store()
            .export(snapshot, destination.as_ref(), languages)
            .map_err(Into::into)
    }

    pub fn garbage_collect(
        &self,
        keep_snapshots: usize,
        dry_run: bool,
    ) -> Result<GcResult, ArcanaError> {
        self.engine
            .store()
            .garbage_collect(keep_snapshots, dry_run)
            .map_err(Into::into)
    }

    pub fn store(&self) -> &Store {
        self.engine.store()
    }
}

// The caller holds the writer lock through recovery and the first publication.
fn verify_existing_config(repository: &Path, state: &Path) -> Result<bool, ArcanaError> {
    let path = state.join("config.json");
    reject_symlink_path(&path)?;
    let exists = path.try_exists()?;
    if exists {
        verify_repository(repository, state)?;
    }
    Ok(exists)
}

fn check_initial_state(
    repository: &Path,
    state: &Path,
) -> Result<(bool, Option<String>), ArcanaError> {
    let had_config = verify_existing_config(repository, state)?;
    if !had_config {
        let pending = state.join("PENDING");
        reject_symlink_path(&pending)?;
        if pending.try_exists()? || state.join("CURRENT").try_exists()? {
            return Err(ArcanaError::new(
                "Arcana publication exists without a repository configuration",
            ));
        }
    }
    let recovered = crate::publication::recover(state)?;
    if crate::publication::current(state)?.is_some() {
        return Err(ArcanaError::new(
            "Arcana is already initialized, use arcana scan or arcana rebuild",
        ));
    }
    Ok((had_config, recovered))
}

fn initial_config(
    repository: &Path,
    state: &Path,
    adapter_root: &Path,
    enabled_languages: Option<&[String]>,
    had_config: bool,
) -> Result<Config, ArcanaError> {
    if had_config {
        // A crash can leave configuration installed before the first pair.
        // Retry only if all explicitly requested inputs still agree.
        let saved = load_at(state).map_err(ArcanaError::new)?;
        let requested = enabled_languages
            .map(normalize_enabled_languages)
            .transpose()
            .map_err(ArcanaError::new)?;
        if Path::new(&saved.adapter_root) != absolute(adapter_root)?
            || requested.is_some_and(|languages| languages != saved.enabled_languages)
        {
            return Err(ArcanaError::new(
                "reinitialization would replace existing Arcana settings",
            ));
        }
        Ok(saved)
    } else {
        save_at(repository, state, adapter_root, enabled_languages).map_err(ArcanaError::new)
    }
}

fn remove_unpublished_config(state: &Path) -> Result<(), ArcanaError> {
    if !state.join("CURRENT").try_exists()?
        && state
            .join("PENDING")
            .symlink_metadata()
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    {
        std::fs::remove_file(state.join("config.json"))?;
    }
    Ok(())
}

fn selected_state(repository: &Path, selected: Option<&Path>) -> Result<PathBuf, ArcanaError> {
    if !repository.is_dir() {
        return Err(ArcanaError::new("select an existing repository directory"));
    }
    match selected {
        None => writable_state_root(repository).map_err(ArcanaError::new),
        Some(state) => validated_state_root(repository, state).map_err(ArcanaError::new),
    }
}

fn absolute(path: &Path) -> Result<PathBuf, ArcanaError> {
    if path.is_absolute() {
        return Ok(clean_path(path));
    }
    std::env::current_dir()
        .map(|current| clean_path(&current.join(path)))
        .map_err(Into::into)
}
