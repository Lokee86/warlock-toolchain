import unittest
from types import SimpleNamespace

import mcp_find_benchmark as bench


GEN = "sha256:" + "a" * 64
SNAP = "sha256:" + "b" * 64


class FakeClient:
    def __init__(self, values):
        self.values = iter(values)
        self.calls = []

    async def call_tool(self, name, arguments):
        self.calls.append((name, arguments))
        value = next(self.values)
        return SimpleNamespace(model_dump=lambda *, by_alias: {
            "isError": False, "structuredContent": value
        } if by_alias else {})


class FindBenchmarkTests(unittest.IsolatedAsyncioTestCase):
    def test_tool_and_snapshot_selection(self):
        self.assertEqual(bench.find_tool(["warlock_lexicon_find"]), "warlock_lexicon_find")
        with self.assertRaises(ValueError):
            bench.find_tool(["warlock_lexicon_find", "warlock_arcana_find"])
        self.assertEqual(bench.snapshot_identity("warlock_lexicon_find", {"state": {"lexicon": GEN}}),
                         (GEN, GEN))
        with self.assertRaises(ValueError):
            bench.snapshot_identity("warlock_arcana_find", {"analysis": {"freshness": "stale"}})

    async def test_repeats_pinned_query_and_preserves_raw_times(self):
        status = {"analysis": {"freshness": "current", "generation": GEN, "snapshot_id": SNAP}}
        value = {"generation": GEN, "snapshot_id": SNAP, "result": [{"id": "node", "name": "main"}]}
        client = FakeClient([value] * 3)
        ticks = iter([0, 1, 2, 2.5, 3, 3.25])
        result = await bench.measure(client, "warlock_arcana_find", status, "main", 2, lambda: next(ticks))
        self.assertEqual(result["first_ms"], 1000)
        self.assertEqual(result["samples_ms"], [500, 250])
        self.assertEqual(result["node_ids"], ["node"])
        self.assertEqual(client.calls, [("warlock_arcana_find", {
            "query": "main", "snapshot": GEN, "limit": 20,
        })] * 3)

    async def test_changed_results_or_snapshot_fail(self):
        status = {"state": {"lexicon": GEN}}
        value = {"snapshot": GEN, "result": [{"id": "node"}]}
        changed = {"snapshot": GEN, "result": [{"id": "node", "name": "changed"}]}
        with self.assertRaisesRegex(ValueError, "different results"):
            await bench.measure(FakeClient([value, changed]), "warlock_lexicon_find", status, "main", 1)
        with self.assertRaisesRegex(ValueError, "different snapshot"):
            bench.result_identity("warlock_lexicon_find", {**value, "snapshot": SNAP}, GEN, GEN)


if __name__ == "__main__":
    unittest.main()
