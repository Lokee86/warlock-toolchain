use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use ::lexicon::consumer::{
    CONSUMER_VERSION, ConsumerDefinition, add_consumer_definition, list_consumer_paths,
    remove_consumer_definition, run_definition,
};
use ::lexicon::{
    AdapterHost, GcOptions, Lexicon, ScanOutcome, ScanReport, Store, WatchNotice, WatchOptions,
    WatchStop,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::arcana::{path_arg, sync};
use crate::catalog::{Arguments, Fields};
use crate::workspace::{Workspace, confined, digest, relative, small_file};
use crate::{Error, Result};

pub(crate) fn lookup(workspace: &Workspace, name: &str, options: &Fields) -> Result<Value> {
    let snapshot = workspace.lexicon_snapshot(options.word("snapshot"))?;
    let command = name.trim_start_matches("warlock_lexicon_");
    let selector = options
        .word("query")
        .or_else(|| options.word("selector"))
        .unwrap();
    if let Some(path) = options.word("path") {
        confined(&workspace.root, relative(path)?)?;
    }
    let mut args = vec![
        command.into(),
        selector.into(),
        "--repo".into(),
        path_arg(&workspace.root)?,
        "--snapshot".into(),
        snapshot.clone(),
        "--no-refresh".into(),
        "--json".into(),
    ];
    options.flags(
        &[
            ("limit", "--limit"),
            ("kind", "--kind"),
            ("language", "--lang"),
            ("path", "--path"),
            ("include_locals", "--all"),
        ],
        &mut args,
    );
    let (output, _, _) = cli(args, false)?;
    Ok(json!({"snapshot": snapshot, "result": serde_json::from_str::<Value>(&output)?}))
}

pub(crate) fn run(
    workspace: &Workspace,
    name: &str,
    options: &Fields,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    match name {
        "warlock_lexicon_init"
        | "warlock_lexicon_scan"
        | "warlock_lexicon_rebuild"
        | "warlock_lexicon_set_languages" => refresh(workspace, name, options, cancelled),
        "warlock_lexicon_export" => export(workspace, options),
        "warlock_lexicon_gc_preview" | "warlock_lexicon_gc_apply" => {
            gc(workspace, name.ends_with("_apply"), options)
        }
        "warlock_lexicon_languages" | "warlock_lexicon_doctor" => {
            let mut args = if name.ends_with("languages") {
                vec!["languages".into(), "list".into()]
            } else {
                vec!["doctor".into()]
            };
            args.extend(["--repo".into(), path_arg(&workspace.root)?]);
            let (output, warnings, code) = cli(args, true)?;
            Ok(
                json!({"passed": code == 0, "summary": if code == 0 { output.trim() } else {warnings.trim()},
                "warnings": warnings.lines().collect::<Vec<_>>()}),
            )
        }
        _ => Err(Error::new("unknown_tool", name)),
    }
}

fn refresh(
    workspace: &Workspace,
    name: &str,
    args: &Fields,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    let before = workspace.current("lexicon")?;
    let languages = languages(args)?;
    let report = match name {
        "warlock_lexicon_init" => {
            let adapters = workspace.adapters()?;
            Lexicon::initialize_at(
                &workspace.root,
                &workspace.lexicon_root(),
                AdapterHost::new(adapters),
                args.contains_key("languages")
                    .then_some(languages.as_slice()),
            )
            .map(|(_, report)| ScanOutcome::Completed(report))
        }
        _ => {
            let mut lexicon = open(workspace)?;
            if name == "warlock_lexicon_set_languages" {
                ::lexicon::config::update_enabled_languages_at(
                    &workspace.root,
                    &workspace.lexicon_root(),
                    &languages,
                )
                .map_err(failure)?;
                lexicon = open(workspace)?;
            }
            if name == "warlock_lexicon_rebuild" {
                lexicon.rebuild(&languages).map(ScanOutcome::Completed)
            } else {
                lexicon.scan_with_cancel(cancelled)
            }
        }
    };
    let report = match report {
        Ok(ScanOutcome::Completed(report)) => report,
        Ok(ScanOutcome::Cancelled { recovered }) => return Err(cancelled_scan(name, recovered)),
        Err(error) if workspace.current("lexicon")? != before => {
            return Ok(json!({
                "state": workspace.state()?, "lexicon_published": true, "error": failure(error).value()["error"]
            }));
        }
        Err(error) => return Err(failure(error)),
    };
    finish_refresh(workspace, name, report, cancelled)
}

fn cancelled_scan(name: &str, recovered: Option<String>) -> Error {
    let mut message = match recovered {
        Some(id) => {
            format!("Scan cancelled after recovering Lexicon snapshot {id}. Check warlock_status.")
        }
        None => "Scan cancelled before publication.".to_owned(),
    };
    if name == "warlock_lexicon_set_languages" {
        message.push_str(
            " Language selection saved. Run warlock_lexicon_scan to apply it to the index.",
        );
    }
    Error::new("cancelled", message)
}

fn finish_refresh(
    workspace: &Workspace,
    name: &str,
    report: ScanReport,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    let check_cancel = || {
        if cancelled() {
            return Err(Error::new(
                "cancelled",
                format!(
                    "Cancelled after Lexicon completed snapshot {}. Check warlock_status before resuming.",
                    report.snapshot_id
                ),
            ));
        }
        Ok(())
    };
    check_cancel()?;
    let mut warnings = Vec::new();
    if name != "warlock_lexicon_init" {
        run_registered(workspace, &report.snapshot_id, &mut warnings);
    }
    let summary = format!(
        "Lexicon snapshot {}: {} changed files, languages: {}",
        report.snapshot_id,
        report.changed.len(),
        report.languages.join(", ")
    );
    let mut result = json!({"summary": summary, "state": workspace.state()?});
    check_cancel()?;
    match sync(workspace, false, &mut warnings) {
        Ok(synced) => {
            result["state"] = synced["state"].clone();
            result["sync"] = synced;
        }
        Err(error) => result["sync_error"] = error.value()["error"].clone(),
    }
    result["warnings"] = json!(warnings);
    Ok(result)
}

fn open(workspace: &Workspace) -> Result<Lexicon> {
    let adapters = workspace.adapters()?;
    let state = workspace.lexicon_root();
    let config = ::lexicon::config::load_at(&state).map_err(|_| {
        Error::new(
            "needs_index",
            "Initialize Lexicon for this checkout using the configured Warlock bundle.",
        )
    })?;
    if Path::new(&config.adapter_root).canonicalize().ok().as_ref() != Some(&adapters) {
        return Err(Error::new(
            "incompatible_adapters",
            "Reinitialize Lexicon using the profile's Warlock bundle.",
        ));
    }
    Lexicon::open_at(&workspace.root, &state, Some(AdapterHost::new(adapters)))
        .map(Lexicon::without_registered_consumers)
        .map_err(failure)
}

fn languages(args: &Fields) -> Result<Vec<String>> {
    let mut selection = args.words("languages");
    selection
        .iter_mut()
        .for_each(|lang| lang.make_ascii_lowercase());
    if selection == ["all"] {
        selection.clear();
    }
    ::lexicon::normalize_enabled_languages(&selection)
        .map_err(|error| Error::new("invalid_arguments", error))
}

fn export(workspace: &Workspace, args: &Fields) -> Result<Value> {
    let snapshot = workspace.lexicon_snapshot(args.word("snapshot"))?;
    let artifact = workspace.artifact_dir("facts-")?;
    let languages = languages(args)?;
    store(workspace)
        .export(&snapshot, artifact.path(), &languages)
        .map_err(failure)?;
    let mut files =
        std::fs::read_dir(artifact.path())?.collect::<std::result::Result<Vec<_>, _>>()?;
    files.sort_by_key(|file| file.file_name());
    let files = files
        .into_iter()
        .filter(|file| file.path().extension().is_some_and(|ext| ext == "jsonl"))
        .map(|file| workspace.artifact(&file.path()))
        .collect::<Vec<_>>();
    Ok(
        json!({"snapshot": snapshot, "artifact": workspace.artifact(&artifact.keep()), "files": files}),
    )
}

fn gc(workspace: &Workspace, apply: bool, args: &Fields) -> Result<Value> {
    let retain = args.number("retain", 20) as usize;
    let store = store(workspace);
    let plan = store
        .plan_gc(GcOptions {
            keep_snapshots: retain,
        })
        .map_err(failure)?;
    let target = workspace.lexicon_root();
    let review = digest(format!("{:?}:{target:?}:{retain}:{plan:?}", workspace.root).as_bytes());
    let summary = format!(
        "{} snapshots, {} objects, {} topology objects, {} bootstrap snapshots, {} interstack proofs",
        plan.delete_snapshots.len(),
        plan.delete_objects.len(),
        plan.delete_topology_objects.len(),
        plan.delete_bootstrap_snapshots.len(),
        plan.delete_interstack_proofs.len()
    );
    if !apply {
        // Page the display only. The token always covers the full inventory.
        let total = plan.delete_interstack_proofs.len();
        let offset = (args.number("offset", 0) as usize).min(total);
        let end = offset.saturating_add(200).min(total);
        return Ok(json!({
            "preview": review, "target": target, "summary": summary, "retain": retain,
            "delete_interstack_proofs": &plan.delete_interstack_proofs[offset..end],
            "proof_inventory_error": plan.proof_inventory_error,
            "offset": offset, "next_offset": (end < total).then_some(end), "total": total,
        }));
    }
    if args.word("preview") != Some(&review) {
        return Err(Error::new(
            "stale_preview",
            "Garbage collection state changed. Preview again before applying.",
        ));
    }
    let deleted = store.execute_gc(plan, false).map_err(failure)?;
    let mut receipt = json!({
        "target": target,
        "summary": summary,
        "deleted_snapshots": deleted.deleted_snapshots,
        "deleted_objects": deleted.deleted_objects,
        "deleted_interstack_proofs": deleted.deleted_interstack_proofs,
        "proof_cleanup_errors": deleted.proof_cleanup_errors,
        "proof_cleanup_error_count": deleted.proof_cleanup_errors.len(),
        "proof_cleanup_complete": deleted.proof_cleanup_errors.is_empty(),
    });
    let data = serde_json::to_vec(&receipt)?;
    if data.len() > 40_000 {
        let saved = (|| -> Result<Value> {
            let dir = workspace.artifact_dir("gc-")?;
            let path = dir.path().join("receipt.json");
            std::fs::write(&path, data)?;
            let _ = dir.keep();
            Ok(workspace.artifact(&path))
        })();
        // A report write failure must not discard a completed GC receipt.
        match saved {
            Ok(artifact) => receipt["artifact"] = artifact,
            Err(err) => receipt["receipt_error"] = json!(err.to_string()),
        }
    }
    Ok(receipt)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preset {
    command: PathBuf,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default = "consumer_timeout")]
    timeout_seconds: u64,
}

