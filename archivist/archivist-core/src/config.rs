use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::diagnostics::ArchivistError;

pub const DEFAULT_INDEX_FILE: &str = "INDEX.md";
pub const CONFIG_FILES: &[&str] = &["archivist.toml", "demon-docs.toml"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MarkerConfig {
    pub prefix: String,
}

impl Default for MarkerConfig {
    fn default() -> Self {
        Self {
            prefix: "archivist".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParentLinkConfig {
    pub label: String,
    pub folder_indexes: bool,
    pub indexed_files: bool,
}

impl Default for ParentLinkConfig {
    fn default() -> Self {
        Self {
            label: "Parent index".to_owned(),
            folder_indexes: true,
            indexed_files: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SectionsConfig {
    pub files_heading: String,
    pub stubs_heading: String,
    pub folders_heading: String,
    pub legacy_files_headings: Vec<String>,
    pub legacy_folders_headings: Vec<String>,
}

impl Default for SectionsConfig {
    fn default() -> Self {
        Self {
            files_heading: "Files".to_owned(),
            stubs_heading: "Stubs".to_owned(),
            folders_heading: "Folders".to_owned(),
            legacy_files_headings: Vec::new(),
            legacy_folders_headings: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesConfig {
    pub include_patterns: Vec<String>,
    pub exclude_patterns: Vec<String>,
    pub editable_parent_index_extensions: Vec<String>,
}

impl Default for FilesConfig {
    fn default() -> Self {
        Self {
            include_patterns: vec!["**/*.md".to_owned()],
            exclude_patterns: Vec::new(),
            editable_parent_index_extensions: vec![".md".to_owned()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditableConfig {
    pub parent_index_extensions: Vec<String>,
}

impl Default for EditableConfig {
    fn default() -> Self {
        Self {
            parent_index_extensions: vec![".md".to_owned()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchConfig {
    pub debounce_seconds: f64,
    pub ignored_dirs: Vec<String>,
    pub ignored_suffixes: Vec<String>,
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            debounce_seconds: 0.5,
            ignored_dirs: vec![
                ".git".to_owned(),
                ".warlock".to_owned(),
                "node_modules".to_owned(),
            ],
            ignored_suffixes: vec![".tmp".to_owned(), ".swp".to_owned()],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewConfig {
    pub undo_depth: usize,
    pub undo_max_age_days: u32,
}

impl Default for ReviewConfig {
    fn default() -> Self {
        Self {
            undo_depth: 20,
            undo_max_age_days: 30,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToggleConfig {
    pub enabled: bool,
}

impl Default for ToggleConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReverseIndexConfig {
    pub roots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodemapConfig {
    pub headings: Vec<String>,
    pub remove_undiscovered_links: bool,
    pub remove_low_score_links: bool,
}

impl Default for CodemapConfig {
    fn default() -> Self {
        Self {
            headings: vec!["Code map".to_owned(), "Component routing".to_owned()],
            remove_undiscovered_links: false,
            remove_low_score_links: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CoverageConfig {
    pub enabled: bool,
    pub manifest: String,
    pub ignore_members: Vec<String>,
}

impl Default for CoverageConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            manifest: "Cargo.toml".to_owned(),
            ignore_members: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DriftConfig {
    pub retired_patterns: Vec<String>,
    pub ignore_paths: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrontmatterField {
    #[serde(rename = "type")]
    pub field_type: String,
    pub required: bool,
    pub immutable: bool,
    pub generated: bool,
    pub default: Option<toml::Value>,
    pub default_from: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrontmatterRule {
    pub when_field: String,
    pub equals: Option<toml::Value>,
    pub require: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FrontmatterConfig {
    pub enabled: bool,
    pub default_format: String,
    pub allowed_formats: Vec<String>,
    pub default_author: String,
    pub unknown_fields: String,
    pub fields: BTreeMap<String, FrontmatterField>,
    pub rules: Vec<FrontmatterRule>,
}

impl Default for FrontmatterConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            default_format: "yaml".to_owned(),
            allowed_formats: vec!["yaml".to_owned(), "toml".to_owned()],
            default_author: String::new(),
            unknown_fields: "keep".to_owned(),
            fields: BTreeMap::new(),
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormatPathRule {
    pub pattern: String,
    pub schema: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FormatConfig {
    pub enabled: bool,
    pub schema_dir: String,
    pub document_schema_dir: String,
    pub default_schema: String,
    pub invalidation_similarity: f64,
    pub path_rules: Vec<FormatPathRule>,
}

impl Default for FormatConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            schema_dir: String::new(),
            document_schema_dir: String::new(),
            default_schema: String::new(),
            invalidation_similarity: 0.75,
            path_rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftConfig {
    pub folder: String,
    pub description_prefix: String,
}

impl Default for DraftConfig {
    fn default() -> Self {
        Self {
            folder: "stubs".to_owned(),
            description_prefix: "Draft:".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DescriptionConfig {
    pub file_template: String,
    pub folder_template: String,
}

impl Default for DescriptionConfig {
    fn default() -> Self {
        Self {
            file_template: "Documentation for {title}.".to_owned(),
            folder_template: "Index for {title}.".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DemonConfig {
    pub run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateConfig {
    pub managed_sections: Vec<String>,
    pub include_ownership: bool,
    pub include_does_not_belong: bool,
    pub include_related_docs: bool,
    pub include_notes: bool,
}

impl Default for TemplateConfig {
    fn default() -> Self {
        Self {
            managed_sections: Vec::new(),
            include_ownership: true,
            include_does_not_belong: true,
            include_related_docs: true,
            include_notes: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IoConfig {
    /// `"auto"` (in-place + WAL on Windows, atomic rename on Unix), `"inplace"`, or `"atomic"`.
    pub write_mode: String,
    /// Bounded parallel writer count (`0` = OS-tuned default: 4 on Windows, min(cpus, 8) on Unix).
    pub max_concurrent_writes: usize,
    /// Retry attempts on transient OS sharing/access locks (e.g. Windows Defender scan handles).
    pub retry_attempts: usize,
    /// Optional inter-file pacing delay in milliseconds for strict EDR environments.
    pub batch_yield_ms: u64,
}

impl Default for IoConfig {
    fn default() -> Self {
        Self {
            write_mode: "auto".to_owned(),
            max_concurrent_writes: 0,
            retry_attempts: 5,
            batch_yield_ms: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub docs_root: String,
    pub index_file: String,
    pub markers: MarkerConfig,
    pub parent_link: ParentLinkConfig,
    pub sections: SectionsConfig,
    pub draft: DraftConfig,
    pub description: DescriptionConfig,
    pub files: FilesConfig,
    pub editable: EditableConfig,
    pub watch: WatchConfig,
    pub demon: DemonConfig,
    pub review: ReviewConfig,
    pub index: ToggleConfig,
    pub links: ToggleConfig,
    pub reverse_index: ReverseIndexConfig,
    pub codemap: CodemapConfig,
    pub coverage: CoverageConfig,
    pub drift: DriftConfig,
    pub template: TemplateConfig,
    pub frontmatter: FrontmatterConfig,
    pub format: FormatConfig,
    pub io: IoConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            docs_root: "docs".to_owned(),
            index_file: DEFAULT_INDEX_FILE.to_owned(),
            markers: MarkerConfig::default(),
            parent_link: ParentLinkConfig::default(),
            sections: SectionsConfig::default(),
            draft: DraftConfig::default(),
            description: DescriptionConfig::default(),
            files: FilesConfig::default(),
            editable: EditableConfig::default(),
            watch: WatchConfig::default(),
            demon: DemonConfig::default(),
            review: ReviewConfig::default(),
            index: ToggleConfig::default(),
            links: ToggleConfig::default(),
            reverse_index: ReverseIndexConfig::default(),
            codemap: CodemapConfig::default(),
            coverage: CoverageConfig::default(),
            drift: DriftConfig::default(),
            template: TemplateConfig::default(),
            frontmatter: FrontmatterConfig::default(),
            format: FormatConfig::default(),
            io: IoConfig::default(),
        }
    }
}

impl Config {
    /// Loads `archivist.toml` (preferred) or `demon-docs.toml` from `repo_root`.
    /// Returns defaults when neither file exists.
    pub fn load(repo_root: &Path) -> Result<(Self, Option<PathBuf>), ArchivistError> {
        for name in CONFIG_FILES {
            let candidate = crate::verify_no_symlink_components(repo_root, Path::new(name))?;
            if candidate.is_file() {
                let raw = fs::read_to_string(&candidate)?;
                let parsed = Self::parse(&raw)?;
                return Ok((parsed, Some(candidate)));
            }
        }
        Ok((Self::default(), None))
    }

    pub fn parse(toml_text: &str) -> Result<Self, ArchivistError> {
        let mut config: Self = toml::from_str(toml_text)
            .map_err(|err| ArchivistError::InvalidConfig(err.to_string()))?;
        if config.index_file.trim().is_empty() {
            config.index_file = DEFAULT_INDEX_FILE.to_owned();
        }
        if config.docs_root.trim().is_empty() {
            config.docs_root = "docs".to_owned();
        }
        Ok(config)
    }

    pub fn docs_root_path(&self, repo_root: &Path) -> PathBuf {
        repo_root.join(&self.docs_root)
    }

    pub fn reverse_index_paths<'a>(&'a self, repo: &'a Path) -> impl Iterator<Item = PathBuf> + 'a {
        self.reverse_index.roots.iter().filter_map(move |root| {
            let path = Path::new(root).join("reverse-index.md");
            crate::verify_no_symlink_components(repo, &path).ok()
        })
    }

    /// Reverse indexes are written in their own batch and can live outside the docs tree.
    /// Only an exact match for every target permits a repository-relative transaction.
    pub fn transaction_root<'a, 'b>(
        &self,
        repo: &'a Path,
        docs: &'a Path,
        mut paths: impl Iterator<Item = &'b Path>,
    ) -> &'a Path {
        if !self.reverse_index.roots.is_empty()
            && paths.all(|path| self.reverse_index_paths(repo).any(|index| index == path))
        {
            repo
        } else {
            docs
        }
    }
}
