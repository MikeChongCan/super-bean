from collections import namedtuple

from .. import _bridge
from ..core.number import ZERO  # noqa: F401 - public export

__plugins__ = ("validate_sell_gains",)

SellGainsError = namedtuple("SellGainsError", "source message entry")


def validate_sell_gains(entries, options_map):
    return _bridge.run(
        "beancount.plugins.sellgains.validate_sell_gains", entries, options_map
    )


EXTRA_TOLERANCE_MULTIPLIER = 2
