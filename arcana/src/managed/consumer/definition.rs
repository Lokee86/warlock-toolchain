use serde_json::Value;

use crate::managed::api::error::ArcanaError;

pub const CONSUMER_VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsumerDefinition {
    pub version: u64,
    pub command: String,
    pub args: Vec<String>,
    pub timeout_nanos: u64,
}

impl ConsumerDefinition {
    pub fn parse(data: &[u8]) -> Result<Self, ArcanaError> {
        let value: Value = serde_json::from_slice(data)
            .map_err(|error| ArcanaError::new(format!("decode Arcana consumer: {error}")))?;
        let object = value
            .as_object()
            .ok_or_else(|| ArcanaError::new("Arcana consumer definition is not an object"))?;
        let version = object.get("version").and_then(Value::as_u64).unwrap_or(0);
        let command = object
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let args = object
            .get("args")
            .map(parse_args)
            .transpose()?
            .unwrap_or_default();
        let timeout_nanos = object
            .get("timeout")
            .map(parse_timeout)
            .transpose()?
            .unwrap_or(0);
        let definition = Self {
            version,
            command,
            args,
            timeout_nanos,
        };
        definition.validate()?;
        Ok(definition)
    }

    pub fn validate(&self) -> Result<(), ArcanaError> {
        if self.version != CONSUMER_VERSION {
            return Err(ArcanaError::new(format!(
                "unsupported Arcana consumer version {}",
                self.version
            )));
        }
        if self.command.trim().is_empty() {
            return Err(ArcanaError::new("Arcana consumer has no command"));
        }
        Ok(())
    }
}

fn parse_args(value: &Value) -> Result<Vec<String>, ArcanaError> {
    let values = value
        .as_array()
        .ok_or_else(|| ArcanaError::new("Arcana consumer args must be an array"))?;
    values
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(ToOwned::to_owned)
                .ok_or_else(|| ArcanaError::new("Arcana consumer args must be strings"))
        })
        .collect()
}

fn parse_timeout(value: &Value) -> Result<u64, ArcanaError> {
    match value {
        Value::Null => Ok(0),
        Value::Number(number) => number
            .as_u64()
            .ok_or_else(|| ArcanaError::new("consumer timeout must not be negative")),
        Value::String(text) => parse_duration(text),
        _ => Err(ArcanaError::new(
            "consumer timeout must be a duration string",
        )),
    }
}

fn parse_duration(text: &str) -> Result<u64, ArcanaError> {
    if text == "0" {
        return Ok(0);
    }
    let invalid = || ArcanaError::new(format!("invalid consumer timeout {text:?}"));
    let numeric = |c: char| c.is_ascii_digit() || c == '.';
    let mut total = 0_f64;
    let mut rest = text;
    while !rest.is_empty() {
        let unit_start = rest.find(|c| !numeric(c)).ok_or_else(invalid)?;
        let number = rest[..unit_start].parse::<f64>().map_err(|_| invalid())?;
        let suffix = &rest[unit_start..];
        let (unit, next) = suffix.split_at(suffix.find(numeric).unwrap_or(suffix.len()));
        let multiplier = match unit {
            "ns" => 1_f64,
            "us" | "µs" | "μs" => 1_000_f64,
            "ms" => 1_000_000_f64,
            "s" => 1_000_000_000_f64,
            "m" => 60_000_000_000_f64,
            "h" => 3_600_000_000_000_f64,
            _ => return Err(invalid()),
        };
        total += number * multiplier;
        rest = next;
    }
    if text.is_empty() || !total.is_finite() || total > u64::MAX as f64 {
        return Err(invalid());
    }
    Ok(total as u64)
}
