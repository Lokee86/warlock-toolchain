use super::ScanExecutionError;
use crate::{AdapterHost, SnapshotManifest};
use std::collections::BTreeMap;

pub(crate) fn adapter_fingerprints(
    host: &AdapterHost,
    manifest: &SnapshotManifest,
) -> Result<BTreeMap<String, String>, ScanExecutionError> {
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
