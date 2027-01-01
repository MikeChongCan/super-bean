"""Generate a seeded JSON Lines corpus for superbean-query's baseline test.

The checked-in sample uses --seed 42 --count 8. Omit --count for 20,000
comparisons. Redirect stdout to the Rust generated test and stderr to a
separate file for the coverage counts.
"""

import argparse
import os
import random
import re
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from datetime import date, timedelta
from pathlib import Path
from tempfile import TemporaryDirectory

from baseline import dump, export

ROOT = Path(__file__).resolve().parents[2]
SIGNATURE = re.compile(r"^([a-z_]+)\(([^)]*)\) → \S+$", re.MULTILINE)
AGGREGATES = {"count", "first", "last", "max", "min", "sum"}

TABLES = (
    "accounts",
    "balances",
    "commodities",
    "documents",
    "entries",
    "events",
    "notes",
    "postings",
    "prices",
    "transactions",
)
PAYEES = ("Market", "Billing", "Cafe", "Paie", "Travel")


def ledger(rng):
    year = rng.randrange(2000, 2025)
    start = date(year, rng.randrange(1, 11), 1)
    label = rng.choice(PAYEES)
    currency = rng.choice(("USD", "CAD", "EUR"))
    booked_currency = rng.choice(("USD", "CAD", "EUR"))
    shares = rng.randint(2, 10)
    cost = rng.randint(2, 50)
    total = shares * cost
    second_shares, second_cost = rng.randint(1, 5), rng.randint(50, 90)
    second_total = second_shares * second_cost

    def day(n):
        return start + timedelta(days=n)

    lines = [
        f'{start} open Assets:Stock XYZ "FIFO"',
        f'  broker: "{label}"',
        f"{start} open Assets:Cash USD,CAD,EUR",
        '  marker: "account"',
        f"{start} open Assets:Unused",
        f"{start} open Equity:Opening",
        f"{start} open Expenses:Fees",
        f"{start} open Income:Pay",
        f"{start} commodity XYZ",
        '  marker: "stock"',
        f"{start} commodity USD",
        '  marker: "currency"',
        f"{start} commodity CAD",
        f"{start} commodity EUR",
        f"{day(1)} price XYZ {rng.randint(1, 40)}.10 USD",
        f"{day(1)} price USD 1.35 CAD",
        f"{day(1)} price EUR 1.16 USD",
        f'{day(2)} * "{label}" "opening"',
        '  marker: "transaction"',
        f"  Assets:Cash {rng.randrange(140, 800)}.00 {currency}",
        '    marker: "posting"',
        '    rank: "12.50"',
        '    count: "3"',
        f'    refdate: "{start}"',
        "  Equity:Opening",
        f'{day(3)} * "stock" #trade ^proof',
        f'  ! Assets:Stock {shares}.0 XYZ {{{cost}.00 {booked_currency}, "first"}}',
        f"  Assets:Cash -{total}.000 {booked_currency}",
        f'{day(4)} * "second" #trade',
        f'  Assets:Stock {second_shares} XYZ {{{second_cost} {booked_currency}, "second"}} @ {second_cost + 1}.20 {booked_currency}',
        f"  Assets:Cash -{second_total} {booked_currency}",
        f'{day(5)} ! "{label}" "income" #pay',
        f"  Assets:Cash 12.25 {currency}",
        f"  Income:Pay -12.25 {currency}",
        f'{day(6)} * "fee"',
        f"  Expenses:Fees 1.4 {currency}",
        f"  Assets:Cash -1.40 {currency}",
        f"{day(7)} balance Assets:Stock {shares + second_shares} ~ 0.01 XYZ",
        f'{day(8)} note Assets:Cash "reconcile" #review ^proof',
        f'{day(8)} event "location" "{label}"',
        f'{day(8)} document Assets:Stock "sample.bean" #trade',
        f"{day(9)} close Assets:Unused",
    ]
    return "\n".join(lines) + "\n", start


