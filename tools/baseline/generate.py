import argparse
import json
import random
import re
import sys
from collections import Counter
from datetime import date, timedelta


def generate(seed, count):
    """Generate the original command-line fixture."""
    rng = random.Random(seed)
    counts = Counter()
    lines = []
    for i in range(count):
        account = f"Assets:A{i}"
        other = f"Equity:B{i}"
        currency = rng.choice(["EUR", "CAD", "USD"])
        stock = rng.choice(["ABC", "XYZ", "DEF"])
        size = rng.randint(3, 100)

        def add(features, text):
            counts.update(features.split())
            lines.append(text)

        add("multi_currency", f"2000-01-01 open {account}\n2000-01-01 open {other}")

        def tx(day, features, units, offset="", *, i=i, account=account, other=other):
            add(
                features + (" incomplete" if not offset else "") + " metadata tags",
                f'2000-01-{day:02} * "case {i}" #generated\n  seed: "{seed}"\n'
                f"  {account}  {units}\n  {other}  {offset}".rstrip(),
            )

        tx(2, "lots arithmetic", f"({size} + 1) {stock} {{2 {currency}}}")
        tx(3, "partial", f"-{rng.randint(1, size)} {stock} {{}}")
        tx(4, "lots", f"2 {stock} {{3 {currency}}}")
        tx(5, "ambiguity", f"-1 {stock} {{}}")
        tx(6, "short", f"-{size} SHORT {{1 {currency}}}")
        tx(7, "tolerance", f"1.0 {currency}", f"-1.04 {currency}")
        add(
            "pad balance",
            f"2000-01-08 pad {account} {other}\n2000-01-09 balance {account} {size} {currency}",
        )
    return "\n".join(lines) + "\n", counts


METHODS = ("STRICT", "STRICT_WITH_SIZE", "FIFO", "LIFO", "HIFO", "NONE", "AVERAGE")
CURRENCIES = ("USD", "CAD", "EUR", "CHF")
OPTION_FEATURES = {
    "infer_tolerance_from_cost",
    "tolerance_default",
    "tolerance_multiplier",
}


class Ledger:
    def __init__(self, seed):
        self.rng = random.Random(seed)
        self.features = Counter()
        self.lines = []
        self.day = date(2000, 1, 2)

    def add(self, text, *features):
        self.lines.append(text)
        self.features.update(features)

    def directive(self, text, *features):
        self.add(f"{self.day} {text}", *features)
        self.day += timedelta(days=1)

    def transaction(self, postings, *features):
        self.directive(
            '* "Generated"\n  ' + "\n  ".join(postings),
            f"postings_{len(postings)}",
            *features,
        )


def add_lots(ledger, currency, method, bad):
    rng = ledger.rng
    stock = rng.choice(("ABC", "DEF", "XYZ"))
    holding = "Assets:Stock"
    cash = "Equity:Cash"
    ledger.add(f'2000-01-01 open {holding} "{method}"', f"method_{method}")
    lots = []
    for index in range(rng.randint(2, 4)):
        units = rng.randint(2, 7)
        cost = rng.choice((2, 3, 5)) if index < 2 else lots[0][1]
        label = f"lot{index}"
        day = ledger.day
        lots.append((units, cost, label, day))
        ledger.transaction(
            [f'{holding} {units} {stock} {{{cost} {currency}, "{label}"}}', cash],
            "lots",
            "labels",
            "missing_whole",
            *(["same_cost"] if any(lot[1] == cost for lot in lots[:-1]) else []),
        )

    units, cost, label, day = rng.choice(lots)
    if method == "AVERAGE":
        if bad:
            ledger.transaction(
                [f"{holding} -1 {stock} {{}}", cash], "average_reduction"
            )
        return

    if method == "NONE":
        ledger.transaction(
            [f"{holding} -{units} {stock} {{{cost} {currency}}}", cash],
            "none_reduction",
        )
        return

    if bad and rng.randrange(3) == 0:
        ledger.transaction(
            [f"{holding} -{sum(lot[0] for lot in lots) + 1} {stock} {{}}", cash],
            "oversell",
        )
        ledger.features.update(["after_failed_transaction"])

    forms = (
        (f'{{"{label}"}}', "match_label"),
        (f"{{{day}}}", "match_date"),
        (f'{{{currency}, "{label}"}}', "match_currency"),
        (f"{{{cost} {currency}, {day}}}", "match_cost"),
    )
    spec, feature = rng.choice(forms)
    amount = rng.randint(1, units)
    sale = [f"{holding} -{amount} {stock} {spec}", cash]
    if rng.choice((True, False)):
        sale.reverse()
    ledger.transaction(
        sale, feature, "partial_reduction" if amount < units else "full_reduction"
    )

    if method in ("FIFO", "LIFO", "HIFO"):
        ledger.transaction(
            [f"{holding} -{sum(lot[0] for lot in lots) - amount} {stock} {{}}", cash],
            "multi_lot_reduction",
        )


