use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Normalized parameter captured by `declaration-facts-v1`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterFact {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<bool>,
}

impl ParameterFact {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    fn is_empty(&self) -> bool {
        self.declared_type.is_none()
            && self.default.is_none()
            && self.mode.is_none()
            && self.optional.is_none()
            && self.name.is_empty()
    }

    fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Normalized declaration surface attached to `NodeRecord.attributes["declaration"]`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclarationFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility_raw: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub return_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<ParameterFact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nullable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mutable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointer_depth: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modifiers: Vec<String>,
}

impl DeclarationFacts {
    pub fn is_empty(&self) -> bool {
        self.visibility.is_none()
            && self.visibility_raw.is_none()
            && self.declared_type.is_none()
            && self.return_type.is_none()
            && self.parameters.iter().all(ParameterFact::is_empty)
            && self.nullable.is_none()
            && self.optional.is_none()
            && self.mutable.is_none()
            && self.pointer_depth.is_none()
            && self.modifiers.is_empty()
    }

    /// Compact, deterministic JSON: `None` fields and empty vectors are
    /// omitted, modifiers are sorted and deduplicated, and object keys
    /// serialize in lexicographic order.
    pub fn to_value(&self) -> Value {
        let mut object = Map::new();
        if let Some(value) = &self.declared_type {
            object.insert("declared_type".into(), Value::String(value.clone()));
        }
        if !self.modifiers.is_empty() {
            let mut modifiers = self.modifiers.clone();
            modifiers.sort();
            modifiers.dedup();
            object.insert(
                "modifiers".into(),
                Value::Array(modifiers.into_iter().map(Value::String).collect()),
            );
        }
        if let Some(value) = self.mutable {
            object.insert("mutable".into(), Value::Bool(value));
        }
        if let Some(value) = self.nullable {
            object.insert("nullable".into(), Value::Bool(value));
        }
        if let Some(value) = self.optional {
            object.insert("optional".into(), Value::Bool(value));
        }
        if !self.parameters.is_empty() {
            object.insert(
                "parameters".into(),
                Value::Array(
                    self.parameters
                        .iter()
                        .map(ParameterFact::to_value)
                        .collect(),
                ),
            );
        }
        if let Some(value) = self.pointer_depth {
            object.insert("pointer_depth".into(), Value::from(value));
        }
        if let Some(value) = &self.return_type {
            object.insert("return_type".into(), Value::String(value.clone()));
        }
        if let Some(value) = &self.visibility {
            object.insert("visibility".into(), Value::String(value.clone()));
        }
        if let Some(value) = &self.visibility_raw {
            object.insert("visibility_raw".into(), Value::String(value.clone()));
        }
        Value::Object(object)
    }
}
