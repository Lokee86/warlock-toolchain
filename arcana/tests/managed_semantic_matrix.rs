#[path = "../index/tests/support/mod.rs"]
mod support;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use arcana::managed::Arcana;
use arcana_index::adapters::csharp::CSharpAdapter;
use arcana_index::{AdapterHost, FindFilter, SnapshotLookup, content_id, node_id};
use serde_json::json;

use support::{TestDirectory, scan_adapter::write};

// Go uses the real packaged helper in managed_incremental_structural.
// The remaining named surfaces and generic fallback share a mixed checkout.
struct Surface {
    adapter: &'static str,
    path: &'static str,
    source: &'static str,
    symbol: &'static str,
}

const SURFACES: &[Surface] = &[
    Surface {
        adapter: "blood",
        path: "blood/model.blood",
        source: "struct BloodProbe { x: i32, }\n",
        symbol: "BloodProbe",
    },
    Surface {
        adapter: "c-family",
        path: "native/main.c",
        source: "int c_probe(void) { return 1; }\n",
        symbol: "c_probe",
    },
    Surface {
        adapter: "c-family",
        path: "native/tool.cpp",
        source: "int cpp_probe() { return 2; }\n",
        symbol: "cpp_probe",
    },
    Surface {
        adapter: "csharp",
        path: "dotnet/Matrix.cs",
        source: "public class CSharpProbe {}\n",
        symbol: "CSharpProbe",
    },
    Surface {
        adapter: "gdscript",
        path: "godot/model.gd",
        source: "extends Node\nfunc godot_probe():\n    return 1\n",
        symbol: "godot_probe",
    },
    Surface {
        adapter: "java",
        path: "jvm/JavaProbe.java",
        source: "public class JavaProbe {}\n",
        symbol: "JavaProbe",
    },
    Surface {
        adapter: "kotlin",
        path: "jvm/KotlinProbe.kt",
        source: "class KotlinProbe { fun run() {} }\n",
        symbol: "KotlinProbe",
    },
    Surface {
        adapter: "lotusscript",
        path: "domino/Probe.lss",
        source: "Public Function LotusProbe() As Integer\n    LotusProbe = 1\nEnd Function\n",
        symbol: "LotusProbe",
    },
    Surface {
        adapter: "python",
        path: "python/probe.py",
        source: "def python_probe():\n    return 1\n",
        symbol: "python_probe",
    },
    Surface {
        adapter: "ruby",
        path: "ruby/probe.rb",
        source: "def ruby_probe\n  1\nend\n",
        symbol: "ruby_probe",
    },
    Surface {
        adapter: "rust",
        path: "src/lib.rs",
        source: "pub fn rust_probe() -> u32 { 1 }\n",
        symbol: "rust_probe",
    },
    Surface {
        adapter: "typescript",
        path: "web/Matrix.ts",
        source: "export function ts_probe() { return 1; }\n",
        symbol: "ts_probe",
    },
    Surface {
        adapter: "typescript",
        path: "web/Matrix.js",
        source: "export function js_probe() { return 1; }\n",
        symbol: "js_probe",
    },
    Surface {
        adapter: "typescript",
        path: "web/Matrix.svelte",
        source: "<script lang=\"ts\">\nexport function svelte_probe() { return 1; }\n</script>\n",
        symbol: "svelte_probe",
    },
    Surface {
        adapter: "generic-ps1",
        path: "scripts/Matrix.ps1",
        source: "function Start-MatrixProbe { }\n",
        symbol: "Start-MatrixProbe",
    },
];

