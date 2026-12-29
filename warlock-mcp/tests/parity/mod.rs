//! Run the same successful workflow against the linked library and an actual stdio child.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use warlock_operations::{Configuration, Workspace, approval_message, bounded_result, catalog};

use super::{Wire, operation};

mod embeddings;

struct Session<'a> {
    repo: &'a Path,
    invoke: &'a mut dyn FnMut(&str, Value) -> Value,
    results: Vec<(String, Value)>,
}

impl Session<'_> {
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let name = format!("warlock_{tool}");
        let result = (self.invoke)(&name, args);
        assert!(
            result.get("error").is_none() && result.get("sync_error").is_none(),
            "{name}: {result}"
        );
        self.results.push((name, result.clone()));
        result
    }

    fn exercise(mut self) -> Vec<(String, Value)> {
        self.call("status", json!({}));
        self.call("help", json!({"topic":"arcana"}));
        #[cfg(feature = "cerberus")]
        {
            let edit = self.call(
                "cerberus_apply",
                json!({
                    "edits":[{"path":"note.txt","create":"verified\n"}],
                    "checks":[{"argv":[env!("CARGO_BIN_EXE_warlock-mcp"),"--version"]}]
                }),
            );
            assert_eq!(edit["verification"], "passed");
            assert_eq!(fs::read(self.repo.join("note.txt")).unwrap(), b"verified\n");
        }
        let before = self.index();
        self.graph(&before);
        self.policy();
        fs::write(
            self.repo.join("worker.py"),
            format!("{SOURCE}\ndef health():\n    return route()\n"),
        )
        .unwrap();
        let scan = self.call("arcana_scan", json!({}));
        let after = &scan["analysis"]["generation"];
        assert_ne!(after, &before);
        self.assert_head(after);
        self.call("arcana_diff", json!({"other_snapshot":before}));
        self.call(
            "pitlord_diff",
            json!({"before":before,"after":after,"policy":"policy.json"}),
        );
        self.mutation(&before, after);
        self.artifacts();
        self.lifecycle();
        self.docs();
        let invoked: BTreeSet<_> = self.results.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            invoked,
            catalog().iter().map(|op| op.name.as_str()).collect()
        );
        comparable(&mut self.results);
        self.results
    }

    fn assert_head(&self, id: &Value) {
        let head = self.repo.join(".warlock/arcana/v2/CURRENT");
        assert_eq!(
            fs::read_to_string(head).unwrap().trim(),
            id.as_str().unwrap()
        );
        assert!(!self.repo.join(".warlock/lexicon").exists());
    }

    fn index(&mut self) -> Value {
        let init = self.call("arcana_init", json!({"languages":["python"]}));
        let snapshot = init["analysis"]["generation"].clone();
        self.assert_head(&snapshot);
        self.call("arcana_doctor", json!({}));
        self.call("arcana_languages", json!({}));
        self.call("arcana_find", json!({"query":"respond"}));
        for name in ["arcana_show", "arcana_refs", "arcana_calls"] {
            self.call(name, json!({"selector":"respond","snapshot":snapshot}));
        }
        snapshot
    }

    fn graph(&mut self, snapshot: &Value) {
        for tool in [
            "arcana_capabilities",
            "arcana_stats",
            "arcana_architecture_summary",
            "arcana_unresolved",
        ] {
            self.call(tool, json!({}));
        }
        self.call("arcana_search_nodes", json!({"query":"route"}));
        self.call("arcana_resolve_file", json!({"path":"worker.py"}));
        self.call("arcana_export_graph", json!({"limit":3}));
        let mut resolve = |name: &str| {
            self.call("arcana_resolve_symbol",json!({"name":name}))["result"]["nodes"][0]["node_id"].clone()
        };
        let start = resolve("route");
        let target = resolve("respond");
        self.call(
            "arcana_neighbors",
            json!({"snapshot":snapshot,"node_id":target,"direction":"incoming"}),
        );
        self.call(
            "arcana_impact",
            json!({"snapshot":snapshot,"node_id":target}),
        );
        self.call(
            "arcana_operational_role",
            json!({"snapshot":snapshot,"node_id":target}),
        );
        for tool in ["arcana_paths", "arcana_shortest_call_chain"] {
            self.call(
                tool,
                json!({"snapshot":snapshot,"from_node_id":start,"to_node_id":target}),
            );
        }
        for tool in ["arcana_reachability", "arcana_dead_symbols"] {
            self.call(tool, json!({"snapshot":snapshot,"entry_node_ids":[start]}));
        }
        self.call("arcana_vectorize", json!({"batch_concurrency":1}));
        self.call("arcana_semantic_query", json!({"query":"route handler"}));
    }

    fn policy(&mut self) {
        self.call("pitlord_inspect", json!({}));
        self.call("pitlord_scan", json!({}));
        self.call("pitlord_schema", json!({"kind":"policy"}));
        let policy = json!({"version":1,"areas":[{"id":"entry","paths":["worker.py"]}],
            "rules":[{"id":"missing-doc","type":"require_path","path":"README.md"}]});
        self.call(
            "pitlord_save",
            json!({"kind":"policy","path":"policy.json","document":policy}),
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(self.repo.join("policy.json")).unwrap())
                .unwrap(),
            policy
        );
        self.call(
            "pitlord_validate",
            json!({"kind":"policy","path":"policy.json"}),
        );
        self.call("pitlord_analyze", json!({"policy":"policy.json"}));
        let check = self.call(
            "pitlord_check",
            json!({"policy":"policy.json","save_report":true}),
        );
        assert_eq!(check["passed"], false);
        assert_eq!(
            serde_json::from_slice::<Value>(
                &fs::read(check["artifact"]["path"].as_str().unwrap()).unwrap()
            )
            .unwrap(),
            check["result"]
        );
        self.call("pitlord_baseline", json!({"policy":"policy.json"}));
        self.write("specimen.json",json!({"version":1,"architecture":{"areas":["./src","examples"],"forbidden":["src -> examples"]}}));
        self.call("pitlord_generate", json!({"manifest":"specimen.json"}));
        self.write("reference.json",json!({"schema":"pitlord.calibration.v1","corpus":"fixture","source_revision":"test",
            "detector":"symbol-intermediary-bypass","expectations":[{"id":"clean","path_prefix":".","class":"clean","finding":"absent"}]}));
        self.call(
            "pitlord_calibrate",
            json!({"reference":"reference.json","skip_revision_check":true}),
        );
    }

    fn write(&self, path: &str, value: Value) {
        fs::write(self.repo.join(path), value.to_string()).unwrap();
    }

    fn mutation(&mut self, before: &Value, after: &Value) {
        self.write("mutation.json",json!({"version":1,"mutation_id":"fixture-change","kind":"graph-change","language":"python",
            "summary":"introduce health wrapper","source_repository":"fixture","source_was_dirty":false,
            "base_commit":"fixture","worktree":"fixture","expected_added_relationships":[{"source":"worker.py::health",
            "relation":"calls","target":"worker.py::route"}],"expected_removed_relationships":[]}));
        let verified = self.call(
            "pitlord_verify_mutation",
            json!({"before":before,"after":after,"manifest":"mutation.json"}),
        );
        assert_eq!(verified["result"]["matched"], true, "{verified}");
    }

    fn artifacts(&mut self) {
        let exported = self.call("arcana_export", json!({"languages":["python"]}));
        let facts = &exported["files"][0]["id"];
        let graph = self.call("arcana_import_facts", json!({"facts":facts}));
        let id = &graph["snapshot"];
        let nodes = self.call("arcana_list_nodes", json!({"snapshot":id}));
        // The packed query consumes Arcana's public debug TSV and the matching dense graph.
        let mut tsv = String::from("version\t1\n");
        for n in nodes["result"]["nodes"].as_array().unwrap() {
            let field = |k: &str| n[k].as_str().unwrap();
            tsv.push_str(&format!(
                "N\t{}\t{}\t{}\t{}\t{}\t-\t-\t-\t-\t-\t-\n",
                n["node_id"],
                field("key"),
                field("kind"),
                field("path"),
                field("name")
            ));
        }
        fs::write(self.repo.join("catalogue.tsv"), tsv).unwrap();
        let packed = format!("{}/graph.arcana", graph["artifact"]["id"].as_str().unwrap());
        let query = self.call(
            "arcana_query_packed",
            json!({"graph":packed,"catalogue":"catalogue.tsv","name":"route"}),
        );
        assert!(
            query["result"]
                .as_str()
                .unwrap()
                .contains("exact-name matches: 1")
        );
        let updated = self.call(
            "arcana_update_facts",
            json!({"facts":facts,"snapshot":id,"changed_paths":["worker.py"]}),
        );
        assert_ne!(updated["snapshot"], *id);
        self.call("arcana_stats", json!({"snapshot":updated["snapshot"]}));
        let bench = self.call("arcana_benchmark", json!({"samples":1,"queries":2}));
        assert!(
            fs::metadata(bench["artifact"]["path"].as_str().unwrap())
                .unwrap()
                .len()
                > 0
        );
    }

    fn lifecycle(&mut self) {
        for name in ["arcana_set_languages", "arcana_rebuild"] {
            let result = self.call(name, json!({"languages":["python"]}));
            self.assert_head(&result["analysis"]["generation"]);
        }
        let probe = json!({"name":"probe"});
        self.call("arcana_consumer_add", probe.clone());
        assert_eq!(
            self.call("arcana_consumer_list", json!({}))["consumers"][0]["approved"],
            true
        );
        self.call("arcana_consumer_run", probe.clone());
        self.call("arcana_consumer_remove", probe);
        assert_eq!(
            self.call("arcana_consumer_list", json!({}))["consumers"],
            json!([])
        );
        let gc = self.call("arcana_gc_preview", json!({"retain":1}));
        assert_eq!(gc, self.call("arcana_gc_preview", json!({"retain":1})));
        self.call(
            "arcana_gc_apply",
            json!({"retain":1,"preview":gc["preview"]}),
        );
        self.call("arcana_watch_start", json!({}));
        assert_eq!(self.call("arcana_watch_status", json!({}))["running"], true);
        assert_eq!(self.call("arcana_watch_stop", json!({}))["running"], false);
    }

    fn docs(&mut self) {
        fs::create_dir(self.repo.join("docs")).unwrap();
        let text = "# Guide\n\n## Usage\nSearch the BM25 index.\n";
        fs::write(self.repo.join("docs/guide.md"), text).unwrap();
        self.call("archivist_status", json!({}));
        self.call("archivist_sync", json!({}));
        assert!(self.repo.join("docs/INDEX.md").is_file());
        self.call("archivist_check", json!({}));
        let hits = self.call("archivist_search", json!({"query":"BM25"}));
        assert_eq!(hits["result"][0]["path"], "docs/guide.md");
        self.call("archivist_get", json!({"path":"docs/guide.md"}));
        self.call("archivist_codemap", json!({"action":"reverse-index"}));
        self.call("archivist_review", json!({"action":"list"}));
        self.call(
            "archivist_mv",
            json!({"from":"docs/guide.md","to":"docs/moved.md"}),
        );
        assert!(self.repo.join("docs/moved.md").is_file());
        self.call("archivist_undo", json!({}));
        assert!(!self.repo.join("docs/moved.md").exists());
        assert_eq!(
            fs::read_to_string(self.repo.join("docs/guide.md")).unwrap(),
            text
        );
    }
}