def add_amounts(ledger, currencies):
    rng = ledger.rng
    cash = "Equity:Cash"
    currency, foreign = currencies
    for _ in range(rng.randint(2, 5)):
        size = rng.randint(2, 10)
        option = rng.randrange(8)
        if option == 0:
            postings = [f"Assets:Cash {size} {currency}", f"{cash} {currency}"]
            feature = "missing_units_number"
        elif option == 1:
            postings = [f"Assets:Cash {size}", f"{cash} -{size} {currency}"]
            feature = "missing_units_currency"
        elif option == 2:
            postings = [
                f"Assets:Cash {size} {foreign} @ {currency}",
                f"{cash} -{size * 3} {currency}",
            ]
            feature = "missing_price_number"
        elif option == 3:
            postings = [f"Assets:Cash {size} {foreign} @@ {size * 3} {currency}", cash]
            feature = "total_price"
        elif option == 4:
            postings = [
                f"Assets:Cost {size} FUND {{# {size * 3} {currency}}}",
                f"{cash} -{size * 3} {currency}",
            ]
            feature = "missing_cost_per"
        elif option == 5:
            postings = [
                f"Assets:Cost FUND {{3 {currency}}}",
                f"{cash} -{size * 3} {currency}",
            ]
            feature = "missing_cost_units"
        elif option == 6:
            postings = [f"Assets:Cost {size} FUND {{2 # {size} {currency}}}", cash]
            feature = "compound_cost"
        else:
            postings = [
                f"Assets:Cash {size} {currency}",
                f"Assets:Cash {size} {foreign}",
                cash,
            ]
            feature = "multiple_groups"

        for _ in range(rng.randrange(7 - len(postings))):
            postings.append(f"Assets:Cash 0 {currency}")
        rng.shuffle(postings)
        ledger.transaction(postings, feature)


def add_short(ledger, currency, bad):
    rng = ledger.rng
    holding = "Assets:Short"
    cash = "Equity:Cash"
    units = rng.randint(3, 8)
    ledger.add(f"2000-01-01 open {holding}")
    ledger.transaction(
        [f"{holding} -{units} SHORT {{2 {currency}}}", cash], "short_open"
    )
    if bad:
        ledger.transaction([f"{holding} {units + 1} SHORT {{}}", cash], "cross_zero")
    ledger.transaction([f"{holding} {units - 1} SHORT {{}}", cash], "short_cover")


