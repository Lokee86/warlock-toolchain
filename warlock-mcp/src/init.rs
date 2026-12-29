//! `warlock-mcp init` — render client-ready MCP server configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
use warlock_cli_support::Output;

const CLIENTS: &[&str] = &[
    "claude-code",
    "cursor",
    "codex",
    "devin",
    "hermes",
    "generic",
];

const USAGE: &str = "Usage: warlock-mcp init --repo <path> \
    [--client <claude-code|cursor|codex|devin|hermes|generic>] [--data-dir <path>] \
    [--bundle <path>] [--command <path>] [--server-name <name>] \
    [--write <path>] [--force] [--json] [--help|-h]";

struct InitArgs {
    repo: PathBuf,
    client: String,
    data_dir: PathBuf,
    bundle: Option<PathBuf>,
    command: PathBuf,
    server_name: String,
    write: Option<PathBuf>,
    force: bool,
    json: bool,
}

struct Rendered {
    format: &'static str,
    target_hint: &'static str,
    config: Value,
    rendered: String,
}

fn parse_args(
    args: impl Iterator<Item = OsString>,
    valued: &[&str],
    switches: &[&str],
) -> Result<(BTreeMap<String, OsString>, BTreeSet<String>), String> {
    let mut values = BTreeMap::new();
    let mut flags = BTreeSet::new();
    let mut args = args;
    while let Some(arg) = args.next() {
        let flag = arg
            .into_string()
            .map_err(|_| "Invalid option name.".to_owned())?;
        if valued.contains(&flag.as_str()) {
            let value = args
                .next()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| format!("Missing value for {flag}"))?;
            if values.insert(flag.clone(), value).is_some() {
                return Err(format!("Duplicate option {flag}"));
            }
        } else if switches.contains(&flag.as_str()) {
            flags.insert(flag);
        } else {
            return Err(format!("Unknown option {flag}"));
        }
    }
    Ok((values, flags))
}

fn fail(message: &str) -> ExitCode {
    eprintln!("warlock-mcp init: {message}\n{USAGE}");
    ExitCode::from(2)
}

fn displayable(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    text.strip_prefix(r"\\?\")
        .map(str::to_owned)
        .unwrap_or(text)
}

fn absolutize(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    }
}

fn resolve_repo(repo: &Path) -> PathBuf {
    fs::canonicalize(repo).unwrap_or_else(|_| {
        if repo.is_absolute() {
            repo.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(repo)
        }
    })
}

fn sanitize_repo_name(repo: &Path) -> String {
    repo.file_name()
        .and_then(|name| name.to_str())
        .map(|name| {
            name.chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                        ch
                    } else {
                        '-'
                    }
                })
                .collect::<String>()
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "workspace".to_owned())
}

/// First writable state root that already exists, so the data directory's
/// parent is guaranteed present (Workspace::open_at requires it).
fn existing_state_base() -> Option<PathBuf> {
    for variable in ["LOCALAPPDATA", "XDG_STATE_HOME", "XDG_CACHE_HOME", "HOME"] {
        if let Some(root) = std::env::var_os(variable) {
            let base = PathBuf::from(root);
            if base.is_dir() {
                return Some(base);
            }
        }
    }
    None
}

fn repo_hash(repo: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    repo.to_string_lossy().hash(&mut hasher);
    hasher.finish()
}

fn data_dir_leaf(repo: &Path) -> String {
    format!(
        "warlock-mcp-{}-{:016x}",
        sanitize_repo_name(repo),
        repo_hash(repo)
    )
}

fn default_data_dir(repo: &Path) -> PathBuf {
    let leaf = data_dir_leaf(repo);
    let base = existing_state_base().unwrap_or_else(std::env::temp_dir);
    let candidate = base.join(&leaf);
    if candidate.starts_with(repo) {
        return std::env::temp_dir().join(leaf);
    }
    candidate
}

fn exe_name(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_owned()
    }
}

/// A `<root>/bin/` directory is only a usable bundle when it also holds
/// `arcana` and the sibling `adapters/` tree Workspace::adapters() needs.
fn infer_bundle(bin: &Path) -> Option<PathBuf> {
    if bin.file_name().and_then(|name| name.to_str()) != Some("bin") {
        return None;
    }
    let root = bin.parent()?;
    (bin.join(exe_name("arcana")).is_file() && root.join("adapters").is_dir())
        .then(|| root.to_path_buf())
}

