"""Compare seeded ledgers at load, including ledgers with Python plugins."""

import argparse
import json
import random
import subprocess
import sys
from collections import Counter
from decimal import InvalidOperation
from pathlib import Path
from tempfile import TemporaryDirectory

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "tools/baseline"))
from baseline import export
from compare import normalized
from generate import generate_ledger
from gen_syntax import generate


def tree(root, rng, counts):
    def write(path, lines):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join(lines) + "\n", encoding="utf8")
        counts["files"] += 1

    def chance(feature, probability):
        if rng.random() < probability:
            counts[feature] += 1
            return True
        return False

    main = root / "main.bean"
    raw = chance("raw", 0.15)
    currency = rng.choice(["USD", "CAD", "EUR"])
    lines = [
        f'option "operating_currency" "{currency}"',
        'option "documents" "docs"',
        'include "account.inc"',
    ]
    if raw:
        lines.append('option "plugin_processing_mode" "raw"')
    if chance("native", 0.65):
        lines.append('plugin "beancount.plugins.auto_accounts"')
    if chance("second_plugin", 0.3):
        lines.append('plugin "beancount.plugins.onecommodity"')
    if chance("recursive", 0.65):
        lines.append('include "parts/**/*.inc"')
    else:
        lines.append('include "parts/[ab]?/*.inc"')
    if chance("duplicate", 0.14):
        lines.append('include "./account.inc"')
    if chance("missing", 0.14):
        lines.append('include "missing*.inc"')
    account = [
        'option "title" "local"',
        'option "operating_currency" "EUR"',
        'plugin "ignored.child"',
        "2000-01-01 open Equity:E",
        "2000-01-01 open Assets:A",
    ]
    if chance("cycle", 0.12):
        account.append('include "main.bean"')
    write(root / "account.inc", account)
    write(root / "parts/.hidden.inc", ["2000-01-01 commodity HIDDEN"])
    write(root / "parts/.private/x.inc", ["2000-01-01 commodity PRIVATE"])
    for i in range(rng.randint(1, 5)):
        name = rng.choice("abc") + str(i)
        folder = root / "parts" / name
        if chance("nested", 0.45):
            folder /= f"level{rng.randrange(8)}"
        unit = rng.choice([currency, "USD", "CAD"])
        value = rng.randrange(-9, 20)
        child = [
            f'option "operating_currency" "{unit}"',
            f'2000-01-0{i+3} * "txn {i}"',
            f"  Assets:A {value}.00 {unit}",
            "  Equity:E",
        ]
        if chance("relative", 0.25):
            child.append(f'include "../extra-{i}.part"')
            write(folder.parent / f"extra-{i}.part", [f'2000-01-01 event "n" "{i}"'])
        write(folder / f"{i}.inc", child)
    if chance("document", 0.75):
        write(root / f"docs/Assets/A/2000-01-0{rng.randrange(1,9)}-proof.txt", ["proof"])
    if chance("explicit", 0.2):
        lines.append('2000-01-01 document Assets:A "missing.pdf"')
    if chance("pad", 0.75):
        lines.append("2000-01-02 pad Assets:A Equity:E")
    for unit in rng.sample(["USD", "CAD", "EUR"], rng.randint(1, 3)):
        counts["assertions"] += 1
        lines.append(f"2000-01-10 balance Assets:A {rng.randrange(-5,20)}.00 {unit}")
    write(main, lines)
    return main


