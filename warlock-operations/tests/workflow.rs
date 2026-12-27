use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use serde_json::{Value, json};
use warlock_operations::{Configuration, Workspace, catalog, help, skills};

fn call(ws: &Arc<Workspace>, name: &str, args: Value) -> Value {
    ws.prepare(name, &args)
        .unwrap_or_else(|error| panic!("{name} prepare: {error}"))
        .execute(true)
        .unwrap_or_else(|error| panic!("{name} execute: {error}"))
}

#[test]
fn full_catalog_validates_and_exposes_six_skill_topics() {
    let names = catalog()
        .iter()
        .map(|op| op.name.as_str())
        .collect::<BTreeSet<_>>();
    assert_eq!(names.len(), 68);
    assert!(names.contains("warlock_cerberus_apply"));
    assert!(!names.contains("warlock_pitlord_docs"));
    assert_eq!(skills().len(), 6);
    let manual = include_str!("../../docs/reference/warlock-manual.md");
    for name in &names {
        assert!(manual.contains(&format!("`{name}`")), "missing {name}");
    }
    for doc in [manual, include_str!("../MANUAL.md")] {
        for name in doc
            .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
            .filter(|name| name.starts_with("warlock_"))
        {
            assert!(names.contains(name), "unknown tool {name}");
        }
    }
    for op in catalog() {
        let spec = help(&json!({"topic":op.name})).unwrap();
        assert_eq!(spec["input_schema"], op.input_schema);
        assert_eq!(spec["input_schema"]["additionalProperties"], false);
    }
}

#[test]
fn gateway_rejects_state_cutover_until_reopened() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().join("repo");
    let profile = fixture.path().join("profile");
    fs::create_dir_all(repo.join(".lexicon")).unwrap();
    fs::create_dir_all(&profile).unwrap();
    let bundle = fixture.path().join("bundle");
    let adapters = bundle.join("adapters");
    fs::create_dir_all(&adapters).unwrap();
    lexicon::save_config(&repo, &adapters).unwrap();
    let ws = Workspace::open(
        &repo,
        &profile,
        Configuration {
            bundle: Some(bundle),
            ..Default::default()
        },
    )
    .unwrap();
    let watch = call(&ws, "warlock_lexicon_watch_start", json!({}));
    assert_eq!(watch["running"], true);
    fs::create_dir_all(repo.join(".warlock/lexicon")).unwrap();
    let error = ws.prepare("warlock_status", &json!({})).err().unwrap();
    assert_eq!(error.code, "unsafe_state");
    let stopped = call(&ws, "warlock_lexicon_watch_stop", json!({}));
    assert_eq!(stopped["running"], false);
    assert!(ws.prepare("warlock_lexicon_scan", &json!({})).is_err());
    let error = Workspace::open(&repo, &profile, Configuration::default())
        .err()
        .unwrap();
    assert_eq!(error.code, "unsafe_state");
    fs::remove_dir(repo.join(".warlock/lexicon")).unwrap();
    Workspace::open(&repo, &profile, Configuration::default()).unwrap();
}

#[cfg(unix)]
#[test]
fn gateway_rejects_redirected_consumer_capture_directory() {
    let fixture = tempfile::tempdir().unwrap();
    for layout in [".lexicon", ".warlock/lexicon"] {
        let repo = fixture.path().join(layout).join("repo");
        let state = repo.join(layout);
        let profile = fixture.path().join("profile");
        fs::create_dir_all(&state).unwrap();
        fs::create_dir_all(&profile).unwrap();
        let ws = Workspace::open(&repo, &profile, Configuration::default()).unwrap();
        std::os::unix::fs::symlink(&profile, state.join("tmp")).unwrap();
        let error = ws
            .prepare("warlock_lexicon_scan", &json!({}))
            .err()
            .unwrap();
        assert_eq!(error.code, "invalid_path");
    }
}

#[test]
fn status_reports_damaged_lexicon_state() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().join("repo");
    let profile = fixture.path().join("profile");
    let state = repo.join(".lexicon");
    fs::create_dir_all(&state).unwrap();
    fs::create_dir_all(&profile).unwrap();
    let ws = Workspace::open(&repo, &profile, Configuration::default()).unwrap();
    let status = || {
        ws.prepare("warlock_status", &json!({}))
            .unwrap()
            .execute(true)
    };

    fs::write(state.join("config.json"), "{").unwrap();
    let error = status().unwrap_err();
    assert_eq!(error.code, "command_failed");
    assert!(error.message.contains("decode Lexicon configuration"));

    fs::remove_file(state.join("config.json")).unwrap();
    fs::write(state.join("CURRENT"), format!("sha256:{}", "a".repeat(64))).unwrap();
    let error = status().unwrap_err();
    assert_eq!(error.code, "command_failed");
    assert!(error.message.contains("read Lexicon configuration"));
}

