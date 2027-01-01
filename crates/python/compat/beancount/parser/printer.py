"""Render directives and diagnostics as ledger text."""

import datetime
import enum
import io
import re
import sys
import textwrap
from decimal import Decimal

from beancount.core import (
    account,
    amount,
    convert,
    data,
    display_context,
    interpolate,
    inventory,
    position,
)
from beancount.utils.misc_utils import escape_string


def align_position_strings(strings):
    starts = []
    for text in strings:
        match = re.search("[A-Z]", text)
        starts.append(match.start() if match else 0)
    column = max(starts, default=0)
    aligned = [
        (" " * (column - start) if start else "") + text
        for text, start in zip(strings, starts)
    ]
    width = max(map(len, aligned), default=0)
    return [text.ljust(width) for text in aligned], width


def render_flag(inflag):
    return inflag or ""


def render_source(meta):
    return f"{meta['filename']}:{meta['lineno']}:"


def _tags(entry):
    return ["#" + tag for tag in sorted(entry.tags or ())] + [
        "^" + link for link in sorted(entry.links or ())
    ]


def _quote(value):
    return '"' + escape_string(value) + '"'


def _value(value):
    if isinstance(value, str):
        return _quote(value)
    if isinstance(value, bool):
        return str(value).upper()
    if value is None:
        return ""
    return str(value)


class EntryPrinter:
    META_IGNORE = frozenset(("filename", "lineno"))

    def __init__(
        self,
        dcontext=None,
        render_weight=False,
        min_width_account=None,
        prefix=None,
        stringify_invalid_types=False,
        write_source=False,
    ):
        self.dcontext = dcontext or display_context.DEFAULT_DISPLAY_CONTEXT
        self.dformat = self.dcontext.build()
        self.dformat_max = self.dcontext.build(
            precision=display_context.Precision.MAXIMUM
        )
        self.render_weight = render_weight
        self.min_width_account = min_width_account
        self.prefix = prefix or "  "
        self.stringify_invalid_types = stringify_invalid_types
        self.write_source = write_source

    def __call__(self, obj):
        out = io.StringIO()
        self.write_entry_source(obj.meta, out, "")
        getattr(self, type(obj).__name__)(obj, out)
        return out.getvalue()

    def write_entry_source(self, meta, oss, prefix=None):
        if self.write_source:
            oss.write(
                f"{self.prefix if prefix is None else prefix}; source: {render_source(meta)}\n"
            )

    def write_metadata(self, meta, oss, prefix=None):
        for key, value in (meta or {}).items():
            if (
                key in self.META_IGNORE
                or key.startswith("__")
                or isinstance(value, (dict, inventory.Inventory))
            ):
                continue
            if not self.stringify_invalid_types and not isinstance(
                value,
                (
                    str,
                    Decimal,
                    datetime.date,
                    bool,
                    enum.Enum,
                    amount.Amount,
                    type(None),
                ),
            ):
                raise ValueError(f"Unexpected value: '{value}'")
            oss.write(
                f"{self.prefix if prefix is None else prefix}{key}: {_value(value)}\n"
            )

    def _line(self, entry, oss, text):
        oss.write(f"{entry.date} {text}\n")
        self.write_metadata(entry.meta, oss)

    def Open(self, entry, oss):
        currencies = ",".join(entry.currencies or ())
        booking = f' "{entry.booking.name}"' if entry.booking else ""
        self._line(
            entry, oss, f"open {entry.account:<47} {currencies}{booking}".rstrip()
        )

    def Close(self, entry, oss):
        self._line(entry, oss, "close " + entry.account)

    def Pad(self, entry, oss):
        self._line(entry, oss, f"pad {entry.account} {entry.source_account}")

    def Commodity(self, entry, oss):
        self._line(entry, oss, "commodity " + entry.currency)

    def Balance(self, entry, oss):
        number, currency = entry.amount
        value = self.dformat.format(number, currency)
        if entry.tolerance is not None:
            value += " ~ " + self.dformat.format(entry.tolerance, currency)
        diff = f"   ; Diff: {entry.diff_amount}" if entry.diff_amount else ""
        self._line(entry, oss, f"balance {entry.account:<47} {value} {currency}{diff}")

    def Note(self, entry, oss):
        self._line(
            entry,
            oss,
            " ".join(["note", entry.account, f'"{entry.comment}"', *_tags(entry)]),
        )

    def Document(self, entry, oss):
        self._line(
            entry,
            oss,
            " ".join(["document", entry.account, f'"{entry.filename}"', *_tags(entry)]),
        )

    def Event(self, entry, oss):
        self._line(entry, oss, f'event "{entry.type}" "{entry.description}"')

    def Query(self, entry, oss):
        self._line(entry, oss, f'query "{entry.name}" "{entry.query_string}"')

    def Custom(self, entry, oss):
        def render(value, dtype):
            if isinstance(value, str) and dtype != account.TYPE:
                return f'"{value}"'
            if isinstance(value, (bool, datetime.date, Decimal, amount.Amount)):
                return _value(value)
            return value

        values = " ".join(render(value, dtype) for value, dtype in entry.values)
        self._line(entry, oss, f'custom "{entry.type}" {values}')

    def Price(self, entry, oss):
        self._line(
            entry,
            oss,
            f"price {entry.currency:<22} {entry.amount.to_string(self.dformat_max):>22}",
        )

    def render_posting_strings(self, posting):
        name = f"{posting.flag} {posting.account}" if posting.flag else posting.account
        units = ""
        weight = ""
        if isinstance(posting.units, amount.Amount):
            units = posting.units.to_string(self.dformat)
            if posting.cost:
                formatter = (
                    display_context.DEFAULT_FORMATTER
                    if isinstance(posting.cost, position.CostSpec)
                    else self.dformat
                )
                units += " {" + position.cost_to_str(posting.cost, formatter) + "}"
            if not isinstance(posting.cost, position.CostSpec):
                weight = str(convert.get_weight(posting))
        if posting.price is not None:
            units += " @ " + posting.price.to_string(self.dformat_max)
        return name, units, weight

    def Posting(self, posting, oss):
        name, units, weight = self.render_posting_strings(posting)
        oss.write(f"{self.prefix}{name:<64} {units} ; {weight}".rstrip())
        self.write_metadata(posting.meta, oss, "    ")

    def Transaction(self, entry, oss):
        fields = []
        if entry.payee:
            fields.append(_quote(entry.payee))
        if entry.narration or entry.payee:
            fields.append(_quote(entry.narration or ""))
        fields.extend(_tags(entry))
        self._line(entry, oss, f"{render_flag(entry.flag)} {' '.join(fields)}")
        if not entry.postings:
            return
        names, positions, weights = zip(
            *(self.render_posting_strings(post) for post in entry.postings)
        )
        width = max(self.min_width_account or 0, *map(len, names))
        positions, _ = align_position_strings(positions)
        weights, _ = align_position_strings(weights)
        show = self.render_weight and any(
            map(interpolate.has_nontrivial_balance, entry.postings)
        )
        for post, name, units, weight in zip(entry.postings, names, positions, weights):
            line = f"{self.prefix}{name:<{width}}  {units}"
            if show:
                line += "  ; " + weight
            oss.write(line.rstrip() + "\n")
            self.write_metadata(post.meta, oss, "    ")


