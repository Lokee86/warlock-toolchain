use std::fs;
use std::path::Path;

use archivist_core::Config;
use archivist_policy::{DocumentPolicy, SectionRule, ValidationCache, evaluate_document};

#[test]
fn validates_frontmatter_rules_sections_exemptions_and_cache() {
    let config = Config::parse(
        r#"
[frontmatter]
enabled = true
default_format = "yaml"
allowed_formats = ["yaml", "toml"]
unknown_fields = "error"

[frontmatter.fields.document_id]
type = "uuid"
required = true

[frontmatter.fields.created]
type = "date"
required = true

[frontmatter.fields.document_type]
type = "string"
required = true

[frontmatter.fields.policy_exempt]
type = "boolean"

[frontmatter.fields.policy_exempt_reason]
type = "string"

[[frontmatter.rules]]
when_field = "policy_exempt"
equals = true
require = "policy_exempt_reason"
"#,
    )
    .unwrap();

    let policy = DocumentPolicy {
        rules: vec![SectionRule {
            path_pattern: Some("docs/**/*.md".into()),
            document_type: Some("adr".into()),
            required_headings: vec!["Context".into(), "Decision".into()],
            require_parent_link: true,
        }],
        exclude_patterns: vec!["docs/historical/**".into()],
    };

    // Valid ADR passes cleanly.
    let valid_adr = r#"---
document_id: 019f7d55-31e4-7366-a679-359c693253d2
created: "2026-12-15"
document_type: adr
---
# ADR 0001

Parent index: [Decisions](INDEX.md)

## Context
Background.

## Decision
Use Rust.
"#;
    assert!(evaluate_document(Path::new("docs/decisions/0001.md"), valid_adr, &config, &policy).is_empty());

    // Missing section + conditional rule violation (policy_exempt without reason).
    let invalid_adr = r#"---
document_id: not-a-uuid
created: "2026-12-15"
document_type: adr
policy_exempt: true
---
# Broken ADR
"#;
    let diags = evaluate_document(Path::new("docs/decisions/0002.md"), invalid_adr, &config, &policy);
    let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"FM_TYPE_MISMATCH"));
    assert!(codes.contains(&"FM_RULE_VIOLATION"));
    assert!(codes.contains(&"DOC_MISSING_SECTION"));
    assert!(codes.contains(&"DOC_MISSING_PARENT_LINK"));

    // Exempt doc with reason skips section checks.
    let exempt = r#"---
document_id: 019f7d55-31e4-7366-a679-359c693253d2
created: "2026-12-15"
document_type: adr
policy_exempt: true
policy_exempt_reason: legacy imported record
---
# Legacy
"#;
    assert!(evaluate_document(Path::new("docs/decisions/0003.md"), exempt, &config, &policy).is_empty());

    // ValidationCache round-trip & policy fingerprint invalidation.
    let dir = std::env::temp_dir().join(format!("archivist-policy-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let doc_path = dir.join("0001.md");
    fs::write(&doc_path, valid_adr).unwrap();

    let fp = policy.fingerprint(&config);
    let mut cache = ValidationCache::load(&dir, &fp);
    cache.record("docs/decisions/0001.md", &doc_path, valid_adr, Vec::new());
    cache.save(&dir).unwrap();

    let reloaded = ValidationCache::load(&dir, &fp);
    assert!(reloaded.lookup("docs/decisions/0001.md", &doc_path).is_some());
    let invalidated = ValidationCache::load(&dir, "sha256:different");
    assert!(invalidated.lookup("docs/decisions/0001.md", &doc_path).is_none());
    let _ = fs::remove_dir_all(&dir);
}
