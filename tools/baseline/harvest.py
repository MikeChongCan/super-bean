"""Run every ledger text of the official suite through our engine.

The suite runs unmodified against the official package. We record the text that
each test gives to the public parser and loader, and compare the baseline and a
candidate on that text. This also covers the tests in skips.txt, which call
private functions. The texts stay in a temporary folder.
"""

import argparse
import difflib
import json
import os
import random
import re
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import compare
from baseline import dump, export
from official import run

RECORD = """
import functools, json, random, textwrap
random.seed(int(os.environ["HARVEST_SEED"]))
from beancount import loader
from beancount.parser import parser

def record(module, name):
    original = getattr(module, name)

    @functools.wraps(original)
    def call(text, *args, **kwargs):
        clean = text.decode("utf8", "replace") if isinstance(text, bytes) else text
        if isinstance(clean, str):
            if kwargs.get("dedent"):
                clean = textwrap.dedent(clean)
            with open(os.environ["HARVEST"], "a") as out:
                out.write(json.dumps(clean) + "\\n")
        return original(text, *args, **kwargs)

    setattr(module, name, call)

record(parser, "parse_string")
record(loader, "load_string")
"""
METHODS = ["STRICT", "STRICT_WITH_SIZE", "FIFO", "LIFO", "HIFO", "NONE", "AVERAGE"]


def safe(text):
    # The baseline process dies on a division by zero in the grammar.
    return text.strip() and "/ 0" not in text


POSTING = re.compile(r"(?m)^[ \t]+(?:[!*?] +)?[A-Z][\w-]*(?::[A-Z0-9][\w-]*)+[^\n]*")
NUMBER = re.compile(r"(?<![\w.,/-])\d+(?:\.\d+)?(?![\w.,/-])")
DATE = re.compile(r"(?m)^(\d{4}[-/]\d\d[-/])\d\d")
TX = re.compile(
    r"(?m)^\d{4}[-/]\d\d[-/]\d\d[ \t]+(?:txn|[*!?])[ \t][^\n]*(?:\n[ \t]+[^\n]*)*"
)
AMOUNT = re.compile(r"(?<=\s)[+-]?\d+(?:\.\d+)?[ \t]+[A-Z][A-Z0-9._-]*\b")
METHOD = re.compile(
    r'(?m)^(?:option "booking_method"|\d{4}[-/]\d\d[-/]\d\d +open +[^\n]*?) +"('
    + "|".join(METHODS)
    + ')"'
)
KINDS = ("number", "date", "method", "swap", "posting", "amount")


def mutate(text, kind, rng):
    if kind == "method":
        matches = list(METHOD.finditer(text))
        if not matches:
            return text + f'\noption "booking_method" "{rng.choice(METHODS)}"\n'
        match = rng.choice(matches)
        return text[: match.start(1)] + rng.choice(METHODS) + text[match.end(1) :]
    if kind == "swap":
        transactions = list(TX.finditer(text))
        if len(transactions) < 2:
            return text
        a, b = sorted(rng.sample(transactions, 2), key=lambda m: m.start())
        return (
            text[: a.start()]
            + b[0]
            + text[a.end() : b.start()]
            + a[0]
            + text[b.end() :]
        )
    if kind == "date":
        matches = list(DATE.finditer(text))
    else:
        postings = list(POSTING.finditer(text))
        if kind == "posting":
            matches = postings
        else:
            pattern = NUMBER if kind == "number" else AMOUNT
            matches = [m for p in postings for m in pattern.finditer(text, *p.span())]
    if not matches:
        return text
    match = rng.choice(matches)
    value = ""
    if kind == "number":
        _, dot, fraction = match[0].partition(".")
        value = f"{rng.randint(1, 999)}{dot}{fraction}"
    if kind == "date":
        value = match[1] + f"{rng.randint(1, 28):02}"
    return text[: match.start()] + value + text[match.end() :]


