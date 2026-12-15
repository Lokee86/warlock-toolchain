use std::path::{Path, PathBuf};

use crate::{AdapterHost, GcOptions, GcResult, ScanEngine, ScanReport, StateRepository, Store};

use super::LexiconError;

pub struct Lexicon {
    pub(super) repository: PathBuf,
    pub(super) state_root: PathBuf,
    adapter_root: PathBuf,
    pub(super) registered_consumers: bool,
    pub(super) engine: ScanEngine,
}

impl Lexicon {
    pub fn open(repository: impl AsRef<Path>) -> Result<Self, LexiconError> {
        Self::open_configured(repository.as_ref(), None, None)
    }

    pub fn open_with_host(
        repository: impl AsRef<Path>,
        host: AdapterHost,
    ) -> Result<Self, LexiconError> {
        Self::open_configured(repository.as_ref(), None, Some(host))
    }

    /// Pins a built-in checkout layout. Use `open` with LEXICON_STATE_DIR for custom stores.
    pub fn open_at(
        repository: &Path,
        state: &Path,
        host: Option<AdapterHost>,
    ) -> Result<Self, LexiconError> {
        Self::open_configured(repository, Some(state), host)
    }

    fn open_configured(
        repository: &Path,
        state: Option<&Path>,
        host: Option<AdapterHost>,
    ) -> Result<Self, LexiconError> {
        let repository = absolute(repository)?;
        let state_root = selected_state(&repository, state)?;
        let config = crate::config::load_at(&state_root).map_err(LexiconError::new)?;
        let host = host.unwrap_or_else(|| AdapterHost::new(&config.adapter_root));
        let adapter_root = host.root().to_path_buf();
        let engine = ScanEngine::direct(
            &repository,
            Store::new(&state_root),
            host,
            config.enabled_languages,
        );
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
    ) -> Result<(Self, ScanReport), LexiconError> {
        let repository = absolute(repository.as_ref())?;
        let adapter_root = absolute(adapter_root.as_ref())?;
        let host = AdapterHost::new(adapter_root);
        Self::initialize_with_host(repository, host)
    }

    pub fn initialize_with_languages(
        repository: impl AsRef<Path>,
        adapter_root: impl AsRef<Path>,
        enabled_languages: &[String],
    ) -> Result<(Self, ScanReport), LexiconError> {
        let repository = absolute(repository.as_ref())?;
        let adapter_root = absolute(adapter_root.as_ref())?;
        let host = AdapterHost::new(adapter_root);
        Self::initialize_with_host_and_languages(repository, host, enabled_languages)
    }

    pub fn initialize_with_host(
        repository: impl AsRef<Path>,
        host: AdapterHost,
    ) -> Result<(Self, ScanReport), LexiconError> {
        Self::initialize_configured(repository.as_ref(), None, host, None)
    }

    pub fn initialize_with_host_and_languages(
        repository: impl AsRef<Path>,
        host: AdapterHost,
        enabled_languages: &[String],
    ) -> Result<(Self, ScanReport), LexiconError> {
        Self::initialize_configured(repository.as_ref(), None, host, Some(enabled_languages))
    }

    /// Pins a built-in checkout layout. Use `initialize` with LEXICON_STATE_DIR for custom stores.
    pub fn initialize_at(
        repository: &Path,
        state: &Path,
        host: AdapterHost,
        enabled_languages: Option<&[String]>,
    ) -> Result<(Self, ScanReport), LexiconError> {
        Self::initialize_configured(repository, Some(state), host, enabled_languages)
    }

    fn initialize_configured(
        repository: &Path,
        state: Option<&Path>,
        host: AdapterHost,
        enabled_languages: Option<&[String]>,
    ) -> Result<(Self, ScanReport), LexiconError> {
        let repository = absolute(repository)?;
        let state_root = selected_state(&repository, state)?;
        let store = Store::new(&state_root);
        let _guard = store.lock()?;

        let config =
            crate::config::save_at(&repository, &state_root, host.root(), enabled_languages)
                .map_err(LexiconError::new)?;

        let adapter_root = PathBuf::from(&config.adapter_root);
        let engine = ScanEngine::direct(&repository, store, host, config.enabled_languages);
        let report = engine.initialize_full_locked()?;
        let value = Self {
            repository,
            state_root,
            adapter_root,
            registered_consumers: true,
            engine,
        };
        Ok((value, report))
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
    ) -> Result<(), LexiconError> {
        self.engine
            .store()
            .export(snapshot, destination.as_ref(), languages)
            .map_err(Into::into)
    }

    pub fn garbage_collect(
        &self,
        options: GcOptions,
        dry_run: bool,
    ) -> Result<GcResult, LexiconError> {
        self.engine
            .store()
            .garbage_collect(options, dry_run)
            .map_err(Into::into)
    }

    pub fn store(&self) -> &Store {
        self.engine.store()
    }

    pub fn state_repository(&self) -> Option<&StateRepository> {
        self.engine.optional_state_repository()
    }
}

fn selected_state(repository: &Path, selected: Option<&Path>) -> Result<PathBuf, LexiconError> {
    let Some(state) = selected else {
        return crate::config::writable_state_root(repository).map_err(LexiconError::new);
    };
    // Only these layouts are unconditionally excluded by every source walker.
    if state == repository.join(".lexicon") || state == repository.join(".warlock").join("lexicon")
    {
        return Ok(state.to_owned());
    }
    Err(LexiconError::new(
        "expected a checkout-local .lexicon or .warlock/lexicon store",
    ))
}

fn absolute(path: &Path) -> Result<PathBuf, LexiconError> {
    if path.is_absolute() {
        return Ok(crate::config::clean_path(path));
    }
    std::env::current_dir()
        .map(|current| crate::config::clean_path(&current.join(path)))
        .map_err(Into::into)
}