#[test]
fn mixed_semantic_publications_have_identical_facts_and_resolve_every_surface() {
    const CHILD_ROOT: &str = "ARCANA_SEMANTIC_MATRIX_TEST_ROOT";
    const VERIFIED: &str = "Mixed semantic matrix verified";
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        run_matrix(Path::new(&root));
        println!("{VERIFIED}");
        return;
    }
    let root = TestDirectory::new("mixed-semantic-matrix");
    let typescript = root.path.join("adapters/typescript");
    write(&typescript, "dist/cli.js", "// process fixture\n");
    let fake_node = fixture_helper(
        &typescript,
        "node",
        &fixture_stream("typescript", "function"),
    );
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "mixed_semantic_publications_have_identical_facts_and_resolve_every_surface",
            "--nocapture",
        ])
        .env(CHILD_ROOT, &root.path)
        .env("LEXICON_TYPESCRIPT_NODE", fake_node)
        .env_remove("LEXICON_TYPESCRIPT_ADAPTER")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains(VERIFIED),
        "semantic matrix subprocess failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn run_matrix(root: &Path) {
    let adapters = root.join("adapters");
    let csharp = fixture_helper(
        &adapters.join("csharp"),
        "lexicon-csharp",
        &fixture_stream("csharp", "type"),
    );
    let left_root = root.join("left/repo");
    let right_root = root.join("right/repo");
    let host = || {
        let mut host = AdapterHost::new(&adapters);
        host.register("csharp", Arc::new(CSharpAdapter::with_executable(&csharp)));
        host
    };
    for repo in [&left_root, &right_root] {
        write(
            repo,
            "Cargo.toml",
            "[package]\nname = 'matrix_fixture'\nversion = '0.1.0'\n",
        );
        for surface in SURFACES {
            write(repo, surface.path, surface.source);
        }
    }
    let (left, first) = Arcana::initialize_with_host(&left_root, host()).unwrap();
    let (right, second) = Arcana::initialize_with_host(&right_root, host()).unwrap();
    assert_eq!(first.snapshot_id, second.snapshot_id);
    assert_eq!(first.warnings, second.warnings);
    let left_export = root.join("left-export");
    let right_export = root.join("right-export");
    left.export(&first.snapshot_id, &left_export, &[]).unwrap();
    right
        .export(&second.snapshot_id, &right_export, &[])
        .unwrap();
    let adapters = SURFACES
        .iter()
        .map(|case| case.adapter)
        .collect::<BTreeSet<_>>();
    for adapter in adapters {
        let name = format!("{adapter}.jsonl");
        assert_eq!(
            fs::read(left_export.join(&name)).unwrap(),
            fs::read(right_export.join(&name)).unwrap(),
            "exported facts differ for {adapter}"
        );
    }

    for (handle, report) in [(&left, &first), (&right, &second)] {
        let lookup = SnapshotLookup::load_nodes(handle.store(), &report.snapshot_id).unwrap();
        let pin = handle.store().pin(&report.snapshot_id).unwrap();
        assert_eq!(pin.pin.generation, report.generation);
        let labels = pin.pin.source_languages().unwrap();
        assert_eq!(labels.get("native/main.c").map(String::as_str), Some("c"));
        assert_eq!(
            labels.get("native/tool.cpp").map(String::as_str),
            Some("cpp")
        );
        assert_eq!(
            labels.get("web/Matrix.js").map(String::as_str),
            Some("javascript")
        );
        assert_eq!(
            labels.get("web/Matrix.svelte").map(String::as_str),
            Some("svelte")
        );
        let graph = pin.pin.protocol().unwrap();
        for surface in SURFACES {
            let filter = FindFilter {
                language: Some(surface.adapter.into()),
                path: Some(surface.path.into()),
                ..FindFilter::default()
            };
            assert!(
                lookup
                    .find_filtered(surface.symbol, &filter, 12)
                    .iter()
                    .any(|entry| {
                        entry.node.name == surface.symbol && entry.node.path == surface.path
                    }),
                "missing {} symbol {} in fact lookup",
                surface.path,
                surface.symbol
            );
            let resolved = graph.handle_line(
                &json!({
                    "op": "resolve_symbol", "name": surface.symbol, "path": surface.path
                })
                .to_string(),
            );
            assert!(
                resolved["result"]["nodes"]
                    .as_array()
                    .is_some_and(|nodes| !nodes.is_empty()),
                "missing {} symbol {} in graph: {resolved}",
                surface.path,
                surface.symbol
            );
        }
        let status = handle.status().unwrap();
        assert_eq!(
            status.generation.as_deref(),
            Some(report.generation.as_str())
        );
        assert_eq!(
            status.current_snapshot_id.as_deref(),
            Some(report.snapshot_id.as_str())
        );
        assert!(!status.stale);
    }
}

#[test]
fn missing_external_frontend_leaves_no_managed_publication() {
    let root = TestDirectory::new("missing-matrix-frontend");
    let repo = root.path.join("repo");
    write(&repo, "Matrix.cs", "class Matrix {}\n");
    let mut host = AdapterHost::new(root.path.join("adapters"));
    host.register(
        "csharp",
        Arc::new(CSharpAdapter::with_executable(root.path.join("missing"))),
    );
    let error = Arcana::initialize_with_host(&repo, host)
        .err()
        .expect("missing helper must fail");
    assert!(
        error
            .to_string()
            .contains("C# adapter executable not found"),
        "{error}"
    );
    assert!(!arcana::managed::state_root(&repo).join("CURRENT").exists());
}

fn fixture_helper(root: &Path, name: &str, stream: &str) -> PathBuf {
    write(root, "facts.jsonl", stream);
    #[cfg(windows)]
    let (script, contents) = (
        format!("{name}.cmd"),
        "@echo off\r\ntype \"%~dp0facts.jsonl\"\r\n",
    );
    #[cfg(unix)]
    let (script, contents) = (name, "#!/bin/sh\ncat \"$(dirname \"$0\")/facts.jsonl\"\n");
    let executable = root.join(script);
    let temporary = root.join("temporary-helper");
    fs::write(&temporary, contents).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::rename(temporary, &executable).unwrap();
    executable
}

fn fixture_stream(adapter: &str, kind: &str) -> String {
    let mut records = vec![json!({
        "record": "lexicon", "schema_version": 1, "adapter_version": "matrix-fixture",
        "language": adapter, "repository": "repo", "mode": "full"
    })];
    for surface in SURFACES.iter().filter(|case| case.adapter == adapter) {
        let file = node_id(adapter, "file", surface.path);
        let declaration = node_id(adapter, kind, surface.symbol);
        let display = match surface.path {
            "web/Matrix.js" => "javascript",
            "web/Matrix.svelte" => "svelte",
            _ => adapter,
        };
        records.extend([
            json!({
                "record": "node", "id": file, "kind": "file", "name": surface.path,
                "qualified_name": surface.path, "path": surface.path, "owner": surface.path,
                "content_id": content_id(surface.source.as_bytes()),
                "attributes": { "language": display }
            }),
            json!({
                "record": "node", "id": declaration, "kind": kind, "name": surface.symbol,
                "qualified_name": surface.symbol, "path": surface.path, "owner": surface.path
            }),
            json!({
                "record": "edge", "source": file, "target": declaration,
                "relation": "defines", "owner": surface.path
            }),
        ]);
    }
    records
        .into_iter()
        .map(|record| format!("{record}\n"))
        .collect()
}
