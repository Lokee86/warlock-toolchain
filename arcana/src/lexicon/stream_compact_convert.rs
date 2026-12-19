use super::LexiconSnapshotError;
use super::binary_v2_reader::SpanRef;
use super::stream_compact::CompatibilityCounts;
use crate::repository::{NodeKind, RelationKind, UnresolvedReason, normalize_repository_path};
use crate::repository_store::format::{
    node_kind_code, relation_code as store_relation_code, unresolved_reason_code,
};
use crate::repository_store::{CompactRepositoryAssembler, TempSpan};

pub(super) fn node_kind(value: &str, compatibility: &mut CompatibilityCounts) -> u16 {
    let kind = NodeKind::parse(value).unwrap_or_else(|| {
        *compatibility
            .entry(format!(
                "unrecognized Lexicon node kind {value:?}; treating as symbol"
            ))
            .or_default() += 1;
        NodeKind::Symbol
    });
    node_kind_code(&kind)
}

pub(super) fn relation_code(
    value: &str,
    record: &str,
    compatibility: &mut CompatibilityCounts,
) -> Option<u16> {
    let Some(relation) = RelationKind::parse(value) else {
        let message = if record == "edge" {
            format!("unrecognized Lexicon edge relation {value:?}; skipping edge")
        } else {
            format!("unrecognized Lexicon unresolved relation {value:?}; skipping record")
        };
        *compatibility.entry(message).or_default() += 1;
        return None;
    };
    Some(store_relation_code(&relation))
}

pub(super) fn unresolved_reason(
    value: &str,
    compatibility: &mut CompatibilityCounts,
) -> Result<(u16, bool), LexiconSnapshotError> {
    let reason = UnresolvedReason::parse(value)
        .ok_or(LexiconSnapshotError::Malformed("empty unresolved reason"))?;
    if reason.is_unknown() {
        *compatibility
            .entry(format!(
                "unrecognized Lexicon unresolved reason {value:?}; preserving label"
            ))
            .or_default() += 1;
    }
    Ok((unresolved_reason_code(&reason), reason.is_unknown()))
}

pub(super) fn compact_span(
    assembler: &mut CompactRepositoryAssembler,
    span: Option<SpanRef<'_>>,
) -> Result<Option<TempSpan>, LexiconSnapshotError> {
    span.map(|span| {
        let path = normalize_repository_path(span.path).map_err(|_| {
            LexiconSnapshotError::InvalidPath {
                field: "fact",
                path: span.path.to_owned(),
            }
        })?;
        Ok(TempSpan {
            path: assembler.intern(&path)?,
            start_line: u32_value(span.start_line, "span start line")?,
            start_column: u32_value(span.start_column, "span start column")?,
            end_line: u32_value(span.end_line, "span end line")?,
            end_column: u32_value(span.end_column, "span end column")?,
        })
    })
    .transpose()
}

fn u32_value(value: u64, field: &'static str) -> Result<u32, LexiconSnapshotError> {
    u32::try_from(value).map_err(|_| LexiconSnapshotError::Malformed(field))
}

#[test]
fn known_reasons_survive_both_ingestion_paths_without_warnings() {
    use crate::repository_store::format::unresolved_reason_from_code;
    let mut warnings = CompatibilityCounts::new();
    for label in ["unresolved-symbol", "incomplete-analysis"] {
        let reason = UnresolvedReason::parse(label).unwrap();
        assert!(!reason.is_unknown(), "{label}");
        assert_eq!(reason.as_str(), label);
        let (code, unknown) = unresolved_reason(label, &mut warnings).unwrap();
        assert!(!unknown);
        assert_eq!(unresolved_reason_from_code(code), Some(reason));
    }
    assert!(warnings.is_empty());
    assert!(unresolved_reason("future-signal", &mut warnings).unwrap().1);
    assert_eq!(warnings.len(), 1);
}
