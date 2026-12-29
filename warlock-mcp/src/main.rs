use std::borrow::Cow;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ElicitRequestParams,
    ElicitationAction, ElicitationSchema, Implementation, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServerHandler, ServiceExt};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use warlock_cli_support::{Output, PrepareExit, Topic, prepare};
use warlock_operations::{
    Configuration, TOOLSET_VERSION, Workspace, approval_message, bounded_result, catalog, help,
};

mod doctor;
mod init;
mod progress;

const APPROVAL_TIMEOUT: Duration = Duration::from_secs(60);
const INLINE_BYTES: usize = 48_000;
const VERSION: &str = match option_env!("WARLOCK_MCP_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};
const VALUE_FLAGS: &[&str] = &[
    "--repo",
    "--data-dir",
    "--bundle",
    "--consumer-presets",
    "--embedding-endpoint",
    "--client",
    "--command",
    "--server-name",
    "--write",
];
const TOPICS: &[Topic] = &[
    Topic::new(
        "",
        if cfg!(feature = "cerberus") {
            "--repo <path> --data-dir <path> [options]\n\n--cerberus-inherit-sandbox requires a host-enforced sandbox."
        } else {
            "--repo <path> --data-dir <path> [options]"
        },
        "Serve one trusted checkout over MCP stdio.\n\
         Omit the subcommand to start the server. Clients can read checkout files before indexing.\n\
         Writes require confirmation. Stdout carries only MCP messages while serving.",
        "--repo <path>             Checkout root to authorize\n\
         --data-dir <path>         Separate artifact directory with an existing parent\n\
         --bundle <path>           Tool bundle for adapters and Arcana\n\
         --consumer-presets <path> Consumer definitions for this server\n\
         --embedding-endpoint <url> Endpoint for semantic vector operations\n\
         -V, --version             Print the server version",
        "warlock-mcp --repo . --data-dir ~/warlock-data",
    ),
    Topic::new(
        "doctor",
        "[--repo <path>] [--bundle <path>] [--json]",
        "Check binary versions, optional runtimes and repository state without indexing.\n\
         Five tools are required. The optional warlock executable must match if present.\n\
         Missing runtimes are advisory. Exit 1 signals missing or mismatched tools or an invalid checkout.",
        "--repo <path>    Inspect this checkout's state and suggest next steps\n\
         --bundle <path>  Probe a bundle first, then sibling executables and PATH\n\
         --json           Print the warlock.doctor.v2 report",
        "warlock-mcp doctor --repo . --json",
    ),
    Topic::new(
        "init",
        "--repo <path> [options]",
        "Render an MCP client configuration without starting the server or indexing.\n\
         Print JSON or Codex TOML. Only --write creates a file and any missing parent directories.",
        "--repo <path>         Checkout root to authorize\n\
         --client <name>       claude-code, cursor, codex, devin, hermes or generic (default)\n\
         --data-dir <path>     Artifact directory (default: per-checkout state outside the repo)\n\
         --bundle <path>       Tool bundle (inferred from this executable when possible)\n\
         --command <path>      Server executable (default: this program)\n\
         --server-name <name>  Server entry name (default: warlock)\n\
         --write <path>        Also write the configuration to a file\n\
         --force               Allow --write to overwrite an existing file\n\
         --json                Print a warlock.mcp-init.v1 report containing the configuration",
        "warlock-mcp init --repo . --client codex",
    ),
];
static WORKERS: Semaphore = Semaphore::const_new(4);

struct Server {
    workspace: Result<Arc<Workspace>, warlock_operations::Error>,
    output: Output,
}

impl Server {
    async fn run(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<Value, Value> {
        let args = Value::Object(request.arguments.unwrap_or_default());
        if request.name == "warlock_help" {
            return help(&args).map_err(|error| error.value());
        }
        let workspace = match &self.workspace {
            Ok(workspace) => Arc::clone(workspace),
            Err(error)
                if request.name == "warlock_status"
                    && args.as_object().is_some_and(|args| args.is_empty()) =>
            {
                return Ok(json!({"configured": false, "setup": error.message,
                    "toolset_version": TOOLSET_VERSION, "expected_warlock": VERSION}));
            }
            Err(error) => return Err(error.value()),
        };
        let name = request.name.into_owned();
        let tool = name.clone();
        let permit = WORKERS.acquire().await.map_err(worker_error)?;
        let prepared = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            workspace.prepare(&tool, &args)
        })
        .await
        .map_err(worker_error)?
        .map_err(|error| error.value())?;
        let approved = if let Some(review) = prepared.approval() {
            let capable = context.peer.peer_info().is_some_and(|info| {
                info.capabilities
                    .elicitation
                    .as_ref()
                    .is_some_and(|capability| capability.form.is_some() || capability.url.is_none())
            });
            if !capable {
                false
            } else {
                let prompt = ElicitRequestParams::FormElicitationParams {
                    meta: None,
                    message: approval_message(&name, review),
                    requested_schema: ElicitationSchema::new(Default::default()),
                };
                tokio::select! {
                    biased;
                    _ = context.ct.cancelled() => false,
                    answer = context.peer.create_elicitation_with_timeout(prompt, Some(APPROVAL_TIMEOUT)) => {
                        answer.is_ok_and(|answer| {
                            if answer.action == ElicitationAction::Cancel {
                                context.ct.cancel();
                            }
                            answer.action == ElicitationAction::Accept
                                && answer.content.is_none_or(|content| content == json!({}))
                        })
                    }
                }
            }
        } else {
            true
        };
        if !approved {
            return prepared
                .execute_with_cancel(false, || context.ct.is_cancelled())
                .map_err(|error| error.value());
        }
        let permit = WORKERS.acquire().await.map_err(worker_error)?;
        let cancellation = context.ct.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            prepared.execute_with_cancel(true, || cancellation.is_cancelled())
        })
        .await
        .map_err(worker_error)?
        .map_err(|error| error.value())
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(ProtocolVersion::V_2025_11_25)
            .with_server_info(Implementation::new("warlock", TOOLSET_VERSION))
            .with_instructions("Use warlock_help for the manual and warlock_status for setup.")
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[ProtocolVersion::V_2025_11_25])
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = catalog()
            .iter()
            .map(|operation| {
                Tool::new(
                    operation.name.clone(),
                    operation.description.clone(),
                    operation
                        .input_schema
                        .as_object()
                        .expect("bundled tool schema")
                        .clone(),
                )
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let started = Instant::now();
        let result = self.run(request, context).await;
        self.output.detail(format_args!(
            "MCP tool call completed in {} ms (ok={})",
            started.elapsed().as_millis(),
            result.is_ok()
        ));
        Ok(match result {
            Ok(value) => CallToolResult::structured(bounded_result(value, INLINE_BYTES)),
            Err(error) => CallToolResult::structured_error(bounded_result(error, INLINE_BYTES)),
        }
        .into())
    }
}

