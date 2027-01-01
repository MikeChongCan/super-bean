from datetime import date

from beancount.core.data import Event, new_metadata

__plugins__ = ("record",)


def record(entries, options, *args):
    summary = ",".join(
        type(x).__name__ + ":" + getattr(x, "account", "") for x in entries
    )
    return entries + [
        Event(new_metadata("<probe>", 0), date(2001, 1, 1), str(len(args) + 2), summary)
    ], []
