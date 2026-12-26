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
            forbidden_headings: Vec::new(),
            max_lines: None,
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
    assert!(
        evaluate_document(
            Path::new("docs/decisions/0001.md"),
            valid_adr,
            &config,
            &policy
        )
        .is_empty()
    );

    // Missing section + conditional rule violation (policy_exempt without reason).
    let invalid_adr = r#"---
document_id: not-a-uuid
created: "2026-12-15"
document_type: adr
policy_exempt: true
---
# Broken ADR
"#;
    let diags = evaluate_document(
        Path::new("docs/decisions/0002.md"),
        invalid_adr,
        &config,
        &policy,
    );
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
    assert!(
        evaluate_document(
            Path::new("docs/decisions/0003.md"),
            exempt,
            &config,
            &policy
        )
        .is_empty()
    );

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
    assert!(
        reloaded
            .lookup("docs/decisions/0001.md", &doc_path)
            .is_some()
    );
    let mtime = fs::metadata(&doc_path).unwrap().modified().unwrap();
    fs::write(&doc_path, valid_adr.replace("Context", "Missing")).unwrap();
    fs::File::options()
        .write(true)
        .open(&doc_path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert!(
        reloaded
            .lookup("docs/decisions/0001.md", &doc_path)
            .is_none()
    );
    let invalidated = ValidationCache::load(&dir, "sha256:different");
    assert!(
        invalidated
            .lookup("docs/decisions/0001.md", &doc_path)
            .is_none()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn normalizes_frontmatter_generates_uuid_date_strips_unknowns_and_loads_schema_dir() {
    let config = Config::parse(
        r#"
[frontmatter]
enabled = true
default_format = "yaml"
default_author = "brian"
unknown_fields = "remove"

[frontmatter.fields.document_id]
type = "uuid"
required = true
generated = true
immutable = true

[frontmatter.fields.created]
type = "date"
required = true
generated = true

[frontmatter.fields.author]
type = "string"
required = true
default_from = "frontmatter.default_author"

[format]
enabled = true
schema_dir = "schemas"

[[format.path_rules]]
pattern = "docs/decisions/*.md"
schema = "adr"
"#,
    )
    .unwrap();

    let raw = "---\nstray_key: dropme\n---\n# ADR 0009\n\n## Context\nWhy.\n\n## Decision\nWhat.\n";
    let updated = archivist_policy::normalize_frontmatter(
        Path::new("docs/decisions/0009.md"),
        raw,
        &config.frontmatter,
        "2026-12-15",
    )
    .unwrap()
    .expect("expected normalized frontmatter");
    assert!(!updated.contains("stray_key"));
    assert!(updated.contains("author: brian"));
    assert!(updated.contains("created: \"2026-12-15\""));
    assert!(updated.contains("document_id: "));

    // Re-normalizing is idempotent.
    assert!(
        archivist_policy::normalize_frontmatter(
            Path::new("docs/decisions/0009.md"),
            &updated,
            &config.frontmatter,
            "2026-12-15",
        )
        .unwrap()
        .is_none()
    );

    // Load schema_dir from disk and validate.
    let dir = std::env::temp_dir().join(format!("archivist-schema-dir-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("schemas")).unwrap();
    fs::write(
        dir.join("schemas/adr.toml"),
        "required_headings = [\"Context\", \"Decision\"]\nrequire_parent_link = false\n",
    )
    .unwrap();
    let mut bad = config.clone();
    bad.format.schema_dir = "../outside".into();
    assert!(DocumentPolicy::load_from_config(&dir, &bad).is_err());
    bad = config.clone();
    bad.format.path_rules[0].schema = "missing".into();
    assert!(DocumentPolicy::load_from_config(&dir, &bad).is_err());
    let policy = DocumentPolicy::load_from_config(&dir, &config).unwrap();
    assert!(
        evaluate_document(
            Path::new("docs/decisions/0009.md"),
            &updated,
            &config,
            &policy
        )
        .is_empty()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn enforces_forbidden_headings_max_lines_and_warlock_docs_rules() {
    let config = Config::default();
    let policy = DocumentPolicy {
        rules: vec![
            SectionRule {
                path_pattern: Some("docs/planning/roadmap.md".into()),
                required_headings: vec![
                    "Current status".into(),
                    "Expected ownership".into(),
                    "Planned behavior".into(),
                    "Implementation sequence".into(),
                    "Acceptance criteria".into(),
                    "Open decisions".into(),
                ],
                require_parent_link: true,
                ..SectionRule::default()
            },
            SectionRule {
                path_pattern: Some("**/MAINTAINER_MAP.md".into()),
                forbidden_headings: vec!["Code map".into()],
                max_lines: Some(120),
                ..SectionRule::default()
            },
        ],
        exclude_patterns: Vec::new(),
    };

    // Real repo roadmap passes cleanly.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roadmap_path = repo_root.join("docs/planning/roadmap.md");
    if roadmap_path.is_file() {
        let text = fs::read_to_string(&roadmap_path).unwrap();
        let diags = evaluate_document(
            Path::new("docs/planning/roadmap.md"),
            &text,
            &config,
            &policy,
        );
        assert!(diags.is_empty(), "roadmap failed policy: {diags:?}");
    }

    // Maintainer map with forbidden heading + >120 lines fails both checks.
    let bad_map = format!("# Map\n\n## Code map\n{}", "line\n".repeat(125));
    let diags = evaluate_document(
        Path::new("lexicon/docs/MAINTAINER_MAP.md"),
        &bad_map,
        &config,
        &policy,
    );
    let codes: Vec<&str> = diags.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"DOC_FORBIDDEN_SECTION"));
    assert!(codes.contains(&"DOC_MAX_LINES_EXCEEDED"));
}

#[test]
fn sync_preserves_nested_metadata_and_body_bytes() {
    let cfg = Config::parse(
        r#"
[frontmatter]
enabled = true
[frontmatter.fields.author]
default = 'A: "quoted" # value'
"#,
    )
    .unwrap();
    let path = Path::new("docs/a.md");
    let body = "# Body\r\n\r\n  trailing spaces  \r\n\r\n";
    let input =
        format!("---\r\nmeta:\r\n  labels: [blue, red]\r\n  literal: 'true'\r\n---\r\n{body}");
    let output =
        archivist_policy::normalize_frontmatter(path, &input, &cfg.frontmatter, "2026-12-15")
            .unwrap()
            .unwrap();
    assert!(output.ends_with(body));
    let fm = archivist_policy::parse_frontmatter(&output)
        .unwrap()
        .unwrap();
    assert_eq!(fm.fields["meta"]["labels"][1], "red");
    assert_eq!(fm.fields["meta"]["literal"], "true");
    assert_eq!(fm.fields["author"], "A: \"quoted\" # value");
    assert!(
        archivist_policy::normalize_frontmatter(path, &output, &cfg.frontmatter, "2026-12-15")
            .unwrap()
            .is_none()
    );
    for input in ["---\ntitle: [bad\n---\n", "---\ntitle: A\ntitle: B\n---\n"] {
        assert!(
            archivist_policy::normalize_frontmatter(path, input, &cfg.frontmatter, "2026-12-15")
                .is_err()
        );
    }
}

#[test]
fn drift_retired_patterns_flag_active_doc_prose_only() {
    let config = Config::parse(
        "[drift]\nretired_patterns = [\"grimoire runtime\"]\nignore_paths = [\"docs/exempt/**\"]\n",
    )
    .unwrap();
    let policy = DocumentPolicy::default();

    // Active doc: pattern in prose flags DRIFT_RETIRED_PATTERN; the fenced
    // code block occurrence is ignored.
    let diags = evaluate_document(
        Path::new("docs/active.md"),
        "# Active\n\nmentions grimoire runtime here\n\n```\ngrimoire runtime in code\n```\n",
        &config,
        &policy,
    );
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].code, "DRIFT_RETIRED_PATTERN");
    assert_eq!(diags[0].line, Some(3));

    // docs/decisions/ is historical evidence and never drifts.
    assert!(
        evaluate_document(
            Path::new("docs/decisions/0001.md"),
            "# ADR\n\ngrimoire runtime was retired.\n",
            &config,
            &policy,
        )
        .is_empty()
    );

    // ignore_paths globs exempt matching docs.
    assert!(
        evaluate_document(
            Path::new("docs/exempt/legacy.md"),
            "# Legacy\n\ngrimoire runtime reference.\n",
            &config,
            &policy,
        )
        .is_empty()
    );

    // Historical-titled docs are skipped.
    assert!(
        evaluate_document(
            Path::new("docs/old.md"),
            "# Historical Grimoire notes\n\ngrimoire runtime reference.\n",
            &config,
            &policy,
        )
        .is_empty()
    );
}