fn consumer_timeout() -> u64 {
    60
}

fn presets(workspace: &Workspace) -> Result<BTreeMap<String, Preset>> {
    match workspace.configuration.consumer_presets.as_ref() {
        Some(path) if path.is_absolute() => Ok(serde_json::from_slice(&small_file(path)?)?),
        Some(_) => Err(Error::new(
            "invalid_config",
            "Use an absolute path to the operator's consumer presets.",
        )),
        None => Ok(BTreeMap::new()),
    }
}

fn expected(
    workspace: &Workspace,
    name: &str,
    presets: &BTreeMap<String, Preset>,
) -> Result<ConsumerDefinition> {
    if name == "arcana" {
        return Ok(ConsumerDefinition {
            version: CONSUMER_VERSION,
            command: path_arg(&workspace.arcana_binary()?)?,
            args: vec![
                "sync".to_owned(),
                "--lexicon".into(),
                path_arg(&workspace.lexicon_root())?,
                "--state".into(),
                path_arg(&workspace.arcana_root())?,
            ],
            timeout_nanos: 0,
        });
    }
    let preset = presets.get(name).ok_or_else(|| {
        Error::new(
            "unapproved_consumer",
            format!("No operator preset for {name}."),
        )
    })?;
    if !preset.command.is_absolute()
        || !preset.command.is_file()
        || !(1..=300).contains(&preset.timeout_seconds)
        || preset.args.iter().any(|arg| arg.contains('\0'))
    {
        return Err(Error::new(
            "invalid_config",
            format!("Invalid executable, arguments, or timeout in preset {name}."),
        ));
    }
    Ok(ConsumerDefinition {
        version: CONSUMER_VERSION,
        command: path_arg(&preset.command.canonicalize()?)?,
        args: preset.args.clone(),
        timeout_nanos: Duration::from_secs(preset.timeout_seconds).as_nanos() as u64,
    })
}

