import argparse
import os
import sys
from pathlib import Path

from baseline import dump, export

ROOT = Path(__file__).resolve().parents[2] / "tests"


def queries(f):
    if f.parent.name != "bql":
        return []
    return [
        line.split('"')[3] for line in f.read_text().splitlines() if " query " in line
    ]


def check(write=False):
    expected = ROOT / "expected"
    stale = set(expected.rglob("*.json"))
    failures = []
    for f in sorted((ROOT / "ledgers").glob("*/*.bean")):
        out = expected / f.parent.name / (f.stem + ".json")
        stale.discard(out)
        data = {
            m: export(f, m, queries(f) if m == "load" else [])
            for m in ("parse", "book", "load")
        }
        text = dump(data) + "\n"
        if write:
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(text)
        elif not out.exists() or text != out.read_text():
            failures.append(out)
    for p in failures + sorted(stale):
        print(p)
    return bool(failures or stale)


if __name__ == "__main__":
    if os.getenv("PYTHONHASHSEED") != "1":
        os.execve(
            sys.executable,
            [sys.executable, *sys.argv],
            dict(os.environ, PYTHONHASHSEED="1"),
        )
    cli = argparse.ArgumentParser()
    cli.add_argument("--write", action="store_true")
    raise SystemExit(check(**vars(cli.parse_args())))