def add_tail(ledger, currencies, bad):
    currency, foreign = currencies
    rng = ledger.rng
    places = rng.randint(1, 4)
    scale = "0" * places
    delta = rng.choice((4, 5, 6)) if bad else rng.choice((4, 5))
    cash = "Equity:Cash"
    ledger.transaction(
        [f"Assets:Cash 1.{scale} {currency}", f"{cash} -1.{scale}{delta} {currency}"],
        f"tolerance_{delta}",
        f"scale_{places}",
    )
    ledger.directive(f"price {foreign} {rng.randint(1, 9)} {currency}", "price")
    if rng.choice((True, False)):
        ledger.directive(f"pad Assets:Pad {cash}", "pad")
        ledger.directive(f"balance Assets:Pad 1 {currency}", "balance")
    if bad:
        error = rng.randrange(5)
        if error == 0:
            ledger.transaction(
                [f"Assets:Cash 1 {currency}"], "one_posting", "unbalanced"
            )
        elif error == 1:
            ledger.transaction(
                [f"Assets:Cash 1 {currency}", cash, "Assets:Pad"], "multiple_missing"
            )
        elif error == 2:
            ledger.transaction(
                ["Assets:Cash 1", f"{cash} -1"], "multiple_missing_currencies"
            )
        elif error == 3:
            ledger.directive(f"balance Assets:Pad 999 {currency}", "bad_balance")
            ledger.directive(f"pad Assets:Pad {cash}", "unused_pad")
        else:
            ledger.transaction(
                [f"Assets:Cost 1 FUND {{{currency}}}", cash],
                "multiple_missing_cost",
            )
    ledger.directive("close Assets:Pad", "close")


def generate_ledger(seed):
    ledger = Ledger(seed)
    rng = ledger.rng
    currencies = rng.sample(CURRENCIES, 2)
    method = rng.choice(METHODS)
    bad = rng.choice((False, True))
    ledger.features["multi_currency"] += 1
    if rng.choice((True, False)):
        ledger.add(
            'option "infer_tolerance_from_cost" "TRUE"', "infer_tolerance_from_cost"
        )
    if rng.choice((True, False)):
        multiplier = rng.choice(("0.5", "0.75", "1")) if bad else "0.5"
        ledger.add(
            f'option "tolerance_multiplier" "{multiplier}"', "tolerance_multiplier"
        )
    if rng.choice((True, False)):
        ledger.add(
            f'option "inferred_tolerance_default" "{currencies[0]}:0.00001"',
            "tolerance_default",
        )
    for account in ("Assets:Cash", "Assets:Cost", "Assets:Pad", "Equity:Cash"):
        ledger.add(f"2000-01-01 open {account}")
    add_lots(ledger, currencies[0], method, bad)
    add_amounts(ledger, currencies)
    if rng.randrange(4) == 0:
        add_short(ledger, currencies[0], bad)
    add_tail(ledger, currencies, bad)
    add_cost_and_price_cases(ledger, currencies, bad)
    add_regression(ledger, currencies[0], method)
    return "\n".join(ledger.lines) + "\n", ledger.features


def add_regression(ledger, currency, method):
    rng = ledger.rng
    size = rng.randint(2, 20)
    cash = "Equity:Cash"
    case = rng.randrange(6)
    if case == 0:
        ledger.add(f'2000-01-01 open Assets:Mixed "{method}"')
        ledger.transaction(
            [
                f"Assets:Mixed {size} MIX {{3 {currency}}}",
                f"Assets:Mixed -{size} MIX {{5 {currency}}}",
                cash,
            ],
            "mixed_sign",
        )
        ledger.transaction(
            [f"Assets:Mixed {size - 1} MIX {{3 {currency}}}", cash],
            f"same_sign_{method}",
        )
    elif case == 1:
        ledger.add("2000-01-01 open Assets:Zero")
        ledger.transaction(
            [f"Assets:Zero {size} ITEM {{7 {currency}}}", cash], "zero_basis"
        )
        ledger.transaction(["Assets:Zero 0 ITEM {}"], "zero_missing_cost")
    elif case == 2:
        if not ledger.features["infer_tolerance_from_cost"]:
            ledger.add(
                'option "infer_tolerance_from_cost" "TRUE"', "infer_tolerance_from_cost"
            )
        ledger.add('option "tolerance_multiplier" "0.5"', "tolerance_multiplier")
        places = rng.randint(1, 4)
        price = f"{10**places}.00 {currency}"
        spec = rng.choice(("{" + price + "}", "@ " + price))
        ledger.transaction(
            [f"Assets:Cost {size}.{'0' * places} CAP {spec}", cash], "exact_cap"
        )
    elif case == 3:
        ledger.transaction(
            [
                f"Assets:Cash {size}.00 SEK @ 0 {currency}",
                f"Assets:Cash -{size}.00 NOK @ {currency}",
            ],
            "zero_price",
        )
    elif case == 4:
        ledger.add("2000-01-01 open Assets:Sale")
        ledger.transaction(
            [f"Assets:Sale {size} SHARE {{8 {currency}}}", cash], "sale_basis"
        )
        ledger.transaction(
            [f"Assets:Sale -{size} SHARE {{}} @", f"{cash} {size * 8} {currency}"],
            "matched_missing_price",
        )
    else:
        ledger.add('plugin "beancount.plugins.check_drained"', "drained")
        ledger.add("2000-01-01 open Assets:Vault USD,CAD")
        ledger.directive("close Assets:Vault", "tied_balances")


