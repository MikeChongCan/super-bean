from collections import namedtuple

from ..core import data
from ..core.number import ZERO, Decimal

__plugins__ = ("validate_average_cost",)

MatchBasisError = namedtuple("MatchBasisError", "source message entry")
DEFAULT_TOLERANCE = 0.01


def validate_average_cost(entries, options_map, config_str=None):
    tolerance = eval(config_str, {}) if config_str and config_str.strip() else DEFAULT_TOLERANCE
    if not isinstance(tolerance, float):
        raise TypeError("check_average_cost tolerance must be a float")
    lower, upper = Decimal(1 - tolerance), Decimal(1 + tolerance)

    accounts = set()
    basis = {}
    errors = []
    for entry in entries:
        if isinstance(entry, data.Open) and entry.booking == data.Booking.NONE:
            accounts.add(entry.account)
        if not isinstance(entry, data.Transaction):
            continue
        for posting in entry.postings:
            if posting.account not in accounts:
                continue
            number, currency = posting.units
            cost = posting.cost
            key = (posting.account, currency, None if cost is None else cost.currency)
            units, total = basis.get(key, (ZERO, ZERO))
            if number < ZERO and units:
                average = total / units
                if cost.number < average * lower or cost.number > average * upper:
                    errors.append(
                        MatchBasisError(
                            entry.meta,
                            "Cost basis on reducing posting is too far from the "
                            f"average cost ({cost.number} vs. {average})",
                            entry,
                        )
                    )
            if cost is not None:
                total += number * cost.number
            basis[key] = (units + number, total)
    return entries, errors
