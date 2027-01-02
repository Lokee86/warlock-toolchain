use std::collections::BTreeMap;
use std::time::Duration;

use pitlord_core::PitlordError;

/// Value-taking options shared by the process frontend and embedded CLI.
pub fn value_flags(command: &str) -> &'static [&'static str] {
    macro_rules! repository_flags {
        ($($flag:literal),+) => {
            &["--repo", "--snapshot", "--format", "--timeout", "--arcana", $($flag),+]
        };
    }
    match command {
        "validate" => &[
            "--policy",
            "--baseline",
            "--homunculus-manifest",
            "--homunculus-mutation",
            "--format",
        ],
        "check" => repository_flags!("--policy", "--homunculus-manifest", "--baseline"),
        "baseline" => repository_flags!("--policy", "--homunculus-manifest", "--output"),
        "diff" => repository_flags!("--before-snapshot", "--after-snapshot", "--policy"),
        "analyze" => repository_flags!(
            "--policy",
            "--scope",
            "--scope-exclude",
            "--ownership-kinds",
            "--relations",
            "--example-limit"
        ),
        "generate" => &["--homunculus-manifest", "--output"],
        "scan" => repository_flags!("--analyzers", "--guard-analyzers", "--jobs"),
        "inspect" => repository_flags!("--relations", "--min-community-size", "--limit"),
        "docs" => repository_flags!("--docs-root", "--ddocs-root", "--changed-from", "--ddocs"),
        "calibrate" => repository_flags!("--reference"),
        "verify-mutation" => {
            repository_flags!("--manifest", "--baseline-snapshot", "--mutated-snapshot")
        }
        _ => &[],
    }
}

pub fn literal_value_flags(command: &str) -> &'static [&'static str] {
    match command {
        "scan" => &["--path-prefix", "--ratchet"],
        "inspect" => &["--path-prefix"],
        "schema" => &["--kind"],
        _ => &[],
    }
}

pub(crate) fn boolean_flag(command: &str, name: &str) -> bool {
    name == "json"
        || matches!(
            (command, name),
            ("check", "no-tighten" | "ratchet" | "verify-current")
                | (
                    "scan",
                    "ratchet-seed" | "ratchet-tighten" | "verify-current"
                )
                | ("diff", "full")
                | ("calibrate", "fail-on-mismatch" | "skip-revision-check")
        )
}

#[derive(Debug, Default)]
pub struct ParsedArgs {
    flags: BTreeMap<String, String>,
    bools: BTreeMap<String, bool>,
}

impl ParsedArgs {
    pub fn parse(command: &str, args: &[String]) -> Result<Self, PitlordError> {
        let mut out = Self::default();
        let values = value_flags(command);
        let literals = literal_value_flags(command);
        let mut args = args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            if arg == "--" && args.len() == 0 {
                break;
            }
            let raw = arg
                .strip_prefix("--")
                .or_else(|| arg.strip_prefix('-'))
                .ok_or_else(|| PitlordError::invalid(format!("unexpected argument {arg}")))?;
            let (name, value) = raw
                .split_once('=')
                .map_or((raw, None), |(k, v)| (k, Some(v)));
            let duplicate = if boolean_flag(command, name) {
                let enabled = parse_switch(name, value.unwrap_or("true"))?;
                out.bools.insert(name.to_owned(), enabled).is_some()
            } else {
                let flag = format!("--{name}");
                if !values.contains(&flag.as_str()) && !literals.contains(&flag.as_str()) {
                    return Err(PitlordError::invalid(format!(
                        "unknown flag {flag} for {command}"
                    )));
                }
                let value = value.or_else(|| args.next()).ok_or_else(|| {
                    PitlordError::invalid(format!("flag needs an argument: -{name}"))
                })?;
                out.flags
                    .insert(name.to_owned(), value.to_owned())
                    .is_some()
            };
            if duplicate {
                return Err(PitlordError::invalid(format!("duplicate flag --{name}")));
            }
        }
        Ok(out)
    }

    pub fn last(&self, name: &str) -> Option<&str> {
        self.flags.get(name).map(String::as_str)
    }

    pub fn opt_non_empty(&self, name: &str) -> Option<&str> {
        self.last(name).map(str::trim).filter(|s| !s.is_empty())
    }

    pub fn get_or(&self, name: &str, default: &str) -> String {
        self.last(name).unwrap_or(default).to_owned()
    }

    pub fn flag_bool(&self, name: &str) -> bool {
        self.bools.get(name).copied().unwrap_or(false)
    }

    pub fn positive_usize(&self, name: &str, default: usize) -> Result<usize, PitlordError> {
        let Some(raw) = self.opt_non_empty(name) else {
            return Ok(default);
        };
        let val: usize = raw
            .parse()
            .map_err(|_| PitlordError::invalid(format!("--{name} must be a positive integer")))?;
        if val == 0 {
            return Err(PitlordError::invalid(format!(
                "--{name} must be a positive integer"
            )));
        }
        Ok(val)
    }
}

