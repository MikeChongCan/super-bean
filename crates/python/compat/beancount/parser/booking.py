from collections import namedtuple

from .. import _bridge
from ..core.number import (
    MISSING,  # noqa: F401 - public export
    ZERO,  # noqa: F401 - public export
)

BookingError = namedtuple("BookingError", "source message entry")


def book(incomplete_entries, options_map, initial_balances=None):
    return _bridge.book(incomplete_entries, options_map, initial_balances)


def convert_lot_specs_to_lots(entries):
    raise NotImplementedError("beancount.parser.booking.convert_lot_specs_to_lots")


def convert_spec_to_cost(units, cost_spec):
    raise NotImplementedError("beancount.parser.booking.convert_spec_to_cost")


def validate_inventory_booking(entries, unused_options_map, booking_methods):
    raise NotImplementedError("beancount.parser.booking.validate_inventory_booking")


def validate_missing_eliminated(entries, unused_options_map):
    raise NotImplementedError("beancount.parser.booking.validate_missing_eliminated")
