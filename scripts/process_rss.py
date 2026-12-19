"""Process-tree memory sampling shared by the local profilers."""

import subprocess
import time

try:
    import psutil
except ImportError as exc:
    raise SystemExit("Process-tree RSS sampling requires psutil. Run python -m pip install psutil.") from exc


def read_tree(root) -> tuple[int | None, bool]:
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
