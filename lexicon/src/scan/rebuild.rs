use crate::{
    AnalysisPlan, Change, RecoveryOutcome,
    interstack::refresh_interstack,
    languages::{for_path, language_enabled, supported},
    repository::mirror_stat::path_stamp,
};

use super::engine::ScanEngine;
use super::legacy::remove_legacy_library;
use super::planner::prune_disabled_languages;
use super::{ScanExecutionError, ScanReport, execute_analysis_plans};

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

impl ScanEngine {
    pub fn rebuild(&self, languages: &[String]) -> Result<ScanReport, ScanExecutionError> {
        if self.git.is_none() {
            return self.direct_rebuild(languages);
        }
        let git = self.mirror_git();
        let mirror = self.mirror_root();
        let _guard = self.store.lock()?;
        let head = git.head_option()?;
        match self.store.recover_pending(head.as_deref())? {
            RecoveryOutcome::NoPending
            | RecoveryOutcome::Discarded
            | RecoveryOutcome::Published(_) => {}
        }
        git.reset_index()?;

        let (_, manifest) = self.load_manifest()?;
        remove_legacy_library(git.root())?;
        let sync_summary = mirror.sync_all_detailed(&self.repository, None, None)?;
        git.stage_source()?;
        let changes = git.source_changes()?;
        let (manifest, _) = prune_disabled_languages(manifest, &self.enabled_languages);

        let deferred = deferred_paths(&changes, languages);
        let languages = self.rebuild_languages(languages, &sync_summary.present_languages)?;
        let plans = languages
            .iter()
            .map(|language| AnalysisPlan {
                language: language.clone(),
                full: true,
                known_present: true,
                changed_files: Vec::new(),
                added_files: Vec::new(),
                removed_files: Vec::new(),
                context_files: Vec::new(),
            })
            .collect::<Vec<_>>();
        let temporary = self.store.root().join("tmp");
        let manifest = execute_analysis_plans(
            &self.store,
            &self.host,
            mirror.root(),
            &temporary,
            manifest,
            &plans,
        )?;
        let (manifest, _) = refresh_interstack(&self.store, mirror.root(), manifest)?;
        let (snapshot_id, committed_head) = self.commit_manifest_with_head(manifest, &deferred)?;
        if deferred.is_empty() {
            let index_stamp = path_stamp(&git.git_index_path());
            mirror.save_committed_stat(sync_summary.stat_entries, committed_head, index_stamp);
        } else {
            mirror.invalidate_stat_cache();
        }
        Ok(ScanReport {
            changed: changes,
            languages,
            snapshot_id,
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
                .filter(|language| language_enabled(language, &self.enabled_languages))
                .cloned()
                .collect());
        }

        let mut languages = requested.to_vec();
        languages.sort();
        languages.dedup();
        for language in &languages {
            if !supported(language) {
                return Err(ScanExecutionError::new(format!(
                    "unsupported Lexicon language {language:?}"
                )));
            }
            if !language_enabled(language, &self.enabled_languages) {
                return Err(ScanExecutionError::new(format!(
                    "Lexicon language {language:?} is disabled"
                )));
            }
        }
        Ok(languages)
    }
}
