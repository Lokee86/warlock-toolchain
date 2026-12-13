use std::time::{SystemTime, UNIX_EPOCH};

use crate::{AdapterHost, Lexicon};

use super::*;

fn temp_repo(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("lexicon-interstack-proof-{label}-{nonce}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn interstack_proof_reuses_on_comment_edit_and_refreshes_on_contract_edit() {
    let root = temp_repo("noop-and-contract");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n",
    )
    .unwrap();

    let languages = vec!["python".to_owned()];
    let (lex, init_report) =
        Lexicon::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (_, init_manifest) = lex.store().current().unwrap();
    let init_interstack_id = init_manifest
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();
    assert!(!init_report.snapshot_id.is_empty());

    // Comment-only edit in a non-interstack file must prove no-op and reuse
    // the exact same immutable interstack object ID.
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n# trailing comment\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (_, after_comment) = lex.store().current().unwrap();
    assert_eq!(
        after_comment
            .language("interstack")
            .unwrap()
            .shared_object_id,
        init_interstack_id
    );

    // Adding a real interstack contract (env config read) must fail closed
    // and publish a new interstack object containing the config contract.
    fs::write(
        repo.join("helper.py"),
        "import os\ndef compute(x):\n    mode = os.getenv('APP_MODE')\n    return x + 1\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (_, after_contract) = lex.store().current().unwrap();
    let new_interstack_id = after_contract
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();
    assert_ne!(new_interstack_id, init_interstack_id);
    let obj = lex.store().load_object(&new_interstack_id).unwrap();
    assert!(
        obj.records.iter().any(|record| matches!(
            record,
            crate::FactRecord::Edge(edge) if edge.relation == "reads-config"
        )),
        "expected reads-config edge after contract edit"
    );

    let _ = fs::remove_dir_all(root);
}

#[test]
fn interstack_proof_reuses_when_unchanged_signaling_dependent_is_reemitted() {
    let root = temp_repo("signaling-dependent");
    let repo = root.join("repo");
    let adapters = root.join("adapters");
    fs::create_dir_all(&repo).unwrap();
    fs::create_dir_all(&adapters).unwrap();
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n",
    )
    .unwrap();
    fs::write(
        repo.join("service.py"),
        "import os\nfrom helper import compute\n\ndef run(x):\n    mode = os.getenv('APP_MODE')\n    return compute(x)\n",
    )
    .unwrap();

    let languages = vec!["python".to_owned()];
    let (lex, _) =
        Lexicon::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (_, init_manifest) = lex.store().current().unwrap();
    let init_interstack_id = init_manifest
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();

    // Simulate `service.py` (which has interstack signals) having a new object_id
    // after reverse-dependent re-emission while its source content_id and nodes
    // are identical, alongside a comment edit in `helper.py`.
    fs::write(
        repo.join("helper.py"),
        "def compute(x):\n    return x + 1\n# harmless comment\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (_, after_edit) = lex.store().current().unwrap();
    assert_eq!(
        after_edit.language("interstack").unwrap().shared_object_id,
        init_interstack_id
    );

    let _ = fs::remove_dir_all(root);
}
