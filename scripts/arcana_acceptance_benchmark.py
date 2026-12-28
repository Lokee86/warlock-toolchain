#!/usr/bin/env python3
"""Compare old Lexicon+Arcana and unified Arcana on isolated Git archives."""
import argparse
from collections import Counter
from contextlib import contextmanager
import hashlib
import json
import math
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import tarfile
import tempfile
import time

import psutil
from process_rss import TreeRssSampler
from benchmark_scale import adapter_modes

PERF = re.compile(r'^\[lexicon-perf\] stage=([^ ]+) elapsed_ms=([\d.]+)(.*)$', re.M)


def digest(path):
    h = hashlib.sha256()
    with path.open('rb') as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def tree_hash(directory):
    if directory.is_symlink():
        raise ValueError(f'cannot establish helper provenance through symlink: {directory}')
    if not directory.is_dir():
        return None
    files = {}
    for path in sorted(directory.rglob('*')):
        if path.is_symlink():
            raise ValueError(f'cannot establish helper provenance through symlink: {path}')
        if path.is_file():
            files[path.relative_to(directory).as_posix()] = digest(path)
    encoded = json.dumps(files, sort_keys=True, separators=(',', ':')).encode()
    return {'path': str(directory), 'sha256': hashlib.sha256(encoded).hexdigest(), 'files': files}


def source_tree_hash(directory):
    """Hash archived files, links and modes, including files ignored by Git."""
    entries = []
    for path in sorted(directory.rglob('*')):
        name = path.relative_to(directory).as_posix()
        if path.is_symlink():
            entries.append((name, 'link', os.readlink(path)))
        elif path.is_file():
            entries.append((name, 'file', digest(path), bool(path.stat().st_mode & 0o111)))
        elif path.is_dir():
            entries.append((name, 'directory'))
    return hashlib.sha256(json.dumps(entries, ensure_ascii=False, separators=(',', ':')).encode()).hexdigest()


def bundle(root, old):
    suffix = '.exe' if os.name == 'nt' else ''
    root = root.resolve(strict=True)
    def binary(name):
        for path in (root / 'bin' / (name + suffix), root / (name + suffix)):
            if path.is_file():
                return path
        raise ValueError(f'{name} binary missing in {root}')
    arcana = binary('arcana')
    lexicon = binary('lexicon') if old else None
    adapters = next((p for p in (root / 'adapters', root / 'bin' / 'adapters') if p.is_dir()), None)
    if adapters is None:
        raise ValueError(f'adapters directory missing in {root}')
    return {'arcana': arcana, 'lexicon': lexicon, 'adapters': adapters}


def archive(repository, revision, destination):
    if not re.fullmatch(r'[0-9a-f]{40}', revision):
        raise ValueError('revision must be the full pinned commit ID')
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith('GIT_')}
    env.update(GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull,
               GIT_ATTR_NOSYSTEM='1', GIT_AUTHOR_DATE='2000-01-01T00:00:00+00:00',
               GIT_COMMITTER_DATE='2000-01-01T00:00:00+00:00')
    resolved = subprocess.check_output(['git', '-C', str(repository), 'rev-parse', '--verify', revision + '^{commit}'], text=True, env=env).strip()
    if revision != resolved:
        raise ValueError('revision must be the full pinned commit ID')
    with tempfile.TemporaryFile() as stream:
        subprocess.run(['git', '-C', str(repository), 'archive', '--format=tar', resolved], stdout=stream, env=env, check=True)
        stream.seek(0)
        with tarfile.open(fileobj=stream) as tar:
            tar.extractall(destination, filter='data')
    for name in ('.warlock', '.lexicon', '.arcana'):
        path = destination / name
        if path.exists() or path.is_symlink():
            raise ValueError(f'archived corpus contains existing state: {name}')
    source_hash = source_tree_hash(destination)
    # A fresh commit is needed for scanners, but timestamps, hooks, Git config,
    # and inherited GIT_* variables must not make the two fixtures diverge.
    def git(*args):
        return subprocess.run(['git', '-C', str(destination), '-c', 'core.autocrlf=false',
            '-c', 'core.hooksPath=.git/benchmark-no-hooks', '-c', 'commit.gpgsign=false',
            '-c', 'user.name=bench', '-c', 'user.email=bench@example.com', *args],
            env=env, check=True, capture_output=True, text=True).stdout.strip()
    git('init', '-q')
    git('add', '-A')
    git('commit', '--allow-empty', '-qm', 'corpus')
    return {'head': git('rev-parse', 'HEAD'), 'tree': git('rev-parse', 'HEAD^{tree}'),
            'archive_tree_sha256': source_hash}


