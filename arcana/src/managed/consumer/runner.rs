#[cfg(test)]
use std::fs;
use std::io::Write;
use std::path::Path;

use arcana_index::validate_sha256_id;

use crate::managed::{api::error::ArcanaError, config::verify_repository};
use crate::publication::{pin_snapshot, state::Pin};

use super::definition::ConsumerDefinition;
use super::intents::pending_path;
use super::process::invoke;
use super::registry::{list_consumer_paths, load_consumer_definition, validate_consumer_name};
use super::state::{ConsumerSuccessState, parse_receipt};

pub fn run_consumers(
    repository: &Path,
    state_root: &Path,
    snapshot_id: &str,
    output: Option<&mut dyn Write>,
) -> Result<(), ArcanaError> {
    let pin = pin_snapshot(state_root, snapshot_id)?;
    run_registered(
        repository,
        &pin,
        output,
        &|| false,
        DeliveryMode::Registered,
    )
}

pub(in crate::managed) fn run_pinned(
    repository: &Path,
    pin: &Pin,
    output: Option<&mut dyn Write>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ArcanaError> {
    run_registered(repository, pin, output, cancelled, DeliveryMode::Automatic)
}

fn run_registered(
    repository: &Path,
    pin: &Pin,
    mut output: Option<&mut dyn Write>,
    cancelled: &dyn Fn() -> bool,
    mode: DeliveryMode,
) -> Result<(), ArcanaError> {
    let paths = list_consumer_paths(pin.root())?;
    let mut failures = Vec::new();
    for path in paths {
        if cancelled() {
            failures.push("consumer delivery cancelled".to_owned());
            break;
        }
        let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
            failures.push("Arcana consumer has non-UTF-8 filename".to_owned());
            continue;
        };
        let sink = output
            .as_mut()
            .map(|writer| &mut **writer as &mut dyn Write);
        let result = load_consumer_definition(&path).and_then(|definition| {
            deliver(repository, pin, name, &definition, sink, mode, cancelled)
        });
        if let Err(error) = result {
            failures.push(format!("Arcana consumer {name}: {error}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(ArcanaError::new(failures.join("; ")))
    }
}

/// Explicit retry uses the requested immutable generation, without re-analysis.
pub fn run_consumer(
    repository: &Path,
    state_root: &Path,
    name: &str,
    snapshot_id: &str,
    output: Option<&mut dyn Write>,
) -> Result<(), ArcanaError> {
    let pin = pin_snapshot(state_root, snapshot_id)?;
    run_consumer_pinned(repository, &pin, name, output)
}

/// Replay an installed hook against an exact physical generation selected by the CLI.
pub fn run_consumer_pinned(
    repository: &Path,
    pin: &Pin,
    name: &str,
    output: Option<&mut dyn Write>,
) -> Result<(), ArcanaError> {
    run_consumer_pinned_with_cancel(repository, pin, name, output, &|| false)
}

pub(crate) fn run_consumer_pinned_with_cancel(
    repository: &Path,
    pin: &Pin,
    name: &str,
    output: Option<&mut dyn Write>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ArcanaError> {
    let name = validate_consumer_name(name)?;
    let definition = load_consumer_definition(&pin.root().join("consumers").join(&name))?;
    deliver(
        repository,
        pin,
        &name,
        &definition,
        output,
        DeliveryMode::Registered,
        cancelled,
    )
}

/// Run the exact approved definition for a selected semantic snapshot.
pub fn run_definition(
    repository: &Path,
    state_root: &Path,
    name: &str,
    snapshot_id: &str,
    definition: &ConsumerDefinition,
    output: Option<&mut dyn Write>,
) -> Result<(), ArcanaError> {
    let pin = pin_snapshot(state_root, snapshot_id)?;
    run_definition_pinned(repository, &pin, name, definition, output)
}

pub fn run_definition_pinned(
    repository: &Path,
    pin: &Pin,
    name: &str,
    definition: &ConsumerDefinition,
    output: Option<&mut dyn Write>,
) -> Result<(), ArcanaError> {
    run_definition_pinned_with_cancel(repository, pin, name, definition, output, &|| false)
}

pub fn run_definition_pinned_with_cancel(
    repository: &Path,
    pin: &Pin,
    name: &str,
    definition: &ConsumerDefinition,
    output: Option<&mut dyn Write>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ArcanaError> {
    deliver(
        repository,
        pin,
        name,
        definition,
        output,
        DeliveryMode::Standalone,
        cancelled,
    )
}

/// Select automatic delivery or an explicit reviewed retry of an installed registration.
pub enum RegisteredDelivery<'a> {
    Automatic,
    Explicit(&'a mut dyn Write),
}

pub fn run_registered_definition_pinned_with_cancel(
    repository: &Path,
    pin: &Pin,
    name: &str,
    definition: &ConsumerDefinition,
    delivery: RegisteredDelivery<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ArcanaError> {
    let (output, mode) = match delivery {
        RegisteredDelivery::Automatic => (None, DeliveryMode::ApprovedAutomatic),
        RegisteredDelivery::Explicit(output) => (Some(output), DeliveryMode::Approved),
    };
    deliver(repository, pin, name, definition, output, mode, cancelled)
}

#[derive(Clone, Copy)]
enum DeliveryMode {
    Standalone,
    Registered,
    Automatic,
    Approved,
    ApprovedAutomatic,
}

impl DeliveryMode {
    fn registered(self) -> bool {
        !matches!(self, Self::Standalone)
    }
    fn automatic(self) -> bool {
        matches!(self, Self::Automatic | Self::ApprovedAutomatic)
    }
    fn restricted(self) -> bool {
        matches!(
            self,
            Self::Standalone | Self::Approved | Self::ApprovedAutomatic
        )
    }
}

fn deliver(
    repository: &Path,
    pin: &Pin,
    name: &str,
    definition: &ConsumerDefinition,
    output: Option<&mut dyn Write>,
    mode: DeliveryMode,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ArcanaError> {
    if cancelled() {
        return Err(ArcanaError::new("consumer delivery cancelled"));
    }
    let name = validate_consumer_name(name)?;
    definition.validate()?;
    let state = pin.root();
    verify_repository(repository, state)?;
    let success = state.join("consumer-state").join(&name);
    // A newer successful generation must not overwrite an earlier failed
    // delivery. Explicit replay clears only its own pending receipt.
    let pending = pending_path(state, &name, &pin.generation);
    super::atomic::validate_target(&success)?;
    let delivery = ConsumerSuccessState::for_delivery(pin, &name, definition)?;
    let Some(_guard) = prepare_delivery(state, &name, definition, &delivery, mode)? else {
        return Ok(());
    };
    // A later scan can finish delivery while this one waits to acquire the
    // consumer lock. Leave the older intent available for explicit replay.
    if mode.automatic()
        && crate::publication::current(state)?.is_none_or(|head| head.generation != pin.generation)
    {
        return Err(ArcanaError::new(
            "consumer generation superseded before delivery; explicitly retry the pending generation",
        ));
    }
    if cancelled() {
        return Err(ArcanaError::new("consumer delivery cancelled"));
    }
    invoke(
        definition,
        repository,
        state,
        &delivery,
        output,
        mode.restricted(),
        cancelled,
    )?;
    delivery.save(&success)?;
    std::fs::remove_file(pending).map_err(Into::into)
}

fn prepare_delivery(
    state: &Path,
    name: &str,
    definition: &ConsumerDefinition,
    delivery: &ConsumerSuccessState,
    mode: DeliveryMode,
) -> Result<Option<crate::managed::StoreLock>, ArcanaError> {
    // Registration mutations take these locks in the same order. Keep the
    // registry stable even when the name is busy and a receipt must be saved.
    let _registry = super::registry::registry_lock(state)?;
    let guard = super::registry::try_consumer_lock(state, name)?;
    if mode.registered() {
        let current = load_consumer_definition(&state.join("consumers").join(name))?;
        if current != *definition {
            return Err(ArcanaError::new(
                "consumer registration changed before delivery",
            ));
        }
    }
    let pending = pending_path(state, name, &delivery.generation);
    super::atomic::validate_target(&pending)?;
    if mode.automatic() && !pending.try_exists()? {
        return Ok(None);
    }
    let transaction = mode
        .automatic()
        .then(|| publication_transaction(state, delivery))
        .transpose()?;
    ensure_pending(&pending, delivery, transaction.as_deref())?;
    guard.map(Some).ok_or_else(|| super::registry::busy(name))
}

fn publication_transaction(
    state: &Path,
    delivery: &ConsumerSuccessState,
) -> Result<String, ArcanaError> {
    validate_sha256_id(&delivery.generation)
        .map_err(|error| ArcanaError::new(error.to_string()))?;
    let marker = state
        .join("generations")
        .join(delivery.generation.trim_start_matches("sha256:"))
        .join("transaction");
    let transaction = super::atomic::read_bounded(&marker, 128)?;
    String::from_utf8(transaction).map_err(|_| ArcanaError::new("invalid publication transaction"))
}

fn ensure_pending(
    path: &Path,
    delivery: &ConsumerSuccessState,
    transaction: Option<&str>,
) -> Result<(), ArcanaError> {
    if !path.try_exists()? {
        return if transaction.is_some() {
            Err(ArcanaError::new("publication consumer intent disappeared"))
        } else {
            delivery.save(path)
        };
    }
    let (saved, value) = parse_receipt(path)
        .map_err(|error| ArcanaError::new(format!("invalid pending consumer delivery: {error}")))?;
    if transaction.is_some_and(|expected| value["transaction"] != expected) {
        return Err(ArcanaError::new(
            "consumer intent does not match the publication",
        ));
    }
    if saved != *delivery {
        return Err(ArcanaError::new(
            "pending consumer delivery belongs to a different registration",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::intents::discard_uncommitted_intents;
    use super::*;

    fn definition() -> ConsumerDefinition {
        ConsumerDefinition {
            version: 1,
            command: "consumer".into(),
            args: vec![],
            timeout_nanos: 0,
        }
    }

    fn delivery() -> ConsumerSuccessState {
        ConsumerSuccessState {
            version: super::super::CONSUMER_STATE_VERSION,
            generation: format!("sha256:{}", "a".repeat(64)),
            snapshot_id: format!("sha256:{}", "b".repeat(64)),
            delivery_id: format!("sha256:{}", "c".repeat(64)),
        }
    }

    #[test]
    fn stale_registration_cannot_restore_pending_or_dispatch() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path();
        let original = definition();
        let receipt = delivery();
        let name = "hook.json";
        super::super::registry::add_consumer_definition(state, name, &original).unwrap();
        let observed = load_consumer_definition(&state.join("consumers").join(name)).unwrap();
        super::super::registry::remove_consumer_definition(state, name).unwrap();
        assert!(
            prepare_delivery(state, name, &observed, &receipt, DeliveryMode::Registered).is_err()
        );
        assert!(!pending_path(state, name, &receipt.generation).exists());
        let mut replacement = original;
        replacement.args.push("new".into());
        super::super::registry::add_consumer_definition(state, name, &replacement).unwrap();
        assert!(
            prepare_delivery(state, name, &observed, &receipt, DeliveryMode::Registered).is_err()
        );
        assert!(!pending_path(state, name, &receipt.generation).exists());
    }

    #[test]
    fn busy_delivery_retains_receipt_and_approved_delivery_stays_independent() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path();
        let definition = definition();
        let receipt = delivery();
        let name = "hook.json";
        super::super::registry::add_consumer_definition(state, name, &definition).unwrap();
        let guard = super::super::registry::consumer_lock(state, name).unwrap();
        let error = prepare_delivery(state, name, &definition, &receipt, DeliveryMode::Registered)
            .unwrap_err();
        assert!(error.to_string().contains("busy"));
        let pending = pending_path(state, name, &receipt.generation);
        assert!(pending.exists());
        drop(guard);
        super::super::registry::remove_consumer_definition(state, name).unwrap();
        assert!(!pending.exists());
        let guard = prepare_delivery(state, name, &definition, &receipt, DeliveryMode::Standalone)
            .unwrap()
            .unwrap();
        assert!(pending.exists());
        assert!(super::super::registry::remove_consumer_definition(state, name).is_err());
        drop(guard);
    }

    #[test]
    fn automatic_delivery_requires_the_matching_committed_intent() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path();
        let definition = definition();
        let receipt = delivery();
        let name = "hook.json";
        super::super::registry::add_consumer_definition(state, name, &definition).unwrap();
        let pending = pending_path(state, name, &receipt.generation);
        for mode in [DeliveryMode::Automatic, DeliveryMode::ApprovedAutomatic] {
            assert!(
                prepare_delivery(state, name, &definition, &receipt, mode)
                    .unwrap()
                    .is_none()
            );
            assert!(!pending.exists());
        }
        let generation = state.join("generations").join("a".repeat(64));
        fs::create_dir_all(&generation).unwrap();
        fs::write(generation.join("transaction"), b"transaction").unwrap();
        let mut other = receipt.clone();
        other.delivery_id = format!("sha256:{}", "d".repeat(64));
        other.save(&pending).unwrap();
        assert!(
            prepare_delivery(state, name, &definition, &receipt, DeliveryMode::Automatic).is_err()
        );
        let mut wrong = serde_json::to_value(&other).unwrap();
        wrong["transaction"] = serde_json::json!("transaction");
        fs::write(&pending, serde_json::to_vec(&wrong).unwrap()).unwrap();
        assert!(
            prepare_delivery(state, name, &definition, &receipt, DeliveryMode::Automatic).is_err()
        );
        let mut staged = serde_json::to_value(&receipt).unwrap();
        staged["transaction"] = serde_json::json!("transaction");
        fs::write(&pending, serde_json::to_vec(&staged).unwrap()).unwrap();
        let guard = prepare_delivery(
            state,
            name,
            &definition,
            &receipt,
            DeliveryMode::ApprovedAutomatic,
        )
        .unwrap()
        .unwrap();
        drop(guard);
        let mut replacement = definition.clone();
        replacement.args.push("changed".into());
        super::super::registry::add_consumer_definition(state, name, &replacement).unwrap();
        assert!(
            prepare_delivery(state, name, &definition, &receipt, DeliveryMode::Approved).is_err()
        );
        assert!(pending.exists());
    }

    #[test]
    fn recovery_validates_all_intents_before_removing_any() {
        let temp = tempfile::tempdir().unwrap();
        let state = temp.path();
        let generation = format!("sha256:{}", "a".repeat(64));
        let snapshot = format!("sha256:{}", "b".repeat(64));
        let delivery = ConsumerSuccessState {
            version: super::super::CONSUMER_STATE_VERSION,
            generation: generation.clone(),
            snapshot_id: snapshot.clone(),
            delivery_id: format!("sha256:{}", "c".repeat(64)),
        };
        let directory = state.join("consumer-pending");
        fs::create_dir(&directory).unwrap();
        let first = pending_path(state, "first.json", &generation);
        let second = pending_path(state, "second.json", &generation);
        let mut receipt = serde_json::to_value(delivery).unwrap();
        receipt["transaction"] = serde_json::json!("expected");
        fs::write(&first, serde_json::to_vec(&receipt).unwrap()).unwrap();
        receipt["transaction"] = serde_json::json!("other");
        fs::write(&second, serde_json::to_vec(&receipt).unwrap()).unwrap();
        assert!(discard_uncommitted_intents(state, &generation, &snapshot, "expected").is_err());
        assert!(first.exists());
        assert!(second.exists());
    }
}
