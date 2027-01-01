"""Transaction weights and tolerances for plugin-generated postings."""

from collections import defaultdict, namedtuple
from copy import copy
from decimal import Decimal

from ..utils import defdict
from . import convert, getters, inventory
from .amount import Amount
from .data import (
    Balance,  # noqa: F401 - plugin export
    Posting,
    Transaction,
)
from .number import MISSING, ONE, ZERO, D
from .position import Cost, CostSpec

Inventory = inventory.Inventory
AUTOMATIC_META = "__automatic__"
AUTOMATIC_RESIDUAL = "__residual__"
AUTOMATIC_TOLERANCES = "__tolerances__"
MAXIMUM_TOLERANCE = D("0.5")
MAX_TOLERANCE_DIGITS = 5
BalanceError = namedtuple("BalanceError", "source message entry")


def has_nontrivial_balance(posting):
    return posting.cost or posting.price


def compute_residual(postings):
    residual = Inventory()
    for posting in postings:
        if not (posting.meta and posting.meta.get(AUTOMATIC_RESIDUAL)):
            residual.add_amount(convert.get_weight(posting))
    return residual


def get_residual_postings(residual, account_rounding):
    return [
        Posting(
            account_rounding,
            -pos.units,
            pos.cost,
            None,
            None,
            {AUTOMATIC_META: True, AUTOMATIC_RESIDUAL: True},
        )
        for pos in residual
    ]


def fill_residual_posting(entry, account_rounding):
    extra = get_residual_postings(compute_residual(entry.postings), account_rounding)
    return entry._replace(postings=entry.postings + extra) if extra else entry


def infer_tolerances(postings, options_map, use_cost=None, mode="max"):
    assert mode in ("max", "min")
    choose = max if mode == "max" else min
    multiplier = options_map["tolerance_multiplier"]
    defaults = options_map["inferred_tolerance_default"]
    if use_cost is None:
        use_cost = options_map["infer_tolerance_from_cost"]
    postings = list(postings)
    used = {
        item.currency for posting in postings
        for item in (posting.units, posting.cost, posting.price)
        if item is not None and item is not MISSING
    }
    direct = {k: v for k, v in defaults.items() if k in used}
    indirect = defaultdict(Decimal)

    for posting in postings:
        units = posting.units
        if posting.meta and AUTOMATIC_META in posting.meta:
            continue
        if not isinstance(units, Amount) or not isinstance(units.number, Decimal):
            continue
        exponent = units.number.as_tuple().exponent
        if exponent >= 0:
            continue
        tolerance = ONE.scaleb(exponent) * multiplier
        currency = units.currency
        direct[currency] = choose(tolerance, direct.get(currency, tolerance))
        if not use_cost:
            continue
        cost = posting.cost
        if isinstance(cost, CostSpec):
            values = [
                v * tolerance
                for v in (cost.number_per, cost.number_total)
                if isinstance(v, Decimal)
            ]
            indirect[cost.currency] += min([*values, MAXIMUM_TOLERANCE])
        elif isinstance(cost, Cost):
            indirect[cost.currency] += min(tolerance * cost.number, MAXIMUM_TOLERANCE)
        price = posting.price
        if isinstance(price, Amount) and isinstance(price.number, Decimal):
            indirect[price.currency] += min(tolerance * price.number, MAXIMUM_TOLERANCE)

    for currency, value in indirect.items():
        direct[currency] = choose(value, direct.get(currency, value))
    return defdict.ImmutableDictWithDefault(direct, default=defaults.get("*", ZERO))


def is_tolerance_user_specified(tolerance):
    return len(tolerance.as_tuple().digits) < MAX_TOLERANCE_DIGITS


def quantize_with_tolerance(tolerances, currency, number):
    tolerance = tolerances.get(currency)
    if tolerance:
        quantum = (tolerance * 2).normalize()
        if is_tolerance_user_specified(quantum):
            return number.quantize(quantum)
    return number


def compute_entries_balance(entries, prefix=None, date=None):
    result = Inventory()
    for entry in entries:
        if date is not None and entry.date >= date:
            break
        if isinstance(entry, Transaction):
            for posting in entry.postings:
                if not prefix or posting.account.startswith(prefix):
                    result.add_position(posting)
    return result


def compute_entry_context(entries, context_entry, additional_accounts=None):
    selected = set(getters.get_entry_accounts(context_entry))
    selected.update(additional_accounts or ())
    before = defaultdict(Inventory)
    for entry in entries:
        if entry is context_entry:
            break
        if isinstance(entry, Transaction):
            for posting in entry.postings:
                if posting.account in selected:
                    before[posting.account].add_position(posting)
    after = defaultdict(
        Inventory, ((key, copy(value)) for key, value in before.items())
    )
    if isinstance(context_entry, Transaction):
        for posting in context_entry.postings:
            after[posting.account].add_position(posting)
    return before, after
