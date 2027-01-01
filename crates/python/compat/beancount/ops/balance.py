"""Balance assertions."""

from .. import _bridge
from ..core.data import Balance  # noqa: F401 - plugin export
from ..core.interpolate import BalanceError  # noqa: F401 - plugin export
from ..core.number import ONE, ZERO

__plugins__ = ("check",)


def check(entries, options_map):
    return _bridge.run(__name__ + ".check", entries, options_map)


def get_balance_tolerance(balance_entry, options_map):
    if balance_entry.tolerance is not None:
        return balance_entry.tolerance
    exponent = balance_entry.amount.number.as_tuple().exponent
    if exponent >= 0:
        return ZERO
    return ONE.scaleb(exponent) * options_map["tolerance_multiplier"] * 2
