use super::{AnalysisPlan, ScanExecutionError};
use crate::{AdapterHost, SnapshotManifest};
use std::collections::{BTreeMap, btree_map::Entry};

pub(super) type AdapterFingerprints = BTreeMap<String, String>;

pub(super) fn adapter_fingerprints(
    host: &AdapterHost,
    manifest: &SnapshotManifest,
) -> Result<AdapterFingerprints, ScanExecutionError> {
    manifest
        .languages
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.language != "interstack")
        .map(|entry| {
            host.fingerprint_with_config(&entry.language, crate::CONFIG_VERSION)
                .map(|fingerprint| (entry.language.clone(), fingerprint))
                .map_err(ScanExecutionError::from)
        })
        .collect()
}

pub(super) fn capture_plan_fingerprints(
    host: &AdapterHost,
    plans: &[AnalysisPlan],
    fingerprints: &mut AdapterFingerprints,
) -> Result<(), ScanExecutionError> {
    for plan in plans {
        if let Entry::Vacant(slot) = fingerprints.entry(plan.language.clone()) {
            let fingerprint = host.fingerprint_with_config(slot.key(), crate::CONFIG_VERSION)?;
            slot.insert(fingerprint);
        }
    }
    Ok(())
}

pub(super) fn confirm_adapter_fingerprints(
    host: &AdapterHost,
    fingerprints: &AdapterFingerprints,
) -> Result<(), ScanExecutionError> {
    for (language, expected) in fingerprints {
        if host.fingerprint_with_config(language, crate::CONFIG_VERSION)? != *expected {
            return Err(ScanExecutionError::new(format!(
                "{language} adapter changed during analysis, retry arcana scan"
            )));
        }
    }
    Ok(())
}
