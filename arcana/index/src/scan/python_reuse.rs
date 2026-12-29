//! Reuse a verified Python fact set only when all extraction inputs are equivalent.
use sha2::{Digest, Sha256};
use std::path::Path;

use super::{IndexBuilder, ScanExecutionError, ScanPlan};
use crate::repository::{SourceState, source_state::SourceScan};
use crate::{FactRecord, FileEntry, LanguageEntry, content_id};

impl IndexBuilder<'_> {
    pub(super) fn reuse_python_extraction(
        &self,
        plan: &mut ScanPlan,
        scan: &SourceScan,
        base: &SourceState,
    ) -> Result<(), ScanExecutionError> {
        let ([analysis], [change]) = (plan.analyses.as_slice(), scan.changes.as_slice()) else {
            return Ok(());
        };
        if analysis.full || analysis.language != "python" || change.status != "M" {
            return Ok(());
        }
        let path = &change.new;
        let (Some(old), Some(current), Some(previous)) = (
            base.entries.get(path),
            scan.state.entries.get(path),
            plan.manifest
                .languages
                .iter_mut()
                .flatten()
                .find(|entry| entry.language == "python"),
        ) else {
            return Ok(());
        };
        if current.stamp.size <= old.stamp.size || previous.dependency_index_id.is_empty() {
            return Ok(());
        }
        let Some(entry) =
            self.python_extension(previous, path, old.stamp.size, current.content_id)?
        else {
            return Ok(());
        };

        *previous = entry;
        plan.analyses.clear();
        crate::perf::emit(
            "python.reused_extraction",
            std::time::Duration::ZERO,
            &[("files", 1)],
        );
        Ok(())
    }

    fn python_extension(
        &self,
        previous: &LanguageEntry,
        path: &str,
        size: u64,
        expected: [u8; 32],
    ) -> Result<Option<LanguageEntry>, ScanExecutionError> {
        let (Some(adapter), Ok(size)) = (self.host.builtin_python(), usize::try_from(size)) else {
            return Ok(None);
        };
        let mut updated = previous.clone();
        let Some(file) = updated
            .files
            .iter_mut()
            .flatten()
            .find(|file| file.path == path)
        else {
            return Ok(None);
        };
        let source = crate::config::verify_no_symlink_components(self.repository, Path::new(path))?;
        let bytes = std::fs::read(source)?;
        // A stamp provides a candidate length only. The old manifest proves the bytes.
        if bytes
            .get(..size)
            .is_none_or(|prefix| content_id(prefix) != file.content_id)
            || !adapter.equivalent_extension(path, &bytes, size)
        {
            return Ok(None);
        }
        let shared = self.store.load_object(&previous.shared_object_id)?;
        previous.validate_object_owner(&shared, None)?;
        if !adapter.structure_matches(self.repository, &previous.repository, &shared.records)? {
            return Ok(None);
        }

        let actual = Sha256::digest(&bytes);
        if actual[..] != expected {
            return Err(ScanExecutionError::new(
                "source changed during analysis, retry arcana scan",
            ));
        }
        if !self.update_file_digest(previous, file, format!("sha256:{actual:x}"))? {
            return Ok(None);
        }
        updated.dependency_index_id = self.store.rebind_topology(previous, &updated)?;
        Ok(Some(updated))
    }

    fn update_file_digest(
        &self,
        previous: &LanguageEntry,
        file: &mut FileEntry,
        digest: String,
    ) -> Result<bool, ScanExecutionError> {
        let path = file.path.as_str();
        let mut object = self.store.load_object(&file.object_id)?;
        previous.validate_object_owner(&object, Some((path, &file.content_id)))?;
        let mut files = object.records.iter_mut().filter_map(|record| match record {
            FactRecord::Node(node) if node.kind == "file" => Some(node),
            _ => None,
        });
        let Some(node) = files.next() else {
            return Ok(false);
        };
        if files.next().is_some()
            || node.path != path
            || node.content_id.as_ref() != Some(&file.content_id)
        {
            return Ok(false);
        }
        file.content_id = digest;
        node.content_id = Some(file.content_id.clone());
        object.source_content_id.clone_from(&file.content_id);
        file.object_id = self.store.write_object(&object)?;
        Ok(true)
    }
}