fn default_bundle() -> Option<PathBuf> {
    infer_bundle(std::env::current_exe().ok()?.parent()?)
}

fn default_command() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("warlock-mcp"))
}

fn parse(args: impl Iterator<Item = OsString>) -> Result<InitArgs, ExitCode> {
    let valued = [
        "--repo",
        "--client",
        "--data-dir",
        "--bundle",
        "--command",
        "--server-name",
        "--write",
    ];
    let (values, flags) = match parse_args(args, &valued, &["--force", "--json"]) {
        Ok(parsed) => parsed,
        Err(error) => return Err(fail(&error)),
    };
    let repo = match values.get("--repo") {
        Some(repo) => resolve_repo(&PathBuf::from(repo)),
        None => return Err(fail("--repo <path> is required")),
    };
    let client = values
        .get("--client")
        .and_then(|client| client.to_str().map(str::to_owned))
        .unwrap_or_else(|| "generic".to_owned());
    if !CLIENTS.contains(&client.as_str()) {
        return Err(fail(&format!(
            "Unknown client {client:?}; expected one of {}",
            CLIENTS.join(", ")
        )));
    }
    let server_name = values
        .get("--server-name")
        .and_then(|name| name.to_str().map(str::to_owned))
        .unwrap_or_else(|| "warlock".to_owned());
    if server_name.trim().is_empty() {
        return Err(fail("--server-name must not be empty"));
    }
    let data_dir = values
        .get("--data-dir")
        .map(|dir| absolutize(PathBuf::from(dir)))
        .unwrap_or_else(|| default_data_dir(&repo));
    Ok(InitArgs {
        repo,
        client,
        data_dir,
        bundle: values
            .get("--bundle")
            .map(|dir| absolutize(PathBuf::from(dir)))
            .or_else(default_bundle),
        command: values
            .get("--command")
            .map(PathBuf::from)
            .unwrap_or_else(default_command),
        server_name,
        write: values.get("--write").map(PathBuf::from),
        force: flags.contains("--force"),
        json: flags.contains("--json"),
    })
}

fn json_client(
    server_name: &str,
    key: &str,
    stdio_typed: bool,
    target_hint: &'static str,
    command: &str,
    args: &[String],
) -> Rendered {
    let mut entry = json!({"command": command, "args": args});
    if stdio_typed {
        entry["type"] = json!("stdio");
    }
    let config = json!({key: {server_name: entry}});
    Rendered {
        format: "json",
        target_hint,
        rendered: serde_json::to_string_pretty(&config).unwrap_or_default(),
        config,
    }
}

/// Escape a value for a TOML basic string (`"..."`): backslash, quote, and
/// every control character (`\b \t \n \f \r`, other C0, DEL as `\uXXXX`).
fn toml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\u{0008}' => out.push_str("\\b"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\u{000C}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            ch if ch <= '\u{001F}' || ch == '\u{007F}' => {
                out.push_str(&format!("\\u{:04X}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out
}

fn toml_key(name: &str) -> String {
    let bare = name
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
    if bare {
        name.to_owned()
    } else {
        format!("\"{}\"", toml_escape(name))
    }
}

fn codex_client(server_name: &str, command: &str, args: &[String]) -> Rendered {
    let arg_list = args
        .iter()
        .map(|arg| format!("\"{}\"", toml_escape(arg)))
        .collect::<Vec<_>>()
        .join(", ");
    let rendered = format!(
        "[mcp_servers.{}]\ncommand = \"{}\"\nargs = [{}]",
        toml_key(server_name),
        toml_escape(command),
        arg_list
    );
    Rendered {
        format: "toml",
        target_hint: "~/.codex/config.toml",
        config: json!({"mcp_servers": {server_name: {"command": command, "args": args}}}),
        rendered,
    }
}

fn render(parsed: &InitArgs, command: &str, args: &[String]) -> Rendered {
    let name = parsed.server_name.as_str();
    match parsed.client.as_str() {
        "claude-code" => json_client(
            name,
            "mcpServers",
            true,
            ".mcp.json (project) or ~/.claude.json (user)",
            command,
            args,
        ),
        "cursor" => json_client(name, "mcpServers", false, ".cursor/mcp.json", command, args),
        "devin" => json_client(
            name,
            "mcpServers",
            false,
            ".devin/config.json or ~/.config/devin/config.json",
            command,
            args,
        ),
        "hermes" => json_client(
            name,
            "mcp_servers",
            false,
            "Hermes MCP configuration",
            command,
            args,
        ),
        "codex" => codex_client(name, command, args),
        _ => json_client(
            name,
            "mcpServers",
            false,
            "client MCP configuration file",
            command,
            args,
        ),
    }
}

fn write_body(path: &Path, body: &str, force: bool) -> Result<(), String> {
    use std::io::Write;
    if force {
        return fs::write(path, body)
            .map_err(|error| format!("cannot write {}: {error}", path.display()));
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => file
            .write_all(body.as_bytes())
            .map_err(|error| format!("cannot write {}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(format!(
            "{} already exists; pass --force to overwrite",
            path.display()
        )),
        Err(error) => Err(format!("cannot write {}: {error}", path.display())),
    }
}

fn write_rendered(path: &Path, rendered: &str, force: bool) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    write_body(path, &format!("{rendered}\n"), force)
}

