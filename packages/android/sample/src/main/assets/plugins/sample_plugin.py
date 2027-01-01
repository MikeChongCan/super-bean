from _decimal import Decimal
from beancount.core.data import Event

__plugins__ = ("verify",)


def verify(entries, options_map):
    if not entries:
        return entries, []
    assert str(Decimal("1.00") + Decimal("2.00")) == "3.00"
    first = entries[0]
    meta = {"filename": "<sample_plugin>", "lineno": 0}
    return [*entries, Event(meta, first.date, "python", "Plugin executed")], []