fn installed(
    workspace: &Workspace,
    state: &Path,
    name: &str,
    presets: &BTreeMap<String, Preset>,
) -> Result<ConsumerDefinition> {
    let definition = expected(workspace, name, presets)?;
    let path = confined(state, &Path::new("consumers").join(format!("{name}.json")))?;
    let raw = ConsumerDefinition::parse(&small_file(&path)?).map_err(failure)?;
    if raw != definition {
        return Err(Error::new(
            "unapproved_consumer",
            format!("The registered definition for {name} differs from the operator preset."),
        ));
    }
    Ok(definition)
}

pub(crate) fn review(workspace: &Workspace, name: &str, args: &Fields) -> Result<Option<Value>> {
    let state = workspace.lexicon_root();
    match name {
        "warlock_lexicon_consumer_add" | "warlock_lexicon_consumer_run" => {
            let consumer = args.word("name").unwrap();
            let presets = presets(workspace)?;
            let definition = if name.ends_with("_run") {
                installed(workspace, &state, consumer, &presets)?
            } else {
                expected(workspace, consumer, &presets)?
            };
            Ok(Some(
                json!({"name": consumer, "executable": definition.command,
                "args": definition.args, "timeout_nanos": definition.timeout_nanos}),
            ))
        }
        "warlock_lexicon_scan"
        | "warlock_lexicon_rebuild"
        | "warlock_lexicon_set_languages"
        | "warlock_lexicon_watch_start" => {
            let presets = presets(workspace)?;
            let mut consumers = Vec::new();
            for path in list_consumer_paths(&state).map_err(failure)? {
                let name = stem(&path)?;
                let definition = installed(workspace, &state, name, &presets)?;
                consumers.push(json!({"name": name, "executable": definition.command,
                    "args": definition.args, "timeout_nanos": definition.timeout_nanos}));
            }
            Ok(Some(json!(consumers)))
        }
        _ => Ok(None),
    }
}

