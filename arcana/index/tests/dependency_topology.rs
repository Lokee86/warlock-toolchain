#[path = "support/graph.rs"]
mod graph;
mod support;

use arcana_index::Store;

use graph::{
    edge, incremental_analysis, node, publish_language, publish_named_language, unresolved,
    unresolved_candidate, write_file, write_language_file,
};
use support::TestDirectory;

#[test]
fn python_stages_transitive_callers_but_only_emits_direct_dependents() {
    let directory = TestDirectory::new("dependency-scope");
    let store = Store::new(&directory.path);
    let files = vec![
        write_file(
            &store,
            "a.py",
            vec![
                node("node-a", "a.py"),
                node("node-a-child", "a.py"),
                edge("node-a", "node-a-child", "contains", "a.py"),
            ],
        ),
        write_file(
            &store,
            "b.py",
            vec![
                node("node-b", "b.py"),
                edge("node-b", "node-a", "calls", "b.py"),
            ],
        ),
        write_file(
            &store,
            "c.py",
            vec![
                node("node-c", "c.py"),
                edge("node-c", "node-b", "calls", "c.py"),
            ],
        ),
        write_file(
            &store,
            "d.py",
            vec![
                node("node-d", "d.py"),
                unresolved("node-d", "missing-target", "d.py"),
            ],
        ),
        write_file(
            &store,
            "e.py",
            vec![
                node("node-e", "e.py"),
                unresolved("node-e", "builtin-target", "e.py"),
            ],
        ),
    ];
    let store = publish_language(&store, files);

    let scope = store.incremental_scope("python", &["a.py".into()]).unwrap();
    assert!(!scope.full_required);
    assert_eq!(scope.emit, vec!["a.py", "b.py"]);
    assert_eq!(scope.context, vec!["a.py", "b.py", "c.py"]);

    for path in ["b.py", "d.py", "e.py"] {
        assert!(
            !store
                .direct_changes_require_full("python", &[path.into()])
                .unwrap(),
            "{path} should be decided after scoped analysis"
        );
    }
    assert!(
        store
            .direct_changes_require_full("python", &["missing.py".into()])
            .unwrap()
    );
}

#[test]
fn typescript_scope_follows_transitive_forward_context() {
    let directory = TestDirectory::new("dependency-scope-ts-transitive");
    let store = Store::new(&directory.path);
    let store = publish_named_language(
        &store,
        "typescript",
        vec![
            write_language_file(
                &store,
                "typescript",
                "a.ts",
                vec![
                    node("node-a", "a.ts"),
                    edge("node-a", "node-b", "calls", "a.ts"),
                ],
            ),
            write_language_file(
                &store,
                "typescript",
                "b.ts",
                vec![
                    node("node-b", "b.ts"),
                    edge("node-b", "node-c", "calls", "b.ts"),
                ],
            ),
            write_language_file(&store, "typescript", "c.ts", vec![node("node-c", "c.ts")]),
            write_language_file(
                &store,
                "typescript",
                "unrelated.ts",
                vec![node("node-u", "unrelated.ts")],
            ),
        ],
    );

    // Transitive forward context (`a.ts -> b.ts -> c.ts`): unlike the
    // one-hop Python forward scope, `c.ts` must be staged for scoped analysis.
    let scope = store
        .incremental_scope("typescript", &["a.ts".into()])
        .unwrap();
    assert!(!scope.full_required);
    assert_eq!(scope.emit, vec!["a.ts"]);
    assert_eq!(scope.context, vec!["a.ts", "b.ts", "c.ts"]);
    assert!(!scope.context.contains(&"unrelated.ts".to_string()));
}

