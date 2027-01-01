from collections import namedtuple

from .. import _bridge

__plugins__ = ("validate_coherent_cost",)

CoherentCostError = namedtuple("CoherentCostError", "source message entry")


def validate_coherent_cost(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.coherent_cost.validate_coherent_cost",
        entries,
        unused_options_map,
    )
