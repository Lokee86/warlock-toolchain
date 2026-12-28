use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use arcana::managed::Arcana;
use arcana_index::{AdapterHost, FactRecord};

fn temp_dir(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("lexicon-interstack-oracle-{label}-{nonce}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Loads the canonicalized interstack fact records from `lex` and compares them
/// against a completely fresh `Arcana::initialize` on a clean copy of `repo`.
fn assert_interstack_matches_fresh_full(
    lex: &Arcana,
    repo: &Path,
    adapters: &Path,
    languages: &[String],
    stage: &str,
) -> (String, Vec<FactRecord>) {
    let (_, inc_manifest) = lex.store().current().unwrap();
    let inc_entry = inc_manifest
        .language("interstack")
        .expect("interstack entry present after incremental scan");
    let inc_obj = lex
        .store()
        .load_object(&inc_entry.shared_object_id)
        .unwrap();

    let fresh_root = temp_dir(&format!("fresh-{stage}"));
    let fresh_repo = fresh_root.join("repo");
    copy_source_tree(repo, &fresh_repo);
    let (fresh_lex, _) = Arcana::initialize_with_host_and_languages(
        &fresh_repo,
        AdapterHost::new(adapters),
        languages,
    )
    .unwrap();
    let (_, fresh_manifest) = fresh_lex.store().current().unwrap();
    let fresh_entry = fresh_manifest
        .language("interstack")
        .expect("interstack entry present after fresh full scan");
    let fresh_obj = fresh_lex
        .store()
        .load_object(&fresh_entry.shared_object_id)
        .unwrap();

    assert_eq!(
        inc_entry.shared_object_id, fresh_entry.shared_object_id,
        "stage `{stage}`: incremental interstack shared_object_id diverged from fresh full scan"
    );
    assert_eq!(
        inc_obj.records, fresh_obj.records,
        "stage `{stage}`: incremental interstack records diverged from fresh full scan"
    );

    let _ = fs::remove_dir_all(fresh_root);
    (inc_entry.shared_object_id.clone(), inc_obj.records)
}

fn copy_source_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == ".lexicon" || name == ".warlock" || name == ".git" {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if entry.file_type().unwrap().is_dir() {
            copy_source_tree(&from, &to);
        } else {
            fs::copy(&from, &to).unwrap();
        }
    }
}

#[test]
fn interstack_delta_oracle_covers_comments_constants_spans_add_remove_rename() {
    let root = temp_dir("python-oracle");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();

    fs::write(
        repo.join("constants.py"),
        "ENV_KEY = 'INITIAL_MODE'\nPACKET_PING = 'packet_ping'\n",
    )
    .unwrap();
    fs::write(
        repo.join("consumer.py"),
        "import os\nfrom constants import ENV_KEY\n\ndef read_mode():\n    return os.getenv(ENV_KEY)\n",
    )
    .unwrap();
    fs::write(repo.join("plain.py"), "def add(a, b):\n    return a + b\n").unwrap();

    let languages = vec!["python".to_owned()];
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (init_id, init_records) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "init");
    assert!(
        init_records.iter().any(|r| matches!(
            r,
            FactRecord::Node(n) if n.kind == "config-key" && n.name == "INITIAL_MODE"
        )),
        "expected INITIAL_MODE config key on init"
    );

    // 1. Unchanged scan reuses exact interstack object.
    lex.scan().unwrap();
    let (unchanged_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "unchanged");
    assert_eq!(unchanged_id, init_id);

    // Well-formed JSON can still lose an unchanged file's contributions.
    let proof_path = lex
        .store()
        .root()
        .join("interstack-proofs")
        .join(format!("{}.json", init_id.strip_prefix("sha256:").unwrap()));
    let mut damaged: serde_json::Value =
        serde_json::from_slice(&fs::read(&proof_path).unwrap()).unwrap();
    assert!(
        damaged
            .as_object_mut()
            .unwrap()
            .remove("contributions")
            .is_some()
    );
    fs::write(&proof_path, serde_json::to_vec(&damaged).unwrap()).unwrap();
    fs::write(
        repo.join("plain.py"),
        "import os\ndef add(a, b):\n    return os.getenv('OTHER')\n",
    )
    .unwrap();
    lex.scan().unwrap();
    assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "partial-proof");
    fs::write(repo.join("plain.py"), "def add(a, b):\n    return a + b\n").unwrap();
    lex.scan().unwrap();

    // 2. Repeated EOF comments on non-signaling file reuse exact interstack object.
    fs::write(
        repo.join("plain.py"),
        "def add(a, b):\n    return a + b\n# comment 1\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (plain_comment_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "plain-comment");
    assert_eq!(plain_comment_id, init_id);

    // 3. EOF comment on a SIGNALING file (`consumer.py`) must ALSO reuse exact interstack object!
    fs::write(
        repo.join("consumer.py"),
        "import os\nfrom constants import ENV_KEY\n\ndef read_mode():\n    return os.getenv(ENV_KEY)\n# trailing comment\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (sig_comment_id, _) = assert_interstack_matches_fresh_full(
        &lex,
        &repo,
        &adapters,
        &languages,
        "signaling-comment",
    );
    assert_eq!(sig_comment_id, init_id);

    // 4. Changing a global constant (`ENV_KEY`) must propagate via reverse-reference
    //    lookup to `consumer.py` and match fresh full analysis byte-for-byte.
    fs::write(
        repo.join("constants.py"),
        "ENV_KEY = 'UPDATED_MODE'\nPACKET_PING = 'packet_ping'\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (const_id, const_records) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "constant-change");
    assert_ne!(const_id, init_id);
    assert!(
        const_records.iter().any(|r| matches!(
            r,
            FactRecord::Node(n) if n.kind == "config-key" && n.name == "UPDATED_MODE"
        )),
        "expected UPDATED_MODE config key after constant propagation"
    );
    assert!(
        !const_records.iter().any(|r| matches!(
            r,
            FactRecord::Node(n) if n.kind == "config-key" && n.name == "INITIAL_MODE"
        )),
        "stale INITIAL_MODE config key must be removed"
    );

    // 5. Altered callable span (inserting lines above `read_mode`) must update spans identically.
    fs::write(
        repo.join("consumer.py"),
        "import os\nfrom constants import ENV_KEY\n\n# shifted\n# shifted\ndef read_mode():\n    return os.getenv(ENV_KEY)\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (span_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "span-shift");
    assert_ne!(span_id, const_id);

    // 6. Add non-signaling file -> exact reuse.
    fs::write(repo.join("added_plain.py"), "VALUE = 42\n").unwrap();
    lex.scan().unwrap();
    let (add_plain_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "add-plain");
    assert_eq!(add_plain_id, span_id);

    // 7. Add signaling file -> scoped update matching full.
    fs::write(
        repo.join("added_sig.py"),
        "import os\ndef extra():\n    return os.getenv('EXTRA_FLAG')\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (add_sig_id, add_sig_records) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "add-sig");
    assert_ne!(add_sig_id, span_id);
    assert!(add_sig_records.iter().any(|r| matches!(
        r,
        FactRecord::Node(n) if n.kind == "config-key" && n.name == "EXTRA_FLAG"
    )));

    // 8. Rename signaling file -> scoped update matching full.
    fs::rename(repo.join("added_sig.py"), repo.join("renamed_sig.py")).unwrap();
    lex.scan().unwrap();
    let (rename_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "rename-sig");
    assert_ne!(rename_id, add_sig_id);

    // 9. Remove signaling file -> scoped update matching full (back to `span_id`).
    fs::remove_file(repo.join("renamed_sig.py")).unwrap();
    lex.scan().unwrap();
    let (remove_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "remove-sig");
    assert_eq!(remove_id, span_id);

    // Conflicting constants leave no resolved key. Keep an independent signal
    // so that this intermediate snapshot still has a proof for the next scan.
    fs::write(
        repo.join("anchor.py"),
        "import os\nmode = os.getenv('ANCHOR')\n",
    )
    .unwrap();
    // Removing a provider and changing another in one scan invalidates the
    // untouched consumer against the final set of constants.
    fs::write(repo.join("alternate.py"), "ENV_KEY = 'ALTERNATE_MODE'\n").unwrap();
    lex.scan().unwrap();
    assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "two-providers");
    fs::remove_file(repo.join("alternate.py")).unwrap();
    fs::write(repo.join("constants.py"), "ENV_KEY = 'FINAL_MODE'\n").unwrap();
    lex.scan().unwrap();
    let (_, records) = assert_interstack_matches_fresh_full(
        &lex,
        &repo,
        &adapters,
        &languages,
        "replace-providers",
    );
    assert!(records.iter().any(|r| matches!(
        r,
        FactRecord::Node(n) if n.kind == "config-key" && n.name == "FINAL_MODE"
    )));

    let _ = fs::remove_dir_all(root);
}

#[test]
fn interstack_delta_oracle_http_provider_propagation_and_corrupt_proof_fail_closed() {
    let root = temp_dir("http-and-corrupt");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();

    fs::write(
        repo.join("routes.py"),
        "def users_endpoint_url():\n    return '/api/v1/users'\n",
    )
    .unwrap();
    fs::write(
        repo.join("client.py"),
        "import requests\nfrom routes import users_endpoint_url\n\ndef fetch_users():\n    return requests.get(users_endpoint_url())\n",
    )
    .unwrap();

    let languages = vec!["python".to_owned()];
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (init_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "http-init");

    // Change HTTP provider route -> must propagate to client.py via `used_http_providers`.
    fs::write(
        repo.join("routes.py"),
        "def users_endpoint_url():\n    return '/api/v2/users'\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (updated_id, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "http-update");
    assert_ne!(updated_id, init_id);

    // Corrupt the persisted proof file -> must fail closed and still produce exact full parity.
    let hex = updated_id.strip_prefix("sha256:").unwrap();
    let proof_file = lex
        .store()
        .root()
        .join("interstack-proofs")
        .join(format!("{hex}.json"));
    assert!(proof_file.exists(), "expected proof file to exist");
    fs::write(&proof_file, b"{corrupt json").unwrap();

    fs::write(
        repo.join("client.py"),
        "import requests\nfrom routes import users_endpoint_url\n\ndef fetch_users():\n    return requests.get(users_endpoint_url())\n# comment\n",
    )
    .unwrap();
    lex.scan().unwrap();
    assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "corrupt-proof");

    let _ = fs::remove_dir_all(root);
}

#[test]
fn gc_prunes_orphaned_interstack_proofs_and_retains_current() {
    let root = temp_dir("gc-proofs");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();

    fs::write(
        repo.join("app.py"),
        "import os\ndef run():\n    return os.getenv('FIRST_KEY')\n",
    )
    .unwrap();
    let languages = vec!["python".to_owned()];
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (_, first_manifest) = lex.store().current().unwrap();
    let first_id = first_manifest
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();

    fs::write(
        repo.join("app.py"),
        "import os\ndef run():\n    return os.getenv('SECOND_KEY')\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (_, second_manifest) = lex.store().current().unwrap();
    let second_id = second_manifest
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();
    assert_ne!(first_id, second_id);

    let proofs_dir = lex.store().root().join("interstack-proofs");
    let first_proof = proofs_dir.join(format!(
        "{}.json",
        first_id.strip_prefix("sha256:").unwrap()
    ));
    let second_proof = proofs_dir.join(format!(
        "{}.json",
        second_id.strip_prefix("sha256:").unwrap()
    ));
    assert!(first_proof.exists());
    assert!(second_proof.exists());
    let unrelated = proofs_dir.join("notes.json");
    fs::write(&unrelated, "{}").unwrap();

    // Keep only current snapshot (retain = 1) and run GC.
    let plan = lex
        .store()
        .plan_gc(arcana_index::GcOptions { keep_snapshots: 1 })
        .unwrap();
    assert_eq!(
        plan.delete_interstack_proofs,
        std::slice::from_ref(&first_id)
    );
    let preview = lex.store().execute_gc(plan.clone(), true).unwrap();
    assert_eq!(
        preview.deleted_interstack_proofs,
        plan.delete_interstack_proofs
    );
    assert!(first_proof.exists());
    let late = proofs_dir.join(format!("{}.json", "a".repeat(64)));
    fs::write(&late, "{}").unwrap();
    assert!(lex.store().execute_gc(plan.clone(), false).is_err());
    assert!(first_proof.exists() && late.exists());
    fs::remove_file(late).unwrap();
    let result = lex.store().execute_gc(plan, false).unwrap();
    assert_eq!(result.deleted_interstack_proofs, [first_id]);
    assert!(result.proof_cleanup_errors.is_empty());
    assert!(
        unrelated.exists(),
        "GC must only prune content-addressed proofs"
    );

    assert!(
        !first_proof.exists(),
        "orphaned interstack proof should be pruned by GC"
    );
    assert!(
        second_proof.exists(),
        "current interstack proof must be retained by GC"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn newly_eligible_untracked_source_requires_full_resolution() {
    let root = temp_dir("untracked-source");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    let languages = vec!["python".to_owned()];
    fs::write(repo.join(".lexiconignore"), "ignored_constants.py\n").unwrap();
    fs::write(repo.join("constants.py"), "ENV_KEY = 'FIRST'\n").unwrap();
    let reader =
        "import os\nfrom constants import ENV_KEY\ndef read():\n    return os.getenv(ENV_KEY)\n";
    fs::write(repo.join("reader.py"), reader).unwrap();
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (_, initial) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "tracked");
    let has_first = |records: &[FactRecord]| {
        records
            .iter()
            .any(|r| matches!(r, FactRecord::Node(n) if n.name == "FIRST"))
    };
    assert!(has_first(&initial));
    fs::write(repo.join("ignored_constants.py"), "ENV_KEY = 'SECOND'\n").unwrap();
    fs::write(
        repo.join("another.py"),
        "import os\ndef other():\n    return os.getenv('STABLE_MODE')\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (_, updated) = assert_interstack_matches_fresh_full(
        &lex,
        &repo,
        &adapters,
        &languages,
        "untracked-source",
    );
    assert!(!has_first(&updated));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rails_routes_follow_controller_changes_and_misses() {
    let root = temp_dir("rails");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(repo.join("config")).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    let languages = vec!["ruby".to_owned()];
    let routes = repo.join("config/routes.rb");
    let controller = repo.join("users_controller.rb");
    let route = "get '/users', to: 'users#index'\n";
    let handler = "class UsersController\n  def index\n  end\nend\n";
    fs::write(&routes, route).unwrap();
    fs::write(&controller, handler).unwrap();
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (initial, records) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "rails-init");
    assert!(
        records
            .iter()
            .any(|r| matches!(r, FactRecord::Edge(e) if e.relation == "handled-by"))
    );
    fs::write(&routes, format!("{route}# comment\n")).unwrap();
    lex.scan().unwrap();
    let (edited, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "rails-comment");
    assert_eq!(edited, initial);
    for (stage, method) in [("rails-missing", "other"), ("rails-restored", "index")] {
        fs::write(&controller, handler.replace("index", method)).unwrap();
        lex.scan().unwrap();
        let (current, _) =
            assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, stage);
        assert_eq!(current == initial, method == "index");
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_http_candidates_are_counted_once_after_refresh() {
    let root = temp_dir("http-count");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    let languages = vec!["python".to_owned()];
    let source = "import requests\ndef users_endpoint_url():\n    if flag:\n        return '/api/v1/users'\n    return '/api/v2/users'\n\ndef fetch_users():\n    return requests.get(users_endpoint_url())\n";
    fs::write(repo.join("api.py"), source).unwrap();
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (initial, _) =
        assert_interstack_matches_fresh_full(&lex, &repo, &adapters, &languages, "http-count");
    fs::write(repo.join("api.py"), format!("{source}# comment\n")).unwrap();
    lex.scan().unwrap();
    let (edited, _) = assert_interstack_matches_fresh_full(
        &lex,
        &repo,
        &adapters,
        &languages,
        "http-count-edited",
    );
    assert_eq!(edited, initial);
    fs::remove_dir_all(root).unwrap();
}
