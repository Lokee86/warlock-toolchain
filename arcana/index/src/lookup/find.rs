use std::collections::BinaryHeap;

use super::FindFilter;

/// A symbol row to filter and rank for a find query.
pub struct FindCandidate<'a, Id> {
    pub index: usize,
    pub id: Id,
    pub languages: &'a [String],
    pub kind: &'a str,
    pub name: &'a str,
    pub qualified_name: &'a str,
    pub path: &'a str,
}

/// Retains up to the requested number of best matches while scanning symbol rows.
pub struct FindMatches<'a, Id: Ord> {
    query: String,
    lower: String,
    language: Option<String>,
    kind: Option<String>,
    path: Option<String>,
    include_locals: bool,
    limit: usize,
    matched: usize,
    ranked: BinaryHeap<RankedMatch<'a, Id>>,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct RankedMatch<'a, Id> {
    rank: (u8, u8),
    qualified_name: &'a str,
    path: &'a str,
    id: Id,
    // Preserve scan order when all ranking keys tie.
    sequence: usize,
    index: usize,
}

impl<'a, Id: Ord> FindMatches<'a, Id> {
    pub fn new(query: &str, filter: &FindFilter, limit: usize) -> Self {
        let query = query.trim();
        let kind = filter.kind.as_deref().map(str::to_lowercase);
        let include_locals =
            filter.include_locals || matches!(kind.as_deref(), Some("variable" | "parameter"));
        Self {
            query: query.to_owned(),
            lower: query.to_lowercase(),
            language: filter.language.as_deref().map(str::to_lowercase),
            kind,
            path: filter.path.as_deref().map(lower_path),
            include_locals,
            limit,
            matched: 0,
            ranked: BinaryHeap::new(),
        }
    }

    pub fn consider(&mut self, candidate: FindCandidate<'a, Id>) {
        if self.limit == 0
            || self.query.is_empty()
            || (!self.include_locals && is_local_noise_kind(candidate.kind))
            || self.language.as_deref().is_some_and(|language| {
                !candidate
                    .languages
                    .iter()
                    .any(|label| eq_lower(label, language))
            })
            || self
                .kind
                .as_deref()
                .is_some_and(|kind| !eq_lower(candidate.kind, kind))
            || self
                .path
                .as_deref()
                .is_some_and(|path| !path_contains_lower(candidate.path, path))
        {
            return;
        }

        let Some(rank) = match_rank_fields(
            candidate.qualified_name,
            candidate.name,
            candidate.path,
            candidate.kind,
            &self.query,
            &self.lower,
        ) else {
            return;
        };

        let entry = RankedMatch {
            rank,
            qualified_name: candidate.qualified_name,
            path: candidate.path,
            id: candidate.id,
            sequence: self.matched,
            index: candidate.index,
        };
        self.matched += 1;
        if self.ranked.len() < self.limit {
            self.ranked.push(entry);
        } else if let Some(mut worst) = self.ranked.peek_mut()
            && entry < *worst
        {
            *worst = entry;
        }
    }

    /// Returns matching row indices in best-first order.
    pub fn into_indices(self) -> Vec<usize> {
        self.ranked
            .into_sorted_vec()
            .into_iter()
            .map(|entry| entry.index)
            .collect()
    }
}

fn eq_lower(value: &str, lower: &str) -> bool {
    if value.is_ascii() {
        value.eq_ignore_ascii_case(lower)
    } else {
        value.to_lowercase() == lower
    }
}