pub(crate) fn consumer(workspace: &Workspace, name: &str, args: &Fields) -> Result<Value> {
    let state = workspace.lexicon_root();
    let presets = presets(workspace)?;
    if name.ends_with("_list") {
        let mut consumers = Vec::new();
        for path in list_consumer_paths(&state).map_err(failure)? {
            let name = stem(&path)?;
            consumers.push(json!({"name": name, "approved": installed(workspace, &state, name, &presets).is_ok()}));
        }
        return Ok(json!({"consumers": consumers, "presets": presets.keys().collect::<Vec<_>>()}));
    }
    let consumer = args.word("name").unwrap();
    let file_name = format!("{consumer}.json");
    confined(&state, &Path::new("consumers").join(&file_name))?;
    confined(&state, &Path::new("consumer-state").join(&file_name))?;
    let summary = match name {
        "warlock_lexicon_consumer_add" if consumer == "arcana" => {
            return sync(workspace, true, &mut Vec::new());
        }
        "warlock_lexicon_consumer_add" => {
            add_consumer_definition(
                &state,
                &file_name,
                &expected(workspace, consumer, &presets)?,
            )
            .map_err(failure)?;
            format!("Registered consumer {consumer}.")
        }
        "warlock_lexicon_consumer_remove" => {
            remove_consumer_definition(&state, &file_name).map_err(failure)?;
            format!("Removed consumer {consumer}.")
        }
        "warlock_lexicon_consumer_run" => {
            let snapshot = workspace.lexicon_snapshot(args.word("snapshot"))?;
            let definition = installed(workspace, &state, consumer, &presets)?;
            let mut output = Capture::default();
            run_definition(
                &workspace.root,
                &state,
                &file_name,
                &snapshot,
                &definition,
                Some(&mut output),
            )
            .map_err(failure)?;
            format!(
                "{}\nConsumer {consumer} processed {snapshot}.",
                output.text().trim()
            )
        }
        _ => return Err(Error::new("unknown_tool", name)),
    };
    Ok(json!({"consumer": consumer, "summary": summary.trim()}))
}

