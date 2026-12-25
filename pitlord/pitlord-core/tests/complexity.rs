use pitlord_core::compute_cyclomatic_complexity as cc;

#[test]
fn non_decision_tokens_do_not_inflate_the_score() {
    for (ext, source) in [
        ("py", "def read(case):\n    return case.value, case.case\n"),
        (
            "rs",
            "fn f(cb: impl for<'a> Fn(&'a str)) { let _ = &&cb; let _ = || 1; }",
        ),
        (
            "rs",
            "fn f() { macro_rules! m { () => {1}; } let _ = m!(); }",
        ),
        ("js", "function f() {return /foo|if|bar/.test('foo')}"),
        (
            "ts",
            "function f<T>(x?: T extends string ? T : number, y?: number) { return x; }",
        ),
        ("tsx", "const f = (x?: string) => <div>if and ? {x}</div>"),
        ("kt", "fun f(x: String?): String? = x"),
        ("rb", "def f\n  :if\nend"),
        ("cs", "class C { string? F(string? x) => x; }"),
        ("java", "class F { void f(List<?> items) {} }"),
        ("cpp", "int f(int&& x) { return x; }"),
        ("go", "package p\nfunc f() string { return `if x && y` }"),
        ("gd", "func f():\n    # if while for\n    return \"if\"\n"),
    ] {
        assert_eq!(cc(source, ext), 1, "{ext}: {source}");
    }
}

#[test]
fn decisions_inside_executable_expressions_count() {
    for (ext, source, expected) in [
        ("py", "def f(x):\n    return f'{1 if x else 0}'", 2),
        (
            "py",
            "def f(xs):\n    return [x for x in xs if x and x.ok]",
            4,
        ),
        (
            "py",
            "def f(x):\n    match x:\n        case 1: return 1\n        case _: return 0",
            2,
        ),
        (
            "py",
            "def f(x):\n    match x:\n        case case if case.ok: return case",
            2,
        ),
        ("js", "function f(x) {return `${x ? 1 : 0}`}", 2),
        (
            "ts",
            "function f(x?:boolean) { return x && ready() ? 1 : 0; }",
            3,
        ),
        (
            "tsx",
            "const f = (x?: boolean) => <div>{x ? 1 : 0}</div>",
            2,
        ),
        ("rs", "fn f(x:Option<i32>) -> Option<i32> { Some(x?+1) }", 2),
        (
            "rs",
            "fn f(x:Option<i32>) { let Some(y)=x else {return}; if y>1 {return} }",
            3,
        ),
        (
            "rs",
            "fn f(x:bool) -> i32 { match x { true => 1, false => 0 } }",
            2,
        ),
        ("rs", "fn f(x:bool) -> i32 { if x { return 1; } 0 }", 2),
        (
            "rs",
            "fn f(x:i32) {match x { n if n>1 && n<9 => (), _ => () }}",
            4,
        ),
        (
            "go",
            "package p\nfunc f(x int) { for x>0 { if x==2 || x==1 { return }; x-- } }",
            4,
        ),
        (
            "go",
            "package p\nfunc f(x int) { switch x {case 2: return; default: return} }",
            2,
        ),
        ("kt", "fun f(x: Int?) = when(x) { 1 -> 2; else -> 0 }", 2),
        (
            "kt",
            "fun f() = try { read() } catch (e: Exception) { 0 }",
            2,
        ),
        (
            "gd",
            "func f(a,b):\n    if a and b:\n        return 1\n    elif b:\n        return 2\n    return 3\n",
            4,
        ),
        (
            "rb",
            "def f(x)\n  return 1 unless x && x.ok?\n  x ? 2 : 3\nend",
            4,
        ),
        (
            "cs",
            "class F { int F1(int? x) { return x == null ? 1 : 2; } }",
            2,
        ),
        (
            "java",
            "class F { int f(int x) { switch(x) {case 0: return 1; default: return 2;} } }",
            2,
        ),
        (
            "c",
            "int f(int x) { switch(x) {case 0: return 1; default: return 2;} }",
            2,
        ),
        (
            "cpp",
            "int f(int&& x) { if (x && valid()) return 1; return 0; }",
            3,
        ),
        (
            "ls",
            "If test And ready Then ' if then\nElseIf wait Then\nEnd If",
            4,
        ),
    ] {
        assert_eq!(cc(source, ext), expected, "{ext}: {source}");
    }
}