def stop_tree(process):
    try:
        root = psutil.Process(process.pid)
        children = root.children(recursive=True)
    except psutil.NoSuchProcess:
        children = []
    for child in reversed(children):
        try:
            child.kill()
        except psutil.NoSuchProcess:
            # The child has already exited.
            continue
    if process.poll() is None:
        process.kill()
    process.wait()


def metrics(stderr, stdout=''):
    def records(text):
        return [(name, elapsed, fields.strip()) for name, elapsed, fields in PERF.findall(text)]
    errors = records(stderr)
    seen = Counter(errors)
    extra = []
    for record in records(stdout):
        if seen[record]:
            seen[record] -= 1
        else:
            extra.append(record)
    stages = [{'stage': name, 'elapsed_ms': float(elapsed), 'fields': fields}
              for name, elapsed, fields in (*errors, *extra)]
    modes = adapter_modes(stderr + '\n' + stdout)
    return {'stages': stages, 'adapter_modes': {k: sorted(v) for k, v in modes.items()}}


def state_bytes(repo):
    total = 0
    for name in ('.warlock', '.lexicon', '.arcana'):
        for path in (repo / name).rglob('*'):
            if path.is_file() and not path.is_symlink():
                total += path.stat().st_size
    return total


def checked_id(value):
    if not re.fullmatch(r'sha256:[0-9a-f]{64}', value):
        raise ValueError(f'invalid published identity: {value!r}')
    return value[7:]


def published_source(repo, old, relative):
    """Read an immutable publication, returning None if the head is moving."""
    if old:
        index = repo / '.warlock' / 'lexicon'
        graph = repo / '.warlock' / 'arcana'
        index_head = (index / 'CURRENT').read_text(encoding='utf-8').strip()
        generation = (graph / 'CURRENT').read_text(encoding='utf-8').strip()
        if index_head != generation:
            return None
        semantic = index_head
        graph_dir = graph / 'snapshots' / checked_id(generation)
        head_file = graph / 'CURRENT'
    else:
        index = repo / '.warlock' / 'arcana' / 'v2'
        head_file = index / 'CURRENT'
        generation = head_file.read_text(encoding='utf-8').strip()
        graph_dir = index / 'generations' / checked_id(generation)
        record_bytes = (graph_dir / 'manifest.json').read_bytes()
        if 'sha256:' + hashlib.sha256(b'arcana:generation:v2\0' + record_bytes).hexdigest() != generation:
            raise ValueError('generation manifest digest mismatch')
        semantic = json.loads(record_bytes)['snapshot_id']
        graph_dir = graph_dir / 'graph'
    # Store::prepare appends a line feed after computing the semantic ID.
    stored = (index / 'snapshots' / (checked_id(semantic) + '.json')).read_bytes()
    snapshot_bytes = stored.removesuffix(b'\n')
    if 'sha256:' + hashlib.sha256(b'lexicon:snapshot:v1\0' + snapshot_bytes).hexdigest() != semantic:
        raise ValueError('snapshot manifest digest mismatch')
    if (graph_dir / 'lexicon.snapshot').read_text(encoding='utf-8').strip() != semantic:
        raise ValueError('graph does not bind the selected semantic snapshot')
    files = [entry for language in json.loads(snapshot_bytes).get('languages', [])
             for entry in language.get('files', []) if entry.get('path') == relative]
    if len(files) != 1:
        raise ValueError(f'expected exactly one indexed source: {relative}')
    checked_id(files[0]['content_id'])
    if head_file.read_text(encoding='utf-8').strip() != generation:
        return None
    if old and (index / 'CURRENT').read_text(encoding='utf-8').strip() != semantic:
        return None
    return {'generation': generation, 'snapshot_id': semantic, 'content_id': files[0]['content_id']}


def run(command, env, timeout, *, legacy=False):
    with tempfile.TemporaryFile(mode='w+t', encoding='utf-8') as out, tempfile.TemporaryFile(mode='w+t', encoding='utf-8') as err:
        start = time.perf_counter()
        process = subprocess.Popen([str(x) for x in command], stdout=out, stderr=err, env=env)
        sampler = TreeRssSampler(process, track_writes=True)
        try:
            try:
                code = process.wait(timeout=timeout)
            except subprocess.TimeoutExpired:
                stop_tree(process)
                raise TimeoutError(f'timed out: {command}')
            elapsed = (time.perf_counter() - start) * 1000
        finally:
            peak, complete = sampler.stop()
        out.seek(0); stdout = out.read()
        err.seek(0); stderr = err.read()
    if code:
        raise RuntimeError(f'command failed ({code}): {command}\n{stderr}\n{stdout}')
    return {'elapsed_ms': elapsed, 'peak_rss_bytes': peak, 'rss_complete': complete,
            'observed_write_bytes': sampler.observed_write_bytes,
            'stdout': stdout, 'stderr': stderr, **metrics(stderr, stdout if legacy else '')}


