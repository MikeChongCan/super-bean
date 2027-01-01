from .. import _bridge
from ..core.number import ZERO  # noqa: F401 - public export

__plugins__ = ("check_closing",)


def check_closing(entries, options_map):
    return _bridge.run(
        "beancount.plugins.check_closing.check_closing", entries, options_map
    )
