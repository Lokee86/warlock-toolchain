"""Exercise the portable Hermes package against released and local Warlock bundles."""

from asyncio import wait_for
import io
import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from threading import Thread
import tomllib
import unittest
from unittest.mock import patch

from mcp import ClientSession, StdioServerParameters, types
from mcp.client.stdio import stdio_client

from integrations.hermes import launch
from scripts.sync_distribution import hermes_plan


ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "integrations" / "hermes"
BUNDLE = os.environ.get("WARLOCK_TEST_BUNDLE")
SOURCE_BUNDLE = os.environ.get("WARLOCK_TEST_SOURCE_BUNDLE")
SOURCE_VERSION = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
WARLOCK_VERSION = "0.7.2"
# Exercise the exact published API independently of the source bundle.
RELEASE_UNIFIED = tuple(map(int, WARLOCK_VERSION.split(".")[:2])) >= (0, 8)


class BundlePin(unittest.TestCase):
    def test_rejects_mismatched_executable_even_when_marker_matches(self):
        with tempfile.TemporaryDirectory(prefix="warlock-hermes-binary-") as directory:
            root = Path(directory)
            (root / "VERSION").write_text(f"{WARLOCK_VERSION}\n", encoding="utf-8")
            settings = dict(WARLOCK_HOME=directory, WARLOCK_REPO=directory, PLUGIN_DATA=directory)
            with (
                patch.dict(os.environ, settings),
                patch.object(subprocess, "check_output", return_value="warlock-mcp 0.0.0"),
                patch.object(subprocess, "call") as start,
                patch("sys.stderr", new_callable=io.StringIO) as err,
            ):
                self.assertEqual(launch.main(), 2)
                start.assert_not_called()
                self.assertIn(f"Expected warlock-mcp {WARLOCK_VERSION}", err.getvalue())

    def test_catalogue_matches_package_commit(self):
        sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
        output = subprocess.check_output(
            [sys.executable, "scripts/hermes_catalog_entry.py", sha], cwd=ROOT, encoding="utf-8", timeout=30,
            env={**os.environ, "PYTHONIOENCODING": "cp1252"},
        )

        def committed(name):
            return subprocess.check_output(
                ["git", "show", f"{sha}:integrations/hermes/{name}"], cwd=ROOT, encoding="utf-8", timeout=30,
            )

        manifest = json.loads(committed("plugin.json"))
        pin = next(line for line in committed("launch.py").splitlines() if line.startswith("WARLOCK_VERSION = "))
        version = json.loads(pin.split(" = ", 1)[1])
        self.assertIn(f'sha: "{sha}"', output)
        self.assertIn(f'version: "{manifest["version"]}"', output)
        self.assertIn(f"/tree/{sha}/integrations/hermes", output)
        self.assertIn(f"Warlock v{version} stdio MCP server", output)
        self.assertIn(f"Requires the official Warlock v{version} bundle", output)
        self.assertIn("Archivist", output)
        self.assertEqual("Interrupted Archivist moves or undos" in output, version == "0.5.4")

    def test_rejects_wrong_bundle_before_startup(self):
        with tempfile.TemporaryDirectory(prefix="warlock-hermes-pin-") as temporary:
            root = Path(temporary)
            bundle, repo, data = (root / name for name in ("bundle", "repo", "profile"))
            for directory in (bundle, repo, data):
                directory.mkdir()
            (bundle / "VERSION").write_text("0.5.4\n", encoding="utf-8")
            result = subprocess.run(
                [sys.executable, str(PACKAGE / "launch.py")],
                env={**os.environ, "WARLOCK_HOME": str(bundle), "WARLOCK_REPO": str(repo),
                     "PLUGIN_DATA": str(data)},
                capture_output=True, text=True, timeout=15,
            )
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertEqual(result.stdout, "")
            self.assertIn(f"Warlock v{WARLOCK_VERSION} bundle", result.stderr)


def source_catalog():
    path = ROOT / "warlock-operations" / "src" / "catalog.json"
    return {row["name"] for row in json.loads(path.read_text(encoding="utf-8"))}


