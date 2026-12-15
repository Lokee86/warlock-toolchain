use std::collections::BTreeMap;
use std::path::Path;

use archivist_core::config::FrontmatterConfig;
use archivist_core::diagnostics::Diagnostic;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FrontmatterFormat {
    Yaml,
    Toml,
}

impl FrontmatterFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Yaml => "yaml",
            Self::Toml => "toml",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedFrontmatter {
    pub format: FrontmatterFormat,
    pub fields: BTreeMap<String, Value>,
    pub body_start_line: usize,
}

/// Parses leading YAML (`---`) or TOML (`+++`) frontmatter if present.
pub fn parse_frontmatter(text: &str) -> Result<Option<ParsedFrontmatter>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let Some(&first) = lines.first() else {
        return Ok(None);
    };
    let (format, delim) = match first.trim_end() {
        "---" => (FrontmatterFormat::Yaml, "---"),
        "+++" => (FrontmatterFormat::Toml, "+++"),
        _ => return Ok(None),
    };
    let Some(end_idx) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(i, l)| (l.trim_end() == delim).then_some(i))
    else {
        return Err(format!("unterminated {delim} frontmatter block"));
    };

    let raw_block = lines[1..end_idx].join("\n");
    let fields = match format {
        FrontmatterFormat::Toml => {
            let table: toml::Table =
                toml::from_str(&raw_block).map_err(|e| format!("invalid TOML frontmatter: {e}"))?;
            let json = serde_json::to_value(table)
                .map_err(|e| format!("convert TOML frontmatter: {e}"))?;
            match json {
                Value::Object(map) => map.into_iter().collect(),
                _ => BTreeMap::new(),
            }
        }
        FrontmatterFormat::Yaml => parse_simple_yaml(&lines[1..end_idx]),
    };

    Ok(Some(ParsedFrontmatter {
        format,
        fields,
        body_start_line: end_idx + 2,
    }))
}

/// Validates a document's frontmatter against `FrontmatterConfig`.
pub fn validate_frontmatter(
    path: &Path,
    text: &str,
    config: &FrontmatterConfig,
) -> (Option<ParsedFrontmatter>, Vec<Diagnostic>) {
    let mut diags = Vec::new();
    let parsed = match parse_frontmatter(text) {
        Ok(p) => p,
        Err(err) => {
            diags.push(Diagnostic::error("FM_PARSE_ERROR", err).with_location(path, Some(1)));
            return (None, diags);
        }
    };
    if !config.enabled {
        return (parsed, diags);
    }
    let Some(fm) = parsed else {
        if config.fields.values().any(|f| f.required) {
            diags.push(
                Diagnostic::error("FM_MISSING", "missing required frontmatter block")
                    .with_location(path, Some(1)),
            );
        }
        return (None, diags);
    };

    if !config.allowed_formats.is_empty()
        && !config
            .allowed_formats
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(fm.format.as_str()))
    {
        diags.push(
            Diagnostic::error(
                "FM_FORMAT_DISALLOWED",
                format!("frontmatter format '{}' is not allowed", fm.format.as_str()),
            )
            .with_location(path, Some(1)),
        );
    }

    for (name, spec) in &config.fields {
        match fm.fields.get(name) {
            None => {
                if spec.required {
                    diags.push(
                        Diagnostic::error(
                            "FM_REQUIRED_FIELD",
                            format!("missing required frontmatter field '{name}'"),
                        )
                        .with_location(path, Some(1)),
                    );
                }
            }
            Some(value) => {
                if !spec.field_type.is_empty() && !matches_type(value, &spec.field_type) {
                    diags.push(
                        Diagnostic::error(
                            "FM_TYPE_MISMATCH",
                            format!(
                                "frontmatter field '{name}' expected type '{}'",
                                spec.field_type
                            ),
                        )
                        .with_location(path, Some(1)),
                    );
                }
                if spec.required
                    && value.as_str().is_some_and(|s| s.trim().is_empty())
                {
                    diags.push(
                        Diagnostic::error(
                            "FM_REQUIRED_FIELD",
                            format!("required frontmatter field '{name}' must not be empty"),
                        )
                        .with_location(path, Some(1)),
                    );
                }
            }
        }
    }

    if config.unknown_fields.eq_ignore_ascii_case("error") && !config.fields.is_empty() {
        for key in fm.fields.keys() {
            if !config.fields.contains_key(key) {
                diags.push(
                    Diagnostic::error(
                        "FM_UNKNOWN_FIELD",
                        format!("unknown frontmatter field '{key}'"),
                    )
                    .with_location(path, Some(1)),
                );
            }
        }
    }

    for rule in &config.rules {
        if let Some(actual) = fm.fields.get(&rule.when_field)
            && let Some(expected_toml) = &rule.equals
            && let Ok(expected_json) = serde_json::to_value(expected_toml)
            && actual == &expected_json
        {
            let satisfied = fm.fields.get(&rule.require).is_some_and(|v| match v {
                Value::Null => false,
                Value::String(s) => !s.trim().is_empty(),
                _ => true,
            });
            if !satisfied {
                diags.push(
                    Diagnostic::error(
                        "FM_RULE_VIOLATION",
                        format!(
                            "frontmatter field '{}' is required when '{}' == {}",
                            rule.require, rule.when_field, expected_json
                        ),
                    )
                    .with_location(path, Some(1)),
                );
            }
        }
    }

    (Some(fm), diags)
}

fn matches_type(value: &Value, expected: &str) -> bool {
    match expected.to_ascii_lowercase().as_str() {
        "string" => value.is_string(),
        "boolean" | "bool" => value.is_boolean(),
        "integer" | "int" => value.is_i64() || value.is_u64(),
        "array" | "list" => value.is_array(),
        "date" => value.as_str().is_some_and(is_iso_date),
        "uuid" => value.as_str().is_some_and(is_uuid),
        _ => true,
    }
}

fn is_iso_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

fn is_uuid(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| matches!(i, 8 | 13 | 18 | 23) || b.is_ascii_hexdigit())
}

fn parse_simple_yaml(lines: &[&str]) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    let mut current_list_key: Option<String> = None;
    let mut current_list: Vec<Value> = Vec::new();

    for &raw in lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ")
            && current_list_key.is_some()
        {
            current_list.push(parse_yaml_scalar(item.trim()));
            continue;
        }
        if let Some(key) = current_list_key.take() {
            map.insert(key, Value::Array(std::mem::take(&mut current_list)));
        }
        if let Some((key, val)) = raw.split_once(':') {
            let key = key.trim().to_owned();
            let val = val.trim();
            if val.is_empty() {
                current_list_key = Some(key);
            } else {
                map.insert(key, parse_yaml_scalar(val));
            }
        }
    }
    if let Some(key) = current_list_key.take() {
        map.insert(key, Value::Array(current_list));
    }
    map
}

fn parse_yaml_scalar(raw: &str) -> Value {
    if (raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2)
        || (raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2)
    {
        return Value::String(raw[1..raw.len() - 1].to_owned());
    }
    match raw {
        "true" | "True" | "TRUE" => Value::Bool(true),
        "false" | "False" | "FALSE" => Value::Bool(false),
        "null" | "~" => Value::Null,
        _ => {
            if let Ok(n) = raw.parse::<i64>() {
                Value::Number(n.into())
            } else {
                Value::String(raw.to_owned())
            }
        }
    }
}