def compare_batch(batch):
    from pathlib import Path
    from tempfile import TemporaryDirectory

    from harvest import check

    totals = Counter()
    with TemporaryDirectory() as tmp:
        for seed in batch:
            ledger, features = generate_ledger(seed)
            totals.update(features)
            file = Path(tmp).resolve() / f"{seed}.bean"
            file.write_text(ledger)
            for mode in ("parse", "book", "load"):
                _, diff, error = check({"file": str(file), "mode": mode, "queries": []})
                if error:
                    raise RuntimeError(f"baseline {error} at seed {seed} ({mode})")
                if diff:
                    print(mode, diff, flush=True)
                    totals["differences"] += 1
                totals[mode] += 1
    return totals


def compare_ledgers(seed, count, command):
    from concurrent.futures import ProcessPoolExecutor

    from compare import start

    totals = Counter()
    with ProcessPoolExecutor(4, initializer=start, initargs=(command,)) as pool:
        batches = (
            range(i, min(i + 100, seed + count)) for i in range(seed, seed + count, 100)
        )
        for result in pool.map(compare_batch, batches):
            totals.update(result)
    return totals


def add_cost_and_price_cases(ledger, currencies, bad):
    rng = ledger.rng
    currency, foreign = currencies
    cash = "Equity:Cash"
    holding = "Assets:Cost"
    size = rng.randint(2, 8)
    cost = rng.randint(2, 6)
    offset = f"{cash} -{size * cost} {currency}"
    if rng.choice((False, True)):
        ledger.transaction(
            [f"Assets:Cash {size} {foreign} @ {cost}", offset],
            "missing_price_currency",
        )
    no_match = bad and rng.randrange(3) == 0
    if no_match or rng.choice((False, True)):
        ledger.transaction(
            [f"{holding} {size} NEW {{{cost}}}", offset],
            "missing_cost_currency",
        )
    if no_match:
        costs = (f"{cost + 1} {currency}", '"absent"', "1999-12-31")
        spec = rng.choice(costs)
        ledger.transaction([f"{holding} -1 NEW {{{spec}}}", cash], "no_match")
    if rng.randrange(3) == 0:
        spec = "" if bad else f"{cost} {currency}"
        ledger.transaction(
            [
                f"{holding} {size} SELF {{{cost} {currency}}}",
                f"{holding} -1 SELF {{{spec}}}",
                cash,
            ],
            "self_reduction",
        )


