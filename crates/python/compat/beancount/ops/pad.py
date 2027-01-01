"""Host padding plugin."""

from collections import namedtuple

from .. import _bridge

PadError = namedtuple("PadError", "source message entry")
__plugins__ = ("pad",)


def pad(entries, options_map):
    return _bridge.run(__name__ + ".pad", entries, options_map)
