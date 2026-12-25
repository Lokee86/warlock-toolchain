//! `warlock-mcp init` — render client-ready MCP server configuration.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};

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
    text.strip_prefix(r"\\?\")
        .map(str::to_owned)
        .unwrap_or(text)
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

fn state_base() -> PathBuf {
    for (variable, suffix) in [
        ("LOCALAPPDATA", "warlock"),
        ("XDG_STATE_HOME", "warlock"),
        ("HOME", ".local/state/warlock"),
    ] {
        if let Some(root) = std::env::var_os(variable) {
            return PathBuf::from(root).join(suffix);
        }
    }
    std::env::temp_dir().join("warlock")
}

fn default_data_dir(repo: &Path) -> PathBuf {
    state_base().join(format!("warlock-{}", sanitize_repo_name(repo)))
}

fn exe_name(tool: &str) -> String {
    if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_owned()
    }
}

/// When `warlock-mcp` runs from `<root>/bin/` alongside the other tools, the
/// parent `<root>` is the bundle directory.
fn default_bundle() -> Option<PathBuf> {
    let bin = std::env::current_exe().ok()?.parent()?.to_path_buf();
    if bin.file_name().and_then(|name| name.to_str()) == Some("bin")
        && bin.join(exe_name("arcana")).is_file()
    {
        return bin.parent().map(Path::to_path_buf);
    }
    None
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
        .map(PathBuf::from)
        .unwrap_or_else(|| default_data_dir(&repo));
    Ok(InitArgs {
        repo,
        client,
        data_dir,
        bundle: values
            .get("--bundle")
            .map(PathBuf::from)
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

fn toml_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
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

fn write_rendered(path: &Path, rendered: &str, force: bool) -> Result<(), String> {
    if path.exists() && !force {
        return Err(format!(
            "{} already exists; pass --force to overwrite",
            path.display()
        ));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    fs::write(path, format!("{rendered}\n"))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))
}

pub fn run(args: impl Iterator<Item = OsString>, _version: &str) -> ExitCode {
    let args: Vec<OsString> = args.collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let parsed = match parse(args.into_iter()) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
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
    let mut written_to: Option<String> = None;
    if let Some(target) = &parsed.write {
        match write_rendered(target, &rendered.rendered, parsed.force) {
            Ok(()) => written_to = Some(target.display().to_string()),
            Err(error) => {
                eprintln!("warlock-mcp init: {error}");
                return ExitCode::FAILURE;
            }
        }
    }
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
        match &written_to {
            Some(path) => eprintln!("# Wrote {path}"),
            None => eprintln!("# Target: {}", rendered.target_hint),
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{sanitize_repo_name, toml_escape, toml_key};
    use std::path::Path;

    #[test]
    fn sanitize_repo_name_keeps_portable_characters() {
        assert_eq!(
            sanitize_repo_name(Path::new("C:\\code\\My Repo!")),
            "My-Repo-"
        );
        assert_eq!(sanitize_repo_name(Path::new("/")), "workspace");
    }

    #[test]
    fn toml_escapes_backslashes_and_quotes() {
        assert_eq!(toml_escape("C:\\tools\\a\"b"), "C:\\\\tools\\\\a\\\"b");
        assert_eq!(toml_escape("line\nret\ttab"), "line\\nret\\ttab");
        assert_eq!(toml_key("warlock"), "warlock");
        assert_eq!(toml_key("my server"), "\"my server\"");
    }
}
