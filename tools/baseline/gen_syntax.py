"""Generate independent syntax ledgers and report emitted features."""

import argparse
import json
import random
import re
from collections import Counter
from pathlib import Path

BOOKING = ("STRICT", "STRICT_WITH_SIZE", "FIFO", "LIFO", "HIFO", "AVERAGE", "NONE")
CURRENCIES = ("USD", "CAD", "EUR", "ABC", "VTI", "VTS.A", "E-MINI", "TEST_1")
ROOTS = ("Assets", "Liabilities", "Equity", "Income", "Expenses")
OPTIONS = {
    "title": "Generated ledger",
    "operating_currency": "USD",
    "render_commas": "TRUE",
    "account_previous_balances": "Opening",
    "account_previous_earnings": "Prior",
    "account_previous_conversions": "Prior-Conversion",
    "account_current_earnings": "Current",
    "account_current_conversions": "Current-Conversion",
    "account_rounding": "Rounding",
    "account_unrealized_gains": "Unrealized",
    "conversion_currency": "CAD",
    "inferred_tolerance_default": "USD:0.01",
    "tolerance_multiplier": "0.7",
    "infer_tolerance_from_cost": "TRUE",
    "documents": "docs",
    "plugin_processing_mode": "raw",
    "insert_pythonpath": "TRUE",
    "booking_method": "FIFO",
    "long_string_maxlines": "2",
    "display_precision": "USD:2",
    "use_precise_interpolation": "TRUE",
    "allow_pipe_separator": "TRUE",
    "allow_deprecated_none_for_tags_and_links": "TRUE",
    "invalid_option": "invalid",
}