def arguments(name, signature, rng, start):
    num = rng.randrange(1, 100)
    close = start + timedelta(days=9)
    named = {
        "any_meta": "'marker'",
        "close_date": "'Assets:Unused'",
        "entry_meta": "'marker'",
        "filter_currency": "'XYZ'",
        "findfirst": "'^tr'",
        "has_account": "'Assets:.*'",
        "interval": rng.choice(("'1 month'", "'2 days'", "'3 weeks'", "'18 months'")),
        "meta": "'rank'",
        "only": "'XYZ'",
        "parse_date": f"'{start}'",
        "possign": "account",
        "open_date": "account",
    }
    fixed = {
        "commodity_meta": ("currency", "'marker'"),
        "currency_meta": ("currency", "'marker'"),
        "convert": (None, rng.choice(("'CAD'", "'EUR'", "'USD'")), "date"),
        "date_bin": (None, f"{close}", f"{start}"),
        "date_part": (rng.choice(("'day'", "'year'", "'month'")), "date"),
        "date_trunc": (rng.choice(("'month'", "'year'", "'week'")), "date"),
        "getitem": ("meta", "'marker'", "'missing'"),
        "getprice": ("'XYZ'", "'USD'", "date"),
        "grep": ("'[oa]'", "narration"),
        "grepn": ("'([oa])'", "narration", "1"),
        "maxwidth": ("account", str(rng.randint(5, 11))),
        "open_meta": ("account", "'marker'"),
        "parse_date": (None, "'%Y-%m-%d'"),
        "splitcomp": ("account", "':'", str(rng.choice((-1, 0, 1)))),
        "subst": ("'[oa]'", "'x'", "narration"),
    }
    samples = {
        "*": "*",
        "any": rng.choice(("account", "number", "date", "payee", "position"))
        if name in {"count", "first", "last"}
        else rng.choice(("account", "number", "date", "payee")),
        "Amount": rng.choice(("weight", "price", "position.units")),
        "Decimal": rng.choice(("number", "cost_number", f"{num}.25", "-7.50")),
        "Inventory": "balance",
        "Position": "position",
        "bool": rng.choice(("TRUE", "FALSE", "number > 0", "payee IS NULL")),
        "date": rng.choice(("date", "cost_date", str(start), str(close))),
        "dict": "meta",
        "int": str(rng.randrange(1, 5)),
        "list": "open.currencies",
        "object": "meta('rank')",
        "relativedelta": "interval('2 days')",
        "set": rng.choice(("tags", "links", "other_accounts")),
        "str": rng.choice(("narration", "account", "payee", f"'{num}'")),
    }
    if name == "date":
        samples["str"] = f"'{start}'"
        samples["object"] = "meta('refdate')"
        if len(signature) == 3:
            return [str(start.year), str(start.month), str(start.day)]
    if name in {"decimal", "int"}:
        samples["str"] = f"'{num}'"
    if name == "int":
        samples["object"] = "meta('count')"
    if name == "date_bin":
        samples["str"] = "'2 days'"
    if name == "only":
        samples["Inventory"] = "balance"
    args = []
    for i, typ in enumerate(signature):
        choices = fixed.get(name, ())
        override = choices[i] if i < len(choices) else None
        args.append(
            override or (named.get(name) if typ == "str" else None) or samples[typ]
        )
    return args


def overloads():
    specification = (ROOT / "docs/SPEC.md").read_text(encoding="utf-8")
    for name, spec in SIGNATURE.findall(specification):
        arguments = tuple(spec.split(", ")) if spec else ()
        if arguments == ("list",) and name == "count":
            arguments = ("*",)
        yield name, arguments
    yield "coalesce", ("any", "any")


def function_query(name, signature, rng, start):
    args = arguments(name, signature, rng, start)
    group_columns = ("account", "narration", "date")
    projection = f"{name}({', '.join(args)})"
    if name == "length" and signature == ("list",):
        tail = " FROM #accounts ORDER BY account"
    elif name == "today":
        tail = " FROM #"
    elif name in AGGREGATES and rng.choice((True, False)):
        grouped = rng.choice(group_columns)
        projection = f"{grouped}, {projection}"
        tail = f" GROUP BY {grouped} ORDER BY {grouped}"
    elif name in AGGREGATES:
        tail = rng.choice(("", " WHERE number > 0", " WHERE payee IS NOT NULL"))
    else:
        tail = rng.choice(
            (
                "",
                " WHERE number > 0",
                " WHERE payee IS NOT NULL",
                " ORDER BY lineno LIMIT 4",
            )
        )
    return f"SELECT {projection}{tail}"


