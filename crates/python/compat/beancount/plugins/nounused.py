from collections import namedtuple

from .. import _bridge

__plugins__ = ("validate_unused_accounts",)

UnusedAccountError = namedtuple("UnusedAccountError", "source message entry")


def validate_unused_accounts(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.nounused.validate_unused_accounts",
        entries,
        unused_options_map,
    )
