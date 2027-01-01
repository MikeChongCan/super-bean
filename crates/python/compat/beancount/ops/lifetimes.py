"""Intervals of non-zero holdings and dates that need quotes."""

from collections import Counter, defaultdict
from datetime import timedelta

from ..core import data, inventory

ONEDAY = timedelta(days=1)
ONE_WEEK = timedelta(days=7)


def get_commodity_lifetimes(entries):
    balances = defaultdict(inventory.Inventory)
    counts = Counter()
    lifetimes = defaultdict(list)
    for txn in data.filter_txns(entries):
        changes = Counter()
        for posting in txn.postings:
            balance = balances[posting.account]
            pair = (
                posting.units.currency,
                posting.cost.currency if posting.cost else None,
            )
            _, result = balance.add_position(posting)
            if result == inventory.MatchResult.CREATED:
                changes[pair] += 1
            elif (
                result == inventory.MatchResult.REDUCED
                and (pair[0], posting.cost) not in balance
            ):
                changes[pair] -= 1
        for pair, delta in changes.items():
            if not delta:
                continue
            if not counts[pair]:
                lifetimes[pair].append((txn.date, None))
            counts[pair] += delta
            if not counts[pair]:
                start, _ = lifetimes[pair][-1]
                lifetimes[pair][-1] = (start, txn.date + ONEDAY)
    return lifetimes


def compress_intervals_days(intervals, num_days):
    iterator = iter(intervals)
    start, end = next(iterator)
    result = []
    for left, right in iterator:
        if (left - end).days >= num_days:
            result.append((start, end))
            start = left
        end = right
    result.append((start, end))
    return result


def compress_lifetimes_days(lifetimes_map, num_days):
    return {
        pair: compress_intervals_days(rows, num_days)
        for pair, rows in lifetimes_map.items()
    }


def trim_intervals(intervals, trim_start=None, trim_end=None):
    result = []
    for left, right in intervals:
        if trim_start:
            left = max(left, trim_start)
        if trim_end:
            right = min(right or trim_end, trim_end)
        if right is None or left <= right:
            result.append((left, right))
    return result


def _required(lifetimes, date_last, weekly, weekdays_only):
    dates = []
    for (base, quote), rows in lifetimes.items():
        if quote is None:
            continue
        for date, end in rows:
            if weekly or (weekdays_only and date.weekday() >= 5):
                date -= ONEDAY * ((date.weekday() - 4) % 7)
            while date < (end or date_last):
                if not weekdays_only or date.weekday() < 5:
                    dates.append((date, base, quote))
                date += ONE_WEEK if weekly else ONEDAY
    return sorted(dates)


def required_daily_prices(lifetimes_map, date_last, weekdays_only=False):
    return _required(lifetimes_map, date_last, False, weekdays_only)


def required_weekly_prices(lifetimes_map, date_last):
    return _required(lifetimes_map, date_last, True, False)
