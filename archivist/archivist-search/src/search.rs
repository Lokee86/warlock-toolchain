use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::index::SearchIndex;

const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "did", "do", "does", "for", "from", "had",
    "has", "have", "how", "i", "in", "is", "it", "its", "of", "on", "or", "our", "the", "to",
    "was", "we", "were", "what", "when", "where", "which", "who", "why", "will", "with",
];
const SNIPPET_WORDS: usize = 16;
const SNIPPET_LEAD: usize = 4;
const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    pub line: usize,
    pub title: String,
    pub heading: String,
    pub snippet: String,
    pub score: f64,
}

impl SearchIndex {
    /// Returns up to `limit` documents ranked by the Okapi BM25 score of their
    /// best-matching section (best score first, ties broken by path ascending).
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let query_terms = tokenize_query(query);
        if query_terms.is_empty() || limit == 0 {
            return Vec::new();
        }

        type SectionDoc<'a> = (
            &'a str,
            &'a str,
            usize,
            &'a str,
            &'a str,
            HashMap<String, f64>,
            f64,
        );
        // Flatten all sections with weighted term frequencies.
        let mut section_docs: Vec<SectionDoc<'_>> = Vec::new();
        let mut doc_freq: HashMap<String, usize> = HashMap::new();

        for doc in self.documents.values() {
            for chunk in &doc.chunks {
                let mut tf: HashMap<String, f64> = HashMap::new();
                add_weighted_terms(&mut tf, &doc.title, 3.0);
                add_weighted_terms(&mut tf, &chunk.heading_path, 2.5);
                add_weighted_terms(&mut tf, &doc.path, 1.5);
                add_weighted_terms(&mut tf, &chunk.body, 1.0);

                let dl: f64 = tf.values().sum();
                if dl == 0.0 {
                    continue;
                }
                for term in tf.keys() {
                    *doc_freq.entry(term.clone()).or_default() += 1;
                }
                section_docs.push((
                    doc.path.as_str(),
                    doc.title.as_str(),
                    chunk.line,
                    chunk.heading_path.as_str(),
                    chunk.body.as_str(),
                    tf,
                    dl,
                ));
            }
        }

        let n = section_docs.len() as f64;
        if n == 0.0 {
            return Vec::new();
        }
        let avg_dl = section_docs.iter().map(|s| s.6).sum::<f64>() / n;

        // Score each section and keep only the best-matching section per document.
        let mut best_by_doc: HashMap<&str, SearchHit> = HashMap::new();
        for (path, title, line, heading, body, tf, dl) in section_docs {
            let mut score = 0.0f64;
            for q in &query_terms {
                let Some(&freq) = tf.get(q) else {
                    continue;
                };
                let df = *doc_freq.get(q).unwrap_or(&0) as f64;
                let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                let denom = freq + BM25_K1 * (1.0 - BM25_B + BM25_B * (dl / avg_dl));
                score += idf * (freq * (BM25_K1 + 1.0) / denom);
            }
            if score <= 0.0 {
                continue;
            }
            let replace = match best_by_doc.get(path) {
                None => true,
                Some(prev) => score > prev.score,
            };
            if replace {
                let snippet = extract_snippet(body, &query_terms);
                best_by_doc.insert(
                    path,
                    SearchHit {
                        path: path.to_owned(),
                        line,
                        title: title.to_owned(),
                        heading: heading.to_owned(),
                        snippet,
                        score,
                    },
                );
            }
        }

        let mut ranked: Vec<SearchHit> = best_by_doc.into_values().collect();
        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.path.cmp(&b.path))
        });
        ranked.truncate(limit);
        ranked
    }
}

pub fn tokenize_query(query: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in query.split(|c: char| !c.is_alphanumeric()) {
        let norm = normalize_term(raw);
        if norm.len() > 1 && !STOPWORDS.contains(&norm.as_str()) && seen.insert(norm.clone()) {
            out.push(norm);
        }
    }
    out
}

fn add_weighted_terms(tf: &mut HashMap<String, f64>, text: &str, weight: f64) {
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        let norm = normalize_term(raw);
        if norm.len() > 1 && !STOPWORDS.contains(&norm.as_str()) {
            *tf.entry(norm).or_default() += weight;
        }
    }
}

fn normalize_term(raw: &str) -> String {
    let s = raw.to_ascii_lowercase();
    if s.len() > 5 && s.ends_with("ing") {
        s[..s.len() - 3].to_owned()
    } else if s.len() > 4 && (s.ends_with("ed") || s.ends_with("es")) {
        s[..s.len() - 2].to_owned()
    } else if s.len() > 3 && s.ends_with('s') && !s.ends_with("ss") {
        s[..s.len() - 1].to_owned()
    } else {
        s
    }
}

fn extract_snippet(body: &str, query_terms: &[String]) -> String {
    let words: Vec<&str> = body.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }
    let first_match = words
        .iter()
        .position(|word| {
            let cleaned: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
            let norm = normalize_term(&cleaned);
            query_terms.iter().any(|q| q == &norm)
        })
        .unwrap_or(0);
    let start = first_match.saturating_sub(SNIPPET_LEAD);
    let end = (start + SNIPPET_WORDS).min(words.len());
    let mut snippet = words[start..end].join(" ");
    if start > 0 {
        snippet.insert_str(0, "… ");
    }
    if end < words.len() {
        snippet.push_str(" …");
    }
    snippet
}