fn run_registered(workspace: &Workspace, snapshot: &str, warnings: &mut Vec<String>) {
    let result = (|| {
        let state = workspace.lexicon_root();
        let presets = presets(workspace)?;
        for path in list_consumer_paths(&state).map_err(failure)? {
            let name = stem(&path)?;
            let result = installed(workspace, &state, name, &presets).and_then(|definition| {
                let file = format!("{name}.json");
                confined(&state, &Path::new("consumer-state").join(&file))?;
                run_definition(&workspace.root, &state, &file, snapshot, &definition, None)
                    .map_err(failure)
            });
            if let Err(error) = result {
                warnings.push(format!("{name}: {error}"));
            }
        }
        Ok::<_, Error>(())
    })();
    if let Err(error) = result {
        warnings.push(error.to_string());
    }
}

fn stem(path: &Path) -> Result<&str> {
    path.file_stem()
        .and_then(|name| name.to_str())
        .ok_or_else(|| {
            Error::new(
                "invalid_path",
                "A registered consumer has a non-UTF-8 name.",
            )
        })
}

pub(crate) struct Watcher {
    stop: WatchStop,
    worker: Option<JoinHandle<Result<()>>>,
    warning: Arc<Mutex<Option<String>>>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

pub(crate) fn watch(workspace: &Arc<Workspace>, name: &str, args: &Fields) -> Result<Value> {
    let lock = || {
        workspace
            .watcher
            .lock()
            .map_err(|_| Error::new("local_error", "Watcher failed."))
    };
    let mut watcher = lock()?;
    // A stop owns the join handle until the worker has drained. Keep the slot
    // occupied without holding a lock the worker might need to finish.
    if watcher.as_ref().is_some_and(|w| w.worker.is_none()) {
        return Err(Error::new(
            "watch_stopping",
            "Wait for the current watcher stop to finish.",
        ));
    }
    if name == "warlock_lexicon_watch_stop" {
        if let Some(previous) = watcher.as_mut() {
            previous.stop.stop();
            let worker = previous.worker.take().expect("checked active watcher");
            drop(watcher);
            let result = worker.join();
            *lock()? = None;
            result.map_err(|_| Error::new("local_error", "Watcher failed."))??;
        }
        return Ok(json!({"running": false, "exit_code": 0}));
    }
    let running = |watcher: &Watcher| {
        watcher
            .worker
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    };
    if name == "warlock_lexicon_watch_start" && !watcher.as_ref().is_some_and(running) {
        let lexicon = open(workspace)?;
        let approved = review(workspace, name, args)?;
        let weak = Arc::downgrade(workspace);
        let stop = WatchStop::default();
        let thread_stop = stop.clone();
        let warning = Arc::new(Mutex::new(None));
        let thread_warning = Arc::clone(&warning);
        let options = WatchOptions {
            debounce: Duration::from_millis(args.number("debounce_ms", 150)),
            reconcile: Duration::from_millis(args.number("reconcile_ms", 30_000)),
        };
        let worker = std::thread::Builder::new()
            .name("warlock-watch".into())
            .spawn(move || {
                let scan = |paths: Option<&[PathBuf]>| {
                    let workspace = weak
                        .upgrade()
                        .ok_or_else(|| Error::new("cancelled", "Warlock session ended."))?;
                    let _guard = workspace
                        .lock
                        .lock()
                        .map_err(|_| Error::new("local_error", "Warlock worker failed."))?;
                    if thread_stop.is_stopped() {
                        return Err(Error::new("cancelled", "Watcher stopped."));
                    }
                    let access = workspace.check().and_then(|()| {
                        if review(&workspace, "warlock_lexicon_watch_start", &Fields::new())?
                            == approved
                        {
                            Ok(())
                        } else {
                            Err(Error::new(
                                "approval_required",
                                "Review the current consumers and restart the watcher.",
                            ))
                        }
                    });
                    if let Err(error) = access {
                        *thread_warning.lock().unwrap() = Some(error.to_string());
                        thread_stop.stop();
                        return Err(error);
                    }
                    let lexicon = open(&workspace)?;
                    let report = match paths {
                        Some(paths) => lexicon.scan_paths(paths),
                        None => lexicon.scan(),
                    }
                    .map_err(failure)?;
                    if thread_stop.is_stopped() {
                        return Ok(report);
                    }
                    let mut warnings = Vec::new();
                    run_registered(&workspace, &report.snapshot_id, &mut warnings);
                    if let Err(error) = sync(&workspace, false, &mut warnings) {
                        warnings.push(error.to_string());
                    }
                    *thread_warning.lock().unwrap() =
                        (!warnings.is_empty()).then(|| warnings.join("\n"));
                    Ok::<ScanReport, Error>(report)
                };
                let result = lexicon
                    .watch_with_scan(
                        options,
                        &thread_stop,
                        |paths| scan(paths).map_err(|error| io::Error::other(error).into()),
                        |notice| {
                            if let WatchNotice::ScanError { error, .. }
                            | WatchNotice::WatcherError { error } = notice
                            {
                                *thread_warning.lock().unwrap() = Some(error);
                            }
                        },
                    )
                    .map_err(failure);
                if let Err(error) = &result {
                    *thread_warning.lock().unwrap() = Some(error.to_string());
                }
                result
            })?;
        *watcher = Some(Watcher {
            stop,
            worker: Some(worker),
            warning,
        });
    }
    let warning = watcher
        .as_ref()
        .and_then(|w| w.warning.lock().ok()?.clone());
    Ok(
        json!({"running": watcher.as_ref().is_some_and(running), "exit_code": null, "warning": warning}),
    )
}

#[test]
fn overlapping_stop_cannot_acknowledge_a_worker_that_is_still_draining() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().join("repo");
    let profile = fixture.path().join("profile");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&profile).unwrap();
    let ws = Workspace::open(&repo, &profile, crate::Configuration::default()).unwrap();
    let stop = WatchStop::default();
    let signal = stop.clone();
    let (ready, draining) = std::sync::mpsc::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        while !signal.is_stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        ready.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        Ok(())
    });
    *ws.watcher.lock().unwrap() = Some(Watcher {
        stop,
        worker: Some(worker),
        warning: Arc::new(Mutex::new(None)),
    });
    let stopping = ws.clone();
    let first =
        std::thread::spawn(move || watch(&stopping, "warlock_lexicon_watch_stop", &Fields::new()));
    draining.recv_timeout(Duration::from_secs(10)).unwrap();
    for name in [
        "warlock_lexicon_watch_stop",
        "warlock_lexicon_watch_start",
        "warlock_lexicon_watch_status",
    ] {
        assert_eq!(
            watch(&ws, name, &Fields::new()).unwrap_err().code,
            "watch_stopping"
        );
    }
    release.send(()).unwrap();
    assert_eq!(first.join().unwrap().unwrap()["running"], false);
    assert_eq!(
        watch(&ws, "warlock_lexicon_watch_stop", &Fields::new()).unwrap()["running"],
        false
    );
}

fn store(workspace: &Workspace) -> Store {
    Store::new(workspace.lexicon_root())
}

pub(crate) const MAX_CAPTURE: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Capture(Vec<u8>);

impl Capture {
    pub(crate) fn text(self) -> String {
        String::from_utf8_lossy(&self.0).into_owned()
    }
}

impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > MAX_CAPTURE {
            return Err(io::Error::other(
                "Warlock output exceeds the capture limit. Narrow the query.",
            ));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn cli(args: Vec<String>, allow_failure: bool) -> Result<(String, String, i32)> {
    let mut output = Capture::default();
    let mut errors = Capture::default();
    let code = lexicon_cli::run(args, &mut output, &mut errors);
    let warnings = errors.text();
    if code != 0 && !allow_failure {
        return Err(Error::new("command_failed", warnings.trim()));
    }
    Ok((output.text(), warnings, code))
}

fn failure(error: impl std::fmt::Display) -> Error {
    Error::new("command_failed", error)
}
