use crate::{
    AnalysisPlan, Change, SnapshotManifest,
    languages::{for_path, language_enabled, supported},
    repository::{SourceState, source_state::SourceScan},
};

use super::direct::empty_manifest;
use super::{IndexBuilder, ScanExecutionError, ScanPlan, planner::prune_disabled_languages};

// A rename can cross language boundaries. Each side advances independently.
pub(super) fn deferred_paths<'a>(changes: &'a [Change], requested: &[String]) -> Vec<&'a str> {
    if requested.is_empty() {
        return Vec::new();
    }
    changes
        .iter()
        .flat_map(|change| [change.old.as_str(), change.new.as_str()])
        .filter(|path| {
            !path.is_empty() && for_path(path).iter().any(|lang| !requested.contains(lang))
        })
        .collect()
}

impl IndexBuilder<'_> {
    pub(super) fn forced(
        &self,
        manifest: SnapshotManifest,
        scan: &SourceScan,
        previous: Option<&SourceState>,
        requested: &[String],
    ) -> Result<ScanPlan, ScanExecutionError> {
        let (manifest, _) = prune_disabled_languages(manifest, self.enabled_languages);
        let languages = self.rebuild_languages(requested, &scan.present_languages)?;
        if previous.is_none()
            && !requested.is_empty()
            && scan.state.state_digest != manifest.state_commit
            && manifest
                .languages
                .iter()
                .flatten()
                .any(|entry| entry.language != "interstack" && !languages.contains(&entry.language))
        {
            return Err(ScanExecutionError::new(
                "cannot preserve unselected changes without matching source state; run arcana scan first",
            ));
        }
        Ok(ScanPlan {
            manifest: if requested.is_empty() {
                empty_manifest()
            } else {
                manifest
            },
            analyses: languages
                .into_iter()
                .map(|language| AnalysisPlan {
                    language,
                    full: true,
                    known_present: true,
                    changed_files: Vec::new(),
                    added_files: Vec::new(),
                    removed_files: Vec::new(),
                    context_files: Vec::new(),
                })
                .collect(),
            pruned_disabled_languages: false,
        })
    }

    pub(super) fn rebuild_languages(
        &self,
        requested: &[String],
        present_languages: &[String],
    ) -> Result<Vec<String>, ScanExecutionError> {
        if requested.is_empty() {
            return Ok(present_languages
                .iter()
                .filter(|language| language_enabled(language, self.enabled_languages))
                .cloned()
                .collect());
        }

        let mut languages = requested.to_vec();
        languages.sort();
        languages.dedup();
        for language in &languages {
            if !supported(language) {
                return Err(ScanExecutionError::new(format!(
                    "unsupported Arcana language {language:?}"
                )));
            }
            if !language_enabled(language, self.enabled_languages) {
                return Err(ScanExecutionError::new(format!(
                    "Arcana language {language:?} is disabled"
                )));
            }
        }
        Ok(languages)
    }
}
