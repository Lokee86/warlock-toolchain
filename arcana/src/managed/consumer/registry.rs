use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::managed::{StoreLock, api::error::ArcanaError};

use super::atomic::write_atomic;
use super::definition::ConsumerDefinition;

const MAX_DEFINITION_BYTES: u64 = 1_048_576;

pub fn list_consumer_paths(root: &Path) -> Result<Vec<PathBuf>, ArcanaError> {
    let directory = root.join("consumers");
    crate::managed::config::reject_symlink_path(&directory)?;
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(ArcanaError::new(format!("read Arcana consumers: {error}")));
        }
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir()
            || entry.path().extension().and_then(|value| value.to_str()) != Some("json")
        {
            continue;
        }
        paths.push(entry.path());
    }
    paths.sort();
    Ok(paths)
}

pub fn load_consumer_definition(path: &Path) -> Result<ConsumerDefinition, ArcanaError> {
    let data = read_definition(path).map_err(|error| {
        ArcanaError::new(format!("read Arcana consumer {}: {error}", path.display()))
    })?;
    ConsumerDefinition::parse(&data)
        .map_err(|error| ArcanaError::new(format!("Arcana consumer {}: {error}", path.display())))
}

pub(super) fn read_definition(path: &Path) -> std::io::Result<Vec<u8>> {
    // Match the workspace configuration document limit.
    super::atomic::read_bounded(path, MAX_DEFINITION_BYTES)
}

pub(super) fn consumer_lock(state: &Path, name: &str) -> Result<StoreLock, ArcanaError> {
    try_consumer_lock(state, name)?.ok_or_else(|| busy(name))
}

// Serializes registration changes with the publication's intent snapshot.
pub(super) fn registry_lock(state: &Path) -> Result<StoreLock, ArcanaError> {
    consumer_lock(state, ".registry")
}

pub(super) fn busy(name: &str) -> ArcanaError {
    ArcanaError::new(format!("consumer {name} is busy"))
}

pub(super) fn try_consumer_lock(
    state: &Path,
    name: &str,
) -> Result<Option<StoreLock>, ArcanaError> {
    let directory = state.join("consumer-locks");
    let path = directory.join(name);
    super::atomic::validate_target(&path)?;
    fs::create_dir_all(directory)?;
    let guard = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    match StoreLock::try_exclusive(guard) {
        Ok(guard) => Ok(Some(guard)),
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => Ok(None),
        Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
            Ok(None)
        }
        Err(error) => Err(ArcanaError::new(format!(
            "lock Arcana consumer {name}: {error}"
        ))),
    }
}

pub(super) fn pending_prefix(name: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}-", Sha256::digest(name))
}

pub fn add_consumer_definition(
    state_root: &Path,
    name: &str,
    definition: &ConsumerDefinition,
) -> Result<(), ArcanaError> {
    let name = validate_consumer_name(name)?;
    definition.validate()?;
    let _registry = registry_lock(state_root)?;
    let _guard = consumer_lock(state_root, &name)?;
    #[derive(Serialize)]
    struct Wire<'a> {
        version: u64,
        command: &'a str,
        #[serde(skip_serializing_if = "slice_empty")]
        args: &'a [String],
        #[serde(skip_serializing_if = "Option::is_none")]
        timeout: Option<String>,
    }

    let value = Wire {
        version: definition.version,
        command: &definition.command,
        args: &definition.args,
        timeout: (definition.timeout_nanos != 0).then(|| format_duration(definition.timeout_nanos)),
    };
    let mut data = serde_json::to_vec_pretty(&value)
        .map_err(|error| ArcanaError::new(format!("encode Arcana consumer {name}: {error}")))?;
    data.push(b'\n');
    if data.len() as u64 > MAX_DEFINITION_BYTES {
        return Err(ArcanaError::new("Arcana consumer definition is oversized"));
    }
    write_atomic(&state_root.join("consumers").join(name), &data)
}

