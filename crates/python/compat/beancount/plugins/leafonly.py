from collections import namedtuple

from .. import _bridge

__plugins__ = ("validate_leaf_only",)

LeafOnlyError = namedtuple("LeafOnlyError", "source message entry")


def validate_leaf_only(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.leafonly.validate_leaf_only", entries, unused_options_map
    )
