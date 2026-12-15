use std::collections::HashMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

static INLINE_LINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(!?)\[([^\]]*)\]\(([^)\s]+)(?:\s+[^)]*)?\)").unwrap());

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

    let mut fence_marker: Option<(char, usize)> = None;

    for (idx, &raw_line) in lines.iter().enumerate().skip(body_start_idx) {
        let line_no = idx + 1;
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
            let count = slug_counts.entry(base_slug.clone()).or_insert(0);
            let slug = if *count == 0 {
                base_slug
            } else {
                format!("{base_slug}-{count}")
            };
            *count += 1;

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

        for cap in INLINE_LINK_RE.captures_iter(raw_line) {
            let is_image = &cap[1] == "!";
            let link_text = cap[2].to_owned();
            let raw_target = cap[3].trim_matches(|c| c == '<' || c == '>');
            let (target, fragment) = match raw_target.split_once('#') {
                Some((t, f)) => (t.to_owned(), Some(f.to_owned())),
                None => (raw_target.to_owned(), None),
            };
            links.push(MarkdownLink {
                text: link_text,
                target,
                fragment,
                line: line_no,
                is_image,
            });
        }
        current_body.push(raw_line.to_owned());
    }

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
    let body = body_lines.join("\n").trim().to_owned();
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
    let text = rest.trim().trim_end_matches('#').trim_end();
    Some((level, text))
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
