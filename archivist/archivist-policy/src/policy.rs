use std::path::Path;

use archivist_core::config::Config;
use archivist_core::diagnostics::Diagnostic;
use archivist_core::markdown::parse_markdown;
use archivist_core::pathutil::normalize_rel_path;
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
    pub fn fingerprint(&self, config: &Config) -> String {
        let payload = serde_json::json!({
            "policy": self,
            "frontmatter": &config.frontmatter,
            "parent_link": &config.parent_link,
        });
        let digest = Sha256::digest(payload.to_string().as_bytes());
        format!("sha256:{digest:x}")
    }
}

/// Evaluates frontmatter and declarative document policy rules against one Markdown file.
pub fn evaluate_document(
    rel_path: &Path,
    text: &str,
    config: &Config,
    policy: &DocumentPolicy,
) -> Vec<Diagnostic> {
    let rel_str = normalize_rel_path(rel_path);
    for pat in &policy.exclude_patterns {
        if let Ok(glob) = Glob::new(&pat.replace('\\', "/"))
            && glob.compile_matcher().is_match(&rel_str)
        {
            return Vec::new();
        }
    }

    let (fm, mut diags) = validate_frontmatter(rel_path, text, &config.frontmatter);

    if is_policy_exempt(fm.as_ref()) {
        return diags;
    }

    let stem = rel_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let parsed = parse_markdown(text, stem);
    let doc_type = fm
        .as_ref()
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
            if !glob.compile_matcher().is_match(&rel_str) {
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