#[test]
fn native_index_graph_refactor_and_policy_workflow() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().join("repo");
    let profile = fixture.path().join("profile");
    let bundle = fixture.path().join("bundle");
    let entry = repo.join("src/lib.rs");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(&profile).unwrap();
    fs::create_dir_all(bundle.join("adapters")).unwrap();
    fs::write(
        repo.join("Cargo.toml"),
        "[package]\nname = \"warlock-fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        &entry,
        "mod worker;\npub fn route() -> i32 { worker::respond() }\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/worker.rs"),
        "pub fn respond() -> i32 { 200 }\n",
    )
    .unwrap();
    let ws = Workspace::open(
        &repo,
        &profile,
        Configuration {
            bundle: Some(bundle),
            ..Default::default()
        },
    )
    .unwrap();
    let status = call(&ws, "warlock_status", json!({}));
    assert!(status["state"]["lexicon"].is_null());
    assert!(
        status["setup"]
            .as_str()
            .unwrap()
            .contains("warlock_lexicon_init")
    );
    let init = || {
        ws.prepare("warlock_lexicon_init", &json!({"languages":["rust"]}))
            .unwrap()
    };
    assert!(init().approval().is_some());
    assert_eq!(init().execute(false).unwrap_err().code, "approval_required");
    assert!(!repo.join(".lexicon").exists());
    assert!(!repo.join(".warlock/lexicon").exists());

    let setup = init().execute(true).unwrap();
    assert_eq!(setup["state"]["graph_matches_lexicon"], true, "{setup}");
    let before = &setup["state"]["arcana"];
    let warnings_file = repo
        .join(".warlock/arcana/snapshots")
        .join(before.as_str().unwrap().strip_prefix("sha256:").unwrap())
        .join("compatibility.warnings");
    fs::write(&warnings_file, "skipped edge in src/lib.rs\n").unwrap();
    let synced = call(&ws, "warlock_arcana_sync", json!({}));
    assert_eq!(synced["warnings"], json!(["skipped edge in src/lib.rs"]));
    fs::remove_file(warnings_file).unwrap();
    let facts = call(
        &ws,
        "warlock_lexicon_find",
        json!({"query":"respond","snapshot":before}),
    );
    assert_eq!(facts["result"][0]["path"], "src/worker.rs");
    let owner = |name| {
        call(&ws, "warlock_arcana_resolve_symbol", json!({"name":name}))["result"]["nodes"][0]["node_id"].clone()
    };
    let worker = owner("respond");
    let route = owner("route");
    let chain = call(
        &ws,
        "warlock_arcana_shortest_call_chain",
        json!({
            "snapshot": before, "from_node_id": route, "to_node_id": worker,
        }),
    );
    assert_eq!(chain["result"]["found"], true, "{chain}");
    for (tool, args) in [
        ("stats", json!({})),
        ("search_nodes", json!({"query":"route"})),
        ("resolve_file", json!({"path":"src/lib.rs"})),
        ("list_nodes", json!({"limit":3})),
        ("export_graph", json!({"limit":3})),
        (
            "neighbors",
            json!({"snapshot":before,"node_id":worker,"direction":"incoming"}),
        ),
        (
            "paths",
            json!({"snapshot":before,"from_node_id":route,"to_node_id":worker}),
        ),
        (
            "reachability",
            json!({"snapshot":before,"entry_node_ids":[route]}),
        ),
        ("impact", json!({"snapshot":before,"node_id":worker})),
        (
            "dead_symbols",
            json!({"snapshot":before,"entry_node_ids":[route]}),
        ),
        (
            "operational_role",
            json!({"snapshot":before,"node_id":worker}),
        ),
        ("architecture_summary", json!({})),
        ("unresolved", json!({})),
    ] {
        let result = call(&ws, &format!("warlock_arcana_{tool}"), args);
        assert_eq!(result["snapshot"], *before);
    }
    for tool in ["show", "refs", "calls"] {
        let result = call(
            &ws,
            &format!("warlock_lexicon_{tool}"),
            json!({"selector":"respond","snapshot":before}),
        );
        assert_eq!(result["snapshot"], *before);
    }
    call(&ws, "warlock_pitlord_inspect", json!({}));
    call(&ws, "warlock_pitlord_scan", json!({}));
    call(&ws, "warlock_pitlord_schema", json!({"kind":"policy"}));
    let clippy = ws
        .prepare("warlock_pitlord_scan", &json!({"analyzers":["all"]}))
        .unwrap();
    assert!(clippy.approval().is_some());
    assert_eq!(clippy.execute(false).unwrap_err().code, "approval_required");
    let graph_caps = call(&ws, "warlock_arcana_capabilities", json!({}));
    for name in graph_caps["result"]["operations"].as_array().unwrap() {
        assert!(
            catalog()
                .iter()
                .any(|op| op.name == format!("warlock_arcana_{}", name.as_str().unwrap()))
        );
    }
    assert_eq!(
        ws.prepare("warlock_arcana_stats", &json!({"unrecognized": 3}))
            .err()
            .unwrap()
            .code,
        "invalid_arguments"
    );

    let policy = json!({"version": 1, "areas": [{"id":"entry","paths":["src/lib.rs"]}],
        "rules":[{"id":"missing-doc","type":"require_path","path":"README.md"}]});
    let save = json!({"kind":"policy","path":"policy.json","document":policy});
    let candidate = ws.prepare("warlock_pitlord_save", &save).unwrap();
    assert_eq!(candidate.approval().unwrap()["candidate"], policy);
    fs::write(repo.join("policy.json"), b"{}").unwrap();
    assert_eq!(
        candidate.execute(true).unwrap_err().code,
        "changed_destination"
    );
    fs::remove_file(repo.join("policy.json")).unwrap();
    call(&ws, "warlock_pitlord_save", save);
    call(
        &ws,
        "warlock_pitlord_validate",
        json!({"kind":"policy","path":"policy.json"}),
    );
    call(
        &ws,
        "warlock_pitlord_analyze",
        json!({"policy":"policy.json"}),
    );
    // A read-only MCP check must evaluate complexity without rewriting policy state.
    let limits = r#"{"version":1,"entries":{"src/lib.rs#route":20}}"#;
    fs::write(repo.join("limits.json"), limits).unwrap();
    let cc = json!({"version":1, "rules":[{
        "type":"max_cyclomatic_complexity", "id":"complexity", "max_complexity":5,
        "ratchet_file":"limits.json", "ratchet_tighten":true
    }]});
    fs::write(repo.join("cc.json"), cc.to_string()).unwrap();
    let check = ws
        .prepare("warlock_pitlord_check", &json!({"policy":"cc.json"}))
        .unwrap();
    assert!(check.approval().is_none());
    assert_eq!(check.execute(false).unwrap()["passed"], true);
    // Same-length source edits invalidate the snapshot even if spans still fit.
    let indexed = fs::read_to_string(&entry).unwrap();
    fs::write(&entry, indexed.replace("route", "other")).unwrap();
    let stale = call(&ws, "warlock_pitlord_check", json!({"policy":"cc.json"}));
    assert_eq!(stale["passed"], false, "{stale}");
    assert!(stale.to_string().contains("stale"), "{stale}");
    fs::write(&entry, indexed).unwrap();
    call(&ws, "warlock_pitlord_baseline", json!({"policy":"cc.json"}));
    assert_eq!(
        fs::read_to_string(repo.join("limits.json")).unwrap(),
        limits
    );
    let baseline = call(
        &ws,
        "warlock_pitlord_baseline",
        json!({"policy":"policy.json"}),
    );
    call(
        &ws,
        "warlock_pitlord_save",
        json!({"kind":"baseline","path":"baseline.json","document":baseline["result"]}),
    );
    let gate = call(
        &ws,
        "warlock_pitlord_check",
        json!({"policy":"policy.json","save_report":true,"format":"sarif"}),
    );
    assert_eq!(gate["passed"], false);
    assert_eq!(gate["result"]["version"], "2.1.0");
    assert!(std::path::Path::new(gate["artifact"]["path"].as_str().unwrap()).is_file());

    fs::write(&entry, "pub fn route() -> i32 { 200 }\n").unwrap();
    let after = call(&ws, "warlock_lexicon_scan", json!({}));
    assert_eq!(after["state"]["graph_matches_lexicon"], true, "{after}");
    assert_ne!(after["state"]["arcana"], *before);
    let diff = call(&ws, "warlock_arcana_diff", json!({"other_snapshot":before}));
    assert_eq!(diff["snapshot"], after["state"]["arcana"]);
    call(
        &ws,
        "warlock_pitlord_diff",
        json!({"policy":"policy.json","before":before}),
    );

    let facts = call(&ws, "warlock_lexicon_export", json!({"languages":["rust"]}));
    assert!(
        facts["files"]
            .as_array()
            .is_some_and(|files| !files.is_empty())
    );
    let imported = call(
        &ws,
        "warlock_arcana_import_facts",
        json!({"facts":facts["files"][0]["id"]}),
    );
    let stats = call(
        &ws,
        "warlock_arcana_stats",
        json!({"snapshot":imported["snapshot"]}),
    );
    assert_eq!(stats["snapshot"], imported["snapshot"]);
    let benchmark = call(
        &ws,
        "warlock_arcana_benchmark",
        json!({"queries":3,"samples":1}),
    );
    assert!(std::path::Path::new(benchmark["artifact"]["path"].as_str().unwrap()).is_file());
    let consumers = call(&ws, "warlock_lexicon_consumer_list", json!({}));
    assert_eq!(consumers["consumers"], json!([]));
    call(&ws, "warlock_lexicon_languages", json!({}));
    let watch = call(&ws, "warlock_lexicon_watch_start", json!({}));
    assert_eq!(watch["running"], true);
    call(&ws, "warlock_lexicon_watch_stop", json!({}));
    assert_eq!(
        call(&ws, "warlock_lexicon_watch_status", json!({}))["running"],
        false
    );
    let before_gc = call(&ws, "warlock_lexicon_gc_preview", json!({"retain":5}));
    let proofs = repo.join(".warlock/lexicon/interstack-proofs");
    fs::create_dir_all(&proofs).unwrap();
    let digest = "a".repeat(64);
    let orphan = proofs.join(format!("{digest}.json"));
    fs::write(&orphan, "{}").unwrap();
    let stale = ws
        .prepare(
            "warlock_lexicon_gc_apply",
            &json!({"retain":5,"preview":before_gc["preview"]}),
        )
        .unwrap();
    assert_eq!(stale.execute(true).unwrap_err().code, "stale_preview");
    assert!(orphan.exists());
    let preview = call(&ws, "warlock_lexicon_gc_preview", json!({"retain":5}));
    let ids = preview["delete_interstack_proofs"].as_array().unwrap();
    assert!(ids.contains(&json!(format!("sha256:{digest}"))));
    // An identical deletion plan in another layout still needs its own preview.
    let preferred = repo.join(".warlock/lexicon");
    let legacy = repo.join(".lexicon");
    assert_eq!(preview["target"], json!(preferred.canonicalize().unwrap()));
    fs::rename(&preferred, &legacy).unwrap();
    {
        let reopened = Workspace::open(&repo, &profile, Configuration::default()).unwrap();
        let apply = reopened
            .prepare(
                "warlock_lexicon_gc_apply",
                &json!({"retain":5, "preview":preview["preview"]}),
            )
            .unwrap();
        assert_eq!(
            apply.approval().unwrap()["target"],
            json!(legacy.canonicalize().unwrap())
        );
        assert_eq!(apply.execute(true).unwrap_err().code, "stale_preview");
        assert!(
            legacy
                .join("interstack-proofs")
                .join(orphan.file_name().unwrap())
                .exists()
        );
    }
    fs::rename(&legacy, &preferred).unwrap();
    let applied = call(
        &ws,
        "warlock_lexicon_gc_apply",
        json!({"retain":5,"preview":preview["preview"]}),
    );
    assert_eq!(
        applied["deleted_interstack_proofs"],
        preview["delete_interstack_proofs"]
    );
    assert_eq!(applied["target"], preview["target"]);
    assert_eq!(applied["proof_cleanup_errors"], json!([]));
    assert!(!orphan.exists());

    for index in 0..700 {
        fs::write(proofs.join(format!("{index:064x}.json")), "{}").unwrap();
    }
    let page = warlock_operations::bounded_result(
        call(&ws, "warlock_lexicon_gc_preview", json!({"retain":5})),
        48_000,
    );
    assert_eq!(page["total"], 700);
    assert_eq!(page["next_offset"], 200);
    let last = call(
        &ws,
        "warlock_lexicon_gc_preview",
        json!({"retain":5, "offset":600}),
    );
    assert_eq!(last["preview"], page["preview"]);
    assert_eq!(
        last["delete_interstack_proofs"].as_array().unwrap().len(),
        100
    );
    assert!(last["next_offset"].is_null());
    let receipt = warlock_operations::bounded_result(
        call(
            &ws,
            "warlock_lexicon_gc_apply",
            json!({"retain":5,"preview":page["preview"]}),
        ),
        48_000,
    );
    assert_eq!(receipt["proof_cleanup_complete"], true);
    assert_eq!(receipt["proof_cleanup_error_count"], 0);
    let data = fs::read(receipt["artifact"]["path"].as_str().unwrap()).unwrap();
    let full: serde_json::Value = serde_json::from_slice(&data).unwrap();
    assert_eq!(
        full["deleted_interstack_proofs"].as_array().unwrap().len(),
        700
    );
}

