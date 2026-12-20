use super::model::{NodeKey, RelationKind, SourceSpan};

/// Why an adapter could not resolve a symbolic relationship target.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub enum UnresolvedReason {
    MissingTarget,
    AmbiguousTarget,
    UnsupportedForm,
    DynamicTarget,
    ExternalTarget,
    BuiltinTarget,
    GeneratedTarget,
    TypeConversion,
    SelfTarget,
    UnsupportedMacroExpansion,
    MacroArgumentMismatch,
    MacroExpansionCycle,
    MacroExpansionDepth,
    CompilerAnalysisFailed,
    CompilerIdentityMismatch,
    UnresolvedSymbol,
    IncompleteAnalysis,
    Unknown(String),
}

impl UnresolvedReason {
    // The first 15 labels have stable one-based codes. Later labels are stored as text.
    const KNOWN: &'static [(Self, &'static str)] = &[
        (Self::MissingTarget, "missing-target"),
        (Self::AmbiguousTarget, "ambiguous-target"),
        (Self::UnsupportedForm, "unsupported-form"),
        (Self::DynamicTarget, "dynamic-target"),
        (Self::ExternalTarget, "external-target"),
        (Self::BuiltinTarget, "builtin-target"),
        (Self::GeneratedTarget, "generated-target"),
        (Self::TypeConversion, "type-conversion"),
        (Self::SelfTarget, "self-target"),
        (
            Self::UnsupportedMacroExpansion,
            "unsupported-macro-expansion",
        ),
        (Self::MacroArgumentMismatch, "macro-argument-mismatch"),
        (Self::MacroExpansionCycle, "macro-expansion-cycle"),
        (Self::MacroExpansionDepth, "macro-expansion-depth"),
        (Self::CompilerAnalysisFailed, "compiler-analysis-failed"),
        (Self::CompilerIdentityMismatch, "compiler-identity-mismatch"),
        (Self::UnresolvedSymbol, "unresolved-symbol"),
        (Self::IncompleteAnalysis, "incomplete-analysis"),
    ];

    pub(crate) const PACKED: &'static [(Self, &'static str)] = Self::KNOWN.split_at(15).0;

    pub(crate) fn packed_code(&self) -> Option<u16> {
        Self::PACKED
            .iter()
            .position(|(known, _)| known == self)
            .map(|i| i as u16 + 1)
    }

    // The compact store orders numeric reasons before text, then by label.
    // Preserve a total order for callers constructing Unknown with a known label.
    fn order_key(&self) -> (u16, &str, bool) {
        match self.packed_code() {
            Some(code) => (code, "", false),
            None => (u16::MAX, self.as_str(), self.is_unknown()),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        if let Self::Unknown(value) = self {
            return value;
        }
        Self::KNOWN
            .iter()
            .find(|(reason, _)| reason == self)
            .expect("known unresolved reason must have a label")
            .1
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        (!value.is_empty()).then(|| Self::from_label(value))
    }

    pub(crate) fn from_label(value: &str) -> Self {
        Self::KNOWN
            .iter()
            .find(|(_, label)| *label == value)
            .map(|(reason, _)| reason.clone())
            .unwrap_or_else(|| Self::Unknown(value.to_owned()))
    }

    pub(crate) fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown(_))
    }
}

impl Ord for UnresolvedReason {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.order_key().cmp(&other.order_key())
    }
}

impl PartialOrd for UnresolvedReason {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// A symbolic relationship that an adapter observed but could not resolve safely.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct UnresolvedReferenceFact {
    pub source: NodeKey,
    pub relation: RelationKind,
    pub expression: String,
    pub candidate_namespace: Option<String>,
    pub candidate_name: Option<String>,
    pub reason: UnresolvedReason,
    pub span: Option<SourceSpan>,
}

#[cfg(test)]
mod tests {
    use super::UnresolvedReason;

    #[test]
    fn parses_known_macro_reasons() {
        for (value, expected) in [
            (
                "unsupported-macro-expansion",
                UnresolvedReason::UnsupportedMacroExpansion,
            ),
            (
                "macro-argument-mismatch",
                UnresolvedReason::MacroArgumentMismatch,
            ),
            (
                "macro-expansion-cycle",
                UnresolvedReason::MacroExpansionCycle,
            ),
            (
                "macro-expansion-depth",
                UnresolvedReason::MacroExpansionDepth,
            ),
        ] {
            let reason = UnresolvedReason::parse(value).unwrap();
            assert_eq!(reason, expected);
            assert_eq!(reason.as_str(), value);
            assert!(!reason.is_unknown());
        }
    }

    #[test]
    fn parses_known_compiler_reasons() {
        for (value, expected) in [
            (
                "compiler-analysis-failed",
                UnresolvedReason::CompilerAnalysisFailed,
            ),
            (
                "compiler-identity-mismatch",
                UnresolvedReason::CompilerIdentityMismatch,
            ),
        ] {
            let reason = UnresolvedReason::parse(value).unwrap();
            assert_eq!(reason, expected);
            assert_eq!(reason.as_str(), value);
            assert!(!reason.is_unknown());
        }
    }

    #[test]
    fn preserves_unknown_reason_labels() {
        let reason = UnresolvedReason::parse("future-adapter-signal").unwrap();
        assert_eq!(reason.as_str(), "future-adapter-signal");
        assert!(reason.is_unknown());
    }
}
