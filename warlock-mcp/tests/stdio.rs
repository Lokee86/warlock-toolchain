use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};
use warlock_operations::{TOOLSET_VERSION, catalog};

mod parity;

#[cfg(all(target_os = "macos", feature = "cerberus"))]
fn install_test_launcher(bundle: &Path) {
    let launcher = Path::new(env!("CARGO_BIN_EXE_warlock-mcp")).with_file_name("cerberus");
    fs::create_dir_all(bundle.join("bin")).unwrap();
    fs::copy(launcher, bundle.join("bin/cerberus"))
        .expect("macOS tests require `cargo build -p cerberus --bin cerberus` first");
}

struct Wire {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    id: u32,
}

impl Wire {
    fn start(checkout: &Path, data: &Path, bundle: &Path, forms: bool) -> Self {
        Self::configured(checkout, data, bundle, forms, &[])
    }

    fn configured(checkout: &Path, data: &Path, bundle: &Path, forms: bool, args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_warlock-mcp"))
            .args(args)
            .env("ARCANA_STATE_DIR", data.join("unrelated-cli-store"))
            .arg("--repo")
            .arg(checkout)
            .arg("--data-dir")
            .arg(data)
            .arg("--bundle")
            .arg(bundle)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let frame = line.expect("MCP stream read");
                let value = serde_json::from_str(&frame).expect("stdout contains only MCP JSON");
                if sender.send(value).is_err() {
                    break;
                }
            }
        });
        let mut wire = Self {
            child,
            input,
            messages,
            id: 0,
        };
        let capabilities = if forms {
            json!({"elicitation":{"form":{}}})
        } else {
            json!({})
        };
        let hello = wire.request(
            "initialize",
            json!({
                "protocolVersion":"2025-11-25", "capabilities":capabilities,
                "clientInfo":{"name":"warlock-wire-test","version":"1"},
            }),
        );
        assert_eq!(hello["protocolVersion"], "2025-11-25");
        assert_eq!(hello["serverInfo"]["version"], TOOLSET_VERSION);
        assert!(hello["capabilities"]["tools"].is_object());
        wire.notify("notifications/initialized", json!({}));
        wire
    }

    fn send(&mut self, frame: Value) {
        writeln!(self.input, "{frame}").unwrap();
        self.input.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc":"2.0", "method":method, "params":params}));
    }

    fn begin(&mut self, method: &str, params: Value) -> u32 {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0", "id":self.id, "method":method, "params":params}));
        self.id
    }

    fn receive(&self) -> Value {
        self.messages
            .recv_timeout(Duration::from_secs(20))
            .expect("MCP response")
    }

    fn result(&self, id: u32) -> Value {
        for _ in 0..8 {
            let frame = self.receive();
            assert_eq!(frame["jsonrpc"], "2.0");
            if frame["id"] == id && frame.get("method").is_none() {
                assert!(frame["error"].is_null(), "{frame}");
                return frame["result"].clone();
            }
        }
        panic!("Missing MCP response to {id}")
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.begin(method, params);
        self.result(id)
    }

    fn begin_tool(&mut self, name: &str, arguments: Value) -> u32 {
        self.begin("tools/call", json!({"name":name, "arguments":arguments}))
    }

    fn confirmation(&self) -> Value {
        let prompt = self.receive();
        assert_eq!(prompt["method"], "elicitation/create", "{prompt}");
        assert_eq!(prompt["params"]["mode"], "form");
        assert_eq!(prompt["params"]["requestedSchema"]["properties"], json!({}));
        prompt
    }

    fn answer(&mut self, prompt: &Value, accept: bool) {
        let result = if accept {
            json!({"action":"accept", "content":{}})
        } else {
            json!({"action":"decline"})
        };
        self.send(json!({"jsonrpc":"2.0", "id":prompt["id"], "result":result}));
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn operation(result: Value, error: Option<&str>) -> Value {
    assert_eq!(result["isError"], error.is_some(), "{result}");
    let machine = &result["structuredContent"];
    let text = result["content"][0]["text"]
        .as_str()
        .expect("text fallback");
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), *machine);
    if let Some(error) = error {
        assert_eq!(machine["error"]["code"], error, "{machine}");
    }
    machine.clone()
}

