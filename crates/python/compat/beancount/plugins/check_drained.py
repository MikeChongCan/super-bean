from datetime import timedelta

from .. import _bridge
from ..core.number import ZERO  # noqa: F401 - public export

__plugins__ = ("check_drained",)


def check_drained(entries, options_map):
    return _bridge.run(
        "beancount.plugins.check_drained.check_drained", entries, options_map
    )


ONE_DAY = timedelta(days=1)