def variants(texts, count, seed):
    rng = random.Random(seed)
    seen = set(texts)
    for i in range(count):
        kind = KINDS[i % len(KINDS)]
        for _ in range(10000):
            original = rng.choice(texts)
            result = mutate(original, kind, rng)
            if result == original:
                continue
            if kind in ("posting", "amount", "swap") and rng.randrange(2):
                result = mutate(result, rng.choice(("date", "number")), rng)
            if result not in seen and safe(result):
                seen.add(result)
                yield kind, result
                break
        else:
            raise ValueError(f"exhausted distinct {kind} variants at {i}")


def seeded_match(job, expected, actual):
    if job["mode"] != "load" or not isinstance(expected, dict):
        return False
    balances = Counter(
        (d["date"], dump(d["meta"]))
        for d in expected["directives"]
        if d["type"] == "Balance"
    )
    if not any(n > 1 for n in balances.values()):
        return False
    for seed in ("1", "4", "2", "3", "5", "6"):
        output = subprocess.check_output(
            [sys.executable, str(Path(__file__).with_name("baseline.py")), job["file"]],
            env=dict(os.environ, PYTHONHASHSEED=seed),
        )
        if compare.normalized(json.loads(output)) == actual:
            return True
    return False


def check(job):
    try:
        expected = export(**job)
    except (AttributeError, TypeError) as error:
        return job, "", type(error).__name__
    expected = compare.normalized(expected)
    print(dump(job), file=compare.candidate.stdin, flush=True)
    actual = compare.normalized(json.loads(compare.candidate.stdout.readline()))
    if expected == actual or seeded_match(job, expected, actual):
        return job, "", None

    def lines(value):
        return json.dumps(value, sort_keys=True, indent=2).splitlines(True)

    diff = difflib.unified_diff(
        lines(expected),
        lines(actual),
        job["file"] + " baseline",
        job["file"] + " candidate",
    )
    return job, "".join(diff), None


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("command", help="JSON Lines candidate, see compare.py")
    cli.add_argument("--variants", type=int, default=0)
    cli.add_argument("--seed", type=int, default=42)
    args = cli.parse_args()
    if args.variants < 0:
        cli.error("--variants must be nonnegative")
    with tempfile.TemporaryDirectory() as tmp:
        # macOS: /var is a link, and relative document paths would differ.
        tmp = Path(tmp).resolve()
        log = tmp / "texts.jsonl"
        status = run(
            prelude=RECORD,
            extra_env={
                "HARVEST": str(log),
                "HARVEST_SEED": str(args.seed),
                "PYTHONHASHSEED": "1",
            },
        )
        if status:
            sys.exit("the official suite failed with the recorder")
        texts = {json.loads(line) for line in log.read_text().splitlines()}
        texts = sorted(filter(safe, texts))
        jobs = []
        for i, text in enumerate(texts):
            cases = [(None, ["parse", "load"])] + [(m, ["book"]) for m in METHODS]
            for method, modes in cases:
                file = tmp / f"{i}-{method or 'plain'}.bean"
                # At the end, so that line numbers do not change.
                option = f'\noption "booking_method" "{method}"\n' if method else ""
                file.write_text(text + option)
                jobs += [{"file": str(file), "mode": m, "queries": []} for m in modes]
        for i, (kind, text) in enumerate(variants(texts, args.variants, args.seed)):
            file = tmp / f"variant-{i}-{kind}.bean"
            file.write_text(text)
            jobs.append({"file": str(file), "mode": "load", "queries": []})
        counts = Counter()
        coverage = Counter()
        with ProcessPoolExecutor(
            4, initializer=compare.start, initargs=(args.command,)
        ) as pool:
            for job, diff, error in pool.map(check, jobs, chunksize=16):
                key = "baseline " + error if error else "different" if diff else "same"
                name = Path(job["file"]).stem
                mode = job["mode"]
                if name.startswith("variant-"):
                    mode = "variant"
                    if not error:
                        coverage[name.split("-")[-1]] += 1
                counts[mode, key] += 1
                if diff:
                    print(diff)
        if args.variants:
            print("seed", args.seed, "variants compared", dict(coverage))
        print(len(texts), "texts", dict(counts))
        sys.exit(any(k == "different" for _, k in counts))
