"""Combine consecutive transactions selected by a Python callback."""

from collections import defaultdict
from decimal import Decimal
from itertools import groupby

from ..core import data
from ..core.amount import Amount


def merge(entries, prototype_txn):
    totals = defaultdict(Decimal)
    for txn in data.filter_txns(entries):
        for p in txn.postings:
            totals[p.account, p.units.currency, p.cost, p.price, p.flag] += (
                p.units.number
            )
    postings = [
        data.Posting(name, Amount(number, currency), cost, price, flag, None)
        for (name, currency, cost, price, flag), number in sorted(
            totals.items(), key=lambda item: (*item[0][:2], item[1])
        )
    ]
    return prototype_txn._replace(
        postings=postings, tags=frozenset(), links=frozenset()
    )


def compress(entries, predicate):
    result = []

    def selected(entry):
        return isinstance(entry, data.Transaction) and predicate(entry)

    for combine, group in groupby(entries, selected):
        if combine:
            transactions = list(group)
            result.append(merge(transactions, transactions[-1]))
        else:
            result.extend(group)
    return result