def watch(command, env, target, repo, relative, old, timeout):
    with tempfile.TemporaryDirectory(prefix='arcana-watch-') as temp, (Path(temp) / 'out').open('w', encoding='utf-8') as out, (Path(temp) / 'err').open('w', encoding='utf-8') as err:
        out_path, err_path = Path(temp) / 'out', Path(temp) / 'err'
        process = subprocess.Popen([str(x) for x in command], stdout=out, stderr=err, env=env)
        sampler = TreeRssSampler(process, track_writes=True)
        try:
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                if 'watching ' in out_path.read_text(encoding='utf-8'):
                    break
                if process.poll() is not None:
                    raise RuntimeError('watch exited before readiness')
                time.sleep(.05)
            else:
                raise TimeoutError('watch readiness timed out')
            initial = published_source(repo, old, relative)
            if initial is None or initial['content_id'] != 'sha256:' + digest(target):
                raise RuntimeError('watch requires a stable publication of the initial file')

            def edit_and_wait(comment, prior, *, warmup=False):
                # The old CLI prints its banner before the startup scan.
                # Only its untimed warm-up may be published by that scan.
                sources = 'startup|watch|reconcile' if (old and warmup) else 'watch|reconcile'
                offset = len(err_path.read_text(encoding='utf-8'))
                start = time.perf_counter()
                with target.open('a', encoding='utf-8') as stream:
                    stream.write('\n# ' + comment + '\n')
                expected = 'sha256:' + digest(target)
                deadline = time.monotonic() + timeout
                while time.monotonic() < deadline:
                    text = err_path.read_text(encoding='utf-8')
                    new_text = text[offset:]
                    if 'scan failed:' in new_text or 'reconciliation failed:' in new_text or process.poll() is not None:
                        raise RuntimeError(f'watch failed: {new_text}')
                    notice = re.search(rf'({sources}) scan: [1-9]', new_text)
                    try:
                        proof = published_source(repo, old, relative) if notice else None
                    except FileNotFoundError:
                        proof = None  # pointer may have advanced while reading
                    if (proof and proof['generation'] != prior['generation']
                            and proof['snapshot_id'] != prior['snapshot_id']
                            and proof['content_id'] == expected):
                        return (time.perf_counter() - start) * 1000, proof, notice.group(1), text
                    time.sleep(.05)
                raise TimeoutError('watch did not publish the edited source and report a scan')

            _, ready, _, _ = edit_and_wait('arcana acceptance readiness edit', initial, warmup=True)
            elapsed, proof, source, text = edit_and_wait('arcana acceptance watch edit', ready)
        finally:
            stop_tree(process)
            peak, complete = sampler.stop()
        stdout = out_path.read_text(encoding='utf-8') if old else ''
        return {'elapsed_ms': elapsed, 'peak_rss_bytes': peak, 'rss_complete': complete,
                'observed_write_bytes': sampler.observed_write_bytes,
                'readiness_publication': ready, 'publication': proof, 'notice_source': source,
                'stdout': stdout, 'stderr': text, **metrics(text, stdout)}


def lookups(command, env, timeout, term, samples):
    # Run last so an old lookup cache cannot affect state or scan timings.
    timings = []
    ids = None
    for _ in range(samples + 1):
        result = run([*command, '--no-refresh', '--json'], env, timeout)
        current = [node['id'] for node in json.loads(result['stdout'])]
        if not current:
            raise RuntimeError(f'lookup term returned no nodes: {term}')
        if ids is not None and current != ids:
            raise RuntimeError('repeated lookups returned different nodes')
        ids = current
        timings.append(result['elapsed_ms'])
    return {'term': term, 'node_ids': ids, 'first_ms': timings[0],
            'repeat_ms': timings[1:], 'median_repeat_ms': statistics.median(timings[1:])}


@contextmanager
def temporary_checkout():
    directory = tempfile.TemporaryDirectory(prefix='arcana-acceptance-')
    try:
        yield directory.name
    finally:
        # Windows can briefly retain a handle to the checkout after a child exits.
        for attempt in range(6):
            try:
                directory.cleanup()
                break
            except PermissionError as error:
                if getattr(error, 'winerror', None) != 32 or attempt == 5:
                    raise
                time.sleep(0.1 * 2**attempt)