class Grammar:
    def __init__(self, rng, counts):
        self.rng = rng
        self.count = counts.update
        self.choose = rng.choice
        self.roots = dict(zip(ROOTS, ROOTS))
        self.tags = []
        self.keys = []

    def chance(self, probability=0.5):
        return self.rng.random() < probability

    def feature(self, name, value):
        self.count([name])
        return value

    def date(self):
        sep = self.choose(("-", "-", "/"))
        return self.feature(
            "date_slash" if sep == "/" else "date_dash",
            sep.join(
                (
                    "2001",
                    f"{self.rng.randint(1, 12):02}",
                    f"{self.rng.randint(1, 28):02}",
                )
            ),
        )

    def account(self):
        suffix = self.choose(("Cash", "Épargne", "A-1", "AA:BB", "1A", "Bobby"))
        if not suffix.isascii():
            self.count(["unicode_account"])
        return f"{self.choose(list(self.roots.values()))}:{suffix}"

    def currency(self):
        return self.feature("currency", self.choose(CURRENCIES))

    def string(self, multiline=True):
        strings = {
            "plain": '"ledger"',
            "empty": '""',
            "unicode": '"雪 et crème"',
            "escaped": r'"a \"quoted\" label with \\ and \n\t\r"',
            "semicolon": '"#text ^text ; text"',
        }
        if multiline:
            strings["multiline"] = '"line one\nline two\nline three"'
        kind = self.choose(list(strings))
        return self.feature(f"string_{kind}", strings[kind])

    def number(self):
        kind = self.choose(("integer", "decimal", "commas"))
        integer = self.rng.randint(1, 999)
        number = {
            "integer": str(integer),
            "decimal": f"{integer}.{'0' * self.rng.randint(1, 4)}",
            "commas": f"{integer},{self.rng.randrange(1000):03}.50",
        }[kind]
        return self.feature(f"number_{kind}", number)

    def expression(self, depth=0):
        if depth >= 3 or self.chance(0.6):
            value = self.number()
            if self.chance(0.25):
                sign = self.choose(("+", "-"))
                return self.feature(
                    "unary_plus" if sign == "+" else "unary_minus", sign + value
                )
            return value
        op = self.choose(("+", "-", "*", "/"))
        right = self.number() if op == "/" else self.expression(depth + 1)
        self.count([f"arithmetic_{op}", "parentheses"])
        if depth:
            self.count(["nested_arithmetic"])
        return f"({self.expression(depth + 1)} {op} {right})"

    def amount(self, currency=None):
        return f"{self.expression()} {currency or self.currency()}"

    def annotations(self):
        labels = [
            self.choose(("#alpha", "#beta-two", "^receipt", "^second"))
            for _ in range(self.rng.randrange(5))
        ]
        for label in labels:
            self.count(["tag" if label.startswith("#") else "link"])
        if len(labels) > 1:
            self.count(["multiple_tags_links"])
        return "".join(f" {label}" for label in labels)

    def value(self, context):
        values = {
            "string": self.string,
            "account": self.account,
            "number": self.expression,
            "amount": self.amount,
            "date": self.date,
            "boolean": lambda: self.choose(("TRUE", "FALSE")),
        }
        if context != "custom":
            values.update(
                currency=self.currency,
                tag=lambda: "#generated",
                empty=lambda: "",
                null=lambda: "NULL",
            )
        kind = self.choose(list(values))
        return self.feature(f"{context}_{kind}", values[kind]())

    def metadata(self, indent, context):
        lines = []
        keys = self.rng.sample(
            ("memo", "datum", "unit-id", "entry_id"), self.rng.randrange(1, 4)
        )
        if self.chance(0.035):
            keys.append(keys[0])
            self.count([f"{context}_duplicate_key"])
        for key in keys:
            value = self.value(context)
            lines.append(f"{indent}{key}:" + (f" {value}" if value else ""))
        return lines

    def cost(self, currency):
        total = self.chance()
        name = "total_cost" if total else "unit_cost"
        parts = []
        if self.chance(0.65):
            if self.chance(0.03):
                kind = self.choose(("merge", "both", "total"))
            else:
                variants = ("amount", "number", "currency")
                if not total:
                    variants += ("both", "total", "missing_total", "both_missing")
                kind = self.choose(variants)
            values = {
                "amount": lambda: self.amount(currency),
                "number": self.expression,
                "currency": lambda: currency,
                "both": lambda: f"{self.expression()} # {self.amount(currency)}",
                "total": lambda: f"# {self.amount(currency)}",
                "merge": lambda: "*",
                "missing_total": lambda: f"{self.expression()} # {currency}",
                "both_missing": lambda: f"# {currency}",
            }
            parts.append(self.feature(f"{name}_{kind}", values[kind]()))
        if self.chance(0.30):
            parts.append(self.feature(f"{name}_date", self.date()))
        if self.chance(0.30):
            parts.append(self.feature(f"{name}_label", self.string()))
        if self.chance(0.02):
            parts.append(
                self.feature(f"{name}_duplicate_amount", self.amount(currency))
            )
        if not parts:
            self.count([f"{name}_empty"])
        self.rng.shuffle(parts)
        left, right = ("{{", "}}") if total else ("{", "}")
        return left + ", ".join(parts) + right

    def posting(self, indent):
        parts = []
        if self.chance(0.25):
            parts.append(
                self.feature(
                    "posting_flag",
                    self.choose(
                        (
                            "*",
                            "!",
                            "&",
                            "#",
                            "?",
                            "%",
                            "P",
                            "S",
                            "T",
                            "C",
                            "U",
                            "R",
                            "M",
                        )
                    ),
                )
            )
        if parts:
            self.count([f"posting_flag_{parts[0]}"])
        parts.append(self.account())
        unit_index = len(parts)
        units = self.choose(
            ("missing", "number", "currency", "amount", "amount", "amount")
        )
        self.count([f"posting_units_{units}"])
        if units == "amount":
            parts.append(self.amount())
        elif units == "number":
            parts.append(self.expression())
        elif units == "currency":
            parts.append(self.currency())
        conversion_currency = self.currency()
        if self.chance(0.55):
            parts.append(self.cost(conversion_currency))
        if self.chance(0.55):
            price_currency = (
                self.currency() if self.chance(0.03) else conversion_currency
            )
            sign = "-" if self.chance(0.025) else ""
            bodies = {
                "missing": lambda: "",
                "number": self.number,
                "currency": lambda: price_currency,
                "amount": lambda: f"{sign}{self.number()} {price_currency}",
            }
            # A total price can divide by the posting units.
            total = self.chance(0.025) and units in ("missing", "currency")
            if units == "amount" and self.chance(0.3):
                # Use literal nonzero units when generating a total price.
                parts[unit_index] = self.feature(
                    "total_price_nonzero_units",
                    f"{self.choose(('', '-'))}{self.number()} {self.currency()}",
                )
                total = True
            marker = "@@" if total else "@"
            body = self.choose(list(bodies))
            parts.append(self.feature(f"price_{marker}_{body}", marker))
            if body != "missing":
                parts.append(bodies[body]())
        lines = [indent + self.choose((" ", "  ", "\t")).join(parts)]
        if self.chance(0.4):
            lines.extend(
                self.metadata(indent + self.choose((" ", "  ", "\t")), "posting_meta")
            )
        return lines

    def transaction(self, date, indent):
        flag = self.choose(
            ("txn", "*", "!", "&", "#", "?", "%", "P", "S", "T", "C", "U", "R", "M")
        )
        header = [date, self.feature(f"transaction_{flag}", flag)]
        quantity = 3 if self.chance(0.015) else self.choose((0, 1, 2))
        for index in range(quantity):
            if index == 1 and self.chance(0.025):
                header.append(self.feature("pipe", "|"))
            header.append(self.string())
        self.count([f"transaction_strings_{quantity}"])
        labels = self.annotations()
        # A capital at the end of a line is not a transaction flag.
        if flag.isupper() and quantity == 0 and not labels:
            labels = " " + self.feature("tag", "#empty")
        lines = [" ".join(header) + labels]
        if self.chance():
            lines.extend(self.metadata(indent, "transaction_meta"))
        for _ in range(self.rng.randrange(5)):
            lines.extend(self.posting(indent))
        if self.chance(0.015):
            lines.append(indent + self.feature("transaction_late_tag", "#late"))
        return lines

    def directive(self, kind):
        date = self.date()
        indent = self.feature(
            (
                "indent_tab"
                if (indent := self.choose((" ", "  ", "    ", "\t", " \t"))).endswith(
                    "\t"
                )
                else "indent_space"
            ),
            indent,
        )
        if kind == "transaction":
            return self.transaction(date, indent)
        parts = [date, kind]
        if kind in ("open", "close", "balance", "pad", "note", "document"):
            parts.append(self.account())
        if kind == "open":
            if self.chance():
                currencies = self.rng.sample(CURRENCIES, self.rng.randint(1, 3))
                parts.append(
                    self.feature(
                        f"open_currencies_{len(currencies)}",
                        self.choose((",", ", ", " , ")).join(currencies),
                    )
                )
            if self.chance():
                method = "INVALID" if self.chance(0.02) else self.choose(BOOKING)
                parts.append(self.feature(f"open_booking_{method}", f'"{method}"'))
        elif kind == "commodity":
            parts.append(self.currency())
        elif kind == "balance":
            parts.append(self.expression())
            if self.chance():
                parts.extend(
                    (self.feature("balance_tolerance", "~"), self.expression())
                )
            parts.append(self.currency())
        elif kind == "pad":
            parts.append(self.account())
        elif kind in ("note", "document"):
            body = (
                self.string()
                if kind == "note"
                else self.choose(
                    ('"docs/雪.pdf"', '"/virtual/receipt.pdf"', '"./relative.pdf"')
                )
            )
            parts.append(body + self.annotations())
        elif kind in ("event", "query"):
            parts.extend((self.string(), self.string()))
        elif kind == "price":
            parts.extend((self.currency(), self.amount()))
        elif kind == "custom":
            parts.append(self.string())
            parts.extend(self.value("custom") for _ in range(self.rng.randrange(6)))
        lines = [self.choose((" ", "  ", "\t")).join(parts)]
        if self.chance(0.6):
            self.count([f"{kind}_metadata"])
            lines.extend(self.metadata(indent, "directive_meta"))
        return lines

    def statement(self, kind):
        if kind == "option":
            if self.chance(0.25):
                root = self.choose(ROOTS)
                key = f"name_{root.lower()}"
                value = self.choose((root, f"New{root}"))
                self.roots[root] = value
            else:
                key, value = self.choose(list(OPTIONS.items()))
            return [self.feature(f"option_{key}", f'option "{key}" "{value}"')]
        if kind == "plugin":
            config = " " + self.string() if self.chance() else ""
            return [
                self.feature(
                    "plugin_config" if config else "plugin_no_config",
                    'plugin "generated.plugin"' + config,
                )
            ]
        if kind == "include":
            name = self.choose(('"other.bean"', '"parts/*.bean"', '"雪.bean"'))
            return [
                self.feature(
                    "include_glob" if "*" in name else "include_literal",
                    f"include {name}",
                )
            ]
        if kind == "pushtag":
            label = self.choose(("#sample", "#other", "#third"))
            self.tags.append(label)
            return [f"pushtag {label}"]
        if kind == "poptag":
            if self.chance(0.03):
                return [self.feature("poptag_unpaired", "poptag #unknown")]
            if not self.tags:
                push = self.statement("pushtag")
                self.count(["pushtag"])
                return [*push, f"poptag {self.tags.pop()}"]
            return [f"poptag {self.tags.pop(self.rng.randrange(len(self.tags)))}"]
        if kind == "pushmeta":
            key = self.choose(("generated", "file-id", "source"))
            self.keys.append(key)
            return [f"pushmeta {key}: {self.value('pushmeta')}"]
        if kind == "popmeta":
            if self.chance(0.03):
                return [self.feature("popmeta_unpaired", "popmeta unknown:")]
            if not self.keys:
                push = self.statement("pushmeta")
                self.count(["pushmeta"])
                return [*push, f"popmeta {self.keys.pop()}:"]
            return [f"popmeta {self.keys.pop(self.rng.randrange(len(self.keys)))}:"]
        return self.directive(kind)


