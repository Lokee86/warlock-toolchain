//! Setup, authoring, and configuration surface: `scribe init`,
//! `scribe config paths|show`, `scribe schema init`, and `scribe new`.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use archivist_core::config::CONFIG_FILES;
use archivist_core::{
    Config, IGNORE_FILE_NAME, create_state_dir_all, ensure_state_dir_ignored, state_root,
    verify_no_symlink_components,
};
use archivist_policy::SectionRule;
use serde_json::json;

use crate::{ExitClass, io_err, map_err, repo_path};

type CmdResult = Result<i32, (ExitClass, String)>;

const DEFAULT_SCHEMA_DIR: &str = ".warlock/archivist/schemas";

const STARTER_SCHEMAS: [(&str, &[&str]); 5] = [
    ("general", &["Purpose", "Overview", "Related docs", "Notes"]),
    (
        "architecture",
        &[
            "Purpose",
            "Context",
            "Owned behavior",
            "Boundaries",
            "Code map",
            "Related docs",
        ],
    ),
    (
        "reference",
        &["Purpose", "Surface", "Behavior", "Related docs"],
    ),
    (
        "guide",
        &["Purpose", "Prerequisites", "Steps", "Related docs"],
    ),
    (
        "decision",
        &[
            "Status",
            "Context",
            "Decision",
            "Consequences",
            "Related docs",
        ],
    ),
];

fn usage_error(message: impl Into<String>) -> (ExitClass, String) {
    (ExitClass::UsageError, message.into())
}

fn take_flag<'a>(args: &'a [String], name: &str) -> Result<Option<&'a str>, (ExitClass, String)> {
    let mut value = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            i += 1;
            value = Some(
                args.get(i)
                    .ok_or_else(|| usage_error(format!("{name} requires a value")))?
                    .as_str(),
            );
        }
        i += 1;
    }
    Ok(value)
}

fn flag_repo(args: &[String]) -> Result<PathBuf, (ExitClass, String)> {
    match take_flag(args, "--repo")? {
        Some(raw) => repo_path(raw),
        None => std::env::current_dir().map_err(|e| (ExitClass::IoError, e.to_string())),
    }
}

fn safe_rel_path<'a>(
    raw: &'a str,
    what: &str,
    inside: &str,
) -> Result<&'a Path, (ExitClass, String)> {
    let rel = Path::new(raw);
    if rel.is_absolute() || rel.components().any(|c| c == Component::ParentDir) {
        return Err(usage_error(format!(
            "{what} must stay inside {inside}: {raw}"
        )));
    }
    Ok(rel)
}

fn strip_flags(args: &[String], valued: &[&str], bools: &[&str]) -> Vec<String> {
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if valued.contains(&args[i].as_str()) {
            i += 1;
        } else if !bools.contains(&args[i].as_str()) {
            rest.push(args[i].clone());
        }
        i += 1;
    }
    rest
}

/// `scribe init [--repo <path>] [--docs-root <dir>] [--force] [--json]`
pub fn cmd_init(args: &[String], stdout: &mut dyn Write) -> CmdResult {
    let force = args.iter().any(|a| a == "--force");
    let json_mode = args.iter().any(|a| a == "--json");
    let repo = flag_repo(args)?;
    let docs_root = take_flag(args, "--docs-root")?.unwrap_or("docs");

    let existing = CONFIG_FILES
        .iter()
        .find(|name| repo.join(name).is_file())
        .map(|name| (*name).to_owned());
    if let Some(name) = existing
        && !force
    {
        return Err((
            ExitClass::StateError,
            format!("{name} already exists; pass --force to overwrite"),
        ));
    }

    let docs_rel = safe_rel_path(docs_root, "--docs-root", "the repository")?;
    let docs_abs = verify_no_symlink_components(&repo, docs_rel).map_err(io_err)?;
    fs::create_dir_all(&docs_abs).map_err(|e| (ExitClass::IoError, e.to_string()))?;

    let config_path = repo.join("archivist.toml");
    let contents = format!(
        "# Archivist (`scribe`) configuration.\ndocs_root = \"{}\"\n",
        docs_root.replace('\\', "/")
    );
    fs::write(&config_path, contents).map_err(|e| (ExitClass::IoError, e.to_string()))?;

    let state = state_root(&repo);
    create_state_dir_all(&state).map_err(|e| (ExitClass::IoError, e.to_string()))?;
    ensure_state_dir_ignored(&repo, &state).map_err(|e| (ExitClass::IoError, e.to_string()))?;

    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "repo_root": repo,
                "config_path": config_path,
                "docs_root": docs_abs,
                "state_root": state,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(
            stdout,
            "initialized archivist: {} (docs root {}, state {})",
            config_path.display(),
            docs_abs.display(),
            state.display()
        );
    }
    Ok(0)
}

