from collections import namedtuple

from .. import _bridge

__plugins__ = ("add_implicit_prices",)

ImplicitPriceError = namedtuple("ImplicitPriceError", "source message entry")


def add_implicit_prices(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.implicit_prices.add_implicit_prices",
        entries,
        unused_options_map,
    )


METADATA_FIELD = "__implicit_prices__"
