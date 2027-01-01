from datetime import date

from beancount.core.data import Document, new_metadata

__plugins__ = ("insert",)


def insert(entries, options):
    return entries + [
        Document(
            new_metadata("<relative>", 1),
            date(2000, 1, 2),
            "Assets:A",
            "relative.txt",
            frozenset(),
            frozenset(),
        )
    ], []
