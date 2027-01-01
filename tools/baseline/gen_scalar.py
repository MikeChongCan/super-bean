"""Pipe seeded scalar comparisons to superbean-query's generated test."""
import argparse
import decimal
import operator
import random
import textwrap
from pathlib import Path

from baseline import dump, export


def dates():
    diff = "(interval('2 months') - interval('1 month'))"
    for expr in (diff, "2020-01-02", "interval('2 days')"):
        for name in ("day", "month", "year", "yearmonth", "quarter", "weekday",
                     "date", "str", "repr", "bool"):
            yield f"{name}({expr})"
        for part in ("day", "month", "year", "week", "dow", "isodow", "epoch",
                     "quarter", "century", "isoyear", "decade", "millennium"):
            for name in ("date_part", "date_trunc"):
                yield f"{name}('{part}',{expr})"
        for other in (diff, "2020-01-01", "interval('1 day')", "1"):
            for op in ("+", "-", "*", "/", "%", "=", "!=", "<", "<=", ">", ">="):
                yield f"{expr} {op} {other}"
                yield f"{other} {op} {expr}"
            yield f"date_diff({expr},{other})"
            yield f"date_add({expr},{other})"
            yield f"date_bin({expr},{other},2020-01-01)"
            yield f"date_bin('1 day',{expr},{other})"


def row(expr, kind, value):
    q = {"sql": f"select {expr} as x from #", "ordered": False}
    if isinstance(value, Exception):
        q["error"] = type(value).__name__
    else:
        q.update(columns=[["x", kind]], rows=[[value]])
    return q


def widths(rng, count):
    for i in range(count):
        s = "".join(rng.choices(["a", "foo", "2", " ", "-", "--", "é", "_",
                                "中", "!", ",", ".", "?", "&", "—"], k=rng.randint(2, 32)))
        width = rng.randrange(1, 40)
        if not i:
            s, width = "foo--bar baz", 10
        try:
            result = textwrap.shorten(s, width=width)
        except ValueError as e:
            result = e
        yield row(f"maxwidth('{s}',{width})", "str", result)


def numbers(rng, count):
    def operand():
        exponent = rng.choice([-1000026, -999999, 0, 999999]) + rng.randint(-3, 3)
        n = rng.choice([0, 1, 5, 99, rng.randrange(10**30)])
        return rng.choice(["", "-"]) + f"{n}e{exponent}"

    for i in range(count):
        x, y = operand(), operand()
        if i < 4:
            x = ["0", "1e-1000027", "0e1000000", "1e1000000"][i]
            y = "1e-1000027" if i < 2 else "1e1000000"
        a, b = decimal.Decimal(x), decimal.Decimal(y)
        for op, fn in zip("+-*/%", (operator.add, operator.sub, operator.mul,
                                    operator.truediv, operator.mod)):
            try:
                result = None if not b and op in "/%" else str(fn(a, b))
            except decimal.DecimalException as e:
                result = e
            yield row(f"decimal('{x}') {op} decimal('{y}')", "Decimal", result)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--count", type=int, default=10000)
    args = parser.parse_args()
    rng = random.Random(args.seed)
    ledger = Path(__file__).resolve().parents[2] / "tests/ledgers/bql/BQL-1-good.bean"
    queries = [f"select {expr} as x from #" for expr in dict.fromkeys(dates())]
    for case in export(ledger, queries=queries)["queries"]:
        print(dump(dict(directives=[], queries=[case])))
    for generate in (widths, numbers):
        for case in generate(rng, args.count):
            print(dump(dict(directives=[], queries=[case])))