class SourceCatalog(unittest.TestCase):
    def test_skills_and_catalog_match_unified_toolset(self):
        names = source_catalog()
        self.assertEqual(len(names), 66)
        self.assertEqual(sum(name.startswith("warlock_arcana_") for name in names), 43)
        self.assertFalse(any(name.startswith("warlock_lexicon_") for name in names))
        self.assertNotIn("warlock_arcana_sync", names)
        self.assertTrue({"warlock_arcana_init", "warlock_arcana_scan"} <= names)
        for root in (PACKAGE, ROOT / "warlock-operations"):
            skills = {path.parent.name: path for path in (root / "skills").glob("*/SKILL.md")}
            self.assertSetEqual(set(skills), {
                "warlock", "arcana", "pitlord-diagnostics", "pitlord-policy", "archivist",
            })
            for name, path in skills.items():
                text = path.read_text(encoding="utf-8")
                self.assertIn(f"name: {name}\n", text)
                if root == PACKAGE:
                    self.assertIn("Call `warlock_status` first.", text, path)
                    self.assertIn("toolset `0.3.0` or a live catalog", text, path)
                    self.assertIn("`warlock_help` with topic `tools`", text, path)
                for token in text.split("`")[1::2]:
                    if token.startswith("warlock_"):
                        self.assertIn(token, names, path)

    def test_staged_launcher_preserves_published_pin(self):
        plan = hermes_plan(ROOT, SOURCE_VERSION, None)
        self.assertIn(f'WARLOCK_VERSION = "{SOURCE_VERSION}"', plan["integrations/hermes/launch.py"])
        self.assertEqual(WARLOCK_VERSION, launch.WARLOCK_VERSION)


@unittest.skipUnless(SOURCE_BUNDLE, "Set WARLOCK_TEST_SOURCE_BUNDLE to a bundle built from this checkout.")
class SourceBundleSmoke(unittest.IsolatedAsyncioTestCase):
    async def test_unified_generation_without_lexicon_binary(self):
        with tempfile.TemporaryDirectory(prefix="warlock-source-hermes-") as temporary:
            root = Path(temporary)
            package, repo, data = root / "plugin", root / "repo", root / "profile"
            shutil.copytree(PACKAGE, package, ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
            plan = hermes_plan(ROOT, SOURCE_VERSION, None)
            (package / "launch.py").write_text(plan["integrations/hermes/launch.py"], encoding="utf-8")
            binaries = {p.stem for p in (Path(SOURCE_BUNDLE) / "bin").iterdir() if p.is_file()}
            self.assertEqual(binaries, {"arcana", "pitlord", "warlock-mcp", "scribe"})
            repo.mkdir()
            data.mkdir()
            source = repo / "main.py"
            source.write_text("def answer():\n    return 42\n", encoding="utf-8")
            allow = False

            async def approve(_ctx, _params):
                return types.ElicitResult(action="accept" if allow else "decline", content={} if allow else None)

            configuration = json.loads((package / "mcp.json").read_text(encoding="utf-8"))["mcpServers"]["warlock"]
            params = StdioServerParameters(
                command=configuration["command"], cwd=data,
                args=[arg.replace("${PLUGIN_ROOT}", str(package)) for arg in configuration["args"]],
                env={"PLUGIN_DATA": str(data), "WARLOCK_REPO": str(repo), "WARLOCK_HOME": SOURCE_BUNDLE},
            )
            async with stdio_client(params) as (read, write), ClientSession(
                read, write, elicitation_callback=approve,
            ) as client:
                await wait_for(client.initialize(), 40)
                self.assertCountEqual([tool.name for tool in (await wait_for(client.list_tools(), 40)).tools], source_catalog())

                async def call(name, arguments=None, error=None):
                    result = await wait_for(client.call_tool(name, arguments or {}), 40)
                    wire = result.model_dump(by_alias=True)
                    value = wire["structuredContent"]
                    self.assertEqual(wire["isError"], error is not None, (name, value, result.content))
                    if error:
                        self.assertEqual(value["error"]["code"], error, value)
                    return value

                status = await call("warlock_status")
                self.assertEqual(status["toolset_version"], "0.3.0")
                for component in ("arcana", "pitlord", "archivist"):
                    self.assertEqual(status["versions"][component], SOURCE_VERSION)
                self.assertEqual(status["expected_warlock"], SOURCE_VERSION)
                self.assertNotIn("lexicon", status["versions"])
                await call("warlock_arcana_init", {"languages": ["python"]}, "approval_required")
                self.assertFalse((repo / ".warlock" / "arcana" / "v2").exists())
                allow = True
                first = (await call("warlock_arcana_init", {"languages": ["python"]}))["analysis"]
                generation = first["generation"]
                self.assertEqual(first["freshness"], "current")
                self.assertEqual((await call("warlock_arcana_consumer_list"))["consumers"], [])
                found = await call("warlock_arcana_find", {"query": "answer", "snapshot": generation})
                self.assertEqual(found["generation"], generation)
                self.assertEqual(found["snapshot_id"], first["snapshot_id"])
                self.assertEqual(found["result"][0]["path"], "main.py")
                graph = await call("warlock_arcana_resolve_symbol", {"name": "answer"})
                self.assertEqual(graph["snapshot"], generation)
                self.assertEqual(graph["snapshot_id"], first["snapshot_id"])
                self.assertTrue(graph["result"]["nodes"])
                source.write_text("def answer():\n    return 42\n\ndef added():\n    return answer()\n", encoding="utf-8")
                current = (await call("warlock_arcana_scan"))["analysis"]
                self.assertNotEqual(current["generation"], generation)
                self.assertEqual((await call("warlock_arcana_stats"))["snapshot"], current["generation"])
                diff = await call("warlock_arcana_diff", {
                    "snapshot": current["generation"], "other_snapshot": generation,
                })
                self.assertGreater(diff["result"]["counts"]["added"], 0)


class LocalEmbeddings(BaseHTTPRequestHandler):
    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.inputs.extend(request["input"])
        body = json.dumps({"data": [
            {"index": index, "embedding": [1.0] + [0.0] * 511}
            for index, _ in enumerate(request["input"])
        ]}).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, _fmt, *args):
        pass


