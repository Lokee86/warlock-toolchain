#!/usr/bin/env python3
"""Time read-only find calls against an already indexed checkout over persistent MCP.

Run with the optional MCP SDK, for example
uv run --no-project --with mcp==1.26.0 python scripts/mcp_find_benchmark.py --help
"""

import argparse
import asyncio
import hashlib
import json
import math
from pathlib import Path
import re
import sys
import time


def find_tool(names):
    matches = set(names) & {"warlock_lexicon_find", "warlock_arcana_find"}
    if len(matches) != 1:
        raise ValueError(f"Expected one find tool, got {sorted(matches)}")
    return matches.pop()


def snapshot_identity(tool, status):
    if tool == "warlock_arcana_find":
        analysis = status["analysis"]
        if analysis["freshness"] != "current":
            raise ValueError("Arcana requires a current indexed checkout")
        generation, snapshot = analysis["generation"], analysis["snapshot_id"]
    else:
        generation = snapshot = status["state"]["lexicon"]
    if not all(isinstance(value, str) and re.fullmatch(r"sha256:[0-9a-f]{64}", value)
               for value in (generation, snapshot)):
        raise ValueError("No valid published snapshot")
    return generation, snapshot


def result_identity(tool, value, generation, snapshot):
    if tool == "warlock_arcana_find":
        valid = value.get("generation") == generation and value.get("snapshot_id") == snapshot
    else:
        valid = value.get("snapshot") == generation
    if not valid:
        raise ValueError("Find returned a different snapshot")
    nodes = value.get("result")
    if not isinstance(nodes, list) or not nodes or any(
        not isinstance(node, dict) or not isinstance(node.get("id"), str) or not node["id"]
        for node in nodes
    ):
        raise ValueError("Find must return a nonempty list of identified nodes")
    encoded = json.dumps(nodes, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()
    return [node["id"] for node in nodes], hashlib.sha256(encoded).hexdigest()


def response(tool, result):
    # SDK 1 and 2 expose different Python field names for the same wire format.
    data = result.model_dump(by_alias=True)
    if data["isError"] or not isinstance(data.get("structuredContent"), dict):
        raise ValueError(f"{tool} failed or returned no structured result: {result.content}")
    return data["structuredContent"]


async def measure(client, tool, status, term, samples, clock=time.perf_counter, *, timeout=60):
    generation, snapshot = snapshot_identity(tool, status)
    args = {"query": term, "snapshot": generation, "limit": 20}
    timings = []
    expected = None
    for _ in range(samples + 1):
        start = clock()
        result = await asyncio.wait_for(client.call_tool(tool, args), timeout)
        elapsed = (clock() - start) * 1000
        identity = result_identity(tool, response(tool, result), generation, snapshot)
        if expected is not None and identity != expected:
            raise ValueError("Repeated find returned different results")
        expected = identity
        timings.append(elapsed)
    return {"tool": tool, "snapshot": snapshot, "generation": generation,
            "node_ids": expected[0], "result_sha256": expected[1], "result_count": len(expected[0]),
            "first_ms": timings[0], "samples_ms": timings[1:]}


async def benchmark(args):
    from mcp import ClientSession, StdioServerParameters
    from mcp.client.stdio import stdio_client

    params = StdioServerParameters(command=str(args.mcp), args=[
        "--repo", str(args.repo), "--data-dir", str(args.data_dir), "--bundle", str(args.bundle),
    ])
    start = time.perf_counter()
    async with stdio_client(params) as (read, write), ClientSession(read, write) as client:
        await asyncio.wait_for(client.initialize(), args.timeout)
        initialized = time.perf_counter()
        tools = await asyncio.wait_for(client.list_tools(), args.timeout)
        tool = find_tool(item.name for item in tools.tools)
        listed = time.perf_counter()
        status_result = await asyncio.wait_for(client.call_tool("warlock_status", {}), args.timeout)
        status = response("warlock_status", status_result)
        ready = time.perf_counter()
        result = await measure(client, tool, status, args.find, args.samples, timeout=args.timeout)
    return {"startup_ms": (initialized - start) * 1000, "list_ms": (listed - initialized) * 1000,
            "status_ms": (ready - listed) * 1000, **result}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mcp", type=Path, required=True, help="warlock-mcp executable")
    parser.add_argument("--repo", type=Path, required=True, help="already indexed isolated checkout")
    parser.add_argument("--data-dir", type=Path, required=True, help="existing isolated MCP data directory")
    parser.add_argument("--bundle", type=Path, required=True, help="matching installed tool bundle")
    parser.add_argument("--find", required=True, help="query expected to return nodes")
    parser.add_argument("--samples", type=int, default=5, help="repeated calls after the first")
    parser.add_argument("--timeout", type=float, default=60, help="per-request timeout in seconds")
    args = parser.parse_args()
    if args.samples < 1 or not math.isfinite(args.timeout) or args.timeout <= 0 or not args.find or args.find.startswith("-"):
        parser.error("use a positive sample count and timeout, and a nonempty find query")
    for name in ("mcp", "repo", "data_dir", "bundle"):
        path = getattr(args, name).resolve()
        if not (path.is_file() if name == "mcp" else path.is_dir()):
            parser.error(f"--{name.replace('_', '-')} must exist")
        setattr(args, name, path)
    try:
        result = asyncio.run(benchmark(args))
    except Exception as error:
        # Transport contexts may wrap the actual tool failure in a task group.
        while hasattr(error, "exceptions") and len(error.exceptions) == 1:
            error = error.exceptions[0]
        print(f"MCP benchmark failed: {type(error).__name__}: {error}", file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
