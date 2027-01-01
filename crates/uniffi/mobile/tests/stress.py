"""Stress the Mac fixture executable with independent hash seeds and ledger orders."""

import argparse
import concurrent.futures
import json
import os
import subprocess
from pathlib import Path


def compare(seed):
    env = dict(os.environ, PYTHONHASHSEED=str(seed), SUPERBEAN_FIXTURE_ORDER=str(seed))
    result = subprocess.run(
        [args.binary, args.data], env=env, check=True, capture_output=True, timeout=120
    )
    (args.output / f"{seed}.json").write_bytes(result.stdout)
    report = json.loads(result.stdout)
    if (report["failures"] or report["comparisons"] != 3 * report["ledgers"]
            or len(report["external_plugin_load_ms"]) != 10 or not report["queries"]):
        raise ValueError(f"seed {seed}: see {args.output}/{seed}.json")
    return report["comparisons"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("data", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--count", type=int, default=200)
    args = parser.parse_args()
    if args.count < 1:
        parser.error("expected a positive count")
    args.output.mkdir(parents=True, exist_ok=True)
    load = subprocess.Popen(["yes"], stdout=subprocess.DEVNULL)
    try:
        with concurrent.futures.ThreadPoolExecutor(3) as pool:
            total = sum(pool.map(compare, range(args.count)))
        print(f"{args.count} runs, {total} comparisons passed")
    finally:
        load.terminate()
        load.wait()
