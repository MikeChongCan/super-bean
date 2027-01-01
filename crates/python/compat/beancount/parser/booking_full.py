from collections import namedtuple
from enum import Enum

Refer = namedtuple("Refer", "index units_currency cost_currency price_currency")
MissingType = Enum("MissingType", "UNITS COST_PER COST_TOTAL PRICE")
CategorizationError = namedtuple("CategorizationError", "source message entry")
ReductionError = namedtuple("ReductionError", "source message entry")
InterpolationError = namedtuple("InterpolationError", "source message entry")
SelfReduxError = namedtuple("SelfReduxError", "source message entry")


def book(entries, options_map, methods, initial_balances=None):
    from .. import _bridge

    return _bridge.book(entries, options_map, initial_balances, methods=methods)


def book_reductions(entry, group_postings, balances, methods):
    raise NotImplementedError("beancount.parser.booking_full.book_reductions")


def categorize_by_currency(entry, balances):
    raise NotImplementedError("beancount.parser.booking_full.categorize_by_currency")


def compute_cost_number(costspec, units):
    from ..core.number import MISSING

    per, total = costspec.number_per, costspec.number_total
    if per is MISSING or total is MISSING:
        return None
    if total is None:
        return per
    size = abs(units.number)
    return ((per or 0) * size + total) / size


def convert_costspec_to_cost(posting):
    raise NotImplementedError("beancount.parser.booking_full.convert_costspec_to_cost")


def get_bucket_currency(refer):
    raise NotImplementedError("beancount.parser.booking_full.get_bucket_currency")


def has_self_reduction(postings, methods):
    raise NotImplementedError("beancount.parser.booking_full.has_self_reduction")


def interpolate_group(postings, balances, currency, tolerances):
    raise NotImplementedError("beancount.parser.booking_full.interpolate_group")


def replace_currencies(postings, refer_groups):
    raise NotImplementedError("beancount.parser.booking_full.replace_currencies")
