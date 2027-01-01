"""One long-lived JSON Lines candidate per worker."""

import argparse
import difflib
import json
import shlex
import subprocess
import sys
from concurrent.futures import ProcessPoolExecutor
from multiprocessing.util import Finalize
from pathlib import Path

from baseline import dump, export


class CandidateError(Exception):
    pass


def normalized(result):
    for error in result["errors"]:
        if error["class"] in ("LexerError", "ParserSyntaxError"):
            return [error["file"], error["line"]]
        error.pop("message", None)
    for q in result["queries"]:
        if "rows" in q and not q["ordered"]:
            q["rows"].sort(key=dump)
    return result


def start(command):
    global candidate
    candidate = subprocess.Popen(
        shlex.split(command),
        text=True,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        encoding="utf8",
    )

    def finish():
        candidate.stdin.close()
        candidate.wait()

    Finalize(None, finish, exitpriority=1)


def compare(request):
    expected = normalized(export(**request))
    print(dump(request), file=candidate.stdin, flush=True)
    response = json.loads(candidate.stdout.readline())
    if "error" in response:
        raise CandidateError(f'{request["file"]}: {response["error"]}')
    actual = normalized(response)

    def lines(x):
        return json.dumps(x, sort_keys=True, ensure_ascii=False, indent=2).splitlines(
            True
        )

    return "".join(
        difflib.unified_diff(
            lines(expected),
            lines(actual),
            request["file"] + " baseline",
            request["file"] + " candidate",
        )
    )


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("command")
    cli.add_argument("files", nargs="+")
    cli.add_argument("--mode", choices=["parse", "book", "load"], default="load")
    cli.add_argument("-q", dest="queries", action="append", default=[])
    args = cli.parse_args()
    jobs = [
        dict(file=str(Path(f).resolve()), mode=args.mode, queries=args.queries)
        for f in args.files
    ]
    different = False
    try:
        with ProcessPoolExecutor(
            min(4, len(jobs)), initializer=start, initargs=(args.command,)
        ) as pool:
            for diff in pool.map(compare, jobs):
                if diff:
                    print(diff)
                    different = True
    except CandidateError as error:
        print(f"Candidate rejected {error}", file=sys.stderr)
        raise SystemExit(2)
    raise SystemExit(int(different))