fn parse_switch(name: &str, val: &str) -> Result<bool, PitlordError> {
    match val {
        "1" | "t" | "T" | "true" | "TRUE" | "True" => Ok(true),
        "0" | "f" | "F" | "false" | "FALSE" | "False" => Ok(false),
        _ => Err(PitlordError::invalid(format!(
            "invalid boolean value \"{val}\" for -{name}"
        ))),
    }
}

/// Resolves `--format` honoring the `--json` boolean shorthand.
/// `--json` alone is equivalent to `--format json`; combining it with an
/// explicit non-`json` `--format` is a usage error.
pub fn resolve_format(parsed: &ParsedArgs) -> Result<String, PitlordError> {
    if !parsed.flag_bool("json") {
        return Ok(parsed.get_or("format", "text"));
    }
    match parsed.last("format") {
        Some(format) if format != "json" => Err(PitlordError::invalid(format!(
            "--json cannot be combined with --format \"{format}\""
        ))),
        _ => Ok("json".to_owned()),
    }
}

pub fn validate_format(format: &str, allowed: &[&str]) -> Result<(), PitlordError> {
    if allowed.contains(&format) {
        Ok(())
    } else {
        Err(PitlordError::invalid(format!(
            "unsupported format \"{format}\""
        )))
    }
}

pub fn split_comma_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Parses Go `time.ParseDuration` strings (`ms`, `s`, `m`, `h`, e.g. `2m`, `1m30s`, `500ms`).
pub fn parse_go_duration(raw: &str) -> Result<Duration, PitlordError> {
    let s = raw.trim();
    if s.is_empty() || s.starts_with('-') {
        return Err(PitlordError::invalid("--timeout must be positive"));
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut total_ns: u128 = 0;
    while i < bytes.len() {
        let num_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
            i += 1;
        }
        if i == num_start {
            return Err(PitlordError::invalid(format!("invalid duration \"{raw}\"")));
        }
        let value: f64 = s[num_start..i]
            .parse()
            .map_err(|_| PitlordError::invalid(format!("invalid duration \"{raw}\"")))?;
        let unit_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_digit() && bytes[i] != b'.' {
            i += 1;
        }
        let unit = &s[unit_start..i];
        let mult_ns: f64 = match unit {
            "ns" => 1.0,
            "us" | "µs" | "μs" => 1_000.0,
            "ms" => 1_000_000.0,
            "s" => 1_000_000_000.0,
            "m" => 60.0 * 1_000_000_000.0,
            "h" => 3600.0 * 1_000_000_000.0,
            _ => return Err(PitlordError::invalid(format!("invalid duration \"{raw}\""))),
        };
        total_ns = total_ns.saturating_add((value * mult_ns) as u128);
    }
    if total_ns == 0 {
        return Err(PitlordError::invalid("--timeout must be positive"));
    }
    Ok(Duration::from_nanos(total_ns.min(u64::MAX as u128) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_go_flags_and_durations() {
        let raw: Vec<String> = ["-policy", "p.json", "--timeout=2m30s", "--no-tighten"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let parsed = ParsedArgs::parse("check", &raw).unwrap();
        assert_eq!(parsed.last("policy"), Some("p.json"));
        assert_eq!(
            parse_go_duration(parsed.last("timeout").unwrap()).unwrap(),
            Duration::from_secs(150)
        );
        assert!(parsed.flag_bool("no-tighten"));
    }
}
