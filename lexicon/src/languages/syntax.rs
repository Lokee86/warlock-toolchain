//! Syntax selection without loading an adapter, parsing a file or requiring
//! the consumer to link a tree-sitter grammar for every language.

use super::definition::source_adapter;

pub(super) const GENERIC_EXTENSIONS: &[&str] = &[
    ".asm", ".bash", ".bat", ".clj", ".cljs", ".cmd", ".cr", ".dart", ".elm", ".erl", ".ex",
    ".exs", ".f03", ".f90", ".f95", ".fish", ".fs", ".fsx", ".groovy", ".hs", ".jl", ".lhs",
    ".lua", ".m", ".ml", ".mli", ".mm", ".nim", ".nims", ".pas", ".php", ".pl", ".pm", ".proto",
    ".ps1", ".r", ".scala", ".sc", ".s", ".sh", ".sol", ".sql", ".swift", ".sv", ".v", ".vb",
    ".vbs", ".vim", ".zig",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Grammar {
    Blood,
    C,
    Cpp,
    CSharp,
    GdScript,
    Go,
    Java,
    JavaScript,
    Kotlin,
    Python,
    Ruby,
    Rust,
    Tsx,
    TypeScript,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourceLanguage<'a> {
    pub label: &'a str,
    pub inferred: bool,
    pub grammar_candidates: &'static [Grammar],
}

impl SourceLanguage<'_> {
    /// Fall back to the same header evidence as the C-family adapter only
    /// when the index supplied no unambiguous per-file language.
    pub fn grammar(&self, source: &str) -> Option<Grammar> {
        match self.grammar_candidates {
            [only] => Some(*only),
            [Grammar::C, Grammar::Cpp] => {
                let label = crate::adapters::c_family::language::header_language(source.as_bytes());
                Some(if label == "cpp" {
                    Grammar::Cpp
                } else {
                    Grammar::C
                })
            }
            _ => None,
        }
    }
}

/// Return the display language and grammar candidates, preferring recorded
/// evidence. The TypeScript adapter owns several distinct source languages.
pub fn source<'a>(extension: &str, recorded: Option<&'a str>) -> SourceLanguage<'a> {
    let original = extension.strip_prefix('.').unwrap_or(extension);
    let lower;
    let ext = if original != "C" && original.bytes().any(|c| c.is_ascii_uppercase()) {
        lower = original.to_ascii_lowercase();
        &lower
    } else {
        original
    };
    let recorded = recorded.filter(|value| !value.is_empty());
    let owner = recorded.unwrap_or_else(|| source_adapter(ext).unwrap_or_else(|| fallback(ext)));
    let label = match owner {
        "typescript" => match ext {
            "js" | "jsx" | "mjs" | "cjs" => "javascript",
            "svelte" => "svelte",
            _ => "typescript",
        },
        "c-family" => match ext {
            "c" => "c",
            "h" | "inc" => "c-family",
            _ if source_adapter(ext) == Some("c-family") => "cpp",
            _ => "c-family",
        },
        "c++" | "cxx" => "cpp",
        other => other,
    };
    SourceLanguage {
        label,
        inferred: recorded.is_none() || label != owner,
        grammar_candidates: grammars(label, ext),
    }
}

fn fallback(ext: &str) -> &'static str {
    // Stubs are parseable even when an analysis adapter does not index them.
    if ext.eq_ignore_ascii_case("pyi") {
        "python"
    } else if GENERIC_EXTENSIONS
        .iter()
        .any(|suffix| suffix[1..].eq_ignore_ascii_case(ext))
    {
        "generic"
    } else {
        "unknown"
    }
}

fn grammars(label: &str, ext: &str) -> &'static [Grammar] {
    use Grammar::*;
    const BY_LANGUAGE: &[(&str, &[Grammar])] = &[
        ("blood", &[Blood]),
        ("c-family", &[C, Cpp]),
        ("c", &[C]),
        ("cpp", &[Cpp]),
        ("csharp", &[CSharp]),
        ("gdscript", &[GdScript]),
        ("go", &[Go]),
        ("java", &[Java]),
        ("javascript", &[JavaScript]),
        ("kotlin", &[Kotlin]),
        ("python", &[Python]),
        ("ruby", &[Ruby]),
        ("rust", &[Rust]),
        ("typescript", &[TypeScript]),
    ];
    if label == "typescript" && ext.eq_ignore_ascii_case("tsx") {
        return &[Tsx];
    }
    BY_LANGUAGE
        .iter()
        .find_map(|&(name, candidates)| (name == label).then_some(candidates))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_owner_label_and_grammar() {
        let js = source("jsx", Some("typescript"));
        assert_eq!(js.label, "javascript");
        assert_eq!(js.grammar(""), Some(Grammar::JavaScript));
        let tsx = source("tsx", None);
        assert_eq!(tsx.label, "typescript");
        assert_eq!(tsx.grammar(""), Some(Grammar::Tsx));
        assert_eq!(source("svelte", Some("typescript")).grammar(""), None);
        assert_eq!(source("ls", None).label, "lotusscript");
        assert_eq!(source("blood", None).grammar(""), Some(Grammar::Blood));
        assert_eq!(source("zzz", None).label, "unknown");
        assert_eq!(source("JSX", None).grammar(""), Some(Grammar::JavaScript));
    }

    #[test]
    fn header_evidence_wins_over_filename_and_heuristics() {
        let header = source("h", None);
        assert_eq!(header.grammar_candidates, [Grammar::C, Grammar::Cpp]);
        assert_eq!(header.grammar("int call(void);"), Some(Grammar::C));
        assert_eq!(header.grammar("namespace n {}"), Some(Grammar::Cpp));
        assert_eq!(
            source("h", Some("c")).grammar("namespace n {}"),
            Some(Grammar::C)
        );
        assert_eq!(
            source("h", Some("cpp")).grammar("int call(void);"),
            Some(Grammar::Cpp)
        );
        assert_eq!(source("C", None).grammar(""), Some(Grammar::Cpp));
    }
}