pub fn remove_consumer_definition(state_root: &Path, name: &str) -> Result<(), ArcanaError> {
    let name = validate_consumer_name(name)?;
    let _registry = registry_lock(state_root)?;
    let _guard = consumer_lock(state_root, &name)?;
    let mut failures = Vec::new();
    let paths = removal_paths(state_root, &name)?;
    for path in paths {
        if let Err(error) = fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            failures.push(error.to_string());
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(ArcanaError::new(failures.join("; ")))
    }
}

fn removal_paths(state_root: &Path, name: &str) -> Result<Vec<PathBuf>, ArcanaError> {
    let mut paths = vec![
        state_root.join("consumers").join(name),
        state_root.join("consumer-state").join(name),
    ];
    let pending = state_root.join("consumer-pending");
    crate::managed::config::reject_symlink_path(&pending)?;
    if pending.try_exists()? {
        let prefix = pending_prefix(name);
        for entry in fs::read_dir(&pending)? {
            let entry = entry?;
            let file = entry.file_name();
            if let Some(generation) = file
                .to_str()
                .and_then(|file| file.strip_prefix(&prefix))
                .and_then(|suffix| suffix.strip_suffix(".json"))
                && crate::managed::validate_sha256_id(&format!("sha256:{generation}")).is_ok()
            {
                paths.push(entry.path());
            }
        }
    }
    for path in &paths {
        super::atomic::validate_target(path)?;
    }
    Ok(paths)
}

pub fn validate_consumer_name(name: &str) -> Result<String, ArcanaError> {
    let path = Path::new(name);
    let plain = !name.is_empty()
        && path.components().count() == 1
        && !(cfg!(windows) && name.contains(':'))
        && !name.contains('/')
        && !name.contains('\\')
        && path.extension().and_then(|value| value.to_str()) == Some("json")
        && path.file_stem().is_some_and(|value| !value.is_empty());
    if plain && !name.eq_ignore_ascii_case("arcana.json") {
        Ok(name.to_owned())
    } else {
        Err(ArcanaError::new(format!(
            "invalid Arcana consumer name {name:?}"
        )))
    }
}

fn format_duration(nanos: u64) -> String {
    const HOUR: u64 = 3_600_000_000_000;
    const MINUTE: u64 = 60_000_000_000;
    const SECOND: u64 = 1_000_000_000;
    const MILLISECOND: u64 = 1_000_000;
    const MICROSECOND: u64 = 1_000;

    if nanos >= SECOND {
        let hours = nanos / HOUR;
        let remainder = nanos % HOUR;
        let minutes = remainder / MINUTE;
        let seconds_nanos = remainder % MINUTE;
        let mut result = String::new();
        if hours > 0 {
            result.push_str(&format!("{hours}h"));
        }
        if minutes > 0 || hours > 0 {
            result.push_str(&format!("{minutes}m"));
        }
        let seconds = seconds_nanos / SECOND;
        let fraction = seconds_nanos % SECOND;
        if fraction == 0 {
            result.push_str(&format!("{seconds}s"));
        } else {
            result.push_str(&format!(
                "{seconds}.{}s",
                format!("{fraction:09}").trim_end_matches('0')
            ));
        }
        return result;
    }
    if nanos >= MILLISECOND {
        return scaled_duration(nanos, MILLISECOND, 6, "ms");
    }
    if nanos >= MICROSECOND {
        return scaled_duration(nanos, MICROSECOND, 3, "µs");
    }
    format!("{nanos}ns")
}

fn scaled_duration(nanos: u64, divisor: u64, width: usize, unit: &str) -> String {
    let whole = nanos / divisor;
    let remainder = nanos % divisor;
    if remainder == 0 {
        return format!("{whole}{unit}");
    }
    let fraction = format!("{remainder:0width$}", width = width)
        .trim_end_matches('0')
        .to_owned();
    format!("{whole}.{fraction}{unit}")
}

fn slice_empty(values: &&[String]) -> bool {
    values.is_empty()
}
