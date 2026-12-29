#[path = "../index/tests/support/mod.rs"]
mod support;

use arcana::managed::Arcana;
use arcana_index::AdapterHost;
use std::fs;
use support::{TestDirectory, scan_adapter::write};

#[test]
fn java_method_edit_keeps_shared_object_stable() {
    let root = TestDirectory::new("java-extended-incremental");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(repo.join("src/demo")).unwrap();
    fs::create_dir_all(&adapters).unwrap();

    fs::write(
        repo.join("src/demo/Helper.java"),
        "package demo;\n\npublic class Helper {\n    public int compute(int x) { return x + 1; }\n    public static int util(int x) { return x * 2; }\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/demo/App.java"),
        "package demo;\n\nimport static demo.Helper.util;\nimport java.util.function.IntUnaryOperator;\n\npublic class App {\n    private final Helper helper = new Helper();\n\n    public int run(int x) {\n        var local = new Helper();\n        IntUnaryOperator fn = Helper::util;\n        return helper.compute(x) + this.helper.compute(x) + local.compute(x) + util(x);\n    }\n}\n",
    )
    .unwrap();

    // Incremental scan: comment edit & adding a new parameterized method keep shared_object_id stable
    let languages = vec!["java".to_owned()];
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (_, before) = lex.store().current().unwrap();
    let before_shared = before.language("java").unwrap().shared_object_id.clone();
    let before_interstack = before
        .language("interstack")
        .unwrap()
        .shared_object_id
        .clone();

    fs::write(
        repo.join("src/demo/Helper.java"),
        "package demo;\n\npublic class Helper {\n    public int compute(int x) { return x + 1; }\n    public static int util(int x) { return x * 2; }\n}\n// trailing comment\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (_, after_comment) = lex.store().current().unwrap();
    assert_eq!(
        after_comment.language("java").unwrap().shared_object_id,
        before_shared
    );
    assert_eq!(
        after_comment
            .language("interstack")
            .unwrap()
            .shared_object_id,
        before_interstack
    );

    fs::write(
        repo.join("src/demo/Helper.java"),
        "package demo;\n\npublic class Helper {\n    public int compute(int x) { return x + 1; }\n    public static int util(int x) { return x * 2; }\n    public int extra(int a, String b) { return a; }\n}\n",
    )
    .unwrap();
    lex.scan().unwrap();
    let (_, after_method) = lex.store().current().unwrap();
    assert_eq!(
        after_method.language("java").unwrap().shared_object_id,
        before_shared
    );
}

#[test]
fn python_method_edit_keeps_shared_object_stable() {
    let root = TestDirectory::new("python-param-ownership");
    let repo = root.path.join("repo");
    let adapters = root.path.join("adapters");
    fs::create_dir_all(&adapters).unwrap();
    write(
        &repo,
        "helper.py",
        "def compute(value):\n    return value + 1\n",
    );
    write(
        &repo,
        "caller.py",
        "from helper import compute\n\ndef run(x):\n    return compute(x)\n",
    );

    let languages = vec!["python".to_owned()];
    let (lex, _) =
        Arcana::initialize_with_host_and_languages(&repo, AdapterHost::new(&adapters), &languages)
            .unwrap();
    let (_, before) = lex.store().current().unwrap();
    let before_shared = before.language("python").unwrap().shared_object_id.clone();

    write(
        &repo,
        "helper.py",
        "def compute(value):\n    return value + 1\n\ndef extra(a, b):\n    return a + b\n",
    );
    lex.scan().unwrap();
    let (_, after) = lex.store().current().unwrap();
    assert_eq!(
        after.language("python").unwrap().shared_object_id,
        before_shared,
        "adding a parameterized function must not mutate the shared CAS object"
    );
}