/// `scribe config paths|show [--repo <path>] [--json]`
pub fn cmd_config(args: &[String], stdout: &mut dyn Write) -> CmdResult {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(usage_error("config requires a subcommand: paths | show"));
    };
    let json_mode = args.iter().any(|a| a == "--json");
    let repo = flag_repo(&args[1..])?;
    let (config, config_path) = Config::load(&repo).map_err(map_err)?;
    match sub {
        "paths" => config_paths(&repo, &config, config_path, json_mode, stdout),
        "show" => config_show(&config, json_mode, stdout),
        other => Err(usage_error(format!("unknown config subcommand {other:?}"))),
    }
}

fn config_paths(
    repo: &Path,
    config: &Config,
    config_path: Option<PathBuf>,
    json_mode: bool,
    stdout: &mut dyn Write,
) -> CmdResult {
    let docs_abs = verify_no_symlink_components(repo, Path::new(&config.docs_root))
        .unwrap_or_else(|_| repo.join(&config.docs_root));
    let docignore = repo.join(IGNORE_FILE_NAME);
    let docignore_path = docignore.is_file().then_some(docignore);
    let state = state_root(repo);
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "repo_root": repo,
                "docs_root": docs_abs,
                "config_path": config_path,
                "docignore_path": docignore_path,
                "state_root": state,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(stdout, "repo_root: {}", repo.display());
        let _ = writeln!(stdout, "docs_root: {}", docs_abs.display());
        let _ = writeln!(
            stdout,
            "config_path: {}",
            config_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "null".into())
        );
        let _ = writeln!(
            stdout,
            "docignore_path: {}",
            docignore_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "null".into())
        );
        let _ = writeln!(stdout, "state_root: {}", state.display());
    }
    Ok(0)
}

fn config_show(config: &Config, json_mode: bool, stdout: &mut dyn Write) -> CmdResult {
    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(config)
                .map_err(|e| (ExitClass::IoError, e.to_string()))?
        );
    } else {
        let rendered =
            toml::to_string_pretty(config).map_err(|e| (ExitClass::StateError, e.to_string()))?;
        let _ = write!(stdout, "{rendered}");
    }
    Ok(0)
}

/// `scribe schema init [--repo <path>] [--force] [--json]`
pub fn cmd_schema(args: &[String], stdout: &mut dyn Write) -> CmdResult {
    let Some(sub) = args.first().map(String::as_str) else {
        return Err(usage_error("schema requires a subcommand: init"));
    };
    if sub != "init" {
        return Err(usage_error(format!("unknown schema subcommand {sub:?}")));
    }
    let tail = &args[1..];
    let force = tail.iter().any(|a| a == "--force");
    let json_mode = tail.iter().any(|a| a == "--json");
    let repo = flag_repo(tail)?;
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let schema_dir = schema_dir_for(&repo, &config)?;

    let mut written = Vec::new();
    let mut skipped = Vec::new();
    for (name, _) in &STARTER_SCHEMAS {
        let path = schema_dir.join(format!("{name}.toml"));
        if path.exists() && !force {
            skipped.push(path);
            continue;
        }
        fs::write(&path, starter_schema(name)).map_err(|e| (ExitClass::IoError, e.to_string()))?;
        written.push(path);
    }

    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "schema_dir": schema_dir,
                "written": written,
                "skipped": skipped,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(
            stdout,
            "schema init: {} written, {} preserved under {}",
            written.len(),
            skipped.len(),
            schema_dir.display()
        );
    }
    Ok(0)
}

fn schema_rel(config: &Config) -> &str {
    if config.format.schema_dir.is_empty() {
        DEFAULT_SCHEMA_DIR
    } else {
        config.format.schema_dir.as_str()
    }
}

fn schema_dir_for(repo: &Path, config: &Config) -> Result<PathBuf, (ExitClass, String)> {
    let rel = safe_rel_path(schema_rel(config), "schema directory", "the repository")?;
    let dir = verify_no_symlink_components(repo, rel).map_err(io_err)?;
    fs::create_dir_all(&dir).map_err(|e| (ExitClass::IoError, e.to_string()))?;
    Ok(dir)
}