#[test]
fn nested_declarations_and_closures_own_their_decisions() {
    assert_eq!(
        cc(
            "def main(xs):\n    sort(xs, key=lambda x: x.key)\n    if xs: return xs\n",
            "py"
        ),
        2
    );
    for (ext, source) in [
        (
            "py",
            "def f(a):\n    def g(x):\n        return x if x else 0\n    if a: return g(a)",
        ),
        (
            "rs",
            "fn f(a: bool) { fn g(x: bool) {if x {}} let h = || { if a {} }; if a { h(); }}",
        ),
        (
            "ts",
            "function f(a: boolean) { const g = (x: boolean) => x ? 1 : 0; if (a) g(a); }",
        ),
        (
            "go",
            "package p\nfunc f(a bool) {g := func(){if a {return}}; if a {g()}}",
        ),
    ] {
        assert_eq!(cc(source, ext), 2, "{ext}: {source}");
    }
}

#[test]
fn lotusscript_accepts_trailing_backslashes_and_doubled_quotes() {
    let source = r#"path = "C:\"
If exists Then Print "a ""If"" b"
End If"#;
    for ext in ["ls", "lss"] {
        assert_eq!(cc("s = \"C:\\\"\nIf exists Then run\nEnd If", ext), 2);
        assert_eq!(cc(source, ext), 2);
    }
}

#[test]
fn ruby_blocks_do_not_own_the_enclosing_method_decisions() {
    for block in ["do |x| if x then work end end", "{ |x| work if x }"] {
        let source = format!("def f(xs)\n  xs.each {block}\n  return if done\nend");
        assert_eq!(cc(&source, "rb"), 2, "{block}");
    }
}

#[test]
fn blood_functions_score_decisions() {
    for (source, expected) in [
        ("fn f(x: i64) -> i64 { if x > 0 { return 1; } 0 }", 2),
        ("fn f(x: i64) -> i64 { match x { 1 => 1, _ => 0 } }", 2),
        (
            "fn f(x: i64) -> i64 { match x { 1 => 1, 2 => 2, _ => 0 } }",
            3,
        ),
        ("fn f() -> i64 fails { E } { g()? }", 2),
        ("fn f() -> i64 { try { g() } catch { _ => 0 } }", 2),
        (
            "fn f() -> i64 { try { g() } catch { Err(e) => 1, _ => 0 } }",
            3,
        ),
        (
            "fn f(a: bool, b: bool, c: bool) -> i64 { if a && b || c { return 1; } 0 }",
            4,
        ),
        ("fn f(x: Option<i64>) -> i64 { let v = x ?? 0; v }", 2),
        (
            "fn f(o: Option<i64>) -> i64 { let .Some(v) = o else { return 0 }; v }",
            2,
        ),
        ("fn f(xs: [i64]) -> i64 { for x in xs { } 0 }", 2),
        ("fn f(a: i64, b: i64) -> bool { a == b }", 1),
        ("fn f() -> str { \"a && b || c\" }", 1),
    ] {
        assert_eq!(cc(source, "blood"), expected, "{source}");
    }
}

#[test]
fn blood_closures_and_tests_own_their_decisions() {
    // A nested closure's `if` belongs to the closure, not the outer fn.
    let source = concat!(
        "fn f(xs: [i64]) -> i64 {\n",
        "    let g = |x: i64| if x > 0 { 1 } else { 0 }\n",
        "    if xs.len() > 0 { 1 } else { 0 }\n",
        "}\n",
    );
    assert_eq!(cc(source, "blood"), 2);
    // A `test` body is its own callable scope.
    let source = "test \"works\" { if ok { pass() } }\n";
    assert_eq!(cc(source, "blood"), 2);
}

#[test]
fn blood_graph_spans_score_the_matching_function() {
    let root =
        std::env::temp_dir().join(format!("pitlord-blood-complexity-{}", std::process::id()));
    let source = concat!(
        "namespace demo;\n",
        "\n",
        "fn flat(x: i64) -> i64 { x }\n",
        "\n",
        "fn branched(x: i64) -> i64 {\n",
        "    if x > 0 { return 1; }\n",
        "    match x { 1 => 1, _ => 0 }\n",
        "}\n",
    );
    let dir = root.join("src");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.blood"), source).unwrap();
    let node = |name: &str, start: u32, end: u32| pitlord_core::Node {
        kind: "function".to_owned(),
        path: "src/a.blood".to_owned(),
        name: name.to_owned(),
        identity: format!("demo.{name}"),
        span: Some(pitlord_core::Span {
            path: "src/a.blood".to_owned(),
            start_line: start,
            start_column: 0,
            end_line: end,
            end_column: 1,
        }),
        ..Default::default()
    };
    let graph = pitlord_core::Graph {
        sources: vec![node("flat", 3, 3), node("branched", 5, 8)],
        ..Default::default()
    };
    let results = pitlord_core::measure_graph_complexity(&graph, &root, "");
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(
        results
            .iter()
            .map(|m| (m.symbol.as_str(), m.complexity))
            .collect::<Vec<_>>(),
        [("flat", 1), ("branched", 3)]
    );
}
