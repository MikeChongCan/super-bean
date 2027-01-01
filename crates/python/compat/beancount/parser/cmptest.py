import unittest

from ..core import compare
from ..core.amount import Amount
from ..core.data import Transaction
from ..core.number import MISSING
from ..core.position import Cost, CostSpec
from . import booking, booking_full, parser


class TestError(ValueError):
    pass


def read_string_or_entries(entries_or_str, allow_incomplete=False):
    if not isinstance(entries_or_str, str):
        return entries_or_str
    entries, errors, options = parser.parse_string(entries_or_str, dedent=True)
    if errors:
        raise TestError(errors)
    if allow_incomplete:
        return [_local_booking(entry) for entry in entries]
    if any(parser.is_entry_incomplete(entry) for entry in entries):
        raise TestError("Entries in assertions may not use interpolation.")
    entries, errors = booking.book(entries, options)
    if errors:
        raise TestError(errors)
    return entries


class TestCase(unittest.TestCase):
    def _check(self, op, a, b, allow):
        same, *diff = op(
            read_string_or_entries(a, allow), read_string_or_entries(b, allow)
        )
        self.assertTrue(same, diff)

    def assertEqualEntries(
        self, expected_entries, actual_entries, allow_incomplete=False
    ):
        self._check(
            compare.compare_entries, expected_entries, actual_entries, allow_incomplete
        )

    def assertIncludesEntries(self, subset_entries, entries, allow_incomplete=False):
        self._check(compare.includes_entries, subset_entries, entries, allow_incomplete)

    def assertExcludesEntries(self, subset_entries, entries, allow_incomplete=False):
        self._check(compare.excludes_entries, subset_entries, entries, allow_incomplete)


def _local_booking(entry):
    if not isinstance(entry, Transaction):
        return entry

    def present(value):
        return None if value is MISSING else value

    def amount(value):
        if not isinstance(value, Amount):
            return None
        return Amount(present(value.number), present(value.currency))

    postings = []
    for posting in entry.postings:
        units, cost, price = posting.units, posting.cost, posting.price
        if isinstance(cost, CostSpec):
            number = present(cost.number_per)
            if isinstance(units, Amount) and units.number not in (MISSING, None, 0):
                number = booking_full.compute_cost_number(cost, units)
            cost = Cost(
                number, present(cost.currency), present(cost.date), present(cost.label)
            )
        postings.append(
            posting._replace(units=amount(units), cost=cost, price=amount(price))
        )
    return entry._replace(postings=postings)