#[cfg(feature = "cerberus")]
#[test]
fn cerberus_needs_host_support_and_approval_and_retains_failed_edits() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    let data = temp.path().join("data");
    let bundle = temp.path().join("bundle");
    fs::create_dir(&repo).unwrap();
    fs::create_dir_all(bundle.join("adapters")).unwrap();
    #[cfg(target_os = "macos")]
    install_test_launcher(&bundle);
    let name = "warlock_cerberus_apply";
    let args = json!({
        "edits":[{"path":"src/test.rs","create":"// failing regression\n"}],
        "checks":[{"argv":[env!("CARGO_BIN_EXE_warlock-mcp"),"--unknown-test-flag"]},
                  {"argv":["unreachable"]}]
    });
    let mut disabled = Wire::start(&repo, &data, &bundle, true);
    let id = disabled.begin_tool(name, args.clone());
    operation(disabled.result(id), Some("sandbox_required"));
    drop(disabled);
    let mut wire = Wire::configured(&repo, &data, &bundle, true, &["--cerberus-inherit-sandbox"]);
    let id = wire.begin_tool(name, args.clone());
    let prompt = wire.confirmation();
    let message = prompt["params"]["message"].as_str().unwrap();
    assert!(message.contains("src/test.rs") && message.contains("--unknown-test-flag"));
    wire.answer(&prompt, false);
    let denied = operation(wire.result(id), Some("approval_required"));
    assert_eq!(denied["write"], "none");
    assert!(!repo.join("src").exists());
    let id = wire.begin_tool(name, args);
    let prompt = wire.confirmation();
    wire.answer(&prompt, true);
    let failed = operation(wire.result(id), None);
    assert_eq!(failed["verification"], "failed");
    assert_eq!(failed["write"], "applied");
    assert_eq!(failed["exit_code"], 2);
    assert_eq!(failed["checks_run"], 1);
    assert_eq!(failed["checks_total"], 2);
    assert_eq!(
        fs::read(repo.join("src/test.rs")).unwrap(),
        b"// failing regression\n"
    );
    assert!(!repo.join(".warlock").exists());
}