DIRECTIVES = (
    "open",
    "close",
    "commodity",
    "balance",
    "pad",
    "note",
    "document",
    "event",
    "price",
    "query",
    "custom",
    "transaction",
)
STATEMENTS = (
    *DIRECTIVES,
    "transaction",
    "transaction",
    "transaction",
    "option",
    "plugin",
    "include",
    "pushtag",
    "poptag",
    "pushmeta",
    "popmeta",
)
TRIVIA = ("", "; generated comment", "  ; indented comment", "* Generated heading")
MUTATION_ANCHORS = (
    (b"date_invalid_day", b"2001-02-15", b"2001-02-30", b" commodity USD"),
    (b"date_invalid_month", b"2001-01-15", b"2001-13-15", b" commodity USD"),
    (b"directive_unknown", b"commodity", b"unknown", b" USD"),
    (b"currency_lowercase", b"USD", b"usd", b""),
    (b"thousands_invalid_group", b"1,234.56", b"12,34.56", b" USD"),
    (b"missing_operand", b"(3 + 4)", b"(3 + )", b" USD"),
    (b"extra_paren", b"(3 + 4)", b"(3 + 4))", b" USD"),
    (b"unexpected_character", b"USD", b"`SD", b""),
    (b"invalid_utf8", b'"label"', b'"la\xffbel"', b""),
    (b"forbidden_flag", b"*", b"~", b' "generated"'),
)
MUTATION_PREFIXES = (
    b"",
    b"",
    b"2001-02-15 ",
    b"2001-02-15 commodity ",
    b"2001-02-15 price ABC ",
    b"2001-02-15 price ABC ",
    b"2001-02-15 price ABC ",
    b"2001-02-15 commodity ",
    b"2001-02-15 event ",
    b"2001-02-15 ",
)