def generate_combined(seed, count):
    if count == 1:
        return generate_ledger(seed)

    lines = []
    features = Counter()
    for index in range(count):
        ledger, counts = generate_ledger(seed + index)
        for line in ledger.splitlines():
            if line.startswith("option "):
                if index == 0:
                    lines.append(line)
                continue
            lines.append(re.sub(r"\b(Assets|Equity):", rf"\1:Case{index}:", line))
        for feature, occurrences in counts.items():
            if index == 0 or feature not in OPTION_FEATURES:
                features[feature] += occurrences
    return "\n".join(lines) + "\n", features


def export_pair(seed, directory):
    from baseline import export

    ledger, features = generate_ledger(seed)
    file = directory / "generated.bean"
    file.write_text(ledger)
    parsed = export(file, "parse")
    booked = export(file, "book")
    loaded = export(file)
    row = {"seed": seed, "parse": parsed, "book": booked}
    return (
        row,
        features,
        Counter(error["class"] for error in booked["errors"]),
        Counter(error["class"] for error in loaded["errors"]),
    )


def export_batch(seeds, directory):
    from baseline import dump

    features, booking_errors, load_errors = Counter(), Counter(), Counter()
    clean_book = clean_load = 0
    output = directory / "pairs.jsonl"
    directory.mkdir()
    with output.open("w") as file:
        for seed in seeds:
            row, counts, booked, loaded = export_pair(seed, directory)
            file.write(dump(row) + "\n")
            features.update(counts)
            booking_errors.update(booked)
            load_errors.update(loaded)
            clean_book += not booked
            clean_load += not loaded
    return output, features, booking_errors, load_errors, clean_book, clean_load


def export_pairs(seed, count, output):
    from concurrent.futures import ProcessPoolExecutor
    from pathlib import Path
    from shutil import copyfileobj
    from tempfile import TemporaryDirectory

    output = Path(output)
    output.parent.mkdir(parents=True, exist_ok=True)
    batches = [
        range(start, min(start + 100, seed + count))
        for start in range(seed, seed + count, 100)
    ]
    features, booking_errors, load_errors = Counter(), Counter(), Counter()
    clean_book = clean_load = 0
    with (
        TemporaryDirectory(dir=output.parent) as temporary,
        ProcessPoolExecutor(max_workers=4) as pool,
    ):
        directory = Path(temporary)
        with (directory / "pairs.jsonl").open("wb") as merged:
            results = pool.map(
                export_batch, batches, (directory / str(i) for i in range(len(batches)))
            )
            for (
                fragment,
                counts,
                booked,
                loaded,
                batch_clean_book,
                batch_clean_load,
            ) in results:
                with fragment.open("rb") as part:
                    copyfileobj(part, merged)
                fragment.unlink()
                features.update(counts)
                booking_errors.update(booked)
                load_errors.update(loaded)
                clean_book += batch_clean_book
                clean_load += batch_clean_load
        (directory / "pairs.jsonl").replace(output)
    return {
        "features": features,
        "booking_errors": booking_errors,
        "load_errors": load_errors,
        "clean_book": clean_book,
        "clean_load": clean_load,
        "ledgers": count,
    }


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("seed", type=int)
    cli.add_argument("--count", type=int, default=1)
    mode = cli.add_mutually_exclusive_group()
    mode.add_argument("--candidate", help="compare parse, book and load for each seed")
    mode.add_argument("--pairs", metavar="OUTPUT", help="export parse and book JSONL")
    mode.add_argument(
        "--legacy", action="store_true", help="print the original fixture"
    )
    args = cli.parse_args()
    if args.count < 1:
        cli.error("--count must be positive")
    if args.candidate:
        counts = compare_ledgers(args.seed, args.count, args.candidate)
    elif args.pairs:
        counts = export_pairs(args.seed, args.count, args.pairs)
    elif args.legacy:
        ledger, counts = generate(args.seed, args.count)
        print(ledger, end="")
    else:
        ledger, counts = generate_combined(args.seed, args.count)
        print(ledger, end="")
    print(json.dumps(counts, sort_keys=True), file=sys.stderr)
    if counts.get("differences"):
        raise SystemExit(1)
