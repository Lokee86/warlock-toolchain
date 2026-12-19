"""Regression tests for benchmark collection and process-tree memory sampling."""

import io
import json
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

with patch.object(sys, "path", [str(Path(__file__).resolve().parents[1] / "evaluation"), *sys.path]):
    from benchmark_collection import collect_runs
    import revalidate_agent_benchmark as revalidate


class CollectionTests(unittest.TestCase):
    def collect(self, runner, *, partial=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            usage = root / "usage.json"
            if partial:
                usage.write_text('{"tokens":', encoding="utf-8")
            peer = Mock()
            peer.poll.return_value = 0
            active = {
                "trial": (runner, time.perf_counter() - 10, io.StringIO(), io.StringIO(), usage),
                "peer": (peer, time.perf_counter(), io.StringIO(), io.StringIO(), root / "absent"),
            }
            results = collect_runs(active, checkout_by_condition=dict.fromkeys(active, root),
                                   output=root, expected_sections=[], required_path_prefixes=[],
                                   timeout_seconds=1)
            self.assertTrue(results["peer"]["execution_valid"])
            return results["trial"]

    def test_unconfirmed_kill_skips_partial_files(self):
        runner = Mock()
        runner.poll.return_value = None
        runner.wait.side_effect = subprocess.TimeoutExpired("agent", 10)
        result = self.collect(runner, partial=True)
        runner.kill.assert_called_once()
        runner.wait.assert_called_once_with(timeout=10)
        self.assertIsNone(result["exit_code"])
        self.assertFalse(result["termination_confirmed"])
        self.assertIsNone(result["usage"])
        self.assertFalse(result["eligible_for_scoring"])

    def test_timeout_never_scores_even_if_exit_races_kill(self):
        runner = Mock()
        runner.poll.return_value = None
        runner.wait.return_value = 0
        result = self.collect(runner)
        self.assertTrue(result["timed_out"])
        self.assertTrue(result["termination_confirmed"])
        self.assertEqual(result["exit_code"], 0)
        self.assertFalse(result["execution_valid"])

    def test_confirmed_kill_retains_actual_exit_code(self):
        runner = Mock()
        runner.poll.return_value = None
        runner.wait.return_value = 17
        result = self.collect(runner, partial=True)
        self.assertEqual(result["exit_code"], 17)
        self.assertTrue(result["termination_confirmed"])
        self.assertTrue(result["usage_error"])
        self.assertFalse(result["eligible_for_scoring"])

    def test_partial_usage_does_not_abort_other_runs(self):
        runner = Mock()
        runner.poll.return_value = 1
        result = self.collect(runner, partial=True)
        self.assertIsNone(result["usage"])
        self.assertTrue(result["usage_error"])
        self.assertFalse(result["timed_out"])


class RevalidationTests(unittest.TestCase):
    def test_selects_requested_tasks_in_suite_order_and_rejects_unknown_ids(self):
        tasks = [{"id": "a"}, {"id": "b"}]
        self.assertEqual(revalidate.select_tasks(tasks, ["b", "a"]), tasks)
        self.assertEqual(revalidate.select_tasks(tasks, ["b"]), tasks[1:])
        with self.assertRaisesRegex(ValueError, "unknown task ids: missing"):
            revalidate.select_tasks(tasks, ["a", "missing"])

    def test_skips_live_outputs_and_never_rescores_timeouts(self):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw)
            runs = {
                "live": {"timed_out": True, "termination_confirmed": False, "exit_code": None},
                "late": {"timed_out": True, "termination_confirmed": True, "exit_code": 0},
                "normal": {"exit_code": 0},
            }
            summary = root / "summary.json"
            summary.write_text(json.dumps({"tasks": {"one": {"runs": runs}}}), encoding="utf-8")
            suite = {"tasks": [{"id": "one", "rubric": {"required_evidence": []}}], "evidence_sections": []}
            (root / "one" / "normal").mkdir(parents=True)
            (root / "one" / "normal.stdout.txt").write_text("answer", encoding="utf-8")
            args = ["revalidate", "--output", raw, "--checkout-root", raw]
            with (patch.object(sys, "argv", args), patch.object(revalidate, "load_task_suite", return_value=suite),
                  patch.object(revalidate, "validate_answer") as validate, patch("builtins.print")):
                validate.return_value.valid = True
                validate.return_value.process_completed = True
                validate.return_value.to_dict.return_value = {"valid": True}
                revalidate.main()
                validate.assert_called_once()
            saved = json.loads(summary.read_text(encoding="utf-8"))["tasks"]["one"]["runs"]
            self.assertIsNone(saved["live"]["exit_code"])
            for name in ("live", "late"):
                self.assertFalse(saved[name]["execution_valid"])
                self.assertFalse(saved[name]["eligible_for_scoring"])
                self.assertFalse(saved[name]["grounding"]["valid"])
            self.assertTrue(saved["normal"]["eligible_for_scoring"])


class MemoryTests(unittest.TestCase):
    def sampler(self, psutil):
        with patch.dict(sys.modules, {"psutil": psutil}):
            sys.modules.pop("process_rss", None)
            from process_rss import sample_tree_rss
            return sample_tree_rss

    def sample(self, *, parent=4096, child=2048, enumerate_error=None):
        psutil = Mock(AccessDenied=PermissionError, NoSuchProcess=ProcessLookupError)
        proc = Mock(pid=1)
        proc.poll.side_effect = [None, 0]
        root = psutil.Process.return_value
        root.pid = 1
        member = Mock(pid=2)
        root.children.return_value = [member, member]
        root.children.side_effect = enumerate_error
        for item, rss in [(root, parent), (member, child)]:
            if isinstance(rss, Exception):
                item.memory_info.side_effect = rss
            else:
                item.memory_info.return_value.rss = rss
        return self.sampler(psutil)(proc, interval=0)

    def test_no_access_to_parent_still_enforces_timeout(self):
        psutil = Mock(AccessDenied=PermissionError, NoSuchProcess=ProcessLookupError)
        psutil.Process.side_effect = PermissionError
        proc = Mock(pid=1)
        proc.poll.return_value = None
        proc.wait.side_effect = [subprocess.TimeoutExpired("profile", 5), 1]
        self.assertEqual(self.sampler(psutil)(proc, timeout_seconds=0), (None, False, True))
        proc.terminate.assert_called_once()
        proc.kill.assert_called_once()

    def test_measures_each_process_once_and_tolerates_exits(self):
        self.assertEqual(self.sample(), (6144, True, False))
        self.assertEqual(self.sample(child=ProcessLookupError()), (4096, True, False))

    def test_access_denied_marks_partial_or_unavailable(self):
        self.assertEqual(self.sample(child=PermissionError()), (4096, False, False))
        self.assertEqual(self.sample(enumerate_error=PermissionError()), (4096, False, False))
        self.assertEqual(self.sample(parent=PermissionError(), child=PermissionError()), (None, False, False))