#[test]
fn archivist_mcp_tools_enforce_approval_and_execute_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let profile = dir.path().join("profile");
    fs::create_dir_all(repo.join("docs/guides")).unwrap();
    fs::create_dir_all(&profile).unwrap();
    fs::write(
        repo.join("docs/guides/setup.md"),
        "# Setup Guide\n\n## Installation\nRun scribe sync to build indexes and BM25 search.\n",
    )
    .unwrap();

    let ws = Workspace::open(&repo, &profile, Configuration::default()).unwrap();

    // Read-only tools need no approval.
    let status_prep = ws.prepare("warlock_archivist_status", &json!({})).unwrap();
    assert!(status_prep.approval().is_none());
    let status = status_prep.execute(false).unwrap();
    assert_eq!(status["docs_root"], "docs");

    for (name, args) in [
        ("warlock_archivist_search", json!({"query":"BM25"})),
        ("warlock_archivist_check", json!({})),
    ] {
        let call = ws.prepare(name, &args).unwrap();
        assert!(call.approval().is_none());
        call.execute(false).unwrap();
    }
    assert!(!repo.join(".warlock/archivist").exists());
    for (name, args) in [
        (
            "warlock_archivist_check",
            json!({"arcana_dir":"../profile"}),
        ),
        (
            "warlock_archivist_get",
            json!({"path":"../profile/secret.md"}),
        ),
        (
            "warlock_archivist_codemap",
            json!({"action":"recommend","path":"../secret.md"}),
        ),
    ] {
        let error = ws.prepare(name, &args).unwrap().execute(false).unwrap_err();
        assert_eq!(error.code, "invalid_path");
    }
    // Effectful sync requires approval; denied execution leaves checkout untouched.
    let sync_denied = ws.prepare("warlock_archivist_sync", &json!({})).unwrap();
    assert!(sync_denied.approval().is_some());
    assert!(sync_denied.execute(false).is_err());
    assert!(!repo.join("docs/INDEX.md").exists());

    let sync_prep = ws.prepare("warlock_archivist_sync", &json!({})).unwrap();
    let synced = sync_prep.execute(true).unwrap();
    assert_eq!(synced["indexes_updated"], 2);
    assert!(repo.join("docs/INDEX.md").is_file());

    let rev_list = ws
        .prepare("warlock_archivist_review", &json!({"action": "list"}))
        .unwrap();
    assert!(rev_list.approval().is_none());
    let rev_clear = ws
        .prepare("warlock_archivist_review", &json!({"action": "clear"}))
        .unwrap();
    assert!(rev_clear.approval().is_some());
    assert!(rev_clear.execute(false).is_err());
    let mv_args = json!({"from":"docs/guides/setup.md","to":"docs/setup.md"});
    for (name, args) in [
        ("warlock_archivist_mv", &mv_args),
        ("warlock_archivist_undo", &json!({})),
    ] {
        let call = ws.prepare(name, args).unwrap();
        assert!(call.approval().is_some());
        assert!(call.execute(false).is_err());
    }
    ws.prepare("warlock_archivist_mv", &mv_args)
        .unwrap()
        .execute(true)
        .unwrap();
    assert!(repo.join("docs/setup.md").is_file());
    ws.prepare("warlock_archivist_undo", &json!({}))
        .unwrap()
        .execute(true)
        .unwrap();
    assert!(repo.join("docs/guides/setup.md").is_file());
    assert!(!repo.join("docs/setup.md").exists());

    // BM25 search and bounded get work over synced docs.
    let hits = ws
        .prepare(
            "warlock_archivist_search",
            &json!({"query": "BM25 indexes", "limit": 5}),
        )
        .unwrap()
        .execute(false)
        .unwrap();
    assert!(!hits.as_array().unwrap().is_empty());

    let slice = ws
        .prepare(
            "warlock_archivist_get",
            &json!({"path": "docs/guides/setup.md", "from": 1, "lines": 3}),
        )
        .unwrap()
        .execute(false)
        .unwrap();
    assert_eq!(slice["from_line"], 1);

    // Check passes cleanly.
    let check = ws
        .prepare("warlock_archivist_check", &json!({}))
        .unwrap()
        .execute(false)
        .unwrap();
    assert_eq!(check["passed"], true);
}