def clause_cases(rng, start):
    cutoff = start + timedelta(days=rng.randrange(4, 8))
    future = start + timedelta(days=10)
    number = rng.randint(-30, 40)
    account = rng.choice(
        ("Assets:Cash", "Assets:Stock", "Income:Pay", "Equity:Opening")
    )
    return [
        ("wildcard", f"SELECT * FROM #{table}")
        for table in TABLES
        if table != "entries"
    ] + [
        ("wildcard", "SELECT * FROM #"),
        (
            "entries",
            "SELECT type, date, filename, lineno, accounts, description FROM #entries ORDER BY lineno",
        ),
        ("distinct", "SELECT DISTINCT account, currency ORDER BY account, currency"),
        ("alias", "SELECT number AS qty, account AS name ORDER BY qty DESC, name"),
        (
            "from-filter",
            "SELECT account, number FROM account ~ '^Assets:' ORDER BY lineno",
        ),
        (
            "where",
            f"SELECT account, number, payee WHERE number > {number} AND account != '{account}'",
        ),
        (
            "group-by-name",
            "SELECT account AS name, sum(number) AS value GROUP BY name ORDER BY name DESC",
        ),
        ("group-by-index", "SELECT currency, sum(number) GROUP BY 1 ORDER BY 1"),
        (
            "group-by-expression",
            "SELECT year(date), count(*) GROUP BY year(date) ORDER BY year(date)",
        ),
        (
            "having",
            f"SELECT account, sum(number) GROUP BY account HAVING count(*) > {rng.randint(0, 3)} ORDER BY account",
        ),
        (
            "pivot-by",
            "SELECT account, currency, sum(number) GROUP BY account, currency PIVOT BY account, currency",
        ),
        (
            "limit",
            f"SELECT position ORDER BY number DESC, lineno LIMIT {rng.randint(1, 9)}",
        ),
        (
            "subquery",
            "SELECT account, qty FROM (SELECT account, number AS qty) WHERE qty > 0",
        ),
        (
            "open-on",
            f"SELECT account, number FROM OPEN ON {cutoff} ORDER BY account, number",
        ),
        (
            "close-on",
            f"SELECT account, number FROM CLOSE ON {future} ORDER BY account, number",
        ),
        (
            "clear",
            f"SELECT account, number FROM OPEN ON {cutoff} CLOSE ON {future} CLEAR ORDER BY account, number",
        ),
        ("balances", "BALANCES"),
        ("journal", f"JOURNAL '{account}'"),
        ("print", "PRINT FROM type != 'document'"),
        (
            "attribute",
            "SELECT position.units.number, position.cost.currency, entry.accounts",
        ),
        ("subscript", "SELECT meta['marker'], entry.meta['marker'] ORDER BY lineno"),
        ("interval", "SELECT interval('1 month') + date, date - interval('2 days')"),
        (
            "null",
            "SELECT (payee IS NULL) OR (price IS NULL), coalesce(payee, narration), 1/0",
        ),
        (
            "comparison",
            "SELECT account IN ('Assets:Cash','Assets:Stock'), number > 1.0, account ~ '^Assets'",
        ),
        (
            "arithmetic",
            f"SELECT (number + {number}) * 2, number / 2, number % 3 WHERE number != 0",
        ),
    ]


