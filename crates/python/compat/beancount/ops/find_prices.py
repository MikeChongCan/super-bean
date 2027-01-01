"""Find currency pairs used by plugin-provided directives."""

from ..core import data
from . import summarize


def _postings(entries, date):
    for txn in data.filter_txns(entries):
        if date and txn.date >= date:
            break
        yield from txn.postings


def find_currencies_at_cost(entries, date=None):
    return {
        (p.units.currency, p.cost.currency) for p in _postings(entries, date) if p.cost
    }


def find_currencies_converted(entries, date=None):
    return {
        (p.units.currency, p.price.currency)
        for p in _postings(entries, date)
        if data.posting_has_conversion(p)
    }


def find_currencies_priced(entries, date=None):
    return {
        (entry.currency, entry.amount.currency)
        for entry in entries
        if isinstance(entry, data.Price) and (not date or entry.date < date)
    }


def _pairs(entries, date):
    balances, _ = summarize.balance_by_account(entries, date)
    rates = find_currencies_converted(entries, date) | find_currencies_priced(
        entries, date
    )
    held = {pair for balance in balances.values() for pair in balance.currency_pairs()}
    return rates, held


def find_balance_currencies(entries, date=None):
    rates, held = _pairs(entries, date)
    return {(base, quote) for base, quote in held if quote is not None} | {
        (base, quote) for base, quote in rates if (base, None) in held
    }


def find_unpriced_currencies(entries, date=None):
    rates, held = _pairs(entries, date)
    return {base for base, quote in held if quote is None} - {
        base for base, quote in rates
    }