fn lower_path(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

fn path_contains_lower(path: &str, lower: &str) -> bool {
    if path.is_ascii() {
        contains_ascii_ci::<true>(path, lower)
    } else {
        lower_path(path).contains(lower)
    }
}

fn match_rank_fields(
    qname: &str,
    name: &str,
    path: &str,
    kind: &str,
    query: &str,
    lower: &str,
) -> Option<(u8, u8)> {
    let rank = if name == query || qname == query {
        0
    } else if path == query || kind == query {
        1
    } else {
        // Whole-field path/kind matches outrank a substring in a name.
        let names = field_rank(name, lower, [1, 2, 3]).min(field_rank(qname, lower, [1, 2, 3]));
        if names <= 2 {
            names
        } else {
            names
                .min(field_rank(path, lower, [2, 4, 5]))
                .min(field_rank(kind, lower, [2, 4, 5]))
        }
    };
    (rank != u8::MAX).then(|| (rank, kind_priority(kind)))
}

fn field_rank(value: &str, lower: &str, [exact, prefix, substring]: [u8; 3]) -> u8 {
    if value.is_ascii() {
        if value.eq_ignore_ascii_case(lower) {
            exact
        } else if starts_with_ascii_ci(value, lower) {
            prefix
        } else if contains_ascii_ci::<false>(value, lower) {
            substring
        } else {
            u8::MAX
        }
    } else {
        let text = value.to_lowercase();
        if text == lower {
            exact
        } else if text.starts_with(lower) {
            prefix
        } else if text.contains(lower) {
            substring
        } else {
            u8::MAX
        }
    }
}

fn starts_with_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    haystack
        .get(..needle_lower.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(needle_lower))
}

fn contains_ascii_ci<const PATH: bool>(haystack: &str, needle_lower: &str) -> bool {
    let hay = haystack.as_bytes();
    let needle = needle_lower.as_bytes();
    if needle.is_empty() {
        return true;
    }
    if needle.len() > hay.len() {
        return false;
    }
    let first = needle[0];
    let last_start = hay.len() - needle.len();
    for i in 0..=last_start {
        if lower_ascii_byte::<PATH>(hay[i]) == first
            && hay[i..i + needle.len()]
                .iter()
                .zip(needle)
                .all(|(&h, &n)| lower_ascii_byte::<PATH>(h) == n)
        {
            return true;
        }
    }
    false
}

fn lower_ascii_byte<const PATH: bool>(byte: u8) -> u8 {
    if PATH && byte == b'\\' {
        b'/'
    } else {
        byte.to_ascii_lowercase()
    }
}

fn is_local_noise_kind(kind: &str) -> bool {
    matches!(kind, "variable" | "parameter")
}