def invalid_cases(start):
    token = start.year * 12 + start.month

    def pick(options):
        return options[token % len(options)]

    return (
        ("column", f"SELECT missing_{token}"),
        ("table", f"SELECT account FROM #missing_{token}"),
        ("arity", pick(("SELECT date_add(date)", "SELECT upper(narration, payee)"))),
        ("operator", pick(("SELECT account + position", "SELECT tags * date"))),
        ("attribute", f"SELECT position.units.nonexistent_{token}"),
        ("subscript", f"SELECT {pick(('tags', 'position'))}['unknown']"),
        (
            "group",
            f"SELECT account, {pick(('date', 'year', 'day'))}, sum(number) GROUP BY account",
        ),
        ("sort", f"SELECT date ORDER BY {start.month + 1}"),
        ("syntax", "SELECT FROM #postings"),
        ("period", f"SELECT account FROM OPEN ON sometime_{token}"),
        ("literal", f"SELECT {start.year}-99-99 FROM #"),
        ("function", f"SELECT nonexistent_{token}(number)"),
        ("regex", f"SELECT account WHERE account ~ '{pick(('[', '(', '*'))}'"),
    )


def cases(rng, start):
    for name, signature in overloads():
        label = f"overload:{name}({', '.join(signature)})"
        yield label, function_query(name, signature, rng, start)
    yield from ((f"clause:{label}", query) for label, query in clause_cases(rng, start))
    yield from ((f"invalid:{label}", query) for label, query in invalid_cases(start))


def operator_cases(rng):
    for _ in range(16):
        expr = rng.choice(("TRUE", "FALSE", "1 + 3 * 2 = 7", "NOT 1 = 2"))
        for _ in range(rng.randint(1, 4)):
            lhs = rng.choice(("1", "abs(-2)", "(1 + 2)", "5 % 2", "1 + 3 * 2"))
            rhs = rng.choice(("0", "1", "2", "3 * 2", "(3 + 2)"))
            op = rng.choice(("=", "!=", "<", ">", ">=", "<="))
            term = rng.choice((
                f"{lhs} {op} {rhs}",
                f"{lhs} BETWEEN 1 AND {rhs}",
                f"{lhs} IN (1, 2)",
                f"{lhs} NOT IN (1, 2)",
                f"{lhs} IS NOT NULL",
            ))
            if rng.randrange(2):
                if rng.randrange(2):
                    term = f"({term})"
                term += rng.choice((" IS NULL", " IN (TRUE,FALSE)", " < 2", " = 1", " BETWEEN 1 AND 2"))
            if rng.randrange(2):
                term = f"NOT {term}"
            expr += rng.choice((" AND ", " OR ")) + term
        yield "operators", f"SELECT {expr} FROM #"


def lot_cases(rng):
    qty = rng.randint(1, 99)
    cost = rng.randint(1, 25)
    currency, other = rng.sample(("USD", "CAD", "EUR"), 2)
    start = date(rng.randint(2000, 2025), rng.randint(1, 12), 1)
    date_at = lambda n: start + timedelta(days=n)
    scale = rng.randint(1, 4)
    lines = [
        'option "plugin_processing_mode" "raw"',
        'option "infer_tolerance_from_cost" "TRUE"',
        f"{start} open Assets:Fund",
        '  filename: "manual.bean"',
        f"  lineno: {rng.randint(101, 999)}",
        f"{start} open Assets:Cash",
        f"{date_at(1)} open Assets:Fund",
        f'{date_at(2)} custom "budget"',
        f'{date_at(3)} * "swap"',
        f"  Assets:Cash {qty} {currency}",
        f"  Assets:Cash 1.00 {other}",
        f"  Assets:Cash -1.00 {other}",
        f"  Assets:Cash -{qty}.{'0' * scale} {currency}",
        f'{date_at(4)} * "cost tolerance"',
        f"  Assets:Fund {qty}.0 XYZ {{{cost} {currency}}}",
        f"  Assets:Cash 1.00 {other}",
        f"  Assets:Cash -1.00 {other}",
        f"  Assets:Cash -{qty * cost} {currency}",
    ]
    for i, (name, cur, label) in enumerate((
        ("dated", currency, "a"), ("label", currency, "z"),
        ("currency", other, "b"), ("plain", None, ""),
    ), start=5):
        lot = f' {{{cost} {cur}, {date_at(5)}, "{label}"}}' if cur else ""
        lines += [
            f'{date_at(i)} * "{name}"',
            f"  Assets:Fund {qty} XYZ{lot}",
            f"  Assets:Cash -{qty * cost if cur else qty} {cur or 'XYZ'}",
        ]
    lines += [f"{date_at(i)} close Assets:Fund" for i in (9, 10)]
    queries = [
        ("entry-id", "SELECT type, id, meta, filename, lineno FROM #entries"),
        ("posting-id", "SELECT id, meta, filename, lineno, location FROM #postings"),
        ("open-close", "SELECT open.date, open_date(account), close.date, close_date(account) FROM #accounts"),
        ("lot-date", "SELECT max(position) WHERE account='Assets:Fund' AND narration IN ('cost tolerance', 'dated')"),
        ("lot-label", "SELECT max(position) WHERE account='Assets:Fund' AND narration IN ('dated', 'label')"),
        ("lot-currency", "SELECT max(position) WHERE account='Assets:Fund' AND narration IN ('currency', 'dated')"),
        ("lot-missing", "SELECT max(position) WHERE account='Assets:Fund'"),
        ("metadata", "SELECT first(meta), last(meta) FROM #transactions"),
        ("having", "SELECT date FROM #transactions GROUP BY date HAVING coalesce(meta,first(meta)) IS NOT NULL"),
    ]
    for column in ("position", "position.units", "position.cost", "balance"):
        for op in ("first", "last", "min", "max"):
            queries.append((f"{op}:{column}", f"SELECT {op}({column})"))
        queries.append((f"order:{column}", f"SELECT {column} ORDER BY 1"))
    queries.extend(operator_cases(rng))
    return "\n".join(lines) + "\n", queries


