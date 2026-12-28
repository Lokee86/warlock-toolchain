"""Process-tree memory sampling shared by the local profilers."""

import subprocess
import threading
import time

try:
    import psutil
except ImportError as exc:
    raise SystemExit("Process-tree RSS sampling requires psutil. Run python -m pip install psutil.") from exc


def read_tree(root, writes=None) -> tuple[int | None, bool]:
    complete = True
    try:
        children = root.children(recursive=True)
    except psutil.NoSuchProcess:
        return None, False
    except psutil.AccessDenied:
        children = []
        complete = False
    total = None
    members = {member.pid: member for member in [root, *children]}
    for member in members.values():
        try:
            rss = member.memory_info().rss
        except psutil.NoSuchProcess:
            continue
        except psutil.AccessDenied:
            complete = False
            continue
        total = (total or 0) + rss
        if writes is not None:
            try:
                # Absolute counters. Keep one last observation per process,
                # including children which have exited between samples.
                writes[(member.pid, member.create_time())] = member.io_counters().write_bytes
            except (AttributeError, NotImplementedError, psutil.Error):
                # Per-process I/O counters are optional; retain earlier samples.
                continue
    return total, complete and total is not None


def sample_tree_rss(
    process: subprocess.Popen, timeout_seconds: float | None = None, *, interval: float = 0.05
) -> tuple[int | None, bool, bool]:
    """Return observed peak bytes, sample completeness and timeout status."""
    started = time.perf_counter()
    peak = None
    complete = True
    try:
        root = psutil.Process(process.pid)
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        root = None
    while process.poll() is None:
        if root is not None:
            total, sampled = read_tree(root)
            complete &= sampled
            if total is not None:
                peak = max(peak or 0, total)
        if timeout_seconds is not None and time.perf_counter() - started >= timeout_seconds:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait(timeout=5)
            return peak, complete and peak is not None, True
        time.sleep(interval)
    return peak, complete and peak is not None, False


class TreeRssSampler:
    """Sample a running subprocess tree's peak RSS on a background thread.

    Unlike `sample_tree_rss`, which polls on the caller's thread and can add up
    to one polling interval of dead time after the subprocess exits, `stop()`
    wakes the sampler immediately via a `threading.Event`, so wall-clock
    measured before `stop()` is not inflated by sampling.
    """

    def __init__(self, process: subprocess.Popen, *, interval: float = 0.05, track_writes: bool = False) -> None:
        self.peak: int | None = None
        self._writes = {} if track_writes else None
        self.complete = True
        self._stop = threading.Event()
        self._thread = threading.Thread(
            target=self._sample, args=(process,), kwargs={"interval": interval}, daemon=True
        )
        self._thread.start()

    def _sample(self, process: subprocess.Popen, *, interval: float) -> None:
        try:
            root = psutil.Process(process.pid)
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            root = None
        while not self._stop.is_set():
            if root is not None:
                total, sampled = read_tree(root, self._writes)
                self.complete &= sampled
                if total is not None:
                    self.peak = max(self.peak or 0, total)
            self._stop.wait(interval)

    @property
    def observed_write_bytes(self) -> int | None:
        """Sum the last observed per-process counter after stop()."""
        return sum(self._writes.values()) if self._writes else None

    def stop(self) -> tuple[int | None, bool]:
        """Stop sampling, join the thread, return (peak bytes, completeness)."""
        self._stop.set()
        self._thread.join()
        return self.peak, self.complete and self.peak is not None
