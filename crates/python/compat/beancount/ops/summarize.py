"""Period operations that preserve plugin objects and Python callbacks."""

from bisect import bisect_left
from collections import defaultdict
from datetime import timedelta
from operator import attrgetter

from ..core import amount, convert, data, flags, interpolate, inventory, prices
from ..core.account_types import is_income_statement_account
from ..core.data import Close, Open, Transaction
from ..core.number import ZERO
from ..parser import options


def _index(entries, date):
    return (
        len(entries)
        if date is None
        else bisect_left(entries, date, key=attrgetter("date"))
    )


def truncate(entries, date):
    return entries[: bisect_left(entries, date, key=attrgetter("date"))]


def get_open_entries(entries, date):
    active = {}
    for entry in entries:
        if date and entry.date >= date:
            break
        if isinstance(entry, Open):
            active.setdefault(entry.account, entry)
        elif isinstance(entry, Close):
            active.pop(entry.account, None)
    return list(active.values())


def balance_by_account(entries, date=None, compress_unbooked=False):
    totals = defaultdict(inventory.Inventory)
    index = _index(entries, date)
    for txn in data.filter_txns(entries[:index]):
        for posting in txn.postings:
            totals[posting.account].add_position(posting)
    if compress_unbooked:
        for entry in get_open_entries(entries, date):
            if entry.booking == data.Booking.NONE and entry.account in totals:
                totals[entry.account] = totals[entry.account].average()
    return totals, index


def create_entries_from_balances(
    balances, date, source_account, direction, meta, flag, narration_template
):
    result = []
    for account, balance in sorted(balances.items()):
        if balance.is_empty():
            continue
        postings = []
        for pos in balance:
            if not direction:
                pos = -pos
            postings.append(
                data.Posting(account, pos.units, pos.cost, None, None, None)
            )
            postings.append(
                data.Posting(
                    source_account, -convert.get_cost(pos), None, None, None, None
                )
            )
        narration = narration_template.format(account=account, date=date)
        result.append(
            Transaction(
                meta,
                date,
                flag,
                None,
                narration,
                data.EMPTY_SET,
                data.EMPTY_SET,
                postings,
            )
        )
    return result


def _day(entries, date):
    return date - timedelta(days=1) if date else entries[-1].date


def transfer_balances(entries, date, account_pred, transfer_account):
    if not entries:
        return entries
    totals, index = balance_by_account(entries, date)
    selected = {name: value for name, value in totals.items() if account_pred(name)}
    generated = create_entries_from_balances(
        selected,
        _day(entries, date),
        transfer_account,
        False,
        data.new_metadata("<transfer_balances>", 0),
        flags.FLAG_TRANSFER,
        "Transfer balance for '{account}' (Transfer balance)",
    )
    return (
        entries[:index]
        + generated
        + [
            entry
            for entry in entries[index:]
            if not isinstance(entry, data.Balance) or entry.account not in selected
        ]
    )


def conversions(entries, conversion_account, conversion_currency, date=None):
    raw = interpolate.compute_entries_balance(entries, date=date)
    cost = raw.reduce(convert.get_cost)
    if cost.is_empty():
        return entries
    quote = amount.Amount(ZERO, conversion_currency)
    postings = [
        data.Posting(conversion_account, -pos.units, None, quote, None, None)
        for pos in cost
    ]
    generated = Transaction(
        data.new_metadata("<conversions>", -1),
        _day(entries, date),
        flags.FLAG_CONVERSIONS,
        None,
        f"Conversion for {raw}",
        data.EMPTY_SET,
        data.EMPTY_SET,
        postings,
    )
    index = _index(entries, date)
    return entries[:index] + [generated] + entries[index:]


def summarize(entries, date, account_opening):
    balances, index = balance_by_account(entries, date)
    generated = create_entries_from_balances(
        balances,
        date - timedelta(days=1),
        account_opening,
        True,
        data.new_metadata("<summarize>", 0),
        flags.FLAG_SUMMARIZE,
        "Opening balance for '{account}' (Summarization)",
    )
    prefix = data.sorted(
        get_open_entries(entries, date)
        + prices.get_last_price_entries(entries, date)
        + generated
    )
    return prefix + entries[index:], len(prefix)


def clear(entries, date, account_types, account_earnings):
    def is_income(name):
        return is_income_statement_account(name, account_types)

    return transfer_balances(entries, date, is_income, account_earnings), len(entries)


def close(entries, date, conversion_currency, account_conversions):
    current = entries[: _index(entries, date)]
    return conversions(current, account_conversions, conversion_currency, date), len(
        current
    )


def open(
    entries,
    date,
    account_types,
    conversion_currency,
    account_earnings,
    account_opening,
    account_conversions,
):
    adjusted = conversions(entries, account_conversions, conversion_currency, date)
    cleared, _ = clear(adjusted, date, account_types, account_earnings)
    return summarize(cleared, date, account_opening)


def cap(
    entries, account_types, conversion_currency, account_earnings, account_conversions
):
    cleared, _ = clear(entries, None, account_types, account_earnings)
    return conversions(cleared, account_conversions, conversion_currency)


def clamp(
    entries,
    begin_date,
    end_date,
    account_types,
    conversion_currency,
    account_earnings,
    account_opening,
    account_conversions,
):
    cleared, _ = clear(entries, begin_date, account_types, account_earnings)
    started, index = summarize(cleared, begin_date, account_opening)
    ended, _ = close(started, end_date, conversion_currency, account_conversions)
    return ended, index


def open_opt(entries, date, options_map):
    return open(
        entries,
        date,
        options.get_account_types(options_map),
        options_map["conversion_currency"],
        *options.get_previous_accounts(options_map),
    )


def clear_opt(entries, date, options_map):
    return clear(
        entries,
        date,
        options.get_account_types(options_map),
        options.get_current_accounts(options_map)[0],
    )


def close_opt(entries, date, options_map):
    return close(
        entries,
        date,
        options_map["conversion_currency"],
        options.get_current_accounts(options_map)[1],
    )


def cap_opt(entries, options_map):
    return cap(
        entries,
        options.get_account_types(options_map),
        options_map["conversion_currency"],
        *options.get_current_accounts(options_map),
    )


def clamp_opt(entries, begin_date, end_date, options_map):
    earnings, opening, _ = options.get_previous_accounts(options_map)
    _, account = options.get_current_accounts(options_map)
    return clamp(
        entries,
        begin_date,
        end_date,
        options.get_account_types(options_map),
        options_map["conversion_currency"],
        earnings,
        opening,
        account,
    )
