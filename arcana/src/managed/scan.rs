use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::publication::{self, Pin};

use super::{AdapterHost, Change, Config, IndexBuilder, ScanExecutionError, Store, config};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanReport {
    pub changed: Vec<Change>,
    pub languages: Vec<String>,
    pub snapshot_id: String,
    pub generation: String,
    pub mode: String,
    pub warnings: Vec<String>,
    pub fallback: Option<String>,
    pub cleanup_pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanOutcome {
    Completed(ScanReport),
    Cancelled { recovered: Option<String> },
}

/// The writer hands its pin to the caller before releasing the repository lock.
pub(super) enum Completion {
    Committed(ScanReport, Box<Pin>),
    Cancelled(Option<String>),
}

pub struct ScanEngine {
    repository: PathBuf,
    store: Store,
    pub(super) host: AdapterHost,
    config: Config,
    pub(super) fail_on_warnings: bool,
}

impl ScanEngine {
    pub(super) fn configured(
        repository: &Path,
        store: Store,
        host: AdapterHost,
        config: Config,
    ) -> Self {
        Self {
            repository: repository.to_owned(),
            store,
            host,
            config,
            fail_on_warnings: false,
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    fn verify_config(&self) -> io::Result<()> {
        let observed = config::load_at(self.store.root()).map_err(io::Error::other)?;
        if observed != self.config {
            return Err(io::Error::other(
                "Arcana configuration changed, reopen before scanning",
            ));
        }
        Ok(())
    }

    pub(super) fn run(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: Option<&[String]>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Completion, ScanExecutionError> {
        if std::env::var_os("ARCANA_DELIVERY_ID").is_some()
            && let Some(delivery_state) = std::env::var_os("ARCANA_STATE_ROOT")
            && (delivery_state.as_os_str() == self.store.root().as_os_str()
                || fs::canonicalize(&delivery_state).is_ok_and(|path| {
                    fs::canonicalize(self.store.root()).is_ok_and(|root| root == path)
                }))
        {
            return Err(ScanExecutionError::new(
                "a consumer cannot recursively refresh its own repository",
            ));
        }
        let _writer = self.store.lock()?;
        self.verify_config()?;
        let recovered = publication::recover(self.store.root())?;
        self.run_locked(paths, rebuild, cancelled, recovered)
    }

    pub(super) fn run_locked(
        &self,
        paths: Option<&[PathBuf]>,
        rebuild: Option<&[String]>,
        cancelled: &dyn Fn() -> bool,
        recovered: Option<String>,
    ) -> Result<Completion, ScanExecutionError> {
        let root = self.store.root();
        let previous = if rebuild.is_some() {
            publication::current_index_id_for_rebuild(root)?
        } else {
            publication::current(root)?.map(|head| head.snapshot_id)
        };
        let base = match previous {
            Some(id) => self.store.selected(&id)?,
            None => arcana_index::Store::new(root),
        };
        let builder = IndexBuilder {
            repository: &self.repository,
            host: &self.host,
            store: &base,
            enabled_languages: &self.config.enabled_languages,
        };
        let Some(prepared) = builder.prepare(paths, rebuild, cancelled)? else {
            return Ok(Completion::Cancelled(recovered));
        };
        let publication = publication::publish(
            root,
            &prepared.snapshot_id,
            rebuild.is_some(),
            self.fail_on_warnings,
            || {
                self.verify_config()?;
                prepared.confirm_inputs(&self.repository, root)?;
                prepared.confirm_frontends(&self.host)?;
                if cancelled() {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "Arcana scan cancelled",
                    ));
                }
                Ok(())
            },
        );
        let committed = match publication {
            Err(error) if error.kind() == io::ErrorKind::Interrupted && cancelled() => {
                return Ok(Completion::Cancelled(recovered));
            }
            result => result?,
        };
        let report = ScanReport {
            snapshot_id: prepared.snapshot_id,
            generation: committed.pin.generation.clone(),
            changed: prepared.changed,
            languages: prepared.languages,
            mode: committed.mode,
            warnings: committed.pin.warnings.clone(),
            fallback: committed.fallback,
            cleanup_pending: committed.cleanup_pending,
        };
        Ok(Completion::Committed(report, Box::new(committed.pin)))
    }
}
