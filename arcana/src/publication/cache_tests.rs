use super::fixtures::*;
use super::*;

#[test]
fn query_pin_reuses_one_verified_handle_and_releases_it() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let shared = write_object(
        root,
        None,
        None,
        vec![node(
            &sha_id("repo"),
            "repository",
            ".lexicon-repository",
            "repo",
        )],
    );
    let content = sha_id("content");
    let object = write_object(
        root,
        Some("src/a.go"),
        Some(&content),
        vec![node(&sha_id("node"), "function", "src/a.go", "entry")],
    );
    let snapshot = write_snapshot(root, "revision", &shared, &content, &object);
    drop(publish(root, &snapshot, false, false, || Ok(())).unwrap());

    let plain = pin(root, None).unwrap();
    assert!(plain.validated.lock().unwrap().is_none());
    drop(plain);
    let selected = pin_for_query(root, None).unwrap();
    assert!(selected.validated.lock().unwrap().is_some());
    let graph_manifest = selected.graph.join("graph.manifest");
    let moved = selected.graph.join("graph.manifest.saved");
    fs::rename(&graph_manifest, &moved).unwrap();
    assert!(
        pin_for_query(root, None).is_err(),
        "new readers must validate"
    );
    let session = selected.protocol().unwrap();
    assert!(selected.validated.lock().unwrap().is_none());
    assert_eq!(session.handle_line(r#"{"op":"stats"}"#)["ok"], true);
    assert!(
        selected.protocol().is_err(),
        "a second session must reopen and validate"
    );
    drop(session);
    fs::rename(&moved, &graph_manifest).unwrap();
    drop(selected);
    let guard = reclamation_guard(root).unwrap();
    drop(guard);
}
