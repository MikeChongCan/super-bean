"""Run from the repository with Python 3.14 or 3.15 after syncing tools/baseline."""

import os
import random
import subprocess
import sys
from collections import Counter
from datetime import date
from itertools import product
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
ROOT = BASE.parents[2]
SEED = 42873


def operations():
    from beancount.core import compare, convert, data, interpolate, prices, realization
    from beancount.core import display_context as dc
    from beancount.core.amount import Amount, add
    from beancount.core.inventory import Inventory
    from beancount.core.number import D
    from beancount.core.position import Cost, Position
    from beancount.parser.options import OPTIONS_DEFAULTS
    from beancount.utils.test_utils import TestCase

    assertions = TestCase()
    pairs = [
        (f"left{' ' * a}right", f"left{' ' * b}right")
        for a, b in product(range(9), repeat=2)
    ]
    pairs.extend(
        [
            ("start\t\tend", "start  end"),
            ("  first\n\tsecond  \n", "first\nsecond"),
            ("first\n\nsecond", "first\nsecond"),
            ('key: "a     b"', 'key: "a    b"'),
        ]
    )
    for left, right in pairs:
        try:
            assertions.assertLines(left, right)
        except AssertionError:
            yield "assert_lines", False
        else:
            yield "assert_lines", True

    rng = random.Random(SEED)

    def number():
        return D(rng.randint(-400000, 400000)).scaleb(-rng.randrange(6))

    for i in range(6000):
        day = date(2024, rng.randrange(1, 13), rng.randrange(1, 29))
        meta = data.new_metadata("journal", rng.randrange(1000))
        cur = rng.choice(["EUR", "GBP", "CAD", "BTC"])
        x, y = Amount(number(), cur), Amount(number(), cur)
        yield "amount", (add(x, y), -x, abs(y.number), bool(x), x < y)
        cost = (
            Cost(abs(number()), "USD", day, rng.choice([None, "item"]))
            if rng.randrange(2)
            else None
        )
        pos = Position(x, cost)
        yield "position", (pos, -pos, convert.get_cost(pos), convert.get_weight(pos))
        inv = Inventory()
        events = []
        for amt in [x, y, Amount(number(), "USD"), -x]:
            prev, status = inv.add_amount(amt, cost if amt.currency == cur else None)
            events.append((prev, status.name))
        yield (
            "inventory",
            (
                events,
                str(inv),
                inv.reduce(convert.get_cost),
                inv.get_currency_units(cur),
            ),
        )
        name = "Assets:" + rng.choice(["Bank", "Broker", "Card"]) + ":" + cur
        postings = [
            data.Posting(name, x, cost, None, None, meta),
            data.Posting("Equity:Cash", y, None, None, None, None),
        ]
        entry = data.Transaction(
            meta,
            day,
            "*",
            None,
            str(i),
            frozenset(["one", "two"]),
            frozenset(),
            postings,
        )
        tree = realization.realize([entry])
        yield (
            "realization",
            [
                (a.account, str(a.balance), len(a.txn_postings))
                for a in realization.iter_children(tree)
            ],
        )
        quotes = [
            data.Price(
                meta,
                day.replace(day=rng.randrange(1, 29)),
                cur,
                Amount(abs(number()), "USD"),
            )
            for _ in range(4)
        ]
        pm = prices.build_price_map(quotes)
        yield (
            "prices",
            (
                prices.get_price(pm, (cur, "USD"), day),
                prices.get_latest_price(pm, ("USD", cur)),
                convert.convert_amount(x, "USD", pm, day),
            ),
        )
        tol = interpolate.infer_tolerances(
            postings, OPTIONS_DEFAULTS, use_cost=bool(i % 2)
        )
        yield (
            "interpolation",
            (
                sorted(tol.items()),
                interpolate.compute_residual(postings),
                interpolate.quantize_with_tolerance(tol, cur, y.number),
            ),
        )
        yield (
            "hash_entry",
            (
                compare.hash_entry(entry),
                compare.hash_entry(entry, True),
                compare.hash_entry(quotes[0]),
            ),
        )
        entries = [
            entry,
            *quotes,
            data.Open(meta, day, name, [cur], None),
            data.Close(meta, day, name),
        ]
        rng.shuffle(entries)
        yield (
            "sorting",
            [
                (type(e).__name__, data.entry_sortkey(e), getattr(e, "amount", None))
                for e in data.sorted(entries)
            ],
        )
        ctx = dc.DisplayContext()
        for amt in [x, y, *[q.amount for q in quotes]]:
            ctx.update(amt.number, amt.currency)
        fmt = ctx.build(
            alignment=rng.choice(list(dc.Align)),
            precision=rng.choice(list(dc.Precision)),
            commas=bool(i % 2),
        )
        yield (
            "display_context",
            (fmt.format(x.number, cur), fmt.format(y.number, "USD")),
        )


def run(python, compat):
    env = dict(os.environ, PYTHONHASHSEED="1", PYTHONPATH=str(BASE) if compat else "")
    return subprocess.check_output(
        [python, "-P", __file__, "worker", "compat" if compat else "baseline"],
        env=env,
        text=True,
    ).splitlines()


def main():
    baseline = run(ROOT / "tools/baseline/.venv/bin/python", False)
    actual = run(sys.executable, True)
    counts = Counter()
    failures = Counter()
    for i, (a, b) in enumerate(zip(baseline, actual, strict=True)):
        key = a.split()[0]
        counts[key] += 1
        if a != b:
            if not failures[key]:
                print(i, a, b, sep="\n")
            failures[key] += 1
    print(
        "operations", counts.total(), counts, "differences", failures.total(), failures
    )
    assert counts.total() >= 50000 and not failures


if __name__ == "__main__":
    if sys.argv[1:2] == ["worker"]:
        import beancount

        assert beancount.__version__ == "3.2.3"
        assert Path(beancount.__file__).resolve().is_relative_to(BASE) == (
            sys.argv[2] == "compat"
        )
        for name, value in operations():
            print(name, repr(value))
    else:
        main()