// The test executable doubles as the check, with no shell or external runtime.
#[cfg(feature = "cerberus")]
#[test]
#[ignore = "invoked by the Cerberus cancellation test"]
fn cerberus_blocking_check() {
    let lock = fs::File::create("check.lock").unwrap();
    lock.lock().unwrap();
    fs::write("check.started", "ready").unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

#[cfg(feature = "cerberus")]
#[test]
#[ignore = "invoked by the Cerberus cancellation test"]
fn cerberus_followup_check() {
    fs::write("followup.started", "unexpected").unwrap();
}

#[cfg(feature = "cerberus")]
fn wait_until(description: &str, mut condition: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while !condition() {
        assert!(
            std::time::Instant::now() < deadline,
            "Timed out waiting for {description}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(feature = "cerberus")]
#[test]
fn cerberus_cancelled_approval_leaves_checkout_unchanged() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    let data = temp.path().join("data");
    let bundle = temp.path().join("bundle");
    fs::create_dir(&repo).unwrap();
    fs::create_dir_all(bundle.join("adapters")).unwrap();
    #[cfg(target_os = "macos")]
    install_test_launcher(&bundle);
    let mut wire = Wire::configured(&repo, &data, &bundle, true, &["--cerberus-inherit-sandbox"]);
    let request =
        |text| json!({"edits":[{"path":"notes/note.txt","create":text}],"verify_write":true});
    let id = wire.begin_tool("warlock_cerberus_apply", request("dismissed"));
    let prompt = wire.confirmation();
    wire.send(json!({"jsonrpc":"2.0","id":prompt["id"],"result":{"action":"cancel"}}));
    let cancelled = operation(wire.result(id), Some("cancelled"));
    assert_eq!(cancelled["write"], "none");
    assert_eq!(cancelled["files"], 0);
    assert_eq!(cancelled["verification"], "not_run");
    assert_eq!(cancelled["checks_run"], 0);
    assert!(!repo.join("notes").exists());

    // rmcp suppresses the reply to notifications/cancelled. Check the
    // filesystem and continued service after a late approval instead.
    let id = wire.begin_tool("warlock_cerberus_apply", request("cancelled"));
    let prompt = wire.confirmation();
    wire.notify(
        "notifications/cancelled",
        json!({"requestId":id,"reason":"test cancellation"}),
    );
    wire.answer(&prompt, true);
    wire.request("ping", json!({}));
    assert!(!repo.join("notes").exists());

    // A subsequent approved create also detects a late write from the cancelled call.
    let id = wire.begin_tool("warlock_cerberus_apply", request("approved"));
    let prompt = wire.confirmation();
    wire.answer(&prompt, true);
    let result = operation(wire.result(id), None);
    assert_eq!(result["verification"], "written");
    assert_eq!(
        fs::read_to_string(repo.join("notes/note.txt")).unwrap(),
        "approved"
    );
}

#[cfg(feature = "cerberus")]
#[test]
fn cerberus_cancelled_check_stops_child_and_keeps_edits() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repo");
    let data = temp.path().join("data");
    let bundle = temp.path().join("bundle");
    fs::create_dir(&repo).unwrap();
    fs::create_dir_all(bundle.join("adapters")).unwrap();
    #[cfg(target_os = "macos")]
    install_test_launcher(&bundle);
    let mut wire = Wire::configured(&repo, &data, &bundle, true, &["--cerberus-inherit-sandbox"]);
    let executable = std::env::current_exe().unwrap();
    let check = |name| json!({"argv":[executable, "--exact", name, "--ignored", "--nocapture"]});
    let id = wire.begin_tool(
        "warlock_cerberus_apply",
        json!({
            "edits":[{"path":"note.txt","create":"applied"}],
            "checks":[check("cerberus_blocking_check"), check("cerberus_followup_check")]
        }),
    );
    let prompt = wire.confirmation();
    wire.answer(&prompt, true);
    wait_until("check startup", || repo.join("check.started").exists());
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(repo.join("check.lock"))
        .unwrap();
    assert!(matches!(lock.try_lock(), Err(fs::TryLockError::WouldBlock)));
    assert_eq!(
        fs::read_to_string(repo.join("note.txt")).unwrap(),
        "applied"
    );
    wire.notify(
        "notifications/cancelled",
        json!({"requestId":id,"reason":"test cancellation"}),
    );
    wait_until("check termination", || match lock.try_lock() {
        Ok(()) => true,
        Err(fs::TryLockError::WouldBlock) => false,
        Err(error) => panic!("checking child lock: {error}"),
    });
    wire.request("ping", json!({}));
    assert_eq!(
        fs::read_to_string(repo.join("note.txt")).unwrap(),
        "applied"
    );
    assert!(!repo.join("followup.started").exists());
}

#[test]
fn detailed_output_keeps_stdout_protocol_only() {
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp.path().join("checkout");
    fs::create_dir(&checkout).unwrap();
    let mut wire = Wire::configured(
        &checkout,
        &temp.path().join("data"),
        &temp.path().join("bundle"),
        false,
        &["-vv"],
    );
    let page = wire.request("tools/list", json!({}));
    assert_eq!(page["tools"].as_array().unwrap().len(), catalog().len());
}

#[test]
fn catalog_and_approvals_use_the_native_operation_contract() {
    let temp = tempfile::tempdir().unwrap();
    let checkout = temp.path().join("checkout");
    let data = temp.path().join("data");
    let bundle = temp.path().join("bundle");
    fs::create_dir(&checkout).unwrap();
    fs::create_dir_all(bundle.join("adapters")).unwrap();
    fs::write(
        checkout.join("worker.py"),
        "def respond():\n    return 200\n",
    )
    .unwrap();

    let initialize = json!({"languages":["python"]});
    {
        let mut wire = Wire::start(&checkout, &data, &bundle, false);
        let page = wire.request("tools/list", json!({}));
        let tools = page["tools"].as_array().unwrap();
        assert_eq!(tools.len(), catalog().len());
        for definition in catalog() {
            let exposed = tools
                .iter()
                .find(|tool| tool["name"] == definition.name)
                .unwrap();
            assert_eq!(exposed["description"], definition.description);
            assert_eq!(exposed["inputSchema"], definition.input_schema);
            let denied = wire.begin_tool(&definition.name, json!({"unknown_property":0}));
            operation(wire.result(denied), Some("invalid_arguments"));
        }
        let id = wire.begin_tool("warlock_arcana_init", initialize.clone());
        operation(wire.result(id), Some("approval_required"));
        assert!(!checkout.join(".lexicon").exists());
        assert!(!checkout.join(".warlock/arcana/v2").exists());
        assert!(!data.exists());
    }

    let mut wire = Wire::start(&checkout, &data, &bundle, true);
    let id = wire.begin_tool("warlock_arcana_init", initialize.clone());
    let prompt = wire.confirmation();
    assert!(
        prompt["params"]["message"]
            .as_str()
            .unwrap()
            .contains("warlock_arcana_init")
    );
    wire.answer(&prompt, false);
    operation(wire.result(id), Some("approval_required"));
    assert!(!checkout.join(".lexicon").exists());
    assert!(!checkout.join(".warlock/arcana/v2").exists());

    let id = wire.begin_tool("warlock_arcana_init", initialize.clone());
    let prompt = wire.confirmation();
    wire.notify(
        "notifications/cancelled",
        json!({"requestId":id, "reason":"test cancellation"}),
    );
    wire.answer(&prompt, true);
    wire.request("ping", json!({}));
    assert!(!checkout.join(".lexicon").exists());
    assert!(!checkout.join(".warlock/arcana/v2").exists());

    let id = wire.begin_tool("warlock_arcana_init", initialize);
    let prompt = wire.confirmation();
    wire.answer(&prompt, true);
    let setup = operation(wire.result(id), None);
    assert!(setup["analysis"]["generation"].is_string(), "{setup}");
    let id = wire.begin_tool("warlock_arcana_find", json!({"query":"respond"}));
    let found = operation(wire.result(id), None);
    assert_eq!(found["result"][0]["path"], "worker.py");
    let export = wire.begin_tool("warlock_arcana_export", json!({"languages":["python"]}));
    let prompt = wire.confirmation();
    wire.answer(&prompt, true);
    let export = operation(wire.result(export), None);
    assert!(
        Path::new(export["artifact"]["path"].as_str().unwrap())
            .starts_with(data.canonicalize().unwrap())
    );

    let source = checkout.join("worker.py");
    let stamp = std::time::SystemTime::now() - Duration::from_secs(30);
    fs::OpenOptions::new()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let id = wire.begin_tool("warlock_arcana_watch_start", json!({}));
    let prompt = wire.confirmation();
    wire.answer(&prompt, true);
    let started = operation(wire.result(id), None);
    assert_eq!(started["running"], true);
    let original = fs::read_to_string(&source).unwrap();
    let changed = original.replace("respond", "replyxx");
    assert_eq!(original.len(), changed.len());
    assert_ne!(original, changed);
    fs::write(&source, changed).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let id = wire.begin_tool("warlock_arcana_watch_status", json!({}));
        let status = operation(wire.result(id), None);
        assert_eq!(status["running"], true, "{status}");
        if status["snapshot_id"] != started["snapshot_id"] {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "watch did not publish immediate edit: {status}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let id = wire.begin_tool("warlock_arcana_find", json!({"query":"replyxx"}));
    let found = operation(wire.result(id), None);
    assert!(
        found["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["name"] == "replyxx"),
        "{found}"
    );
    let id = wire.begin_tool("warlock_arcana_watch_stop", json!({}));
    let prompt = wire.confirmation();
    wire.answer(&prompt, true);
    assert_eq!(operation(wire.result(id), None)["running"], false);
}

#[test]
fn truncated_results_fit_and_keep_the_error_code() {
    let result = warlock_operations::bounded_result(
        json!({
            "error":{"code":"command_failed","message":"\\\u{001f}".repeat(400_000)},
            "snapshot":"sha256:fixture",
        }),
        48_000,
    );
    assert!(result.to_string().len() <= 48_000);
    assert_eq!(result["error"]["code"], "command_failed");
    assert_eq!(result["snapshot"], "sha256:fixture");
}