@unittest.skipUnless(BUNDLE, "Set WARLOCK_TEST_BUNDLE to the extracted Warlock release.")
class HermesWarlockSmoke(unittest.IsolatedAsyncioTestCase):
    async def test_workflow_in_stock_mcp_client(self):
        with tempfile.TemporaryDirectory(prefix="warlock-hermes-test-") as temporary:
            directory = Path(temporary)
            repo = directory / "repo"
            data = directory / "profile"
            src = repo / "src"
            src.mkdir(parents=True)
            data.mkdir()
            (repo / "Cargo.toml").write_text(
                '[package]\nname = "warlock-fixture"\nversion = "0.1.0"\nedition = "2024"\n', encoding="utf-8",
            )
            entry = src / "lib.rs"
            entry.write_text("mod worker;\npub fn route() -> i32 { worker::respond() }\n", encoding="utf-8")
            (src / "worker.rs").write_text("pub fn respond() -> i32 { 200 }\n", encoding="utf-8")

            indexer = "arcana" if RELEASE_UNIFIED else "lexicon"
            semantic = f"warlock_{indexer}_"
            executable = Path(BUNDLE) / "bin" / (indexer + (".exe" if os.name == "nt" else ""))
            preset_file = directory / "presets.json"
            preset_file.write_text(json.dumps({
                "version-probe": {
                    "command": str(executable.resolve()),
                    "args": ["--version" if RELEASE_UNIFIED else "version"],
                    "timeout_seconds": 60,
                },
            }), encoding="utf-8")
            endpoint = ThreadingHTTPServer(("127.0.0.1", 0), LocalEmbeddings)
            endpoint.inputs = []
            web = Thread(target=endpoint.serve_forever, kwargs={"poll_interval": 0.05}, daemon=True)
            web.start()
            self.addCleanup(endpoint.server_close)
            self.addCleanup(web.join, 5)
            self.addCleanup(endpoint.shutdown)
            allow = False
            decisions = []

            async def approval(_ctx, params):
                decisions.append(params.message)
                return types.ElicitResult(action="accept" if allow else "decline", content={} if allow else None)

            configuration = json.loads((PACKAGE / "mcp.json").read_text(encoding="utf-8"))["mcpServers"]["warlock"]
            params = StdioServerParameters(
                command=configuration["command"], cwd=data,
                args=[arg.replace("${PLUGIN_ROOT}", str(PACKAGE)) for arg in configuration["args"]],
                env={"PLUGIN_DATA": str(data), "WARLOCK_REPO": str(repo), "WARLOCK_HOME": BUNDLE,
                     "WARLOCK_CONSUMER_PRESETS": str(preset_file),
                     "WARLOCK_EMBEDDING_ENDPOINT": f"http://127.0.0.1:{endpoint.server_port}/v1"},
            )

            async with stdio_client(params) as (read, write), ClientSession(
                read, write, elicitation_callback=approval
            ) as client:
                await wait_for(client.initialize(), 40)
                tools = (await wait_for(client.list_tools(), 40)).tools
                names = {tool.name for tool in tools}
                self.assertEqual(len(names), len(tools))
                self.assertEqual(len(names), 66 if RELEASE_UNIFIED else 67)
                self.assertSetEqual(
                    {name.removeprefix("warlock_archivist_") for name in names if name.startswith("warlock_archivist_")},
                    {"status", "check", "search", "get", "codemap", "review", "sync", "mv", "undo"},
                )
                self.assertTrue(all(len("mcp__warlock__" + name) <= 64 for name in names))
                self.assertNotIn("warlock_pitlord_docs", names)

                async def call(name, args=None, *, error=None):
                    self.assertIn(name, names)
                    result = await wait_for(client.call_tool(name, args or {}), 40)
                    wire = result.model_dump(by_alias=True)
                    value = wire["structuredContent"]
                    if error is not None:
                        self.assertTrue(wire["isError"], (name, value))
                        self.assertEqual(value["error"]["code"], error, (name, value))
                    else:
                        self.assertFalse(wire["isError"], (name, value, result.content))
                    return value

                status = await call("warlock_status")
                if RELEASE_UNIFIED:
                    self.assertEqual(status["toolset_version"], "0.3.0")
                    self.assertNotIn("warlock_arcana_sync", names)
                components = ("arcana", "pitlord", "archivist")
                if not RELEASE_UNIFIED:
                    components += ("lexicon",)
                for component in components:
                    self.assertEqual(status["versions"][component], WARLOCK_VERSION)
                help_text = await call("warlock_help", {"topic": "manual"})
                self.assertIn("## Setup", help_text["text"])
                listing = await call("warlock_help", {"topic": "tools"})
                self.assertSetEqual(names, {row["name"] for row in listing["tools"]})
                guide = await call("warlock_help", {"topic": "archivist"})
                self.assertIn("warlock_archivist_search", guide["text"])
                self.assertEqual(decisions, [])

                await call(semantic + "init", {"languages": ["rust"]}, error="approval_required")
                self.assertFalse((repo / ".lexicon").exists())
                self.assertFalse((repo / ".warlock" / indexer).exists())
                allow = True
                setup = await call(semantic + "init", {"languages": ["rust"]})
                if RELEASE_UNIFIED:
                    before = setup["analysis"]["generation"]
                    self.assertEqual(setup["analysis"]["freshness"], "current")
                    self.assertEqual((await call("warlock_arcana_consumer_list"))["consumers"], [])
                else:
                    self.assertTrue(setup["state"]["graph_matches_lexicon"], setup)
                    before = setup["state"]["arcana"]
                    await call(semantic + "consumer_add", {"name": "arcana"})
                    self.assertEqual((await call(semantic + "consumer_list"))["consumers"],
                                     [{"name": "arcana", "approved": True}])

                found = await call(semantic + "find", {"query": "respond", "snapshot": before})
                self.assertEqual(found["result"][0]["path"], "src/worker.rs")
                await call(semantic + "show", {"selector": "respond", "snapshot": before})
                await call(semantic + "refs", {"selector": "respond", "snapshot": before})
                await call(semantic + "calls", {"selector": "respond", "snapshot": before})

                graph_ops = (await call("warlock_arcana_capabilities"))["result"]["operations"]
                self.assertTrue(all("warlock_arcana_" + op in names for op in graph_ops))
                route = (await call("warlock_arcana_resolve_symbol", {"name": "route"}))["result"]["nodes"][0]["node_id"]
                worker = (await call("warlock_arcana_resolve_symbol", {"name": "respond"}))["result"]["nodes"][0]["node_id"]
                chain = await call("warlock_arcana_shortest_call_chain",
                                   {"snapshot": before, "from_node_id": route, "to_node_id": worker})
                self.assertTrue(chain["result"]["found"])
                for name, arguments in [
                    ("stats", {}), ("search_nodes", {"query": "route"}), ("resolve_file", {"path": "src/lib.rs"}),
                    ("list_nodes", {"limit": 3}), ("export_graph", {"limit": 3}),
                    ("neighbors", {"snapshot": before, "node_id": worker, "direction": "incoming"}),
                    ("paths", {"snapshot": before, "from_node_id": route, "to_node_id": worker}),
                    ("reachability", {"snapshot": before, "entry_node_ids": [route]}),
                    ("impact", {"snapshot": before, "node_id": worker}),
                    ("dead_symbols", {"snapshot": before, "entry_node_ids": [route]}),
                    ("operational_role", {"snapshot": before, "node_id": worker}),
                    ("architecture_summary", {}), ("unresolved", {}),
                ]:
                    value = await call("warlock_arcana_" + name, arguments)
                    self.assertEqual(value["snapshot"], before)

                await call("warlock_pitlord_inspect")
                await call("warlock_pitlord_scan")
                await call("warlock_pitlord_schema", {"kind": "policy"})
                policy = {"version": 1, "areas": [{"id": "entry", "paths": ["src/lib.rs"]}], "rules": [
                    {"id": "missing-doc", "type": "require_path", "path": "README.md"},
                ]}
                (repo / "policy.json").write_text(json.dumps(policy), encoding="utf-8")
                await call("warlock_pitlord_validate", {"kind": "policy", "path": "policy.json"})
                await call("warlock_pitlord_analyze", {"policy": "policy.json"})
                report = await call("warlock_pitlord_check",
                                    {"policy": "policy.json", "format": "sarif", "save_report": True})
                self.assertFalse(report["passed"])
                self.assertEqual(report["result"]["version"], "2.1.0")
                self.assertTrue(Path(report["artifact"]["path"]).is_file())
                baseline = (await call("warlock_pitlord_baseline", {"policy": "policy.json"}))["result"]
                save = {"kind": "baseline", "path": "baseline.json", "document": baseline}
                allow = False
                await call("warlock_pitlord_save", save, error="approval_required")
                self.assertFalse((repo / "baseline.json").exists())
                allow = True
                created = await call("warlock_pitlord_save", save)
                self.assertEqual(created["path"], "baseline.json")
                check = await call("warlock_pitlord_check", {"policy": "policy.json", "baseline": "baseline.json"})
                self.assertTrue(check["passed"])
                await call("warlock_pitlord_save", {**save, "expected_sha256": "1" * 64}, error="changed_destination")
                await call("warlock_pitlord_validate", {"kind": "policy", "path": "../outside.json"}, error="invalid_path")

                entry.write_text("mod worker;\npub fn route() -> i32 { worker::respond() }\npub fn health() -> i32 { route() }\n",
                                 encoding="utf-8")
                refreshed = await call(semantic + "scan")
                after = refreshed["analysis"]["generation"] if RELEASE_UNIFIED else refreshed["state"]["arcana"]
                self.assertNotEqual(after, before)
                comparison = await call("warlock_arcana_diff", {"snapshot": after, "other_snapshot": before})
                self.assertGreater(comparison["result"]["counts"]["added"], 0)
                await call("warlock_pitlord_diff", {"before": before, "after": after, "policy": "policy.json"})
                facts = await call(semantic + "export", {"snapshot": after, "languages": ["rust"]})
                rust_facts = next(file["id"] for file in facts["files"] if file["id"].endswith("/rust.jsonl"))
                standalone = await call("warlock_arcana_import_facts", {"facts": rust_facts})
                await call("warlock_arcana_stats", {"snapshot": standalone["snapshot"]})
                updated = await call("warlock_arcana_update_facts", {
                    "facts": rust_facts, "snapshot": standalone["snapshot"],
                    "changed_paths": ["Cargo.toml", "src/lib.rs", "src/worker.rs"],
                })
                self.assertNotEqual(updated["snapshot"], standalone["snapshot"])
                await call("warlock_arcana_stats", {"snapshot": updated["snapshot"]})
                preview = await call(semantic + "gc_preview")
                await call(semantic + "gc_apply", {"preview": preview["preview"], "retain": preview["retain"]})
                await call(semantic + "languages")
                await call(semantic + "doctor")
                await call(semantic + "set_languages", {"languages": ["rust"]})
                await call(semantic + "rebuild", {"languages": ["rust"]})
                await call(semantic + "consumer_add", {"name": "version-probe"})
                consumers = (await call(semantic + "consumer_list"))["consumers"]
                self.assertIn({"name": "version-probe", "approved": True}, consumers)
                version = await call(semantic + "consumer_run", {"name": "version-probe"})
                self.assertIn("version-probe", version["summary"])
                await call(semantic + "consumer_remove", {"name": "version-probe"})
                started = await call(semantic + "watch_start")
                self.assertTrue(started["running"])
                self.assertTrue((await call(semantic + "watch_status"))["running"])
                self.assertFalse((await call(semantic + "watch_stop"))["running"])
                allow = False
                await call("warlock_arcana_vectorize", error="approval_required")
                self.assertFalse(endpoint.inputs)
                allow = True
                await call("warlock_arcana_vectorize", {"batch_size": 8, "batch_concurrency": 1})
                await call("warlock_arcana_semantic_query", {"query": "route handler"})
                self.assertTrue(any("route handler" in text for text in endpoint.inputs))
                (repo / "reference.json").write_text(json.dumps({
                    "schema": "pitlord.calibration.v1", "corpus": "fixture", "source_revision": "test",
                    "detector": "symbol-intermediary-bypass",
                    "expectations": [{"id": "clean", "path_prefix": ".", "class": "clean", "finding": "absent"}],
                }), encoding="utf-8")
                await call("warlock_pitlord_calibrate", {"reference": "reference.json", "skip_revision_check": True})
                (repo / "specimen.json").write_text(json.dumps({"version": 1, "architecture": {
                    "areas": ["./src", "examples"], "forbidden": ["src -> examples"],
                }}), encoding="utf-8")
                generated = await call("warlock_pitlord_generate", {"manifest": "specimen.json"})
                self.assertTrue(generated["result"]["rules"])
                (repo / "mutation.json").write_text(json.dumps({
                    "version": 1, "mutation_id": "fixture-change", "kind": "graph-change", "language": "rust",
                    "summary": "introduce health wrapper", "source_repository": "fixture", "source_was_dirty": False,
                    "base_commit": "fixture", "worktree": "fixture",
                    "expected_added_relationships": [{"source": "src/lib.rs::health", "relation": "calls",
                                                       "target": "src/lib.rs::route"}],
                    "expected_removed_relationships": [],
                }), encoding="utf-8")
                verified = await call("warlock_pitlord_verify_mutation", {"manifest": "mutation.json", "before": before, "after": after})
                self.assertTrue(verified["result"]["matched"], verified)
                benchmark = await call("warlock_arcana_benchmark", {"samples": 1, "queries": 2})
                self.assertTrue(Path(benchmark["artifact"]["path"]).is_file())
                docs = repo / "docs"
                docs.mkdir()
                guide = docs / "guide.md"
                text = "# Guide\n\n## Usage\nSearch the BM25 index.\n"
                guide.write_text(text, encoding="utf-8")
                await call("warlock_archivist_status")
                allow = False
                await call("warlock_archivist_sync", error="approval_required")
                self.assertFalse((docs / "INDEX.md").exists())
                allow = True
                await call("warlock_archivist_sync")
                self.assertTrue((docs / "INDEX.md").is_file())
                await call("warlock_archivist_check")
                hits = await call("warlock_archivist_search", {"query": "BM25"})
                self.assertEqual(hits["result"][0]["path"], "docs/guide.md")
                await call("warlock_archivist_get", {"path": "docs/guide.md"})
                await call("warlock_archivist_codemap", {"action": "reverse-index"})
                await call("warlock_archivist_review", {"action": "list"})
                await call("warlock_archivist_mv", {"from": "docs/guide.md", "to": "docs/moved.md"})
                self.assertTrue((docs / "moved.md").is_file())
                self.assertFalse(guide.exists())
                self.assertIn("](moved.md)", (docs / "INDEX.md").read_text(encoding="utf-8"))
                await call("warlock_archivist_undo")
                self.assertIn("](guide.md)", (docs / "INDEX.md").read_text(encoding="utf-8"))
                self.assertFalse((docs / "moved.md").exists())
                self.assertEqual(guide.read_text(encoding="utf-8"), text)
                self.assertGreater(len(decisions), 10)



