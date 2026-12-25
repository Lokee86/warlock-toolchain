use std::path::{Path, PathBuf};

use crate::cli::StatusCommand;
use crate::cli_sync::{SyncError, read_current, snapshot_directory};
use crate::cli_sync_build::read_compatibility_warnings;
use crate::snapshot::read_manifest;

/// Read-only view of one Arcana state directory.
#[derive(Debug)]
pub struct ArcanaStatus {
    pub state: PathBuf,
    pub initialized: bool,
    pub synced: bool,
    pub snapshot: Option<PathBuf>,
    pub generation: Option<u64>,
    pub lexicon_snapshot_id: Option<String>,
    pub compatibility_warnings: usize,
}

pub fn run_status(command: &StatusCommand) -> Result<String, SyncError> {
    let status = inspect(&command.state)?;
    Ok(if command.json {
        format!("{}\n", status.to_json())
    } else {
        status.to_text()
    })
}

fn inspect(state: &Path) -> Result<ArcanaStatus, SyncError> {
    let mut status = ArcanaStatus {
        state: state.to_owned(),
        initialized: state.is_dir(),
        synced: false,
        snapshot: None,
        generation: None,
        lexicon_snapshot_id: read_current(state)?,
        compatibility_warnings: 0,
    };
    let Some(id) = status.lexicon_snapshot_id.as_deref() else {
        return Ok(status);
    };
    let snapshot = snapshot_directory(state, id)?;
    if !snapshot.is_dir() {
        return Ok(status);
    }
    status.compatibility_warnings = read_compatibility_warnings(&snapshot)?.len();
    if let Ok(manifest) = read_manifest(snapshot.join("graph.manifest")) {
        status.generation = Some(manifest.snapshot_id);
        status.synced = true;
    }
    status.snapshot = Some(snapshot);
    Ok(status)
}

impl ArcanaStatus {
    fn to_json(&self) -> String {
        serde_json::json!({
            "state": self.state.to_string_lossy(),
            "initialized": self.initialized,
            "synced": self.synced,
            "snapshot": self.snapshot.as_ref().map(|p| p.to_string_lossy()),
            "generation": self.generation.map(|id| format!("{id:016x}")),
            "lexicon_snapshot_id": self.lexicon_snapshot_id,
            "compatibility_warnings": self.compatibility_warnings,
        })
        .to_string()
    }

    fn to_text(&self) -> String {
        let mut out = format!(
            "state={} initialized={} synced={}\n",
            self.state.display(),
            self.initialized,
            self.synced
        );
        if let Some(snapshot) = &self.snapshot {
            out.push_str(&format!("snapshot={}\n", snapshot.display()));
        }
        if let Some(generation) = self.generation {
            out.push_str(&format!("generation={generation:016x}\n"));
        }
        if let Some(id) = &self.lexicon_snapshot_id {
            out.push_str(&format!("lexicon-snapshot={id}\n"));
        }
        out.push_str(&format!(
            "compatibility-warnings={}\n",
            self.compatibility_warnings
        ));
        out
    }
}