const SOURCE: &str = "def respond():\n    return 200\n\ndef route():\n    return respond()\n";

fn benchmark_fields(row: &str) -> Vec<&str> {
    let (metric, measurements) = row.split_once(':').unwrap();
    assert!(measurements.contains("file_size"));
    let mut fields = vec![metric];
    let mut words = measurements.split_whitespace();
    while let Some(word) = words.next() {
        match word {
            "median" | "speedup" => {
                fields.push(word);
                words.next().unwrap();
            }
            _ if word.starts_with("throughput=") => fields.push("throughput"),
            _ => fields.push(word),
        }
    }
    fields
}

// Keep result shapes, handles and their relationships comparable across fresh runs.
// Each publication includes its own transaction ID. Compare semantic IDs verbatim.
// Map each generation once so that repeated references and paths must still agree.
fn comparable(results: &mut [(String, Value)]) {
    let mut artifacts = Vec::new();
    let mut generations = Vec::new();
    for (name, value) in results {
        if let Some(generation) = value["analysis"]["generation"].as_str() {
            let id = generation.strip_prefix("sha256:").unwrap();
            assert!(id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()));
            assert_ne!(value["analysis"]["snapshot_id"], generation);
            if !generations.iter().any(|seen| seen == id) {
                generations.push(id.to_owned());
            }
        }
        if let Some(id) = value["artifact"]["id"].as_str() {
            let dir = id
                .strip_prefix("artifact:")
                .unwrap()
                .split('/')
                .next()
                .unwrap();
            let path = Path::new(value["artifact"]["path"].as_str().unwrap());
            assert!(path.exists() && path.ends_with(&id["artifact:".len()..]));
            let prefix = dir.rsplit_once('-').unwrap().0;
            artifacts.push((dir.to_owned(), format!("{prefix}-{}", artifacts.len())));
        }
        match name.as_str() {
            "warlock_arcana_gc_preview" => {
                // The preview token binds the physical generations. It was replayed
                // against the same checkout and successfully consumed by gc_apply.
                let token = value["preview"].as_str().unwrap();
                assert!(token.len() == 64 && token.bytes().all(|c| c.is_ascii_hexdigit()));
                value["preview"] = json!("<reviewed>");
            }
            "warlock_arcana_vectorize" => {
                let summary = value["summary"].as_str().unwrap();
                let (before, rest) = summary.split_once(" duration_ms=").unwrap();
                let (ms, after) = rest.split_once(' ').unwrap();
                assert!(ms.parse::<f64>().unwrap() >= 0.0);
                value["summary"] = json!(format!("{before} {after}"));
            }
            "warlock_arcana_benchmark" => {
                let rows = value["summary"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .map(benchmark_fields)
                    .collect::<Vec<_>>();
                assert!(!rows.is_empty());
                value["summary"] = json!(rows);
            }
            "warlock_archivist_undo" => {
                let stamp = value["timestamp_secs"].as_u64().unwrap();
                assert!(
                    value["id"]
                        .as_str()
                        .unwrap()
                        .starts_with(&format!("undo-{stamp}-"))
                );
                value.as_object_mut().unwrap().remove("timestamp_secs");
                value.as_object_mut().unwrap().remove("id");
            }
            _ => {}
        }
        if let Some(ids) = value.get("deleted_generations") {
            let ids = ids.as_array().expect("deleted generation inventory");
            assert!(
                ids.windows(2)
                    .all(|pair| pair[0].as_str().unwrap() < pair[1].as_str().unwrap())
            );
        }
        let mut text = value.to_string();
        for (index, digest) in generations.iter().enumerate() {
            text = text.replace(digest, &format!("generation-{index}"));
        }
        for (actual, replacement) in &artifacts {
            text = text.replace(actual, replacement);
        }
        *value = serde_json::from_str(&text).unwrap();
        // GC sorts the transaction digests. Their relative order changes across
        // fresh publications, so compare the normalized inventory in ID order.
        if let Some(ids) = value.get_mut("deleted_generations") {
            ids.as_array_mut()
                .unwrap()
                .sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
    }
}

#[test]
fn benchmark_parity_preserves_backends_and_file_sizes() {
    let normalize = |row: &str| {
        let mut rows = [(
            "warlock_arcana_benchmark".to_owned(),
            json!({"summary": row}),
        )];
        comparable(&mut rows);
        rows
    };
    let row = "g/w/query: dense median 15ns speedup 2.50x file_size dense=42B dense throughput=99.0 ops/s";
    let expected = normalize(row);
    assert_eq!(
        expected,
        normalize(
            &row.replace("15ns", "1ms")
                .replace("2.50x", "3.12x")
                .replace("99.0", "77.0")
        )
    );
    assert_ne!(expected, normalize(&row.replace("dense", "packed")));
    assert_ne!(expected, normalize(&row.replace("42B", "43B")));
}

#[test]
fn all_tools_match_across_native_and_stdio() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let repo = root.join("repo");
    let data = root.join("data");
    let bundle = root.join("bundle");
    fs::create_dir_all(bundle.join("adapters")).unwrap();
    #[cfg(all(feature = "cerberus", target_os = "macos"))]
    super::install_test_launcher(&bundle);
    let presets = root.join("presets.json");
    fs::write(&presets,json!({"probe":{"command":env!("CARGO_BIN_EXE_warlock-mcp"),"args":["--version"],"timeout_seconds":30}}).to_string()).unwrap();
    let endpoint = embeddings::Server::start();
    let config = Configuration {
        bundle: Some(bundle.clone()),
        consumer_presets: Some(presets.clone()),
        embedding_endpoint: Some(endpoint.url.clone()),
        #[cfg(feature = "cerberus")]
        cerberus_inherit_sandbox: true,
        #[cfg(feature = "cerberus")]
        cerberus_launcher: None,
    };
    let setup = || {
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("worker.py"), SOURCE).unwrap();
        Workspace::open_at(&repo, &data, config.clone(), || true).unwrap()
    };
    let ws = setup();
    let native = Session {
        repo: &repo,
        results: vec![],
        invoke: &mut |name, args| {
            let result = ws
                .prepare(name, &args)
                .unwrap_or_else(|error| panic!("{name} prepare: {error}"))
                .execute(true)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            bounded_result(result, 48_000)
        },
    }
    .exercise();
    drop(ws);
    // Start the peer with empty state at identical paths. Snapshot identity and GC approvals include paths.
    fs::rename(&repo, root.join("native-repo")).unwrap();
    fs::rename(&data, root.join("native-data")).unwrap();
    let observer = setup();
    let mut wire = Wire::configured(
        &repo,
        &data,
        &bundle,
        true,
        &[
            #[cfg(feature = "cerberus")]
            "--cerberus-inherit-sandbox",
            "--consumer-presets",
            presets.to_str().unwrap(),
            "--embedding-endpoint",
            &endpoint.url,
        ],
    );
    let remote = Session {
        repo: &repo,
        results: vec![],
        invoke: &mut |name, args| {
            let check = observer
                .prepare(name, &args)
                .unwrap_or_else(|error| panic!("{name} approval: {error}"));
            let id = wire.begin_tool(name, args);
            if let Some(review) = check.approval() {
                let prompt = wire.confirmation();
                assert_eq!(prompt["params"]["message"], approval_message(name, review));
                wire.answer(&prompt, true);
            }
            operation(wire.result(id), None)
        },
    }
    .exercise();
    assert_eq!(remote.len(), native.len());
    for ((name, expected), (actual_name, actual)) in native.into_iter().zip(remote) {
        assert_eq!(name, actual_name);
        assert_eq!(actual, expected, "{name}");
    }
}

#[test]
fn physical_identity_normalization_preserves_references_and_fact_ids() {
    fn fake(first: &str, second: &str, semantic: &str) -> Vec<(String, Value)> {
        let g = format!("sha256:{}", first.repeat(64));
        let other = format!("sha256:{}", second.repeat(64));
        let mut results = vec![
            (
                "init".into(),
                json!({"analysis":{"generation":g,"snapshot_id":semantic}}),
            ),
            ("query".into(), json!({"snapshot":other})),
        ];
        comparable(&mut results);
        results
    }
    assert_eq!(fake("a", "a", "facts"), fake("b", "b", "facts"));
    assert_ne!(fake("a", "a", "facts"), fake("a", "b", "facts"));
    assert_ne!(fake("a", "a", "facts"), fake("b", "b", "different"));
}
