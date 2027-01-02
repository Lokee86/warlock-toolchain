use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use archivist_core::config::Config;
use archivist_core::diagnostics::{ArchivistError, Diagnostic};
use archivist_core::markdown::{ParsedDocument, parse_markdown};
use archivist_core::pathutil::{normalize_rel_path, verify_no_symlink_components};
use globset::Glob;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::frontmatter::{ParsedFrontmatter, validate_frontmatter};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SectionRule {
    #[serde(default)]
    pub path_pattern: Option<String>,
    #[serde(default)]
    pub document_type: Option<String>,
    #[serde(default)]
    pub required_headings: Vec<String>,
    #[serde(default)]
    pub forbidden_headings: Vec<String>,
    #[serde(default)]
    pub max_lines: Option<usize>,
    #[serde(default)]
    pub require_parent_link: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DocumentPolicy {
    #[serde(default)]
    pub rules: Vec<SectionRule>,
    #[serde(default)]
    pub exclude_patterns: Vec<String>,
}

impl DocumentPolicy {
    /// Loads external document format schemas from `config.format.schema_dir` /
    /// `document_schema_dir` and binds them via `config.format.path_rules`.
    pub fn load_from_config(repo_root: &Path, config: &Config) -> Result<Self, ArchivistError> {
        if !config.format.enabled {
            return Ok(Self::default());
        }
        let dir_rel = if !config.format.document_schema_dir.is_empty() {
            &config.format.document_schema_dir
        } else if !config.format.schema_dir.is_empty() {
            &config.format.schema_dir
        } else if !config.format.default_schema.is_empty() || !config.format.path_rules.is_empty() {
            return Err(ArchivistError::InvalidConfig(
                "schema rules require a schema directory".into(),
            ));
        } else {
            return Ok(Self::default());
        };
        let schema_dir = verify_no_symlink_components(repo_root, Path::new(dir_rel))?;
        let mut schemas: BTreeMap<String, SectionRule> = BTreeMap::new();
        if schema_dir.is_dir() {
            for entry in fs::read_dir(&schema_dir)? {
                let entry = entry?;
                let path = entry.path();
                if !matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("json" | "toml")
                ) {
                    continue;
                }
                if !verify_no_symlink_components(&schema_dir, &path)?.is_file() {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let raw = fs::read_to_string(&path)?;
                let parsed: SectionRule = match path.extension().and_then(|e| e.to_str()) {
                    Some("json") => serde_json::from_str(&raw).map_err(|e| {
                        ArchivistError::InvalidConfig(format!("{}: {e}", path.display()))
                    })?,
                    Some("toml") => toml::from_str(&raw).map_err(|e| {
                        ArchivistError::InvalidConfig(format!("{}: {e}", path.display()))
                    })?,
                    _ => continue,
                };
                if schemas.insert(stem.to_owned(), parsed).is_some() {
                    return Err(ArchivistError::InvalidConfig(format!(
                        "duplicate schema: {stem}"
                    )));
                }
            }
        }
        let resolve = |name: &str| {
            schemas.get(name).cloned().ok_or_else(|| {
                ArchivistError::InvalidConfig(format!("unknown document schema: {name}"))
            })
        };
        let mut rules = Vec::new();
        for pr in &config.format.path_rules {
            Glob::new(&pr.pattern.replace('\\', "/"))
                .map_err(|err| ArchivistError::InvalidConfig(err.to_string()))?;
            let mut rule = resolve(&pr.schema)?;
            rule.path_pattern = Some(pr.pattern.clone());
            rules.push(rule);
        }
        if !config.format.default_schema.is_empty() {
            rules.push(resolve(&config.format.default_schema)?);
        }
        Ok(Self {
            rules,
            exclude_patterns: Vec::new(),
        })
    }

    pub fn fingerprint(&self, config: &Config) -> String {
        let payload = serde_json::json!({
            "version": 2,
            "drift": &config.drift,
            "policy": self,
            "frontmatter": &config.frontmatter,
            "parent_link": &config.parent_link,
        });
        let digest = Sha256::digest(payload.to_string().as_bytes());
        format!("sha256:{digest:x}")
    }
}

/// Selects which evaluation passes `evaluate_document_scoped` runs. Used by
/// `scribe check --frontmatter/--format` selectors; `EvalScope::all()`
/// reproduces the default behavior exactly.
#[derive(Debug, Clone, Copy)]
pub struct EvalScope {
    pub frontmatter: bool,
    pub rules: bool,
    pub drift: bool,
}

impl EvalScope {
    pub fn all() -> Self {
        Self {
            frontmatter: true,
            rules: true,
            drift: true,
        }
    }
}

/// Evaluates frontmatter and declarative document policy rules against one Markdown file.
pub fn evaluate_document(
    rel_path: &Path,
    text: &str,
    config: &Config,
    policy: &DocumentPolicy,
) -> Vec<Diagnostic> {
    evaluate_document_scoped(rel_path, text, config, policy, &EvalScope::all())
}

/// Scoped variant of `evaluate_document`.
pub fn evaluate_document_scoped(
    rel_path: &Path,
    text: &str,
    config: &Config,
    policy: &DocumentPolicy,
    scope: &EvalScope,
) -> Vec<Diagnostic> {
    let rel_str = normalize_rel_path(rel_path);
    for pat in &policy.exclude_patterns {
        if let Ok(glob) = Glob::new(&pat.replace('\\', "/"))
            && glob.compile_matcher().is_match(&rel_str)
        {
            return Vec::new();
        }
    }

    let (fm, fm_diags) = validate_frontmatter(rel_path, text, &config.frontmatter);
    let mut diags = Vec::new();
    if scope.frontmatter {
        diags.extend(fm_diags);
    }

    if is_policy_exempt(fm.as_ref()) {
        return diags;
    }

    let stem = rel_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let parsed = parse_markdown(text, stem);
    if scope.rules {
        evaluate_policy_rules(
            rel_path,
            &rel_str,
            text,
            config,
            policy,
            &parsed,
            fm.as_ref(),
            &mut diags,
        );
    }

    if scope.drift {
        diags.extend(evaluate_drift_guards(
            rel_path, &rel_str, text, config, &parsed,
        ));
    }

    diags
}

#[allow(clippy::too_many_arguments)]
fn evaluate_policy_rules(
    rel_path: &Path,
    rel_str: &str,
    text: &str,
    config: &Config,
    policy: &DocumentPolicy,
    parsed: &ParsedDocument,
    fm: Option<&ParsedFrontmatter>,
    diags: &mut Vec<Diagnostic>,
) {
    let doc_type = fm
        .and_then(|f| f.fields.get("document_type"))
        .and_then(|v| v.as_str());

    let headings_lower: Vec<String> = parsed
        .headings
        .iter()
        .map(|h| h.text.to_ascii_lowercase())
        .collect();

    for rule in &policy.rules {
        if let Some(pat) = &rule.path_pattern {
            let Ok(glob) = Glob::new(&pat.replace('\\', "/")) else {
                continue;
            };
            if !glob.compile_matcher().is_match(rel_str) {
                continue;
            }
        }
        if let Some(expected_type) = &rule.document_type
            && doc_type != Some(expected_type.as_str())
        {
            continue;
        }
        for required in &rule.required_headings {
            if !headings_lower
                .iter()
                .any(|h| h == &required.to_ascii_lowercase())
            {
                diags.push(
                    Diagnostic::error(
                        "DOC_MISSING_SECTION",
                        format!("missing required section heading '{required}'"),
                    )
                    .with_location(rel_path, Some(1)),
                );
            }
        }
        for forbidden in &rule.forbidden_headings {
            if headings_lower
                .iter()
                .any(|h| h == &forbidden.to_ascii_lowercase())
            {
                diags.push(
                    Diagnostic::error(
                        "DOC_FORBIDDEN_SECTION",
                        format!("forbidden section heading '{forbidden}'"),
                    )
                    .with_location(rel_path, Some(1)),
                );
            }
        }
        if let Some(max_lines) = rule.max_lines {
            let line_count = text.lines().count();
            if line_count > max_lines {
                diags.push(
                    Diagnostic::error(
                        "DOC_MAX_LINES_EXCEEDED",
                        format!("document has {line_count} lines (maximum {max_lines})"),
                    )
                    .with_location(rel_path, Some(max_lines + 1)),
                );
            }
        }
        if rule.require_parent_link {
            let label = format!("{}:", config.parent_link.label);
            if !text.contains(&label) {
                diags.push(
                    Diagnostic::error(
                        "DOC_MISSING_PARENT_LINK",
                        format!("missing parent navigation marker '{label}'"),
                    )
                    .with_location(rel_path, Some(1)),
                );
            }
        }
    }
}

/// Declarative drift guards: flags configured `drift.retired_patterns` in the
/// prose of active documents, skipping historical docs, `docs/decisions/`, and
/// `drift.ignore_paths` globs.
fn evaluate_drift_guards(
    rel_path: &Path,
    rel_str: &str,
    text: &str,
    config: &Config,
    parsed: &ParsedDocument,
) -> Vec<Diagnostic> {
    let mut diags = Vec::new();
    if config.drift.retired_patterns.is_empty()
        || archivist_core::is_historical_document(rel_path, &parsed.title)
    {
        return diags;
    }
    for pattern in &config.drift.ignore_paths {
        if let Ok(glob) = Glob::new(&pattern.replace('\\', "/"))
            && glob.compile_matcher().is_match(rel_str)
        {
            return diags;
        }
    }
    for (line_no, line) in archivist_core::prose_lines(text) {
        for pattern in &config.drift.retired_patterns {
            if line.contains(pattern.as_str()) {
                diags.push(
                    Diagnostic::error(
                        "DRIFT_RETIRED_PATTERN",
                        format!("retired pattern '{pattern}' appears in active documentation"),
                    )
                    .with_location(rel_path, Some(line_no + 1)),
                );
            }
        }
    }
    diags
}

fn is_policy_exempt(fm: Option<&ParsedFrontmatter>) -> bool {
    let Some(fm) = fm else {
        return false;
    };
    let exempt = fm
        .fields
        .get("policy_exempt")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let has_reason = fm
        .fields
        .get("policy_exempt_reason")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    exempt && has_reason
}
