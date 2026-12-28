import io
import hashlib
import contextlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import arcana_acceptance_benchmark as bench
from benchmark_scale import git_init
from process_rss import read_tree


class AcceptanceTests(unittest.TestCase):
    def test_archive_uses_commit_and_leaves_dirty_checkout_alone(self):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw); repo = root / 'source'; repo.mkdir()
            (repo / 'item.py').write_text('original\n')
            git_init(repo)
            revision = subprocess.check_output(['git', '-C', str(repo), 'rev-parse', 'HEAD'], text=True).strip()
            (repo / 'item.py').write_text('dirty\n')
            dest = root / 'archive'; dest.mkdir()
            with mock.patch.dict(os.environ, {'GIT_DIR': str(root / 'wrong-git')}):
                first = bench.archive(repo, revision, dest)
                second = root / 'archive2'; second.mkdir()
                self.assertEqual(first, bench.archive(repo, revision, second))
            self.assertEqual((dest / 'item.py').read_text(), 'original\n')
            self.assertEqual((repo / 'item.py').read_text(), 'dirty\n')
            with self.assertRaises(ValueError):
                bench.archive(repo, 'HEAD', dest)

    def test_archive_rejects_outside_paths(self):
        with tempfile.TemporaryDirectory() as raw:
            data = io.BytesIO()
            with tarfile.open(fileobj=data, mode='w') as tar:
                item = tarfile.TarInfo('../escape'); item.size = 1
                tar.addfile(item, io.BytesIO(b'x'))
            data.seek(0)
            with tarfile.open(fileobj=data) as tar, self.assertRaises(tarfile.FilterError):
                tar.extractall(Path(raw) / 'archive', filter='data')

    def test_metrics_and_state_sizes(self):
        parsed = bench.metrics('[lexicon-perf] stage=scan.adapter.python.incremental elapsed_ms=4.5 files=2\n')
        self.assertEqual(parsed['adapter_modes'], {'python': ['incremental']})
        self.assertEqual(parsed['stages'][0]['fields'], 'files=2')
        with tempfile.TemporaryDirectory() as raw:
            repo = Path(raw); (repo / '.warlock').mkdir()
            (repo / '.warlock' / 'state').write_bytes(b'123')
            (repo / 'source').write_bytes(b'123456')
            self.assertEqual(bench.state_bytes(repo), 3)

    def test_legacy_metrics_include_both_streams_without_duplicate_copies(self):
        shared = '[lexicon-perf] stage=scan.adapter.python.incremental elapsed_ms=4.5 files=2\n'
        child = '[lexicon-perf] stage=graph.project elapsed_ms=8.0 nodes=3\n'
        parsed = bench.metrics(shared + shared, shared + child + child)
        self.assertEqual([stage['stage'] for stage in parsed['stages']],
                         ['scan.adapter.python.incremental', 'scan.adapter.python.incremental',
                          'graph.project', 'graph.project'])
        self.assertEqual(parsed['adapter_modes']['python'], ['incremental'])

    def test_legacy_run_includes_consumer_stdout_metrics(self):
        program = (
            "import sys; "
            "print('[lexicon-perf] stage=graph.project elapsed_ms=8.0 nodes=3'); "
            "print('[lexicon-perf] stage=scan.input elapsed_ms=1.0 files=2', file=sys.stderr)"
        )
        command = [sys.executable, '-c', program]
        legacy = bench.run(command, os.environ.copy(), 10, legacy=True)
        current = bench.run(command, os.environ.copy(), 10)
        self.assertEqual([stage['stage'] for stage in legacy['stages']],
                         ['scan.input', 'graph.project'])
        self.assertEqual([stage['stage'] for stage in current['stages']], ['scan.input'])

    def test_failed_command_surfaces_diagnostics(self):
        with self.assertRaisesRegex(RuntimeError, 'diagnostic'):
            bench.run([sys.executable, '-c', "import sys; print('diagnostic', file=sys.stderr); sys.exit(1)"], os.environ.copy(), 10)

    def test_startup_can_publish_only_the_legacy_warmup(self):
        with tempfile.TemporaryDirectory() as raw:
            target = Path(raw) / 'source.py'
            target.write_text('pass\n')
            program = ("import pathlib,sys,time; p=pathlib.Path(sys.argv[1]); "
                       "print('watching fixture', flush=True); "
                       "exec(\"while 'readiness edit' not in p.read_text():\\n time.sleep(.01)\"); "
                       "print('startup scan: 1 files, python', file=sys.stderr, flush=True); "
                       "exec(\"while 'acceptance watch edit' not in p.read_text():\\n time.sleep(.01)\"); "
                       "print('watch scan: 1 files, python', file=sys.stderr, flush=True); time.sleep(30)")
            def proof(*_args):
                identity = 'sha256:' + bench.digest(target)
                return dict(generation=identity, snapshot_id=identity, content_id=identity)
            with mock.patch.object(bench, 'published_source', side_effect=proof):
                result = bench.watch([sys.executable, '-c', program, target], os.environ.copy(),
                                     target, Path(raw), 'source.py', True, 10)
            self.assertIn('watch scan: 1', result['stderr'])
            self.assertGreaterEqual(result['elapsed_ms'], 0)
            self.assertEqual(result['publication']['content_id'], 'sha256:' + bench.digest(target))

    def test_publication_proof_binds_source_and_graph_for_both_layouts(self):
        with tempfile.TemporaryDirectory() as raw:
            repo = Path(raw); content = 'sha256:' + 'c' * 64
            body = json.dumps({'languages': [{'files': [{'path': 'source.py', 'content_id': content}]}]}).encode()
            semantic = 'sha256:' + hashlib.sha256(b'lexicon:snapshot:v1\0' + body).hexdigest()
            for old in (True, False):
                state = repo / ('old' if old else 'new'); state.mkdir()
                base = state / '.warlock'; base.mkdir()
                index = base / ('lexicon' if old else 'arcana/v2')
                (index / 'snapshots').mkdir(parents=True)
                (index / 'snapshots' / (semantic[7:] + '.json')).write_bytes(body + b'\n')
                if old:
                    graph = base / 'arcana'; directory = graph / 'snapshots' / semantic[7:]
                    directory.mkdir(parents=True)
                    (index / 'CURRENT').write_text(semantic)
                    (graph / 'CURRENT').write_text(semantic)
                else:
                    record = json.dumps({'snapshot_id': semantic}).encode()
                    generation = 'sha256:' + hashlib.sha256(b'arcana:generation:v2\0' + record).hexdigest()
                    parent = index / 'generations' / generation[7:]
                    directory = parent / 'graph'; directory.mkdir(parents=True)
                    (parent / 'manifest.json').write_bytes(record)
                    (index / 'CURRENT').write_text(generation)
                (directory / 'lexicon.snapshot').write_text(semantic)
                self.assertEqual(bench.published_source(state, old, 'source.py')['content_id'], content)
                (directory / 'lexicon.snapshot').write_text('wrong')
                with self.assertRaisesRegex(ValueError, 'graph does not bind'):
                    bench.published_source(state, old, 'source.py')

    def test_watch_does_not_accept_a_notice_from_before_the_edit(self):
        with tempfile.TemporaryDirectory() as raw:
            target = Path(raw) / 'source.py'; target.write_text('pass\n')
            program = ("import sys,time; "
                       "print('watch scan: 1 files, python', file=sys.stderr, flush=True); "
                       "print('watching fixture', flush=True); time.sleep(30)")
            def proof(*_args):
                identity = 'sha256:' + bench.digest(target)
                return dict(generation=identity, snapshot_id=identity, content_id=identity)
            with mock.patch.object(bench, 'published_source', side_effect=proof):
                with self.assertRaisesRegex(TimeoutError, 'edited source'):
                    bench.watch([sys.executable, '-c', program], os.environ.copy(),
                                target, Path(raw), 'source.py', False, 2)

    def test_watch_does_not_accept_notice_without_published_edit(self):
        with tempfile.TemporaryDirectory() as raw:
            target = Path(raw) / 'source.py'; target.write_text('pass\n')
            original = 'sha256:' + bench.digest(target)
            program = ("import pathlib,sys,time; p=pathlib.Path(sys.argv[1]); "
                       "print('watching fixture', flush=True); "
                       "exec(\"while 'readiness edit' not in p.read_text():\\n time.sleep(.01)\"); "
                       "print('watch scan: 1 files, python', file=sys.stderr, flush=True); time.sleep(30)")
            proof = dict(generation=original, snapshot_id=original, content_id=original)
            with mock.patch.object(bench, 'published_source', return_value=proof):
                with self.assertRaisesRegex(TimeoutError, 'edited source'):
                    bench.watch([sys.executable, '-c', program, target], os.environ.copy(),
                                target, Path(raw), 'source.py', False, 2)

    def test_order_can_be_reversed(self):
        spec = {'arcana': Path('arcana'), 'lexicon': None, 'adapters': Path('adapters')}
        argv = ['bench', '--corpus', 'repo', '--revision', 'a' * 40, '--edit', 'a.py',
                '--old-bundle', 'old', '--new-bundle', 'new', '--order', 'new-old']
        with mock.patch.object(sys, 'argv', argv), mock.patch.object(bench, 'bundle', return_value=spec), \
             mock.patch.object(bench, 'tree_hash', return_value=None), \
             mock.patch.object(bench, 'digest', return_value='x'), \
             mock.patch.object(bench, 'scenario', return_value=({}, {'head': 'same'})) as scenario, \
             contextlib.redirect_stdout(io.StringIO()):
            bench.main()
        self.assertEqual([call.args[1] for call in scenario.call_args_list], [False, True])

    def test_helper_tree_hash_tracks_file_changes(self):
        with tempfile.TemporaryDirectory() as raw:
            root = Path(raw); (root / 'module.py').write_text('one')
            before = bench.tree_hash(root)
            self.assertEqual(before['files']['module.py'], bench.digest(root / 'module.py'))
            (root / 'module.py').write_text('two')
            self.assertNotEqual(before['sha256'], bench.tree_hash(root)['sha256'])

    def test_write_samples_count_each_process_once(self):
        root, child = mock.Mock(pid=1), mock.Mock(pid=2)
        root.children.side_effect = [[child], []]
        writes = {}
        for proc in (root, child):
            proc.create_time.return_value = 1
            proc.memory_info.return_value.rss = 3
            proc.io_counters.return_value.write_bytes = 10
        self.assertEqual(read_tree(root, writes), (6, True))
        root.io_counters.return_value.write_bytes = 12
        self.assertEqual(read_tree(root, writes), (3, True))
        self.assertEqual(sum(writes.values()), 22)

    def test_lookup_separates_first_read_and_detects_changed_results(self):
        def result(ms, id='first'):
            return dict(elapsed_ms=ms, stdout=json.dumps([dict(id=id)]))
        with mock.patch.object(bench, 'run', side_effect=[result(200), result(10), result(20)]) as run:
            measured = bench.lookups(['cli', 'find', 'term'], {}, 30, 'term', 2)
        self.assertEqual(measured['median_repeat_ms'], 15)
        self.assertEqual(measured['first_ms'], 200)
        self.assertIn('--no-refresh', run.call_args.args[0])
        with mock.patch.object(bench, 'run', side_effect=[result(1), result(2, 'other')]):
            with self.assertRaisesRegex(RuntimeError, 'different nodes'):
                bench.lookups(['cli'], {}, 30, 'term', 1)

    @mock.patch.object(bench.time, 'sleep')
    def test_cleanup_retries_only_transient_sharing_violations(self, sleep):
        locked = PermissionError('checkout in use')
        locked.winerror = 32
        with mock.patch.object(bench.tempfile, 'TemporaryDirectory') as directory:
            cleanup = directory.return_value.cleanup
            cleanup.side_effect = [locked, None]
            with bench.temporary_checkout():
                pass
            sleep.assert_called_once()
            self.assertEqual(cleanup.call_count, 2)

            for error, attempts in [(PermissionError('denied'), 1), (locked, 6)]:
                cleanup.reset_mock()
                cleanup.side_effect = error
                with self.assertRaises(PermissionError), bench.temporary_checkout():
                    pass
                self.assertEqual(cleanup.call_count, attempts)

    def test_scenario_routes_all_phases_and_isolates_state(self):
        calls = []
        def fake_run(command, env, timeout, *, legacy=False):
            calls.append([str(p) for p in command])
            return {'stdout': json.dumps({'mode': 'overlay', 'fallback': None}), 'stderr': ''}
        def fake_archive(repo, revision, destination):
            (destination / 'source.py').write_text('pass\n')
            return {'head': 'same', 'tree': 'same'}
        with mock.patch.object(bench, 'archive', fake_archive), mock.patch.object(bench, 'run', fake_run), mock.patch.object(bench, 'watch', return_value={'elapsed_ms': 1}):
            result, fixture = bench.scenario({'lexicon': Path('lexicon'), 'arcana': Path('arcana'), 'adapters': Path('adapters')}, True, Path('unused'), 'a' * 40, 'source.py', 10)
        self.assertEqual(list(result), ['cold_index', 'cold_graph', 'noop', 'edit', 'structure', 'rebuild', 'watch'])
        self.assertEqual([c[1] for c in calls], ['init', 'sync', 'scan', 'scan', 'scan', 'rebuild'])
        self.assertIn('--register', calls[1])
        self.assertEqual(result['noop']['publication']['mode'], 'overlay')
        self.assertEqual(fixture['head'], 'same')


if __name__ == '__main__':
    unittest.main()
