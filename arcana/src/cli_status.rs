use serde::Serialize;
use std::io;
use std::path::PathBuf;

use crate::cli::StatusCommand;
use crate::managed::api::{status_at, status_for_pin};
use crate::publication;

#[derive(Debug, Serialize)]
pub struct ArcanaStatus {
    pub schema: &'static str,
    pub repository_root: PathBuf,
    pub state: PathBuf,
    pub initialized: bool,
    pub snapshot: Option<PathBuf>,
    pub generation: Option<String>,
    pub snapshot_id: Option<String>,
    pub stale: bool,
    pub warnings: Vec<String>,
    pub compatibility_warnings: usize,
    pub detected_languages: Vec<String>,
    pub enabled_languages: Vec<String>,
    pub registered_consumers: Vec<String>,
    pub recovery_pending: bool,
}

impl ArcanaStatus {
    pub fn read(command: &StatusCommand) -> io::Result<Self> {
        let state = &command.state;
        let configured = state.join("config.json").try_exists()?;
        let recovery_pending = state.join("PENDING").try_exists()?;
        let published = state.join("CURRENT").try_exists()?;
        let mut status = Self {
            schema: "arcana.status.v2",
            repository_root: std::path::absolute(&command.repo)?,
            state: state.clone(),
            initialized: configured,
            snapshot: None,
            generation: None,
            snapshot_id: None,
            stale: true,
            warnings: Vec::new(),
            compatibility_warnings: 0,
            enabled_languages: Vec::new(),
            detected_languages: Vec::new(),
            registered_consumers: Vec::new(),
            recovery_pending,
        };
        if !configured && !published {
            return Ok(status);
        }
        crate::managed::config::verify_repository(&command.repo, state)?;
        let report = if published {
            let pin = publication::pin(state, None)?;
            status.snapshot = Some(pin.graph.clone());
            status_for_pin(&command.repo, state, &pin)
        } else {
            status_at(&command.repo, state)
        }
        .map_err(io::Error::other)?;
        status.repository_root = report.repository_root;
        status.stale = report.stale;
        status.generation = report.generation;
        status.snapshot_id = report.current_snapshot_id;
        status.compatibility_warnings = report.warnings.len();
        status.warnings = report.warnings;
        status.enabled_languages = report.enabled_languages;
        status.detected_languages = report.detected_languages;
        status.registered_consumers = report.registered_consumers;
        Ok(status)
    }
}

pub fn run_status(command: &StatusCommand) -> io::Result<String> {
    let status = ArcanaStatus::read(command)?;
    if command.json {
        return Ok(format!("{}\n", serde_json::to_string(&status)?));
    }
    let mut output = format!(
        "state={} initialized={} stale={} recovery_pending={}\n",
        status.state.display(),
        status.initialized,
        status.stale,
        status.recovery_pending
    );
    if let (Some(generation), Some(id), Some(snapshot)) =
        (status.generation, status.snapshot_id, status.snapshot)
    {
        output.push_str(&format!(
            "generation={generation}\nsnapshot_id={id}\nsnapshot={}\n",
            snapshot.display()
        ));
    } else if !status.initialized {
        output.push_str("run arcana init to publish the first generation\n");
    }
    output.push_str(&format!("detected_languages={}\nenabled_languages={}\nregistered_consumers={}\ncompatibility_warnings={}\n",
        status.detected_languages.join(","),status.enabled_languages.join(","),status.registered_consumers.join(","),status.compatibility_warnings));
    for warning in status.warnings {
        output.push_str(&format!("warning={warning}\n"));
    }
    Ok(output)
}