fn kind_priority(kind: &str) -> u8 {
    match kind {
        "type" | "struct" | "enum" | "trait" | "interface" | "class" | "function" | "method"
        | "constructor" | "module" | "constant" | "protocol" | "endpoint" => 0,
        "file" | "field" | "property" | "macro" | "test" => 1,
        "import" | "directory" | "repository" | "package" | "dependency" => 2,
        _ => 3,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_matches_preserve_rank_and_stable_ties_at_every_limit() {
        // Expected order comes from the stable full sort by rank, qualified name, path and ID.
        let rows = [
            (0, 1u8, "function", "other", "mod.other", "src/needle.rs"),
            (1, 1, "function", "other", "mod.other", "needle.rs"),
            (2, 1, "function", "needles", "mod.needles", "src/z.rs"),
            (3, 1, "function", "xneedle", "mod.xneedle", "src/z.rs"),
            (4, 1, "function", "other", "z.other", "NEEDLE"),
            (5, 1, "function", "other", "mod.other", "needle"),
            (6, 1, "function", "NEEDLE", "mod.NEEDLE", "src/z.rs"),
            (7, 1, "file", "needle", "a.needle", "src/a.rs"),
            (8, 1, "import", "needle", "a.needle", "src/a.rs"),
            (9, 1, "variable", "needle", "a.needle", "src/a.rs"),
            (10, 1, "function", "needle", "mod.needle", "src/z.rs"),
            (11, 2, "function", "needle", "mod.needle", "src/b.rs"),
            (12, 1, "function", "needle", "mod.needle", "src/b.rs"),
            (13, 1, "function", "needle", "a.needle", "src/z.rs"),
            (14, 1, "function", "other", "mod.other", "src/z.rs"),
            (15, 1, "function", "other", "needle", "src/z.rs"),
            (20, 1, "function", "needle", "mod.needle", "src/b.rs"),
            (16, 1, "function", "needle", "mod.needle", "src/b.rs"),
        ];
        let expected = [13, 12, 20, 16, 11, 10, 15, 7, 8, 6, 5, 2, 4, 3, 1, 0];
        let rust = "rust".to_owned();
        for limit in (0..=rows.len()).chain([usize::MAX]) {
            let mut matches = FindMatches::new("  needle  ", &FindFilter::default(), limit);
            for &(index, id, kind, name, qualified_name, path) in &rows {
                matches.consider(FindCandidate {
                    index,
                    id: [id; 32],
                    languages: std::slice::from_ref(&rust),
                    kind,
                    name,
                    qualified_name,
                    path,
                });
            }
            assert_eq!(
                matches.into_indices(),
                expected[..limit.min(expected.len())]
            );
        }
    }

    #[test]
    fn find_matches_preserve_unicode_and_path_filtering() {
        let rows = [
            ("1", "RUST", "FUNCTION", "CAFÉ", r"SRC\API\lib.rs"),
            ("2", "rust", "function", "CAFÉ", "src/api/ΟΣ"),
            ("3", "rust", "variable", "CAFÉ", "src/api/locals.rs"),
            ("4", "rust", "VARIABLE", "CAFÉ", "src/api/locals.rs"),
            ("5", "rust", "parameter", "CAFÉ", "src/api/locals.rs"),
            ("6", "K", "function", "CAFÉ", "src/api/lib.rs"),
            ("7", "rust", "function", "CAFÉ", "vendor/lib.rs"),
        ];
        let languages = rows
            .iter()
            .map(|(_, language, _, _, _)| (*language).to_owned())
            .collect::<Vec<_>>();
        let find = |query: &str, filter: &FindFilter| {
            let mut matches = FindMatches::new(query, filter, usize::MAX);
            for (index, &(id, _, kind, name, path)) in rows.iter().enumerate() {
                matches.consider(FindCandidate {
                    index,
                    id,
                    languages: std::slice::from_ref(&languages[index]),
                    kind,
                    name,
                    qualified_name: name,
                    path,
                });
            }
            matches.into_indices()
        };
        let path = Some(r"src\API".to_owned());
        let language = Some("Rust".to_owned());
        assert_eq!(
            find(
                "café",
                &FindFilter {
                    language: language.clone(),
                    kind: Some("Function".to_owned()),
                    path: path.clone(),
                    ..FindFilter::default()
                }
            ),
            [1, 0]
        );
        assert_eq!(
            find(
                "café",
                &FindFilter {
                    language: language.clone(),
                    path: path.clone(),
                    ..FindFilter::default()
                }
            ),
            [1, 0, 3]
        );
        assert_eq!(
            find(
                "café",
                &FindFilter {
                    language,
                    path: path.clone(),
                    include_locals: true,
                    ..FindFilter::default()
                }
            ),
            [1, 0, 2, 3, 4]
        );
        assert_eq!(
            find(
                "café",
                &FindFilter {
                    kind: Some("Variable".to_owned()),
                    path: path.clone(),
                    ..FindFilter::default()
                }
            ),
            [2, 3]
        );
        assert_eq!(
            find(
                "café",
                &FindFilter {
                    path: Some(r"api\ος".to_owned()),
                    ..FindFilter::default()
                }
            ),
            [1]
        );
        assert_eq!(
            find(
                "café",
                &FindFilter {
                    language: Some("K".to_owned()),
                    path,
                    ..FindFilter::default()
                }
            ),
            [5]
        );
        assert!(find("  ", &FindFilter::default()).is_empty());
    }
}
