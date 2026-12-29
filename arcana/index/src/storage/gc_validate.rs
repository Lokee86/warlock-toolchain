use std::collections::BTreeSet;

use super::export::operation;
use super::store::validate_storage_id;
use super::{SnapshotManifest, StorageError};

pub(super) fn add_manifest_objects(
    objects: &mut BTreeSet<String>,
    manifest: &SnapshotManifest,
) -> Result<(), StorageError> {
    for language in manifest.languages.as_deref().unwrap_or_default() {
        if !language.shared_object_id.is_empty() {
            validate_storage_id(&language.shared_object_id).map_err(|_| {
                operation(format!(
                    "invalid shared_object_id {:?}",
                    language.shared_object_id
                ))
            })?;
            objects.insert(language.shared_object_id.clone());
        }
        for file in language.files.as_deref().unwrap_or_default() {
            validate_storage_id(&file.object_id)
                .map_err(|_| operation(format!("invalid object_id {:?}", file.object_id)))?;
            objects.insert(file.object_id.clone());
        }
    }
    Ok(())
}
