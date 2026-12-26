use serde::{Deserialize, Serialize};

/// Fidelity level an adapter can verify for one declaration surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CapabilityLevel {
    /// Full fidelity: every declaration shape emits normalized facts.
    Complete,
    /// Declared: primary declaration shapes emit normalized facts.
    Declared,
    /// Partial: some declaration information is available but not normalized.
    Partial,
    /// Unknown: no normalized declaration surface exists.
    Unknown,
    /// Unsupported: no adapter exists for the language.
    Unsupported,
}

/// What an adapter can verify about a language's declarations, reported by
/// `lexicon.artifact-inspect.v1` and `verification_capabilities`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationCapabilities {
    pub language: String,
    pub declarations: CapabilityLevel,
    pub field_types: CapabilityLevel,
    pub visibility: CapabilityLevel,
    pub signatures: CapabilityLevel,
    pub effective_exports: CapabilityLevel,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl VerificationCapabilities {
    fn unsupported(language: &str) -> Self {
        Self {
            language: language.into(),
            declarations: CapabilityLevel::Unsupported,
            field_types: CapabilityLevel::Unsupported,
            visibility: CapabilityLevel::Unsupported,
            signatures: CapabilityLevel::Unsupported,
            effective_exports: CapabilityLevel::Unsupported,
            notes: vec![format!("no adapter registered for {language:?}")],
        }
    }
}

/// Honest declaration-verification capabilities for a canonical or
/// alias language name (`c`, `cpp`, `javascript`, `svelte` resolve to their
/// owning adapters).
pub fn verification_capabilities(language: &str) -> VerificationCapabilities {
    match canonical_language(language) {
        "rust" => VerificationCapabilities {
            language: "rust".into(),
            declarations: CapabilityLevel::Complete,
            field_types: CapabilityLevel::Complete,
            visibility: CapabilityLevel::Complete,
            signatures: CapabilityLevel::Complete,
            effective_exports: CapabilityLevel::Complete,
            notes: vec![
                "declaration facts emitted for fields, types, functions, methods, constants, and aliases"
                    .into(),
            ],
        },
        "go" => VerificationCapabilities {
            language: "go".into(),
            declarations: CapabilityLevel::Complete,
            field_types: CapabilityLevel::Complete,
            visibility: CapabilityLevel::Complete,
            signatures: CapabilityLevel::Complete,
            effective_exports: CapabilityLevel::Declared,
            notes: vec![
                "struct fields emitted including embedded and unreferenced fields".into(),
                "effective exports reflect package-level export analysis".into(),
            ],
        },
        "c-family" => VerificationCapabilities {
            language: "c-family".into(),
            declarations: CapabilityLevel::Complete,
            field_types: CapabilityLevel::Complete,
            visibility: CapabilityLevel::Complete,
            signatures: CapabilityLevel::Complete,
            effective_exports: CapabilityLevel::Partial,
            notes: vec![
                "C++ access specifiers tracked per type body; C static maps to private".into(),
                "effective exports approximate the translation-unit model".into(),
            ],
        },
        "typescript" => VerificationCapabilities {
            language: canonical_language(language).into(),
            declarations: CapabilityLevel::Partial,
            field_types: CapabilityLevel::Partial,
            visibility: CapabilityLevel::Partial,
            signatures: CapabilityLevel::Partial,
            effective_exports: CapabilityLevel::Partial,
            notes: vec![
                "semantic frontend reports declarations without normalized declaration facts".into(),
            ],
        },
        "blood" | "csharp" | "gdscript" | "java" | "kotlin" | "lotusscript" | "python"
        | "ruby" => VerificationCapabilities {
            language: canonical_language(language).into(),
            declarations: CapabilityLevel::Partial,
            field_types: CapabilityLevel::Unknown,
            visibility: CapabilityLevel::Partial,
            signatures: CapabilityLevel::Partial,
            effective_exports: CapabilityLevel::Unknown,
            notes: vec![
                "adapter emits declaration nodes without normalized declaration facts".into(),
            ],
        },
        _ => VerificationCapabilities::unsupported(language),
    }
}

fn canonical_language(language: &str) -> &'static str {
    match language.to_ascii_lowercase().as_str() {
        "rust" => "rust",
        "go" | "golang" => "go",
        "c" | "cpp" | "c++" | "cxx" | "c-family" => "c-family",
        "typescript" | "javascript" | "js" | "ts" | "tsx" | "jsx" | "svelte" => "typescript",
        "csharp" | "c#" => "csharp",
        "gdscript" => "gdscript",
        "java" => "java",
        "kotlin" => "kotlin",
        "lotusscript" => "lotusscript",
        "python" => "python",
        "ruby" => "ruby",
        "blood" => "blood",
        _ => "",
    }
}
