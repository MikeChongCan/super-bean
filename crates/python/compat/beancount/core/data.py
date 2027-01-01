"""Directive records retain the caller's metadata and posting lists."""

import builtins
import datetime
from collections import namedtuple
from decimal import Decimal  # noqa: F401 - public export
from enum import Enum
from typing import Any, Protocol, Union

from .account import has_component
from .amount import Amount
from .number import D
from .position import Cost, CostSpec

Account = Currency = Flag = str
Options = Meta = dict[str, Any]
EMPTY_SET = frozenset()
Booking = Enum(
    "Booking",
    {
        s: s
        for s in [
            "STRICT",
            "STRICT_WITH_SIZE",
            "NONE",
            "AVERAGE",
            "FIFO",
            "LIFO",
            "HIFO",
        ]
    },
)

Open = namedtuple("Open", "meta date account currencies booking")
Close = namedtuple("Close", "meta date account")
Commodity = namedtuple("Commodity", "meta date currency")
Pad = namedtuple("Pad", "meta date account source_account")
Balance = namedtuple("Balance", "meta date account amount tolerance diff_amount")
Transaction = namedtuple(
    "Transaction", "meta date flag payee narration tags links postings"
)
Posting = namedtuple("Posting", "account units cost price flag meta")
TxnPosting = namedtuple("TxnPosting", "txn posting")
Note = namedtuple("Note", "meta date account comment tags links")
Event = namedtuple("Event", "meta date type description")
Query = namedtuple("Query", "meta date name query_string")
Price = namedtuple("Price", "meta date currency amount")
Document = namedtuple("Document", "meta date account filename tags links")
Custom = namedtuple("Custom", "meta date type values")
ALL_DIRECTIVES = (
    Open,
    Close,
    Commodity,
    Pad,
    Balance,
    Transaction,
    Note,
    Event,
    Query,
    Price,
    Document,
    Custom,
)
Directive = Union[ALL_DIRECTIVES]  # noqa: UP007 - preserve the plugin type alias
Entries = Directives = list[Directive]
dtypes = type("dtypes", (), {t.__name__: t for t in ALL_DIRECTIVES})
SORT_ORDER = {Open: -2, Balance: -1, Document: 1, Close: 2}


class BeancountError(Protocol):
    source: Meta
    message: str
    entry: Directive | None


def new_metadata(filename, lineno, kvlist=None):
    m = {"filename": filename, "lineno": lineno}
    if kvlist:
        m.update(kvlist)
    return m


def entry_sortkey(entry):
    return entry.date, SORT_ORDER.get(type(entry), 0), entry.meta["lineno"]


def sorted(entries):
    return builtins.sorted(entries, key=entry_sortkey)


def get_entry(posting_or_entry):
    return (
        posting_or_entry.txn
        if isinstance(posting_or_entry, TxnPosting)
        else posting_or_entry
    )


def posting_sortkey(entry):
    return entry_sortkey(get_entry(entry))


def filter_txns(entries):
    return (e for e in entries if isinstance(e, Transaction))


def iter_entry_dates(entries, date_begin, date_end):
    return (e for e in entries if date_begin <= e.date < date_end)


def find_closest(entries, filename, lineno):
    return max(
        (
            e
            for e in entries
            if e.meta["filename"] == filename and 0 < e.meta["lineno"] <= lineno
        ),
        key=lambda e: e.meta["lineno"],
        default=None,
    )


def posting_has_conversion(posting):
    return posting.cost is None and posting.price is not None


def transaction_has_conversion(transaction):
    return any(map(posting_has_conversion, transaction.postings))


def has_entry_account_component(entry, component):
    return isinstance(entry, Transaction) and any(
        has_component(p.account, component) for p in entry.postings
    )


def remove_account_postings(account, entries):
    return [
        e._replace(postings=[p for p in e.postings if p.account != account])
        if isinstance(e, Transaction)
        else e
        for e in entries
    ]


def _append(entry, account, number, currency, cost):
    p = Posting(
        account,
        Amount(D(number), currency) if number is not None else None,
        cost,
        None,
        None,
        None,
    )
    if entry is not None:
        entry.postings.append(p)
    return p


def create_simple_posting(entry, account, number, currency):
    return _append(entry, account, number, currency, None)


def create_simple_posting_with_cost(
    entry, account, number, currency, cost_number, cost_currency
):
    return _append(
        entry,
        account,
        number,
        currency,
        Cost(D(cost_number), cost_currency, entry.date, None),
    )


def sanity_check_types(entry, allow_none_for_tags_and_links=False):
    assert isinstance(entry, ALL_DIRECTIVES)
    assert isinstance(entry.meta, dict)
    assert "filename" in entry.meta and "lineno" in entry.meta
    assert isinstance(entry.date, datetime.date)
    if isinstance(entry, Transaction):
        assert isinstance(entry.flag, str)
        assert entry.payee is None or isinstance(entry.payee, str)
        assert entry.narration is None or isinstance(entry.narration, str)
        for tags in (entry.tags, entry.links):
            assert isinstance(tags, (set, frozenset)) or (
                allow_none_for_tags_and_links and tags is None
            )
        assert isinstance(entry.postings, list)
        for p in entry.postings:
            assert isinstance(p, Posting) and isinstance(p.account, str)
            assert p.units is None or isinstance(p.units, Amount)
            assert p.cost is None or isinstance(p.cost, (Cost, CostSpec))
            assert p.price is None or isinstance(p.price, Amount)
            assert p.flag is None or isinstance(p.flag, str)
