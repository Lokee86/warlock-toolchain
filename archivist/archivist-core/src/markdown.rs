use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

static INLINE_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(!?)\[([^\]]*)\]\(([^)\s]+)(?:\s+[^)]*)?\)").unwrap());
static REF_DEF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\[([^\]]+)\]:\s*(\S+)").unwrap());
static REF_USE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(!?)\[([^\]]+)\]\[([^\]]*)\]").unwrap());
static HTML_HREF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<a\b[^>]*\bhref\s*=\s*["']([^"']+)["'][^>]*>"#).unwrap());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Inline,
    Reference,
    ReferenceDef,
    Html,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    pub level: usize,
    pub text: String,
    pub slug: String,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkdownLink {
    pub text: String,
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragment: Option<String>,
    pub line: usize,
    pub is_image: bool,
    pub kind: LinkKind,
    /// Byte offset in the original document. Reference uses have no destination here.
    #[serde(skip)]
    pub destination_offset: Option<usize>,
}

/// Heading-bounded document section used by both link/policy analysis and
/// Wave 5 section-ranked BM25 search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionChunk {
    /// 1-based line number of the heading (or 1 for preamble before the first heading).
    pub line: usize,
    /// Outermost-first heading breadcrumb joined with `" > "`.
    pub heading_path: String,
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedDocument {
    pub title: String,
    pub body_start_line: usize,
    pub headings: Vec<Heading>,
    pub links: Vec<MarkdownLink>,
    pub chunks: Vec<SectionChunk>,
}