def format_entry(
    entry, dcontext=None, render_weights=False, prefix=None, write_source=False
):
    return EntryPrinter(
        dcontext, render_weights, prefix=prefix, write_source=write_source
    )(entry)


def print_entry(
    entry, dcontext=None, render_weights=False, file=None, write_source=False
):
    print(
        format_entry(entry, dcontext, render_weights, write_source=write_source),
        file=file,
    )


def print_entries(
    entries,
    dcontext=None,
    render_weights=False,
    file=None,
    prefix=None,
    write_source=False,
):
    out = file if file is not None else sys.stdout
    printer = EntryPrinter(dcontext, render_weights, write_source=write_source)
    if prefix:
        out.write(prefix)
    previous = None
    for entry in entries:
        if (
            write_source
            or isinstance(entry, (data.Transaction, data.Commodity))
            or previous
            and previous != type(entry)
        ):
            out.write("\n")
        out.write(printer(entry))
        previous = type(entry)


def format_error(error):
    header = f"{render_source(error.source)} {error.message}\n"
    if error.entry:
        entries = error.entry if isinstance(error.entry, list) else [error.entry]
        for entry in entries:
            header += "\n" + textwrap.indent(format_entry(entry), "   ")
        header += "\n"
    return header


def print_error(error, file=None):
    print(format_error(error), file=file)


def print_errors(errors, file=None, prefix=None):
    if prefix:
        print(prefix, end="", file=file)
    for error in errors:
        print_error(error, file)