# Start real Hermes discovery from a disposable home without model credentials.
PROFILE_PROBE = """
import json
import os
from pathlib import Path
from hermes_cli.plugins import discover_plugins, get_plugin_manager
from tools.mcp.elicitation import bound_form_asker
from tools.mcp.manager import discover_mcp_tools, shutdown_all_managers
from tools.registry import registry

discover_plugins()
skills = get_plugin_manager().list_plugin_skills("warlock")
assert set(skills) == {"warlock", "arcana", "pitlord-diagnostics", "pitlord-policy", "archivist"}, skills
try:
    names = set(discover_mcp_tools())
    namespace = "mcp__warlock__"
    help_result = json.loads(registry.dispatch(namespace + "warlock_help", {"topic": "tools"}))
    expected = {namespace + row["name"] for row in json.loads(help_result["result"])["tools"]}
    unified = os.environ["WARLOCK_TEST_UNIFIED"] == "1"
    assert len(expected) == (66 if unified else 67) and {name for name in names if name.startswith(namespace)} == expected, names
    result = json.loads(registry.dispatch(namespace + "warlock_status", {}))
    status = json.loads(result["result"])
    assert status["versions"]["arcana"] == os.environ["WARLOCK_TEST_VERSION"], status
    if unified:
        assert status["toolset_version"] == "0.3.0", status

    repo = Path(os.environ["WARLOCK_REPO"])
    init = namespace + ("warlock_arcana_init" if unified else "warlock_lexicon_init")
    args = {"languages": ["rust"]}
    with bound_form_asker(lambda questions: {"outcome": "cancelled"}):
        cancelled = json.loads(registry.dispatch(init, args))
    code = "cancelled" if unified else "approval_required"
    assert json.loads(cancelled["error"])["error"]["code"] == code, cancelled
    assert not (repo / ".lexicon").exists()
    assert not (repo / ".warlock" / ("arcana" if unified else "lexicon")).exists()

    def approve(questions):
        return {"outcome": "submitted", "answers": {questions[0]["qid"]: questions[0]["choices"][0]}}

    with bound_form_asker(approve):
        accepted = json.loads(registry.dispatch(init, args))
    assert "result" in accepted, accepted
    state = json.loads(accepted["result"])
    if unified:
        assert state["analysis"]["generation"] and state["analysis"]["snapshot_id"], state
    else:
        assert state["state"]["graph_matches_lexicon"], state
    docs = repo / "docs"
    docs.mkdir()
    (docs / "guide.md").write_text("# Guide\\n\\n## Usage\\nSearch the BM25 index.\\n", encoding="utf-8")
    with bound_form_asker(approve):
        synced = json.loads(registry.dispatch(namespace + "warlock_archivist_sync", {}))
    assert "result" in synced and (docs / "INDEX.md").is_file(), synced
    hits = json.loads(registry.dispatch(namespace + "warlock_archivist_search", {"query": "BM25"}))
    assert json.loads(hits["result"])["result"][0]["path"] == "docs/guide.md", hits
finally:
    shutdown_all_managers()
"""