fn worker_error(error: impl std::fmt::Display) -> Value {
    json!({"error":{"code":"local_error","message":error.to_string()}})
}

#[derive(Default)]
struct Options {
    repo: PathBuf,
    data_dir: PathBuf,
    configuration: Configuration,
}

impl Options {
    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(flag) = args.next() {
            let flag = flag
                .into_string()
                .map_err(|_| "Invalid option name.".to_owned())?;
            if !seen.insert(flag.clone()) {
                return Err(format!("Duplicate option {flag}"));
            }
            #[cfg(feature = "cerberus")]
            if flag == "--cerberus-inherit-sandbox" {
                options.configuration.cerberus_inherit_sandbox = true;
                continue;
            }
            let value = args
                .next()
                .filter(|arg| !arg.is_empty())
                .ok_or_else(|| format!("Missing value for {flag}"))?;
            match flag.as_str() {
                "--repo" => options.repo = value.into(),
                "--data-dir" => options.data_dir = value.into(),
                "--bundle" => options.configuration.bundle = Some(value.into()),
                "--consumer-presets" => options.configuration.consumer_presets = Some(value.into()),
                "--embedding-endpoint" => {
                    options.configuration.embedding_endpoint = Some(
                        value
                            .into_string()
                            .map_err(|_| "The embedding endpoint requires UTF-8.".to_owned())?,
                    )
                }
                _ => return Err(format!("Unknown option {flag}")),
            }
        }
        Ok(options)
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let invocation = match prepare("warlock-mcp", args, TOPICS, VALUE_FLAGS, &[], |_| false) {
        Ok(invocation) => invocation,
        Err(PrepareExit::Help) => return ExitCode::SUCCESS,
        Err(PrepareExit::UnknownTopic {
            message,
            json_diagnostics: _,
        }) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let output = invocation.output;
    let mut args = invocation.args.into_iter().peekable();
    let code = match args.peek().and_then(|arg| arg.to_str()) {
        Some("--version" | "-V") => {
            println!("warlock-mcp {VERSION}");
            ExitCode::SUCCESS
        }
        Some("doctor") => doctor::run(args.skip(1), VERSION, output.clone()),
        Some("init") => init::run(args.skip(1), output.clone()),
        _ => serve(args, output.clone()).await,
    };
    output.finish(code == ExitCode::SUCCESS);
    code
}

async fn serve(args: impl Iterator<Item = OsString>, output: Output) -> ExitCode {
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("warlock-mcp: {error}\nTry 'warlock-mcp --help'.");
            return ExitCode::from(2);
        }
    };
    output.verbose("Opening the MCP workspace");
    output.detail(format_args!(
        "Bundle supplied={}, consumer presets supplied={}, embedding endpoint supplied={}",
        options.configuration.bundle.is_some(),
        options.configuration.consumer_presets.is_some(),
        options.configuration.embedding_endpoint.is_some()
    ));
    let connection = CancellationToken::new();
    let active = connection.clone();
    let workspace = Workspace::open_at(
        &options.repo,
        &options.data_dir,
        options.configuration,
        move || !active.is_cancelled(),
    );
    output.verbose(format_args!(
        "MCP stdio starting (workspace configured={})",
        workspace.is_ok()
    ));
    let result = match (Server { workspace, output })
        .serve(rmcp::transport::stdio())
        .await
    {
        Ok(running) => running
            .waiting()
            .await
            .map(|_| ())
            .map_err(|error| error.to_string()),
        Err(error) => Err(error.to_string()),
    };
    connection.cancel();
    if let Err(error) = result {
        eprintln!("warlock-mcp: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