def mutate(lines, rng, counts):
    for _ in range(rng.randint(1, 3)):
        operation = rng.choice(
            (
                "token_replace",
                "token_delete",
                "byte_insert",
                "byte_replace",
                "byte_delete",
                "bom",
            )
        )
        counts[f"mutation_{operation}"] += 1
        if operation == "bom":
            lines[0] = b"\xef\xbb\xbf" + lines[0]
            continue
        # Keep push/pop pairs intact. The baseline cannot export an
        # unclosed non-string metadata stack or a division by zero.
        candidates = [
            i
            for i, line in enumerate(lines)
            if line.strip()
            and any(b < 128 for b in line)
            and not line.startswith((b"push", b"pop"))
            and b"/" not in line
        ]
        if candidates and rng.random() < 0.65:
            index = rng.choice(candidates)
            line = lines[index]
            if operation.startswith("token"):
                token = rng.choice(list(re.finditer(rb"\S+", line)))
                replacement = (
                    rng.choice((b"?", b"~", b"USD", b"!", b")"))
                    if operation == "token_replace"
                    else b""
                )
                lines[index] = line[: token.start()] + replacement + line[token.end() :]
            else:
                position = rng.choice([i for i, b in enumerate(line) if b < 128])
                value = rng.choice((b"~", b"(", b";", b"@", b"\t"))
                end = position if operation == "byte_insert" else position + 1
                lines[index] = (
                    line[:position]
                    + (b"" if operation == "byte_delete" else value)
                    + line[end:]
                )
            counts["mutation_in_place"] += 1
            continue
        index = rng.randrange(len(lines) + 1)
        if operation == "token_replace":
            anchor = rng.randrange(len(MUTATION_ANCHORS))
            name, before, after, suffix = MUTATION_ANCHORS[anchor]
            valid = MUTATION_PREFIXES[anchor] + before + suffix
            if name == b"invalid_utf8":
                valid += b' "text"'
            lines.insert(index, valid.replace(before, after, 1))
            counts["mutation_" + name.decode()] += 1
        elif operation == "token_delete":
            valid = rng.choice(
                (
                    b"2001-02-15 commodity USD",
                    b"2001-02-15 close Assets:Cash",
                    b"2001-02-15 pad Assets:Cash Equity:Other",
                )
            )
            lines.insert(index, valid.rsplit(b" ", 1)[0])
        else:
            line = bytearray(b'2001-02-15 event "kind" "generated"')
            position = rng.randrange(25, 34)
            if operation == "byte_insert":
                line.insert(position, rng.choice((0x22, 0x5C, 0xFF, 0xA3)))
            elif operation == "byte_replace":
                line[position] = rng.choice((0x22, 0x5C, 0xFF, 0xA3))
            else:
                del line[position]
            lines.insert(index, bytes(line))


