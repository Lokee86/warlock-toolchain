from __future__ import annotations

from datetime import datetime, timezone
import json
from pathlib import Path
import subprocess
import time
from typing import Any

from benchmark_grounding import Finding, GroundingReport, summarize_audit, validate_answer


def read_usage(path: Path) -> tuple[Any, str | None]:
    try:
        return json.loads(path.read_text(encoding="utf-8")), None
    except FileNotFoundError:
        return None, None
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        return None, str(error)


def stop_run(process: subprocess.Popen) -> int | None:
    process.kill()
    try:
        return process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        return process.poll()


def timeout_report(exit_code: int | None) -> GroundingReport:
    detail = "termination unconfirmed" if exit_code is None else f"exit code {exit_code}"
    return GroundingReport(findings=[Finding("timeout", f"Agent timed out, {detail}")])


def collect_runs(
    active: dict[str, tuple],
    *,
    checkout_by_condition: dict[str, Path],
    output: Path,
    expected_sections: list[str],
    required_path_prefixes: list[str],
    timeout_seconds: int = 2400,
) -> dict[str, dict[str, Any]]:
    results: dict[str, dict[str, Any]] = {}
    pending = set(active)
    while pending:
        for condition in list(pending):
            process, started, stdout_file, stderr_file, usage = active[condition]
            exit_code = process.poll()
            timed_out = exit_code is None
            if timed_out:
                if time.perf_counter() - started <= timeout_seconds:
                    continue
                exit_code = stop_run(process)
            finished = time.perf_counter()
            stdout_file.close()
            stderr_file.close()
            # An unconfirmed stop can leave a writer active. Never consume live output.
            usage_data, usage_error = read_usage(usage) if exit_code is not None else (None, None)
            audit_path = None
            answer_bytes = None
            if timed_out:
                grounding = timeout_report(exit_code)
            else:
                answer_path = output / f"{condition}.stdout.txt"
                answer = answer_path.read_bytes() if answer_path.is_file() else b""
                answer_bytes = len(answer)
                if condition == "grimoire":
                    audit_path = output / "grimoire.mcp-audit.jsonl"
                grounding = validate_answer(
                    checkout_by_condition[condition],
                    answer.decode("utf-8"),
                    exit_code=exit_code,
                    expected_sections=expected_sections,
                    audit_log=audit_path,
                    require_grimoire_handles=False,
                    required_path_prefixes=required_path_prefixes,
                )
            (output / f"{condition}.grounding.json").write_text(
                json.dumps(grounding.to_dict(), indent=2) + "\n", encoding="utf-8"
            )
            execution_valid = not timed_out and exit_code == 0
            results[condition] = {
                "exit_code": exit_code,
                "timed_out": timed_out,
                "termination_confirmed": exit_code is not None,
                "usage_error": usage_error,
                "elapsed_seconds": round(finished - started, 3),
                "usage": usage_data,
                "answer_bytes": answer_bytes,
                "discovery_output": summarize_audit(audit_path),
                "grounding": grounding.to_dict(),
                "execution_valid": execution_valid,
                "grounding_valid": grounding.valid,
                "eligible_for_scoring": execution_valid and grounding.valid,
                "quality_assessed": False,
                "completed_at": datetime.now(timezone.utc).isoformat(),
            }
            pending.remove(condition)
        if pending:
            time.sleep(1)
    return results