PLUGIN = """\
from collections import namedtuple
from datetime import timedelta
from beancount.core.data import Event

__plugins__ = ("transform",)
GeneratedError = namedtuple("GeneratedError", "source message entry")


def transform(entries, options, config):
    action, operand = config.split(":")
    operand = int(operand)
    transactions = [entry for entry in entries if hasattr(entry, "postings")]
    target = transactions[operand % len(transactions)]
    if action == "add":
        return entries + [
            Event(target.meta.copy(), target.date + timedelta(days=operand), "generated", str(operand))
        ], []
    if action == "remove":
        return [entry for entry in entries if entry is not target or len(transactions) == 1], []
    if action == "change":
        return [
            entry._replace(narration=f"changed {operand}") if entry is target else entry
            for entry in entries
        ], []
    if action == "reorder":
        return list(reversed(entries)), []
    if action == "raise":
        raise ValueError(f"generated {operand}")
    return entries, [GeneratedError(target.meta, f"generated {operand}", target)]
"""
PLUGIN_ACTIONS = ("add", "remove", "change", "reorder", "raise", "error")


def plugin_case(root, rng, features):
    (root / "conformance_transform.py").write_text(PLUGIN, encoding="utf8")
    lines = ['option "insert_pythonpath" "TRUE"']
    if rng.randrange(2):
        lines.append('option "plugin_processing_mode" "raw"')
        features["raw"] += 1
    for _ in range(rng.randint(1, 4)):
        action = rng.choice(PLUGIN_ACTIONS)
        features[action] += 1
        lines.append(f'plugin "conformance_transform" "{action}:{rng.randrange(20)}"')
    lines += ["2000-01-01 open Assets:A", "2000-01-01 open Equity:E"]
    dates = rng.sample(range(2, 29), rng.randint(1, 8))
    for i, day in enumerate(dates):
        currency = rng.choice(["USD", "EUR", "CAD"])
        number = rng.randint(-1000, 1000)
        lines += [
            f'2000-02-{day:02d} * "transaction {i}"',
            f"  Assets:A {number}.00 {currency}",
            "  Equity:E",
        ]
    return "\n".join(lines) + "\n"


def run(args):
    counts = Counter()
    features = Counter()
    rng = random.Random(args.seed)
    with subprocess.Popen(
        [args.binary], text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE
    ) as candidate, TemporaryDirectory() as tmp:
        while counts["compared"] < args.count:
            index = counts["attempts"]
            counts["attempts"] += 1
            with TemporaryDirectory(dir=tmp) as folder:
                root = Path(folder).resolve()
                path = root / "main.bean"
                if args.mode == "tree":
                    path = tree(root, rng, features)
                elif args.mode == "booking":
                    ledger, emitted = generate_ledger(index + args.seed)
                    features.update(emitted)
                    path.write_text(ledger)
                elif args.mode == "plugin":
                    path.write_text(plugin_case(root, rng, features), encoding="utf8")
                else:
                    path.write_bytes(generate(rng, features))
                request = dict(file=str(path), mode="load", queries=[])
                print(json.dumps(request), file=candidate.stdin, flush=True)
                actual = json.loads(candidate.stdout.readline())
                try:
                    expected = export(**request)
                except (TypeError, AttributeError, InvalidOperation) as exc:
                    if args.mode != "syntax":
                        raise
                    counts[f"baseline exception: {exc}"] += 1
                    continue
                counts["compared"] += 1
                counts.update(e["class"] for e in expected["errors"])
                counts.update(d["type"] for d in expected["directives"])
                counts["padded"] += sum(d.get("flag") == "P" for d in expected["directives"])
                if normalized(actual) != normalized(expected):
                    counts["differences"] += 1
                    if counts["differences"] <= 5:
                        keys = [k for k in expected if expected[k] != actual.get(k)]
                        print(index, keys, file=sys.stderr)
                        for k in keys:
                            print(str(expected[k])[:900], str(actual.get(k))[:900], file=sys.stderr)
        candidate.stdin.close()
        if candidate.wait():
            raise RuntimeError("candidate failed")
    print(json.dumps(dict(counts=counts, features=features), sort_keys=True))
    return bool(counts["differences"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--count", type=int, default=2000)
    parser.add_argument("--mode", choices=["tree", "syntax", "booking", "plugin"], default="tree")
    raise SystemExit(run(parser.parse_args()))