#[test]
fn go_scope_follows_transitive_forward_context() {
    let directory = TestDirectory::new("dependency-scope-go-transitive");
    let store = Store::new(&directory.path);
    let store = publish_named_language(
        &store,
        "go",
        vec![
            write_language_file(
                &store,
                "go",
                "pkg/a.go",
                vec![
                    node("node-a", "pkg/a.go"),
                    edge("node-a", "node-b", "calls", "pkg/a.go"),
                ],
            ),
            write_language_file(
                &store,
                "go",
                "pkg/b.go",
                vec![
                    node("node-b", "pkg/b.go"),
                    edge("node-b", "node-c", "calls", "pkg/b.go"),
                ],
            ),
            write_language_file(&store, "go", "pkg/c.go", vec![node("node-c", "pkg/c.go")]),
        ],
    );

    let scope = store.incremental_scope("go", &["pkg/a.go".into()]).unwrap();
    assert!(!scope.full_required);
    // Go re-emits direct forward targets: reference artifacts live in the
    // declaring file and must be regenerated when a referrer changes.
    assert_eq!(scope.emit, vec!["pkg/a.go", "pkg/b.go"]);
    assert_eq!(scope.context, vec!["pkg/a.go", "pkg/b.go", "pkg/c.go"]);
}

#[test]
fn additions_fail_closed_on_matching_unresolved_candidates() {
    let directory = TestDirectory::new("dependency-scope-additions");
    let store = Store::new(&directory.path);
    let store = publish_named_language(
        &store,
        "typescript",
        vec![
            write_language_file(
                &store,
                "typescript",
                "src/app.ts",
                vec![
                    node("node-a", "src/app.ts"),
                    unresolved_candidate("node-a", "missing-target", "src/app.ts", "./new"),
                ],
            ),
            write_language_file(
                &store,
                "typescript",
                "src/lib.ts",
                vec![
                    node("node-l", "src/lib.ts"),
                    unresolved_candidate("node-l", "missing-target", "src/lib.ts", "react"),
                ],
            ),
        ],
    );

    // A file resolving a pending relative import must fail closed.
    let scope = store
        .incremental_scope_with_additions("typescript", &[], &["src/new.ts".into()])
        .unwrap();
    assert!(scope.full_required);

    // An unrelated addition stays incremental: `react` is an external
    // package, not a repository path suffix.
    let scope = store
        .incremental_scope_with_additions("typescript", &[], &["src/feature/widget.ts".into()])
        .unwrap();
    assert!(!scope.full_required);
}

#[test]
fn go_addition_fails_closed_on_matching_unresolved_import() {
    let directory = TestDirectory::new("dependency-scope-go-additions");
    let store = Store::new(&directory.path);
    let store = publish_named_language(
        &store,
        "go",
        vec![write_language_file(
            &store,
            "go",
            "pkg/a.go",
            vec![
                node("node-a", "pkg/a.go"),
                unresolved_candidate(
                    "node-a",
                    "missing-target",
                    "pkg/a.go",
                    "example.com/repo/internal/newpkg",
                ),
            ],
        )],
    );

    // A file in the unresolved package directory fails closed.
    let scope = store
        .incremental_scope_with_additions("go", &[], &["internal/newpkg/foo.go".into()])
        .unwrap();
    assert!(scope.full_required);

    // Unrelated package additions stay incremental.
    let scope = store
        .incremental_scope_with_additions("go", &[], &["internal/otherpkg/foo.go".into()])
        .unwrap();
    assert!(!scope.full_required);
}

#[test]
fn resolved_relationship_topology_is_accepted_but_sensitive_unresolved_is_not() {
    let directory = TestDirectory::new("topology");
    let store = Store::new(&directory.path);
    let store = publish_language(
        &store,
        vec![
            write_file(
                &store,
                "a.py",
                vec![
                    node("node-a", "a.py"),
                    edge("node-a", "node-x", "calls", "a.py"),
                ],
            ),
            write_file(&store, "x.py", vec![node("node-x", "x.py")]),
        ],
    );

    let existing = incremental_analysis("node-x");
    assert!(
        !store
            .requires_full_analysis("python", &["a.py".into()], &existing)
            .unwrap()
    );

    let mut resolved = incremental_analysis("node-x");
    let arcana_index::FactRecord::Edge(edge) = &mut resolved.records[1] else {
        unreachable!()
    };
    edge.relation = "references".into();
    assert!(
        !store
            .requires_full_analysis("python", &["a.py".into()], &resolved)
            .unwrap()
    );

    let mut sensitive = incremental_analysis("node-x");
    sensitive.records[1] = unresolved("node-a", "ambiguous-target", "a.py");
    assert!(
        store
            .requires_full_analysis("python", &["a.py".into()], &sensitive)
            .unwrap()
    );
}