fn starter_schema(name: &str) -> String {
    let headings = STARTER_SCHEMAS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, h)| *h)
        .unwrap_or(&[]);
    let list = headings
        .iter()
        .map(|h| format!("\"{h}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!("document_type = \"{name}\"\nrequired_headings = [{list}]\n")
}

/// `scribe new [--repo <path>] [--force] <document_type> <path>`
pub fn cmd_new(args: &[String], stdout: &mut dyn Write) -> CmdResult {
    let force = args.iter().any(|a| a == "--force");
    let json_mode = args.iter().any(|a| a == "--json");
    let repo = flag_repo(args)?;
    let rest = strip_flags(args, &["--repo"], &["--force", "--json"]);
    let [doc_type, rel_target] = rest.as_slice() else {
        return Err(usage_error(
            "new requires <document_type> <path> (e.g. scribe new guide docs/howto.md)",
        ));
    };
    let (config, _) = Config::load(&repo).map_err(map_err)?;
    let (rel, target) = resolve_new_target(&repo, &config, rel_target, force)?;

    let headings = resolve_sections(&repo, &config, doc_type);
    let title = title_from_stem(&rel);
    let content = render_new_document(doc_type, &title, &headings, &config);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| (ExitClass::IoError, e.to_string()))?;
    }
    fs::write(&target, content).map_err(|e| (ExitClass::IoError, e.to_string()))?;

    if json_mode {
        let _ = writeln!(
            stdout,
            "{}",
            serde_json::to_string_pretty(&json!({
                "created": target,
                "document_type": doc_type,
                "sections": headings,
            }))
            .unwrap()
        );
    } else {
        let _ = writeln!(stdout, "created {}", target.display());
    }
    Ok(0)
}

fn resolve_new_target(
    repo: &Path,
    config: &Config,
    rel_target: &str,
    force: bool,
) -> Result<(PathBuf, PathBuf), (ExitClass, String)> {
    let rel = safe_rel_path(rel_target, "document path", &config.docs_root)?;
    let rel = ensure_markdown_extension(rel);
    let rel_under_docs = Path::new(&config.docs_root).join(&rel);
    let target = verify_no_symlink_components(repo, &rel_under_docs).map_err(io_err)?;
    if target.exists() && !force {
        return Err((
            ExitClass::StateError,
            format!("{} already exists; pass --force", target.display()),
        ));
    }
    Ok((rel, target))
}

fn ensure_markdown_extension(rel: &Path) -> PathBuf {
    if rel.extension().is_some() {
        return rel.to_path_buf();
    }
    rel.with_extension("md")
}

fn resolve_sections(repo: &Path, config: &Config, doc_type: &str) -> Vec<String> {
    let schema_path = repo
        .join(schema_rel(config))
        .join(format!("{doc_type}.toml"));
    if let Ok(raw) = fs::read_to_string(&schema_path)
        && let Ok(rule) = toml::from_str::<SectionRule>(&raw)
        && !rule.required_headings.is_empty()
    {
        return rule.required_headings;
    }
    STARTER_SCHEMAS
        .iter()
        .find(|(name, _)| *name == doc_type)
        .map(|(_, headings)| headings.iter().map(|h| (*h).to_owned()).collect())
        .unwrap_or_else(|| {
            STARTER_SCHEMAS[0]
                .1
                .iter()
                .map(|h| (*h).to_owned())
                .collect()
        })
}

fn title_from_stem(rel: &Path) -> String {
    let stem = rel
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    stem.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn render_new_document(
    doc_type: &str,
    title: &str,
    headings: &[String],
    config: &Config,
) -> String {
    let today = jiff::Timestamp::now()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .date()
        .to_string();
    let mut out = String::from("---\n");
    out.push_str(&format!("document_type: {doc_type}\n"));
    out.push_str(&format!("created: {today}\n"));
    if !config.frontmatter.default_author.is_empty() {
        out.push_str(&format!("author: {}\n", config.frontmatter.default_author));
    }
    out.push_str("summary: \"\"\n---\n\n");
    out.push_str(&format!("# {title}\n"));
    for heading in headings {
        out.push_str(&format!("\n## {heading}\n\n"));
    }
    out
}
