use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::run;
use crate::managed::{Store, save_config, state_root};
use arcana_index::{FactObject, FileEntry, LanguageEntry, SnapshotManifest};
use lexicon::{EdgeRecord, FactRecord, NodeRecord, UnresolvedRecord, content_id, node_id};

#[test]
fn lookup_commands_use_published_snapshot_facts() {
    let fixture = Fixture::new();
    let repo = fixture.repository.to_str().unwrap();
    let caller = fixture.caller.as_str();
    let target = fixture.target.as_str();

    let (code, stdout, stderr) = invoke(["find", "pkg.target", "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains(target));
    assert!(stdout.contains("pkg.target"));

    let (code, stdout, stderr) = invoke(["show", "pkg.target", "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains(&format!("id: {target}")));
    assert!(stdout.contains("kind: function"));
    assert!(stdout.contains("qualified_name: pkg.target"));

    let (code, refs, stderr) = invoke(["refs", caller, "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(refs.contains("out\tcalls\tpkg.target"));
    assert!(refs.contains("out\treferences\tpkg.choice"));
    assert!(refs.contains("out\tcalls\t? dynamic()\tdynamic-target"));

    let (code, calls, stderr) = invoke(["calls", caller, "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(calls.contains("out\tcalls\tpkg.target"));
    assert!(calls.contains("out\tpossible-calls\tpkg.choice"));
    assert!(calls.contains("out\tcalls\t? dynamic()\tdynamic-target"));
    assert!(!calls.contains("\treferences\t"));

    let (code, incoming, stderr) = invoke([
        "calls",
        target,
        "--repo",
        repo,
        "--snapshot",
        &fixture.snapshot,
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert!(incoming.contains("in\tcalls\tpkg.caller"));
    assert!(incoming.contains("# warning: 1 unresolved call candidate"));
    assert!(!calls.contains("# warning"));
    let (code, text, stderr) = invoke(["refs", target, "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(text.contains("# warning: 1 unresolved reference candidate"));
    for command in ["calls", "refs"] {
        let (code, text, stderr) = invoke([command, target, "--repo", repo, "--json"]);
        assert_eq!(code, 0, "{stderr}");
        let values: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        assert_eq!(values.len(), 1);
    }
}

#[test]
fn lookup_commands_enforce_selector_and_result_bounds() {
    let fixture = Fixture::new();
    let repo = fixture.repository.to_str().unwrap();

    let (code, _, stderr) = invoke(["show", "target", "--repo", repo]);
    assert_eq!(code, 1);
    assert!(stderr.contains("ambiguous"));

    let (code, _, stderr) = invoke(["find", "target", "--repo", repo, "--limit", "201"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--limit must not exceed 200"));

    let (code, stdout, stderr) = invoke(["find", "repo", "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.is_empty());
}

fn invoke<const N: usize>(arguments: [&str; N]) -> (i32, String, String) {
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = run(
        arguments.into_iter().map(str::to_owned).collect(),
        &mut stdout,
        &mut stderr,
    );
    (
        code,
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

struct Fixture {
    _root: TestDir,
    repository: PathBuf,
    snapshot: String,
    caller: String,
    target: String,
}

impl Fixture {
    fn new() -> Self {
        let root = TestDir::new();
        let repository = root.path().join("repository");
        let adapters = root.path().join("adapters");
        fs::create_dir_all(&repository).unwrap();
        fs::create_dir_all(&adapters).unwrap();
        save_config(&repository, &adapters).unwrap();
        let store = Store::new(state_root(&repository));

        let caller = id("caller");
        let target = id("target");
        let choice = id("choice");
        let duplicate = id("other-target");
        let a = write_object(
            &store,
            "a.py",
            vec![
                node(&caller, "caller", "pkg.caller", "a.py"),
                edge(&caller, &target, "calls", "a.py"),
                edge(&caller, &choice, "possible-calls", "a.py"),
                edge(&caller, &choice, "references", "a.py"),
                unresolved(&caller, "a.py", "dynamic"),
                unresolved(&caller, "a.py", "worker.target"),
                unresolved(&caller, "a.py", "nontarget"),
            ],
        );
        let b = write_object(
            &store,
            "b.py",
            vec![
                node(&target, "target", "pkg.target", "b.py"),
                node(&choice, "choice", "pkg.choice", "b.py"),
                node(&duplicate, "target", "other.target", "b.py"),
            ],
        );
        let snapshot = store
            .prepare(&SnapshotManifest {
                version: 1,
                state_commit: "state".into(),
                languages: Some(vec![language(vec![a, b])]),
            })
            .unwrap();
        crate::publication::publish(store.root(), &snapshot, false, false, || Ok(())).unwrap();
        Self {
            _root: root,
            repository,
            snapshot,
            caller,
            target,
        }
    }
}

fn id(name: &str) -> String {
    node_id("python", "function", name)
}

fn node(id: &str, name: &str, qualified: &str, path: &str) -> FactRecord {
    FactRecord::Node(NodeRecord {
        attributes: None,
        content_id: None,
        id: id.into(),
        kind: "function".into(),
        name: name.into(),
        owner: Some(path.into()),
        path: path.into(),
        qualified_name: qualified.into(),
        span: None,
    })
}

fn edge(source: &str, target: &str, relation: &str, path: &str) -> FactRecord {
    FactRecord::Edge(EdgeRecord {
        attributes: None,
        owner: Some(path.into()),
        relation: relation.into(),
        source: source.into(),
        span: None,
        target: target.into(),
    })
}

fn unresolved(source: &str, path: &str, name: &str) -> FactRecord {
    FactRecord::Unresolved(UnresolvedRecord {
        attributes: None,
        candidate_name: Some(name.into()),
        candidate_namespace: None,
        expression: format!("{name}()"),
        owner: Some(path.into()),
        reason: "dynamic-target".into(),
        relation: "calls".into(),
        source: source.into(),
        span: None,
    })
}

fn write_object(store: &Store, path: &str, records: Vec<FactRecord>) -> FileEntry {
    let content = content_id(path.as_bytes());
    let object = FactObject {
        version: 1,
        language: "python".into(),
        owner: path.into(),
        source_content_id: content.clone(),
        adapter_version: "test".into(),
        schema_version: 1,
        analysis_config_id: content_id(b"config"),
        records,
    };
    FileEntry {
        path: path.into(),
        language: "python".into(),
        content_id: content,
        object_id: store.write_object(&object).unwrap(),
    }
}

fn language(files: Vec<FileEntry>) -> LanguageEntry {
    LanguageEntry {
        language: "python".into(),
        adapter_version: "test".into(),
        adapter_fingerprint: String::new(),
        schema_version: 1,
        repository: "repo".into(),
        analysis_config_id: content_id(b"config"),
        shared_object_id: String::new(),
        dependency_index_id: String::new(),
        files: Some(files),
    }
}

#[test]
fn find_supports_filters_json_and_live_pre_query_refresh() {
    let root = TestDir::new();
    let repo_dir = root.path().join("live-repo");
    let adapters = Path::new(env!("CARGO_MANIFEST_DIR")).join("../lexicon/adapters");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::write(
        repo_dir.join("app.py"),
        "def alpha_handler(local_arg):\n    local_var = local_arg\n    return local_var\n",
    )
    .unwrap();

    let repo = repo_dir.to_str().unwrap();
    let adapters_str = adapters.to_str().unwrap();
    let (code, _, stderr) = invoke([
        "init",
        "--repo",
        repo,
        "--adapters",
        adapters_str,
        "--languages",
        "python",
    ]);
    assert_eq!(code, 0, "{stderr}");

    // Default find excludes local variables/parameters unless --all or --kind is specified.
    let (code, stdout, stderr) = invoke(["find", "local_var", "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.is_empty(),
        "expected locals hidden by default: {stdout}"
    );

    let (code, stdout, stderr) = invoke(["find", "local_var", "--repo", repo, "--all"]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.contains("local_var"),
        "expected local with --all: {stdout}"
    );

    let (code, stdout, stderr) = invoke([
        "find",
        "alpha_handler",
        "--repo",
        repo,
        "--kind",
        "function",
        "--lang",
        "python",
        "--path",
        "app.py",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let parsed: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let items = parsed.as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "function");
    assert_eq!(items[0]["language"], "python");
    assert_eq!(items[0]["languages"], serde_json::json!(["python"]));

    // Edit source without running `scan`; `find` must auto-refresh and surface the new symbol.
    fs::write(
        repo_dir.join("app.py"),
        "def alpha_handler(local_arg):\n    return local_arg\n\ndef fresh_after_edit():\n    return 7\n",
    )
    .unwrap();
    let (code, stdout, stderr) = invoke(["find", "fresh_after_edit", "--repo", repo]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.contains("fresh_after_edit"),
        "expected pre-query auto-refresh to index new function: {stdout}"
    );

    // --no-refresh and explicit snapshots skip scanning edits.
    fs::write(
        repo_dir.join("app.py"),
        "def alpha_handler(local_arg):\n    return local_arg\n\ndef fresh_after_edit():\n    return 7\n\ndef skipped_when_no_refresh():\n    return 9\n",
    )
    .unwrap();
    let (code, stdout, stderr) = invoke([
        "find",
        "skipped_when_no_refresh",
        "--repo",
        repo,
        "--no-refresh",
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert!(
        stdout.is_empty(),
        "expected --no-refresh to read existing snapshot only: {stdout}"
    );
    let (code, stdout, stderr) = invoke([
        "find",
        "skipped_when_no_refresh",
        "--repo",
        repo,
        "--snapshot",
        "CURRENT",
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.is_empty(), "explicit snapshot refreshed: {stdout}");
}

#[test]
fn arcana_grep_groups_by_enclosing_symbol_ranks_by_in_degree_and_tracks_truncation() {
    let dir = TestDir::new();
    let repo = dir.path().join("repo");
    let adapters = dir.path().join("adapters");
    fs::create_dir_all(repo.join("pkg")).unwrap();
    fs::create_dir_all(&adapters).unwrap();

    fs::write(
        repo.join("pkg").join("core.py"),
        "MARKER = 'top'\n\ndef cold():\n    return 'MATCH_TOKEN'\n\ndef hot():\n    return 'MATCH_TOKEN'\n",
    )
    .unwrap();
    fs::write(
        repo.join("pkg").join("a.py"),
        "from pkg.core import hot\n\ndef caller_one():\n    return hot()\n\ndef caller_two():\n    return hot()\n",
    )
    .unwrap();

    let languages = vec!["python".to_owned()];
    crate::managed::Arcana::initialize_with_host_and_languages(
        &repo,
        crate::managed::AdapterHost::new(&adapters),
        &languages,
    )
    .unwrap();

    let repo_str = repo.to_str().unwrap();
    let (code, stdout, stderr) = invoke([
        "grep",
        "MATCH_TOKEN",
        "--repo",
        repo_str,
        "--in",
        "pkg",
        "--fixed",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let parsed: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(parsed["total_hits"], 2);
    assert_eq!(parsed["truncated"]["hits"], 0);
    assert_eq!(parsed["truncated"]["files"], 0);
    assert_eq!(parsed["files_searched"], 2);
    let groups = parsed["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 2);
    // `hot` has incoming calls from caller_one + caller_two, so it ranks ahead of `cold`.
    assert!(
        groups[0]["symbol"]["qualified_name"]
            .as_str()
            .unwrap()
            .ends_with("hot"),
        "expected `hot` ranked first, got: {groups:?}"
    );
    assert!(groups[0]["in_degree"].as_u64().unwrap() > groups[1]["in_degree"].as_u64().unwrap());

    // Limit=1 must report 1 collected hit and 1 truncated hit (never silent).
    let (code, stdout, stderr) = invoke([
        "grep",
        "match_token",
        "--repo",
        repo_str,
        "-i",
        "--limit",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let limited: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(limited["total_hits"], 1);
    assert_eq!(limited["truncated"]["hits"], 1);
    assert_eq!(limited["groups"][0]["symbol"], groups[0]["symbol"]);

    // An oversized replacement sorts before the remaining valid source.
    fs::File::create(repo.join("pkg/a.py"))
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let (code, stdout, stderr) = invoke(["grep", "MATCH_TOKEN", "--repo", repo_str, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let remaining: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(remaining["truncated"]["files"], 1);
    assert_eq!(remaining["files_searched"], 1);
    assert_eq!(remaining["total_hits"], 2);
}

#[test]
fn grep_preserves_literal_patterns_and_skips_unverified_source() {
    let dir = TestDir::new();
    let repo = dir.path().join("repo");
    let file = repo.join(".config/a.py");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let original = "foo=bar # \x1b[31mred\u{202e}\nfoo=baz\n";
    fs::write(&file, original).unwrap();
    crate::managed::Arcana::initialize_with_host_and_languages(
        &repo,
        crate::managed::AdapterHost::new(dir.path().join("adapters")),
        &["python".to_owned()],
    )
    .unwrap();
    let (code, _, stderr) = invoke(["grep", "[", "--repo", repo.to_str().unwrap()]);
    assert_eq!(code, 2, "{stderr}");
    let run = || {
        let (code, stdout, stderr) = invoke([
            "grep",
            "-F",
            "foo=bar",
            "--in=.config",
            "--repo",
            repo.to_str().unwrap(),
            "--json",
        ]);
        assert_eq!(code, 0, "{stderr}");
        serde_json::from_str::<serde_json::Value>(&stdout).unwrap()
    };
    let result = run();
    assert_eq!(result["pattern"], "foo=bar");
    assert_eq!(
        result["groups"][0]["hits"][0]["text"],
        original.lines().next().unwrap()
    );
    let (code, output, stderr) =
        invoke(["grep", "-F", "foo=bar", "--repo", repo.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(output.contains(r"\u{1b}[31mred\u{202e}"), "{output:?}");
    assert!(!output.contains(['\x1b', '\u{202e}']));
    assert_eq!(result["total_hits"], 1);
    assert_eq!(result["files_searched"], 1);
    assert_eq!(result["truncated"]["files"], 0);
    fs::write(&file, "foo=bar # edited\n").unwrap();
    let stale = run();
    assert_eq!(stale["total_hits"], 0);
    assert_eq!(stale["files_searched"], 0);
    assert_eq!(stale["truncated"]["files"], 1);

    #[cfg(unix)]
    {
        let outside = dir.path().join("other");
        fs::rename(repo.join(".config"), &outside).unwrap();
        fs::write(outside.join("a.py"), original).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join(".config")).unwrap();
        let redirected = run();
        assert_eq!(redirected["total_hits"], 0);
        assert_eq!(redirected["truncated"]["files"], 1);
    }
}

#[test]
fn grep_diagnostics_respect_option_values_and_usage_errors() {
    for flag in ["--repo", "--snapshot", "--path", "--in"] {
        let (code, _, stderr) = invoke(["grep", flag, "--json", "token", "--bad"]);
        assert_eq!(code, 2, "{stderr}");
        assert!(!stderr.starts_with('{'), "{stderr}");
    }
    let (code, _, stderr) = invoke(["grep", "--json"]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.starts_with('{'), "{stderr}");
}

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "arcana-cli-lookup-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn missing_selector_text_cannot_change_exit_class() {
    let fixture = Fixture::new();
    let repo = fixture.repository.to_str().unwrap();
    for command in ["show", "refs", "calls"] {
        for selector in [
            "missing",
            "corrupt_file",
            "timed out",
            "lock is held",
            "adapter error",
            "permission denied",
            "a requires --example",
        ] {
            let (code, _, err) =
                invoke([command, selector, "--repo", repo, "--json", "--no-refresh"]);
            let diag: serde_json::Value = serde_json::from_str(&err).unwrap();
            assert_eq!(code, 1, "{err}");
            assert_eq!(diag["exit_code"], 1);
            assert_eq!(diag["exit_class"], "operational_error");
            assert!(diag["message"].as_str().unwrap().contains(selector));
        }
    }
}

#[test]
fn pinned_lookup_uses_one_generation_even_when_current_moves() {
    let fixture = Fixture::new();
    let root = state_root(&fixture.repository);
    let repo = fixture.repository.to_str().unwrap();
    let pin = crate::publication::pin(&root, None).unwrap();
    let expected = ["find", "show", "refs", "calls"].map(|command| {
        let (code, text, error) = invoke([
            command,
            "pkg.caller",
            "--repo",
            repo,
            "--no-refresh",
            "--json",
        ]);
        assert_eq!(code, 0, "{error}");
        (command, text)
    });
    let (code, filtered, error) = invoke([
        "find",
        "target",
        "--path",
        "b.py",
        "--limit",
        "1",
        "--repo",
        repo,
        "--no-refresh",
        "--json",
    ]);
    assert_eq!(code, 0, "{error}");
    assert_eq!(
        serde_json::from_str::<Vec<serde_json::Value>>(&filtered)
            .unwrap()
            .len(),
        1
    );
    // A second head selection would now fail. The authenticated objects remain available.
    fs::rename(root.join("CURRENT"), root.join("previous-head")).unwrap();
    for (command, text) in expected {
        let mut result = Vec::new();
        super::lookup_pinned(&pin, command, "pkg.caller", &[], &mut result).unwrap();
        assert_eq!(result, text.as_bytes(), "{command}");
    }
    let find = |args: &[String]| {
        let mut result = Vec::new();
        super::lookup_pinned(&pin, "find", "target", args, &mut result)?;
        Ok::<_, String>(String::from_utf8(result).unwrap())
    };
    let hits = find(&["--path".into(), "b.py".into(), "--limit".into(), "1".into()]).unwrap();
    assert_eq!(hits, filtered);
    for option in ["--snapshot", "--repo", "--state"] {
        assert!(find(&[option.into(), "other".into()]).is_err());
    }
    assert!(find(&["--limit=201".into()]).unwrap_err().contains("200"));

    let store = arcana_index::Store::new(&root);
    let manifest = store.load_snapshot(&fixture.snapshot).unwrap();
    let languages = manifest.languages.unwrap();
    let files = languages[0].files.as_ref().unwrap();
    let damage = |path: &str| {
        let object = &files.iter().find(|f| f.path == path).unwrap().object_id;
        fs::write(store.object_path(object), b"corrupt").unwrap();
    };
    damage("a.py");
    assert_eq!(
        find(&["--path".into(), "b.py".into(), "--limit".into(), "1".into()]).unwrap(),
        filtered
    );
    damage("b.py");
    assert!(find(&[]).is_err());
}

#[test]
fn pinned_node_queries_neither_create_nor_consume_mutable_lookup_files() {
    let fixture = Fixture::new();
    let repo = fixture.repository.to_str().unwrap();
    let cache = fixture.repository.join(".warlock/arcana/v2/lookup-index");
    let find = || {
        let (code, text, error) = invoke([
            "find",
            "pkg.target",
            "--repo",
            repo,
            "--snapshot",
            &fixture.snapshot,
        ]);
        assert_eq!(code, 0, "{error}");
        assert!(text.contains(&fixture.target));
        text
    };
    let first = find();
    assert!(!cache.exists());
    fs::create_dir(&cache).unwrap();
    let name = fixture.snapshot.strip_prefix("sha256:").unwrap();
    let stale = cache.join(format!("{name}.bin"));
    fs::write(&stale, b"untrusted").unwrap();
    assert_eq!(find(), first);
    let (code, _, error) = invoke(["show", "pkg.target", "--repo", repo, "--no-refresh"]);
    assert_eq!(code, 0, "{error}");
    assert_eq!(fs::read(stale).unwrap(), b"untrusted");
}
