use crate::capture::Capture;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ::arcana::managed::consumer::{
    CONSUMER_VERSION, ConsumerDefinition, RegisteredDelivery, add_consumer_definition,
    list_consumer_paths, remove_consumer_definition, run_registered_definition_pinned_with_cancel,
};
use ::arcana::managed::{
    AdapterHost, Arcana, ScanOutcome, ScanReport, Store, WatchNotice, WatchOptions, WatchSource,
    WatchStop,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::arcana::path_arg;
use crate::catalog::{Arguments, Fields};
use crate::workspace::{Workspace, confined, digest, relative, small_file};
use crate::{Error, Result};
use ::arcana::publication::Pin;

pub(crate) fn lookup(workspace: &Workspace, name: &str, options: &Fields) -> Result<Value> {
    let command = name.trim_start_matches("warlock_arcana_");
    let selector = options
        .word("query")
        .or_else(|| options.word("selector"))
        .unwrap();
    if let Some(path) = options.word("path") {
        confined(&workspace.root, relative(path)?)?;
    }
    let mut args = Vec::new();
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
    let mut output = Capture::default();
    let requested = options.word("snapshot");
    let (generation, snapshot_id) = if matches!(command, "find" | "show") {
        let symbols = workspace.symbols(requested)?;
        ::arcana::commands::lookup_symbols(&symbols, command, selector, &args, &mut output)
            .map_err(failure)?;
        (
            symbols.generation().to_owned(),
            symbols.snapshot_id().to_owned(),
        )
    } else {
        let pin = workspace.pin(requested)?;
        ::arcana::commands::lookup_pinned(&pin, command, selector, &args, &mut output)
            .map_err(failure)?;
        (pin.generation.clone(), pin.snapshot_id.clone())
    };
    Ok(
        json!({"generation": generation, "snapshot_id": snapshot_id, "result": serde_json::from_str::<Value>(&output.text())?}),
    )
}

pub(crate) fn run(
    workspace: &Workspace,
    name: &str,
    options: &Fields,
    approved: Option<&Value>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    match name {
        "warlock_arcana_init"
        | "warlock_arcana_scan"
        | "warlock_arcana_rebuild"
        | "warlock_arcana_set_languages" => refresh(workspace, name, options, approved, cancelled),
        "warlock_arcana_export" => export(workspace, options),
        "warlock_arcana_gc_preview" | "warlock_arcana_gc_apply" => {
            gc(workspace, name.ends_with("_apply"), options)
        }
        "warlock_arcana_languages" | "warlock_arcana_doctor" => {
            let mut args = if name.ends_with("languages") {
                vec!["languages".into(), "list".into()]
            } else {
                vec!["doctor".into()]
            };
            args.extend([
                "--repo".into(),
                path_arg(&workspace.root)?,
                "--state".into(),
                path_arg(&workspace.arcana_base())?,
            ]);
            let (output, warnings, code) = cli(args);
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
    approved: Option<&Value>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    let languages = languages(args)?;
    let revoked = || cancelled() || workspace.check_grant().is_err();
    let outcome = if name == "warlock_arcana_init" {
        Arcana::initialize_at_with_cancel(
            &workspace.root,
            &workspace.arcana_root(),
            AdapterHost::new(workspace.adapters()?),
            args.contains_key("languages")
                .then_some(languages.as_slice()),
            args.enabled("fail_on_warnings"),
            &revoked,
        )
        .map(|initial| match initial {
            Some((_, report)) => ScanOutcome::Completed(report),
            None => ScanOutcome::Cancelled { recovered: None },
        })
    } else {
        let mut handle = open(workspace)?;
        if name == "warlock_arcana_set_languages" {
            ::arcana::managed::config::update_enabled_languages_at(
                &workspace.root,
                &workspace.arcana_root(),
                &languages,
            )
            .map_err(failure)?;
            handle = open(workspace)?;
        }
        let rebuild = (name == "warlock_arcana_rebuild").then_some(languages.as_slice());
        handle
            .with_warning_policy(args.enabled("fail_on_warnings"))
            .scan_with_delivery(None, rebuild, &revoked, &mut |pin| {
                run_registered(workspace, pin, approved, &revoked)
            })
    };
    match outcome {
        Ok(ScanOutcome::Completed(report)) => Ok(analysis(&report)),
        Ok(ScanOutcome::Cancelled { recovered }) => Err(cancelled_scan(name, recovered)),
        Err(error) => {
            let Some(report) = error.publication() else {
                return Err(failure(error));
            };
            let mut result = analysis(report);
            result["error"] = failure(error).value()["error"].clone();
            Ok(result)
        }
    }
}

fn analysis(report: &ScanReport) -> Value {
    json!({"schema":"warlock.analysis.v1","analysis": ::arcana::commands::publication(report)})
}

fn cancelled_scan(name: &str, recovered: Option<String>) -> Error {
    let mut message = match recovered {
        Some(id) => {
            format!("Scan cancelled after recovering Arcana generation {id}. Check warlock_status.")
        }
        None => "Scan cancelled before publication.".to_owned(),
    };
    if name == "warlock_arcana_set_languages" {
        message.push_str(
            " Language selection saved. Run warlock_arcana_scan to apply it to the index.",
        );
    }
    Error::new("cancelled", message)
}

fn open(workspace: &Workspace) -> Result<Arcana> {
    let adapters = workspace.adapters()?;
    let state = workspace.arcana_root();
    let config = ::arcana::managed::config::load_at(&state).map_err(|_| {
        Error::new(
            "needs_index",
            "Initialize Arcana for this checkout using the configured Warlock bundle.",
        )
    })?;
    if Path::new(&config.adapter_root).canonicalize().ok().as_ref() != Some(&adapters) {
        return Err(Error::new(
            "incompatible_adapters",
            "Reinitialize Arcana using the profile's Warlock bundle.",
        ));
    }
    Arcana::open_at(&workspace.root, &state, Some(AdapterHost::new(adapters)))
        .map(Arcana::without_registered_consumers)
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
    ::arcana::managed::normalize_enabled_languages(&selection)
        .map_err(|error| Error::new("invalid_arguments", error))
}

fn export(workspace: &Workspace, args: &Fields) -> Result<Value> {
    let pin = workspace.pin(args.word("snapshot"))?;
    let artifact = workspace.artifact_dir("facts-")?;
    let languages = languages(args)?;
    store(workspace)
        .export(&pin.snapshot_id, artifact.path(), &languages)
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
        json!({"generation": pin.generation, "snapshot_id": pin.snapshot_id, "artifact": workspace.artifact(&artifact.keep()), "files": files}),
    )
}

fn gc(workspace: &Workspace, apply: bool, args: &Fields) -> Result<Value> {
    let retain = args.number("retain", 20) as usize;
    let store = store(workspace);
    let plan = store.plan_gc(retain).map_err(failure)?;
    let target = workspace.arcana_root();
    let review = digest(format!("{:?}:{target:?}:{retain}:{plan:?}", workspace.root).as_bytes());
    let summary = format!(
        "{} generations, {} snapshots, {} objects, {} topology objects, {} bootstrap snapshots, {} interstack proofs",
        plan.delete_generations.len(),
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
            "delete_generation_count":plan.delete_generations.len(),
            "delete_interstack_proofs": &plan.delete_interstack_proofs[offset..end],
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
        "deleted_generations": deleted.deleted_generations,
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

fn expected(name: &str, presets: &BTreeMap<String, Preset>) -> Result<ConsumerDefinition> {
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
    state: &Path,
    name: &str,
    presets: &BTreeMap<String, Preset>,
) -> Result<ConsumerDefinition> {
    let definition = expected(name, presets)?;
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

fn consumer_details(name: &str, definition: &ConsumerDefinition) -> Value {
    json!({"name":name, "executable":definition.command,
        "args":definition.args, "timeout_nanos":definition.timeout_nanos})
}

// Bind execution to the exact definition shown during approval. Presets and
// registered definitions can both change independently of the workspace lock.
fn check_consumer(
    name: &str,
    definition: &ConsumerDefinition,
    approved: Option<&Value>,
) -> Result<()> {
    let exact = consumer_details(name, definition);
    if approved.is_some_and(|value| {
        value == &exact || value.as_array().is_some_and(|list| list.contains(&exact))
    }) {
        Ok(())
    } else {
        Err(Error::new(
            "approval_required",
            "The consumer has changed since approval.",
        ))
    }
}

pub(crate) fn review(workspace: &Workspace, name: &str, args: &Fields) -> Result<Option<Value>> {
    let state = workspace.arcana_root();
    match name {
        "warlock_arcana_consumer_add" | "warlock_arcana_consumer_run" => {
            let consumer = args.word("name").unwrap();
            let presets = presets(workspace)?;
            let definition = if name.ends_with("_run") {
                installed(&state, consumer, &presets)?
            } else {
                expected(consumer, &presets)?
            };
            Ok(Some(consumer_details(consumer, &definition)))
        }
        "warlock_arcana_scan"
        | "warlock_arcana_rebuild"
        | "warlock_arcana_set_languages"
        | "warlock_arcana_watch_start" => {
            let presets = presets(workspace)?;
            let mut consumers = Vec::new();
            for path in list_consumer_paths(&state).map_err(failure)? {
                let name = stem(&path)?;
                let definition = installed(&state, name, &presets)?;
                consumers.push(consumer_details(name, &definition));
            }
            Ok(Some(json!(consumers)))
        }
        _ => Ok(None),
    }
}

fn list_consumers(state: &Path, presets: &BTreeMap<String, Preset>) -> Result<Value> {
    let mut consumers = Vec::new();
    for path in list_consumer_paths(state).map_err(failure)? {
        let name = stem(&path)?;
        consumers.push(json!({"name": name, "approved": installed(state, name, presets).is_ok()}));
    }
    Ok(json!({"consumers": consumers, "presets": presets.keys().collect::<Vec<_>>()}))
}

pub(crate) fn consumer(
    workspace: &Workspace,
    name: &str,
    args: &Fields,
    approved: Option<&Value>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
    let state = workspace.arcana_root();
    let presets = presets(workspace)?;
    if name.ends_with("_list") {
        return list_consumers(&state, &presets);
    }
    let consumer = args.word("name").unwrap();
    let file_name = format!("{consumer}.json");
    confined(&state, &Path::new("consumers").join(&file_name))?;
    confined(&state, &Path::new("consumer-state").join(&file_name))?;
    let summary = match name {
        "warlock_arcana_consumer_add" => {
            let definition = expected(consumer, &presets)?;
            check_consumer(consumer, &definition, approved)?;
            add_consumer_definition(&state, &file_name, &definition).map_err(failure)?;
            format!("Registered consumer {consumer}.")
        }
        "warlock_arcana_consumer_remove" => {
            remove_consumer_definition(&state, &file_name).map_err(failure)?;
            format!("Removed consumer {consumer}.")
        }
        "warlock_arcana_consumer_run" => {
            let pin = workspace.pin(args.word("snapshot"))?;
            let mut output = Capture::default();
            run_approved(
                workspace,
                &pin,
                consumer,
                &presets,
                approved,
                RegisteredDelivery::Explicit(&mut output),
                &|| cancelled() || workspace.check_grant().is_err(),
            )?;
            format!(
                "{}\nConsumer {consumer} processed {}.",
                output.text().trim(),
                pin.generation
            )
        }
        _ => return Err(Error::new("unknown_tool", name)),
    };
    Ok(json!({"consumer": consumer, "summary": summary.trim()}))
}

fn run_approved(
    workspace: &Workspace,
    pin: &Pin,
    name: &str,
    presets: &BTreeMap<String, Preset>,
    approved: Option<&Value>,
    delivery: RegisteredDelivery<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let state = workspace.arcana_root();
    let definition = installed(&state, name, presets)?;
    check_consumer(name, &definition, approved)?;
    let file = format!("{name}.json");
    confined(&state, &Path::new("consumer-state").join(&file))?;
    run_registered_definition_pinned_with_cancel(
        &workspace.root,
        pin,
        &file,
        &definition,
        delivery,
        cancelled,
    )
    .map_err(failure)
}

fn run_registered(
    workspace: &Workspace,
    pin: &Pin,
    approved: Option<&Value>,
    cancelled: &dyn Fn() -> bool,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let result = (|| {
        let state = workspace.arcana_root();
        let presets = presets(workspace)?;
        for path in list_consumer_paths(&state).map_err(failure)? {
            let name = stem(&path)?;
            if cancelled() {
                return Err(Error::new(
                    "cancelled",
                    "Consumer delivery stopped after publication.",
                ));
            }
            let result = run_approved(
                workspace,
                pin,
                name,
                &presets,
                approved,
                RegisteredDelivery::Automatic,
                cancelled,
            );
            if let Err(error) = result {
                warnings.push(format!("{name}: {error}"));
            }
        }
        Ok::<_, Error>(())
    })();
    if let Err(error) = result {
        warnings.push(error.to_string());
    }
    warnings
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

#[derive(Default)]
struct WatchStatus {
    ready: bool,
    generation: String,
    snapshot_id: String,
    warning: Option<String>,
    last_error: Option<String>,
}

impl WatchStatus {
    fn failed(&mut self, message: String) {
        self.last_error = Some(message.clone());
        self.warning = Some(message);
    }
}

pub(crate) struct Watcher {
    stop: WatchStop,
    worker: Option<JoinHandle<Result<()>>>,
    status: Arc<Mutex<WatchStatus>>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

pub(crate) fn watch(
    workspace: &Arc<Workspace>,
    name: &str,
    args: &Fields,
    approved: Option<&Value>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Value> {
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
    if name == "warlock_arcana_watch_stop" {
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
    let create = name == "warlock_arcana_watch_start" && !watcher.as_ref().is_some_and(running);
    if create {
        *watcher = Some(start_watcher(workspace, args, approved)?);
    }
    if name == "warlock_arcana_watch_start" {
        let current = watcher.as_ref().expect("watcher was started");
        let status = Arc::clone(&current.status);
        let stop = current.stop.clone();
        drop(watcher);
        wait_watch_ready(
            workspace,
            &status,
            &stop,
            cancelled,
            Duration::from_secs(300),
            create,
        )?;
        watcher = lock()?;
        if !watcher
            .as_ref()
            .is_some_and(|w| Arc::ptr_eq(&w.status, &status) && running(w) && !w.stop.is_stopped())
        {
            return Err(Error::new(
                "watch_stopped",
                "Watcher stopped during startup.",
            ));
        }
    }
    let status = watcher.as_ref().map(|w| w.status.lock().unwrap());
    Ok(json!({
        "running": watcher.as_ref().is_some_and(running) && status.as_ref().is_some_and(|s| s.ready),
        "exit_code": null,
        "generation": status.as_ref().map(|s| &s.generation),
        "snapshot_id": status.as_ref().map(|s| &s.snapshot_id),
        "warning": status.as_ref().and_then(|s| s.warning.as_ref()),
        "last_error": status.as_ref().and_then(|s| s.last_error.as_ref())
    }))
}

fn start_watcher(
    workspace: &Arc<Workspace>,
    args: &Fields,
    approved: Option<&Value>,
) -> Result<Watcher> {
    let arcana = open(workspace)?;
    let approved = approved.cloned();
    let weak = Arc::downgrade(workspace);
    let stop = WatchStop::default();
    let thread_stop = stop.clone();
    let initial = workspace.pin(None)?;
    let status = Arc::new(Mutex::new(WatchStatus {
        generation: initial.generation.clone(),
        snapshot_id: initial.snapshot_id.clone(),
        ..Default::default()
    }));
    let thread_status = Arc::clone(&status);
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
                    if review(&workspace, "warlock_arcana_watch_start", &Fields::new())? == approved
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
                    thread_status.lock().unwrap().failed(error.to_string());
                    thread_stop.stop();
                    return Err(error);
                }
                let revoked = || thread_stop.is_stopped() || workspace.check_grant().is_err();
                let outcome = open(&workspace)?
                    .scan_with_delivery(paths, None, &revoked, &mut |pin| {
                        run_registered(&workspace, pin, approved.as_ref(), &revoked)
                    })
                    .map_err(failure)?;
                let ScanOutcome::Completed(report) = outcome else {
                    return Err(Error::new("cancelled", "Watcher stopped."));
                };
                let mut current = thread_status.lock().unwrap();
                current.generation.clone_from(&report.generation);
                current.snapshot_id.clone_from(&report.snapshot_id);
                current.warning = (!report.warnings.is_empty()).then(|| report.warnings.join("\n"));
                Ok::<ScanReport, Error>(report)
            };
            let result = arcana
                .watch_with_scan(
                    options,
                    &thread_stop,
                    |paths| scan(paths).map_err(|error| std::io::Error::other(error).into()),
                    |notice| match notice {
                        WatchNotice::Scan {
                            source: WatchSource::Startup,
                            ..
                        } if !thread_stop.is_stopped() => {
                            thread_status.lock().unwrap().ready = true;
                        }
                        WatchNotice::ScanError { error, .. }
                        | WatchNotice::WatcherError { error } => {
                            thread_status.lock().unwrap().failed(error);
                        }
                        _ => {}
                    },
                )
                .map_err(failure);
            if let Err(error) = &result {
                thread_status.lock().unwrap().failed(error.to_string());
            }
            result
        })?;
    Ok(Watcher {
        stop,
        worker: Some(worker),
        status,
    })
}

fn wait_watch_ready(
    workspace: &Workspace,
    status: &Arc<Mutex<WatchStatus>>,
    stop: &WatchStop,
    cancelled: &dyn Fn() -> bool,
    timeout: Duration,
    stop_on_cancel: bool,
) -> Result<()> {
    let started = Instant::now();
    loop {
        if cancelled() {
            if stop_on_cancel {
                stop.stop();
            }
            return Err(Error::new("cancelled", "Watcher startup cancelled."));
        }
        if started.elapsed() >= timeout {
            if stop_on_cancel {
                stop.stop();
            }
            return Err(Error::new(
                "watch_start_timeout",
                "Watcher startup timed out.",
            ));
        }
        let watcher = workspace
            .watcher
            .lock()
            .map_err(|_| Error::new("local_error", "Watcher failed."))?;
        let current = watcher.as_ref().filter(|w| Arc::ptr_eq(&w.status, status));
        let state = status
            .lock()
            .map_err(|_| Error::new("local_error", "Watcher failed."))?;
        if stop.is_stopped()
            || current.is_none_or(|w| w.worker.as_ref().is_none_or(|worker| worker.is_finished()))
        {
            return Err(Error::new(
                "watch_start_failed",
                state
                    .last_error
                    .as_deref()
                    .unwrap_or("Watcher stopped during startup."),
            ));
        }
        if state.ready {
            return Ok(());
        }
        if let Some(error) = &state.last_error {
            stop.stop();
            return Err(Error::new("watch_start_failed", error));
        }
        drop(state);
        drop(watcher);
        std::thread::sleep(
            Duration::from_millis(25).min(timeout.saturating_sub(started.elapsed())),
        );
    }
}

#[test]
fn startup_wait_releases_writer_and_reports_only_after_scan() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().join("repo");
    let profile = fixture.path().join("profile");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&profile).unwrap();
    let ws = Workspace::open(&repo, &profile, crate::Configuration::default()).unwrap();
    let writer = ws.lock.lock().unwrap();
    let stop = WatchStop::default();
    let status = Arc::new(Mutex::new(WatchStatus::default()));
    let worker_ws = ws.clone();
    let worker_status = Arc::clone(&status);
    let worker_stop = stop.clone();
    let worker = std::thread::spawn(move || {
        {
            let _writer = worker_ws.lock.lock().unwrap();
            worker_status.lock().unwrap().ready = true;
        }
        while !worker_stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    });
    *ws.watcher.lock().unwrap() = Some(Watcher {
        stop: stop.clone(),
        worker: Some(worker),
        status: Arc::clone(&status),
    });
    let waiting = ws.clone();
    let ready_status = Arc::clone(&status);
    let ready_stop = stop.clone();
    let (send, receive) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        send.send(wait_watch_ready(
            &waiting,
            &ready_status,
            &ready_stop,
            &|| false,
            Duration::from_secs(5),
            true,
        ))
        .unwrap();
    });
    assert!(receive.recv_timeout(Duration::from_millis(100)).is_err());
    drop(writer);
    receive
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    waiter.join().unwrap();
    assert_eq!(
        watch(
            &ws,
            "warlock_arcana_watch_stop",
            &Fields::new(),
            None,
            &|| false
        )
        .unwrap()["running"],
        false
    );
}

#[test]
fn startup_cancellation_timeout_and_failure_stop_the_worker() {
    for reason in ["cancelled", "watch_start_timeout", "watch_start_failed"] {
        let fixture = tempfile::tempdir().unwrap();
        let repo = fixture.path().join("repo");
        let profile = fixture.path().join("profile");
        std::fs::create_dir(&repo).unwrap();
        std::fs::create_dir(&profile).unwrap();
        let ws = Workspace::open(&repo, &profile, crate::Configuration::default()).unwrap();
        let stop = WatchStop::default();
        let thread_stop = stop.clone();
        let status = Arc::new(Mutex::new(WatchStatus::default()));
        if reason == "watch_start_failed" {
            status.lock().unwrap().failed("registration failed".into());
        }
        let worker = std::thread::spawn(move || {
            while !thread_stop.is_stopped() {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(())
        });
        *ws.watcher.lock().unwrap() = Some(Watcher {
            stop: stop.clone(),
            worker: Some(worker),
            status: Arc::clone(&status),
        });
        let error = wait_watch_ready(
            &ws,
            &status,
            &stop,
            &|| reason == "cancelled",
            Duration::from_millis(75),
            true,
        )
        .unwrap_err();
        assert_eq!(error.code, reason);
        assert!(stop.is_stopped());
        watch(
            &ws,
            "warlock_arcana_watch_stop",
            &Fields::new(),
            None,
            &|| false,
        )
        .unwrap();
    }
}

#[test]
fn cancelling_a_second_start_does_not_stop_the_existing_watcher() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().join("repo");
    let profile = fixture.path().join("profile");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&profile).unwrap();
    let ws = Workspace::open(&repo, &profile, crate::Configuration::default()).unwrap();
    let stop = WatchStop::default();
    let thread_stop = stop.clone();
    let status = Arc::new(Mutex::new(WatchStatus::default()));
    let worker = std::thread::spawn(move || {
        while !thread_stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    });
    *ws.watcher.lock().unwrap() = Some(Watcher {
        stop: stop.clone(),
        worker: Some(worker),
        status: Arc::clone(&status),
    });
    let error =
        wait_watch_ready(&ws, &status, &stop, &|| true, Duration::from_secs(1), false).unwrap_err();
    assert_eq!(error.code, "cancelled");
    assert!(!stop.is_stopped());
    watch(
        &ws,
        "warlock_arcana_watch_stop",
        &Fields::new(),
        None,
        &|| false,
    )
    .unwrap();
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
        status: Arc::default(),
    });
    let stopping = ws.clone();
    let first = std::thread::spawn(move || {
        watch(
            &stopping,
            "warlock_arcana_watch_stop",
            &Fields::new(),
            None,
            &|| false,
        )
    });
    draining.recv_timeout(Duration::from_secs(10)).unwrap();
    for name in [
        "warlock_arcana_watch_stop",
        "warlock_arcana_watch_start",
        "warlock_arcana_watch_status",
    ] {
        assert_eq!(
            watch(&ws, name, &Fields::new(), None, &|| false)
                .unwrap_err()
                .code,
            "watch_stopping"
        );
    }
    release.send(()).unwrap();
    assert_eq!(first.join().unwrap().unwrap()["running"], false);
    assert_eq!(
        watch(
            &ws,
            "warlock_arcana_watch_stop",
            &Fields::new(),
            None,
            &|| false
        )
        .unwrap()["running"],
        false
    );
}

fn store(workspace: &Workspace) -> Store {
    Store::new(workspace.arcana_root())
}

fn cli(args: Vec<String>) -> (String, String, i32) {
    let mut output = Capture::default();
    let mut errors = Capture::default();
    let code = ::arcana::commands::run(args, &mut output, &mut errors);
    (output.text(), errors.text(), code)
}

fn failure(error: impl std::fmt::Display) -> Error {
    Error::new("command_failed", error)
}

#[test]
fn consumer_approval_binds_arguments_for_direct_and_automatic_delivery() {
    let mut definition = ConsumerDefinition {
        version: CONSUMER_VERSION,
        command: "tool".into(),
        args: vec!["a".into()],
        timeout_nanos: 1000,
    };
    let review = consumer_details("sample", &definition);
    let list = json!([review]);
    for approved in [&review, &list] {
        check_consumer("sample", &definition, Some(approved)).unwrap();
    }
    definition.args[0] = "b".into();
    for approved in [Some(&review), Some(&list), None] {
        assert_eq!(
            check_consumer("sample", &definition, approved)
                .unwrap_err()
                .code,
            "approval_required"
        );
    }
}