/// Deterministically parses a Markdown document into headings (with GitHub-style
/// unique slugs), inline links, and heading-bounded section chunks, skipping
/// leading YAML/TOML frontmatter and fenced code blocks.
pub fn parse_markdown(text: &str, fallback_title: &str) -> ParsedDocument {
    let lines: Vec<&str> = text.lines().collect();
    let (fm_title, body_start_idx) = scan_frontmatter_header(&lines);

    let mut headings = Vec::new();
    let mut links = Vec::new();
    let mut slug_counts: HashMap<String, usize> = HashMap::new();
    let mut chunks = Vec::new();

    let mut heading_stack: Vec<(usize, String)> = Vec::new();
    let mut current_chunk_line = body_start_idx + 1;
    let mut current_chunk_heading = String::new();
    let mut current_body = Vec::<String>::new();

    let mut ref_defs: HashMap<String, String> = HashMap::new();
    let mut pending_ref_uses: Vec<(bool, String, String, usize)> = Vec::new();
    let mut fence_marker: Option<(char, usize)> = None;

    for (idx, &raw_line) in lines.iter().enumerate().skip(body_start_idx) {
        let line_no = idx + 1;
        // Each raw line is a slice of text. Masking code spans preserves byte width.
        let line_start = raw_line.as_ptr() as usize - text.as_ptr() as usize;
        if let Some((ch, min_len)) = fence_marker {
            current_body.push(raw_line.to_owned());
            if is_closing_fence(raw_line, ch, min_len) {
                fence_marker = None;
            }
            continue;
        }
        if let Some(fence) = opening_fence(raw_line) {
            fence_marker = Some(fence);
            current_body.push(raw_line.to_owned());
            continue;
        }

        if let Some((level, heading_text)) = parse_atx_heading(raw_line) {
            flush_chunk(
                &mut chunks,
                current_chunk_line,
                &current_chunk_heading,
                &mut current_body,
            );
            let base_slug = github_slug(heading_text);
            let mut slug = base_slug.clone();
            while slug_counts.contains_key(&slug) {
                let next = slug_counts.get_mut(&base_slug).unwrap();
                *next += 1;
                slug = format!("{base_slug}-{next}");
            }
            slug_counts.insert(slug.clone(), 0);

            while heading_stack
                .last()
                .is_some_and(|(prev_level, _)| *prev_level >= level)
            {
                heading_stack.pop();
            }
            heading_stack.push((level, heading_text.to_owned()));

            current_chunk_line = line_no;
            current_chunk_heading = heading_stack
                .iter()
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>()
                .join(" > ");

            headings.push(Heading {
                level,
                text: heading_text.to_owned(),
                slug,
                line: line_no,
            });
            continue;
        }

        if let Some(cap) = REF_DEF_RE.captures(raw_line) {
            let label = cap[1].trim().to_ascii_lowercase();
            let raw_target = cap[2].trim_matches(|c| c == '<' || c == '>');
            ref_defs.insert(label, raw_target.to_owned());
            let (target, fragment) = split_target_fragment(raw_target);
            links.push(MarkdownLink {
                text: cap[1].trim().to_owned(),
                target,
                fragment,
                line: line_no,
                is_image: false,
                kind: LinkKind::ReferenceDef,
                destination_offset: Some(
                    line_start + cap.get(2).unwrap().start() + usize::from(cap[2].starts_with('<')),
                ),
            });
            current_body.push(raw_line.to_owned());
            continue;
        }

        let masked = mask_inline_code_spans(raw_line);
        for cap in INLINE_LINK_RE.captures_iter(&masked) {
            let is_image = &cap[1] == "!";
            let link_text = cap[2].to_owned();
            let raw_target = cap[3].trim_matches(|c| c == '<' || c == '>');
            let (target, fragment) = split_target_fragment(raw_target);
            links.push(MarkdownLink {
                text: link_text,
                target,
                fragment,
                line: line_no,
                is_image,
                kind: LinkKind::Inline,
                destination_offset: Some(
                    line_start + cap.get(3).unwrap().start() + usize::from(cap[3].starts_with('<')),
                ),
            });
        }
        for cap in REF_USE_RE.captures_iter(&masked) {
            let is_image = &cap[1] == "!";
            let text = cap[2].to_owned();
            let label = if cap[3].trim().is_empty() {
                text.to_ascii_lowercase()
            } else {
                cap[3].trim().to_ascii_lowercase()
            };
            pending_ref_uses.push((is_image, text, label, line_no));
        }
        for cap in HTML_HREF_RE.captures_iter(&masked) {
            let (target, fragment) = split_target_fragment(cap[1].trim());
            links.push(MarkdownLink {
                text: String::new(),
                target,
                fragment,
                line: line_no,
                is_image: false,
                kind: LinkKind::Html,
                destination_offset: Some(
                    line_start + cap.get(1).unwrap().start() + usize::from(cap[1].starts_with('<')),
                ),
            });
        }
        current_body.push(raw_line.to_owned());
    }

    for (is_image, text, label, line) in pending_ref_uses {
        if let Some(raw_target) = ref_defs.get(&label) {
            let (target, fragment) = split_target_fragment(raw_target);
            links.push(MarkdownLink {
                text,
                target,
                fragment,
                line,
                is_image,
                kind: LinkKind::Reference,
                destination_offset: None,
            });
        }
    }
    links.sort_by_key(|link| (link.line, link.destination_offset));

    flush_chunk(
        &mut chunks,
        current_chunk_line,
        &current_chunk_heading,
        &mut current_body,
    );

    let title = fm_title
        .filter(|value| !value.is_empty())
        .or_else(|| headings.first().map(|h| h.text.clone()))
        .unwrap_or_else(|| fallback_title.to_owned());

    ParsedDocument {
        title,
        body_start_line: body_start_idx + 1,
        headings,
        links,
        chunks,
    }
}

pub fn github_slug(heading: &str) -> String {
    let mut slug = String::new();
    for ch in heading.trim().chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                slug.push(lower);
            }
        } else if ch == ' ' || ch == '-' || ch == '_' {
            slug.push(if ch == '_' { '_' } else { '-' });
        }
    }
    slug
}