def batches(seed, count):
    rng = random.Random(seed)
    while count:
        text, queries = lot_cases(rng)
        queries = queries[:count]
        yield text, queries, True
        count -= len(queries)
        if not count:
            break
        text, start = ledger(rng)
        queries = list(cases(rng, start))
        rng.shuffle(queries)
        queries = queries[:count]
        count -= len(queries)
        yield text, queries, False


def evaluate(batch):
    text, queries, synthetic = batch
    with TemporaryDirectory(prefix="superbean-bql-") as root:
        path = Path(root) / "sample.bean"
        path.write_text(text, encoding="utf-8")
        result = export(path, queries=[sql for _, sql in queries], source=text if synthetic else None)
    if synthetic:
        result["source"] = text
        if [error["class"] for error in result["errors"]] != ["ValidationError"] * 2:
            raise ValueError(f"expected duplicate open and close: {result['errors']}")
    elif result["errors"]:
        raise ValueError(f"invalid generated ledger: {result['errors']}")
    return [label for label, _ in queries], result


def generate(seed, count, jobs):
    today = date.today()
    counts = Counter()
    with ProcessPoolExecutor(max_workers=jobs) as workers:
        for labels, result in workers.map(evaluate, batches(seed, count)):
            for label, result_query in zip(labels, result["queries"], strict=True):
                outcome = result_query.get("error", "ok")
                counts[label] += 1
                counts[f"result:{outcome}"] += 1
                counts[f"{label}:{outcome}"] += 1
                if label.startswith("overload:"):
                    name = label.split(":", 1)[1].split("(", 1)[0]
                    counts[f"function:{name}"] += 1
            counts["total:ledgers"] += 1
            counts["total:queries"] += len(labels)
            output = {
                "directives": result["directives"],
                "queries": result["queries"],
            }
            if "source" in result:
                output["source"] = result["source"]
            if "overload:today()" in labels:
                output["today"] = today.isoformat()
            yield output
    if date.today() != today:
        raise RuntimeError("date changed during baseline generation")
    print(dump(dict(sorted(counts.items()))), file=sys.stderr)


def main():
    if os.environ.get("PYTHONHASHSEED") != "1":
        os.execve(
            sys.executable,
            [sys.executable, *sys.argv],
            dict(os.environ, PYTHONHASHSEED="1"),
        )
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=42)
    parser.add_argument("--count", type=int, default=20_000)
    parser.add_argument("--jobs", type=int, choices=(1, 2, 3), default=3)
    args = parser.parse_args()
    if args.count <= 0:
        parser.error("--count must be positive")
    for row in generate(args.seed, args.count, args.jobs):
        print(dump(row))


if __name__ == "__main__":
    main()
