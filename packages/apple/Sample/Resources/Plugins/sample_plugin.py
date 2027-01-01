"""Add a short marker to the narration of each transaction."""
from beancount.core import data

__plugins__ = ("mark_transactions",)


def mark_transactions(entries, options_map):
    return [
        entry._replace(narration=entry.narration + " · Python")
        if isinstance(entry, data.Transaction)
        else entry
        for entry in entries
    ], []
