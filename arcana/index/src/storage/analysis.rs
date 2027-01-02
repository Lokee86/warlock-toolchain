use crate::fast_hash::FastHashMap;
use crate::{Analysis, FactRecord, StorageError};
pub(crate) use lexicon::normalize_owner_cow;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(crate) struct RecordGroups<'a> {
    pub(crate) owned: BTreeMap<String, Vec<&'a FactRecord>>,
    pub(crate) shared: Vec<&'a FactRecord>,
}

pub(crate) fn groups<'a>(
    analysis: &'a Analysis,
    allowed: Option<&BTreeSet<String>>,
) -> Result<RecordGroups<'a>, StorageError> {
    let started = crate::perf::start();
    let mut owned_map: FastHashMap<Cow<'_, str>, Vec<&FactRecord>> =
        FastHashMap::with_capacity_and_hasher(allowed.map_or(0, BTreeSet::len), Default::default());
    let mut shared = Vec::new();
    for (record, owner) in analysis.owned_records() {
        let Some(owner) = owner else {
            shared.push(record);
            continue;
        };
        if allowed.is_some_and(|paths| !paths.contains(owner.as_ref())) {
            // A missing local source must not silently turn into shared evidence.
            if crate::languages::owns_source(&analysis.header.language, &owner) {
                return Err(super::materialize_support::materialization(format!(
                    "{} adapter emitted a source outside its inventory: {owner}",
                    analysis.header.language
                )));
            }
            shared.push(record);
        } else if let Some(records) = owned_map.get_mut(owner.as_ref()) {
            records.push(record);
        } else {
            owned_map.insert(owner, vec![record]);
        }
    }
    let owned = owned_map
        .into_iter()
        .map(|(owner, records)| (owner.into_owned(), records))
        .collect::<BTreeMap<_, _>>();
    let groups = RecordGroups { owned, shared };
    if let Some(started) = started {
        let owned_records = groups
            .owned
            .values()
            .map(|records| records.len() as u64)
            .sum::<u64>();
        crate::perf::emit(
            &format!("{}.ownership_partitioning", analysis.header.language),
            started.elapsed(),
            &[
                ("fact_count", analysis.records.len() as u64),
                ("ownership_partitions", groups.owned.len() as u64),
                ("owned_records", owned_records),
                ("shared_records", groups.shared.len() as u64),
                ("record_clones", 0),
                ("record_references", analysis.records.len() as u64),
            ],
        );
    }
    Ok(groups)
}

pub(crate) fn normalized_paths(paths: &[String]) -> Vec<String> {
    let mut result = BTreeSet::new();
    for path in paths {
        if let Some(path) = normalize_owner_cow(path).map(Cow::into_owned) {
            result.insert(path);
        }
    }
    result.into_iter().collect()
}