def generate(rng, counts):
    grammar = Grammar(rng, counts)
    lines = []
    for _ in range(rng.randrange(1, 16)):
        if rng.random() < 0.28:
            index = rng.choice((0, 0, 1, 1, 1, 2, 3, 3, 3, 3, 3, 3))
            if index == 2 and not rng.random() < 0.25:
                index = 1
            counts[
                ("blank_line", "comment", "indented_comment", "org_heading")[index]
            ] += 1
            lines.append(TRIVIA[index].encode())
        kind = rng.choice(STATEMENTS)
        counts[kind] += 1
        statement = grammar.statement(kind)
        for line in statement:
            if rng.random() < 0.11:
                counts["inline_comment"] += 1
                line += " ; generated"
            lines.append(line.encode())
    for key in reversed(grammar.keys):
        lines.append(f"popmeta {key}:".encode())
        counts["popmeta"] += 1
    for label in reversed(grammar.tags):
        lines.append(f"poptag {label}".encode())
        counts["poptag"] += 1
    if rng.random() < 0.3:
        counts["mutated_ledgers"] += 1
        mutate(lines, rng, counts)
    newline = rng.choice((b"\n", b"\n", b"\n", b"\r\n"))
    counts["crlf" if newline == b"\r\n" else "lf"] += 1
    data = newline.join(line.replace(b"\n", newline) for line in lines)
    if rng.random() < 0.15:
        counts["missing_terminal_newline"] += 1
        return data
    return data + newline


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("seed", type=int)
    cli.add_argument("--count", type=int, default=1)
    cli.add_argument("--output", type=Path, required=True)
    cli.add_argument(
        "--baseline-counts",
        action="store_true",
        help="parse each generated file using the pinned baseline",
    )
    args = cli.parse_args()
    if args.count < 1:
        cli.error("--count must be positive")
    if args.baseline_counts:
        from baseline import export

    args.output.mkdir(parents=True, exist_ok=True)
    rng = random.Random(args.seed)
    counts = Counter()
    errors = Counter()
    for index in range(1, args.count + 1):
        file = args.output / f"{index}.bean"
        file.write_bytes(generate(rng, counts))
        if args.baseline_counts:
            result = export(file, mode="parse")
            errors.update(error["class"] for error in result["errors"])
            errors[
                "ledgers_with_errors" if result["errors"] else "ledgers_without_errors"
            ] += 1
    report = {"seed": args.seed, "ledgers": args.count, "features": dict(counts)}
    if args.baseline_counts:
        report["baseline_errors"] = dict(errors)
    print(json.dumps(report, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