@unittest.skipUnless(BUNDLE and os.environ.get("WARLOCK_TEST_HERMES"),
                     "Run with the stock Hermes interpreter and set WARLOCK_TEST_HERMES=1.")
class StockHermesDiscovery(unittest.TestCase):
    def test_installed_package_is_discovered(self):
        with tempfile.TemporaryDirectory(prefix="warlock-hermes-profile-") as temporary:
            directory = Path(temporary)
            home = directory / "profile"
            package = home / "plugins" / "warlock"
            shutil.copytree(PACKAGE, package, ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
            (home / "config.yaml").write_text("plugins:\n  enabled: [warlock]\n", encoding="utf-8")
            repo = directory / "repo"
            (repo / "src").mkdir(parents=True)
            (repo / "Cargo.toml").write_text(
                '[package]\nname = "hermes-fixture"\nversion = "0.1.0"\nedition = "2024"\n', encoding="utf-8",
            )
            (repo / "src" / "lib.rs").write_text("pub fn value() -> u32 { 1 }\n", encoding="utf-8")
            env = {**os.environ, "HERMES_HOME": str(home), "WARLOCK_REPO": str(repo),
                   "WARLOCK_HOME": BUNDLE, "WARLOCK_TEST_VERSION": WARLOCK_VERSION,
                   "WARLOCK_TEST_UNIFIED": str(int(RELEASE_UNIFIED)),
                   "PYTHONDONTWRITEBYTECODE": "1"}
            # Stock discovery populates a fresh dependency cache in this profile.
            probe = subprocess.run([sys.executable, "-c", PROFILE_PROBE], env=env, capture_output=True,
                                   encoding="utf-8", errors="replace", timeout=240)
            self.assertEqual(probe.returncode, 0, probe.stdout + probe.stderr)


if __name__ == "__main__":
    unittest.main()