def scenario(spec, old, repository, revision, edit, timeout, term=None, samples=5):
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith('GIT_')}
    env.update(GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull, GIT_ATTR_NOSYSTEM='1')
    for name in ('LEXICON_STATE_DIR', 'ARCANA_STATE_DIR', 'WARLOCK_STATE_DIR'):
        env.pop(name, None)
    env['LEXICON_PERF'] = '1'
    with temporary_checkout() as temp:
        repo = Path(temp) / 'repo'; repo.mkdir()
        fixture = archive(repository, revision, repo)
        target = repo / edit
        if not target.is_file() or target.is_symlink() or not target.resolve().is_relative_to(repo):
            raise ValueError('edit path must identify a regular file inside the archived corpus')
        fixture['initial_source_sha256'] = digest(target)
        base = spec['lexicon'] if old else spec['arcana']
        root = ['--repo', repo]
        phases = {}
        def measure(name, command):
            before = state_bytes(repo)
            result = run(command, env, timeout, legacy=old)
            after = state_bytes(repo)
            result.update(state_bytes_after=after, state_bytes_delta=after - before)
            try:
                report = json.loads(result['stdout'])
                result['publication'] = {k: report.get(k) for k in ('mode', 'fallback', 'changed')}
            except (ValueError, AttributeError):
                # Older commands need not emit a JSON publication report.
                phases[name] = result
                return
            phases[name] = result
        measure('cold_index', [base, 'init', *root, '--languages', 'python', '--adapters', spec['adapters']] + ([] if old else ['--json']))
        if old:
            measure('cold_graph', [spec['arcana'], 'sync', *root, '--register'])
        def scan(name):
            measure(name, [base, 'scan', *root] + ([] if old else ['--json']))
        scan('noop')
        with target.open('a', encoding='utf-8') as stream:
            stream.write('\n# arcana acceptance edit\n')
        scan('edit')
        added = target.parent / 'arcana_acceptance_generated.py'
        if added.exists() or added.is_symlink():
            raise ValueError('reserved structural fixture already exists')
        added.write_text('def arcana_acceptance_generated():\n    return 1\n', encoding='utf-8')
        scan('structure')
        measure('rebuild', [base, 'rebuild', *root] + ([] if old else ['--json']))
        fixture['prewatch_source_sha256'] = digest(target)
        before = state_bytes(repo)
        phases['watch'] = watch([base, 'demon' if old else 'watch', *root], env,
                                target, repo, Path(edit).as_posix(), old, timeout)
        fixture['final_source_sha256'] = digest(target)
        after = state_bytes(repo)
        phases['watch'].update(state_bytes_after=after, state_bytes_delta=after - before)
        if term:
            phases['lookup'] = lookups([base, 'find', term, *root], env, timeout, term, samples)
        return phases, fixture


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--corpus', type=Path, required=True)
    parser.add_argument('--revision', required=True)
    parser.add_argument('--edit', required=True, help='relative Python file in archived commit')
    parser.add_argument('--old-bundle', type=Path, required=True)
    parser.add_argument('--new-bundle', type=Path, required=True)
    parser.add_argument('--timeout', type=float, default=900)
    parser.add_argument('--find', help='optional lookup term expected to have results on both sides')
    parser.add_argument('--lookup-samples', type=int, default=5, help='number of repeat queries after first lookup')
    parser.add_argument('--order', choices=('old-new', 'new-old'), default='old-new')
    args = parser.parse_args()
    if args.lookup_samples < 1:
        parser.error('lookup samples must be positive')
    if not math.isfinite(args.timeout) or args.timeout <= 0 or Path(args.edit).is_absolute() or '..' in Path(args.edit).parts:
        parser.error('timeout must be positive and edit must be a relative path without ..')
    return args


def main():
    args = parse_args()
    old, new = bundle(args.old_bundle, True), bundle(args.new_bundle, False)
    specs = {'old': old, 'new': new}
    binaries = {name: {k: {'path': str(v), 'sha256': digest(v)}
                       for k, v in spec.items() if k != 'adapters' and v}
                for name, spec in specs.items()}
    helpers = {name: tree_hash(spec['adapters'] / 'python') for name, spec in specs.items()}
    result = {'schema': 'arcana.acceptance.v2', 'revision': args.revision, 'edit': args.edit,
              'order': args.order, 'binaries': binaries, 'python_helpers': helpers,
              'harness_python': {'path': sys.executable, 'sha256': digest(Path(sys.executable))},
              'fixtures': {}}
    for name in args.order.split('-'):
        result[name], result['fixtures'][name] = scenario(
            specs[name], name == 'old', args.corpus, args.revision, args.edit,
            args.timeout, args.find, args.lookup_samples)
        if tree_hash(specs[name]['adapters'] / 'python') != helpers[name]:
            raise RuntimeError(f'{name} Python helper changed during measurement')
        for key, record in binaries[name].items():
            if digest(specs[name][key]) != record['sha256']:
                raise RuntimeError(f'{name} {key} binary changed during measurement')
    if result['fixtures']['old'] != result['fixtures']['new']:
        raise RuntimeError(f"fixture provenance differs: {result['fixtures']}")
    if args.find:
        result['lookup_ids_equal'] = result['old']['lookup']['node_ids'] == result['new']['lookup']['node_ids']
    print(json.dumps(result, indent=2))


if __name__ == '__main__':
    main()
