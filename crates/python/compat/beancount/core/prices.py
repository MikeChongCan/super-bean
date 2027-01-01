"""Dated exchange rates for Python directives."""

from bisect import bisect_right, insort
from operator import itemgetter

from . import data
from .data import Price
from .number import ONE, ZERO


class PriceMap(dict):
    __slots__ = ("forward_pairs",)


def get_last_price_entries(entries, date):
    latest = {}
    for entry in entries:
        if date and entry.date >= date:
            break
        if isinstance(entry, Price):
            latest[entry.currency, entry.amount.currency] = entry
    return sorted(latest.values(), key=data.entry_sortkey)


def _inverse(rows):
    return [(day, ONE / value) for day, value in rows if value != ZERO]


def build_price_map(entries):
    quotes = {}
    for entry in entries:
        if isinstance(entry, Price):
            pair = entry.currency, entry.amount.currency
            quotes.setdefault(pair, []).append((entry.date, entry.amount.number))
    for pair in list(quotes):
        opposite = pair[::-1]
        if pair not in quotes or opposite not in quotes:
            continue
        if pair == opposite:
            del quotes[pair]
            continue
        if len(quotes[opposite]) > len(quotes[pair]):
            pair, opposite = opposite, pair
        quotes[pair].extend(_inverse(quotes.pop(opposite)))
    rates = PriceMap(
        (pair, sorted(dict(rows).items())) for pair, rows in quotes.items()
    )
    rates.forward_pairs = list(rates)
    for pair in rates.forward_pairs:
        rates[pair[::-1]] = _inverse(rates[pair])
    return rates


def normalize_base_quote(base_quote):
    if isinstance(base_quote, str):
        assert base_quote.count("/") == 1, base_quote
        return tuple(base_quote.split("/"))
    assert isinstance(base_quote, tuple), base_quote
    return base_quote


def _lookup_price_and_inverse(price_map, base_quote):
    if base_quote in price_map:
        return price_map[base_quote]
    if base_quote[::-1] in price_map:
        return price_map[base_quote[::-1]]
    raise KeyError(base_quote)


def get_all_prices(price_map, base_quote):
    return _lookup_price_and_inverse(price_map, normalize_base_quote(base_quote))


def get_latest_price(price_map, base_quote):
    return get_price(price_map, base_quote)


def get_price(price_map, base_quote, date=None):
    base, quote = normalize_base_quote(base_quote)
    if quote is None or base == quote:
        return None, ONE
    try:
        rows = _lookup_price_and_inverse(price_map, (base, quote))
    except KeyError:
        return None, None
    end = len(rows) if date is None else bisect_right(rows, date, key=itemgetter(0))
    return rows[end - 1] if end else (None, None)


def project(orig_price_map, from_currency, to_currency, base_currencies=None):
    if from_currency == to_currency:
        return orig_price_map
    result = PriceMap((pair, list(rows)) for pair, rows in orig_price_map.items())
    for (base, quote), rows in orig_price_map.items():
        if quote != from_currency or (base_currencies and base not in base_currencies):
            continue
        pair = base, to_currency
        existing = {day for day, _ in orig_price_map.get(pair, ())}
        for day, price in rows:
            fx_day, fx = get_price(orig_price_map, (quote, to_currency), day)
            if fx is None or fx_day in existing:
                continue
            value = price * fx
            insort(result.setdefault(pair, []), (day, value))
            insort(
                result.setdefault(pair[::-1], []), (day, ONE / value if value else ZERO)
            )
    return result
