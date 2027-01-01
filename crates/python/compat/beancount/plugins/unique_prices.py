from collections import namedtuple

from .. import _bridge

__plugins__ = ("validate_unique_prices",)

UniquePricesError = namedtuple("UniquePricesError", "source message entry")


def validate_unique_prices(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.unique_prices.validate_unique_prices",
        entries,
        unused_options_map,
    )