pub fn run(args: impl Iterator<Item = OsString>, output: Output) -> ExitCode {
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    output.verbose(format_args!(
        "Rendering configuration for {}",
        parsed.client
    ));
    let progress = crate::progress::ProgressIndicator::start(
        "warlock-mcp: preparing client config…",
        output.is_normal() && crate::progress::should_enable(parsed.json),
    );
    let mut args = vec![
        "--repo".to_owned(),
        displayable(&parsed.repo),
        "--data-dir".to_owned(),
        displayable(&parsed.data_dir),
    ];
    if let Some(bundle) = &parsed.bundle {
        args.push("--bundle".to_owned());
        args.push(displayable(bundle));
    }
    let rendered = render(&parsed, &displayable(&parsed.command), &args);
    output.detail(format_args!(
        "Format={}, bundle included={}, file write requested={}",
        rendered.format,
        parsed.bundle.is_some(),
        parsed.write.is_some()
    ));
    let mut written_to: Option<String> = None;
    if let Some(target) = &parsed.write {
        match write_rendered(target, &rendered.rendered, parsed.force) {
            Ok(()) => written_to = Some(target.display().to_string()),
            Err(error) => {
                progress.finish();
                eprintln!("warlock-mcp init: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
    progress.finish();
    if parsed.json {
        let report = json!({
            "schema": "warlock.mcp-init.v1",
            "client": parsed.client,
            "format": rendered.format,
            "target_hint": rendered.target_hint,
            "written_to": written_to,
            "config": rendered.config,
            "rendered": rendered.rendered,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!("{}", rendered.rendered);
        if !output.is_quiet() {
            match &written_to {
                Some(path) => eprintln!("# Wrote {path}"),
                None => eprintln!("# Target: {}", rendered.target_hint),
            }
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{exe_name, infer_bundle, sanitize_repo_name, toml_escape, toml_key};
    use std::path::Path;

    #[test]
    fn sanitize_repo_name_keeps_portable_characters() {
        let nested = Path::new("code").join("My Repo!");
        assert_eq!(sanitize_repo_name(&nested), "My-Repo-");
        assert_eq!(sanitize_repo_name(Path::new("/")), "workspace");
    }

    #[test]
    fn infer_bundle_requires_arcana_and_adapters() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("bundle");
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join(exe_name("arcana")), b"").unwrap();
        assert!(infer_bundle(&bin).is_none(), "missing adapters dir");
        std::fs::create_dir_all(root.join("adapters")).unwrap();
        assert_eq!(infer_bundle(&bin).as_deref(), Some(root.as_path()));
    }

    #[test]
    fn toml_escapes_backslashes_and_quotes() {
        assert_eq!(toml_escape("C:\\tools\\a\"b"), "C:\\\\tools\\\\a\\\"b");
        assert_eq!(toml_escape("line\nret\ttab"), "line\\nret\\ttab");
        assert_eq!(toml_escape("a\u{0008}b\u{000C}"), "a\\bb\\f");
        assert_eq!(toml_escape("x\u{0001}\u{007F}"), "x\\u0001\\u007F");
        assert_eq!(toml_key("warlock"), "warlock");
        assert_eq!(toml_key("my server"), "\"my server\"");
    }
}