fn flush_chunk(
    chunks: &mut Vec<SectionChunk>,
    line: usize,
    heading_path: &str,
    body_lines: &mut Vec<String>,
) {
    // Preserve leading blank lines for consumers reporting source locations.
    let body = body_lines.join("\n").trim_end().to_owned();
    body_lines.clear();
    if !heading_path.is_empty() || !body.is_empty() {
        chunks.push(SectionChunk {
            line,
            heading_path: heading_path.to_owned(),
            body,
        });
    }
}

fn scan_frontmatter_header(lines: &[&str]) -> (Option<String>, usize) {
    let Some(&first) = lines.first() else {
        return (None, 0);
    };
    let delimiter = match first.trim_end() {
        "---" => "---",
        "+++" => "+++",
        _ => return (None, 0),
    };
    let mut title = None;
    for (idx, &line) in lines.iter().enumerate().skip(1) {
        if line.trim_end() == delimiter {
            return (title, idx + 1);
        }
        let sep = if delimiter == "---" { ':' } else { '=' };
        if let Some((key, value)) = line.split_once(sep) {
            let key = key.trim().to_ascii_lowercase();
            if matches!(key.as_str(), "title" | "name") && title.is_none() {
                let cleaned = value.trim().trim_matches(|c| c == '"' || c == '\'');
                if !cleaned.is_empty() {
                    title = Some(cleaned.to_owned());
                }
            }
        }
    }
    (None, 0)
}

fn parse_atx_heading(line: &str) -> Option<(usize, &str)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    let rest = &trimmed[level..];
    if !(1..=6).contains(&level) || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
        return None;
    }
    let text = rest.trim_end();
    let body = text.trim_end_matches('#');
    let text = if body.ends_with([' ', '\t']) {
        body.trim()
    } else {
        text.trim()
    };
    Some((level, text))
}

/// Yields zero-based line numbers and text outside fenced code blocks.
pub fn prose_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut fence = None;
    text.lines().enumerate().filter(move |(_, line)| {
        if let Some((ch, min)) = fence {
            if is_closing_fence(line, ch, min) {
                fence = None;
            }
            return false;
        }
        fence = opening_fence(line);
        fence.is_none()
    })
}

fn opening_fence(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    (count >= 3).then_some((first, count))
}

fn is_closing_fence(line: &str, ch: char, min_len: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    let count = trimmed.chars().take_while(|&c| c == ch).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn split_target_fragment(raw: &str) -> (String, Option<String>) {
    match raw.split_once('#') {
        Some((t, f)) => (t.to_owned(), Some(f.to_owned())),
        None => (raw.to_owned(), None),
    }
}

/// Replaces inline backtick code spans with spaces so link patterns inside
/// code spans (e.g. `` `[text](target.md)` ``) are never mistaken for links.
fn mask_inline_code_spans(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let mut ticks = 0;
            while i + ticks < bytes.len() && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            let search_start = i + ticks;
            let mut close = None;
            let mut j = search_start;
            while j < bytes.len() {
                if bytes[j] == b'`' {
                    let mut run = 0;
                    while j + run < bytes.len() && bytes[j + run] == b'`' {
                        run += 1;
                    }
                    if run == ticks {
                        close = Some(j + run);
                        break;
                    }
                    j += run;
                } else {
                    j += 1;
                }
            }
            if let Some(end) = close {
                for _ in i..end {
                    out.push(' ');
                }
                i = end;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Returns `true` when a document is retained historical evidence rather than
/// an active contract: its title marks it historical or it lives under
/// `docs/decisions/` (ADR files legitimately name retired implementations).
pub fn is_historical_document(rel_path: &Path, title: &str) -> bool {
    if crate::normalize_rel_path(rel_path).starts_with("docs/decisions/") {
        return true;
    }
    title
        .split(|c: char| !(c.is_alphanumeric()))
        .any(|word| word.eq_ignore_ascii_case("historical"))
}
