"""Decimal amounts with currency-aware arithmetic."""

import re
from collections import namedtuple

from .display_context import DEFAULT_FORMATTER
from .number import MISSING, ZERO, D, Decimal

CURRENCY_RE = r"[A-Z][A-Z0-9\'\.\_\-]*[A-Z0-9]?\b|/[A-Z0-9\'\.\_\-]*[A-Z](?:[A-Z0-9\'\.\_\-]*[A-Z0-9])?"


class Amount(namedtuple("Amount", "number currency")):
    __slots__ = ()
    valid_types_number = (Decimal, type, type(None))
    valid_types_currency = (str, type, type(None))

    def __new__(cls, number, currency):
        assert isinstance(number, cls.valid_types_number), number
        assert isinstance(currency, cls.valid_types_currency), currency
        return super().__new__(cls, number, currency)

    def to_string(self, dformat=DEFAULT_FORMATTER):
        value = self.number
        if isinstance(value, Decimal):
            value = dformat.format(value, self.currency)
        elif value is MISSING:
            value = ""
        return f"{value} {self.currency}"

    def __str__(self):
        return self.to_string()

    __repr__ = __str__
    __hash__ = tuple.__hash__

    def __bool__(self):
        return self.number != ZERO

    def __eq__(self, other):
        return (
            other is not None
            and self.number == other.number
            and self.currency == other.currency
        )

    def __lt__(self, other):
        return sortkey(self) < sortkey(other)

    def __neg__(self):
        _check(self)
        return Amount(-self.number, self.currency)

    @staticmethod
    def from_string(string):
        match = re.match(rf"\s*([+-]?[0-9.]+)\s+({CURRENCY_RE})", string)
        if not match:
            raise ValueError(f"Invalid string for amount: {string!r}")
        return Amount(D(match[1]), match[2])


A = from_string = Amount.from_string


def sortkey(amount):
    return amount.currency, amount.number


def _check(amount, index=""):
    assert isinstance(amount.number, Decimal), (
        f"Amount{index}'s number is not a Decimal instance: {amount.number}"
    )


def mul(amount, number):
    _check(amount)
    assert isinstance(number, Decimal), f"Number is not a Decimal instance: {number}"
    return Amount(amount.number * number, amount.currency)


def div(amount, number):
    _check(amount)
    assert isinstance(number, Decimal), f"Number is not a Decimal instance: {number}"
    return Amount(amount.number / number, amount.currency)


def _check_pair(amount1, amount2):
    _check(amount1, 1)
    _check(amount2, 2)
    if amount1.currency != amount2.currency:
        raise ValueError(
            f"Unmatching currencies for operation on {amount1} and {amount2}"
        )


def add(amount1, amount2):
    _check_pair(amount1, amount2)
    return Amount(amount1.number + amount2.number, amount1.currency)


def sub(amount1, amount2):
    _check_pair(amount1, amount2)
    return Amount(amount1.number - amount2.number, amount1.currency)


def abs(amount):
    _check(amount)
    return -amount if amount.number < ZERO else amount
