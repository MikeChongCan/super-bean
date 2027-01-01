"""Hold units together with their lot identity."""

import copy
import datetime
import re
from collections import namedtuple
from decimal import Decimal
from typing import NamedTuple

from .amount import CURRENCY_RE, Amount
from .amount import abs as amount_abs
from .amount import mul as amount_mul
from .display_context import DEFAULT_FORMATTER
from .number import NUMBER_RE, ZERO, D

CURRENCY_ORDER = {
    name: i
    for i, name in enumerate(["USD", "EUR", "JPY", "CAD", "GBP", "AUD", "NZD", "CHF"])
}
NCURRENCIES = len(CURRENCY_ORDER)


class Cost(NamedTuple):
    number: Decimal
    currency: str
    date: datetime.date | None
    label: str | None


class CostSpec(NamedTuple):
    number_per: Decimal | None
    number_total: Decimal | None
    currency: str | None
    date: datetime.date | None
    label: str | None
    merge: bool | None


def cost_to_str(cost, dformat, detail=True):
    if not cost:
        return ""
    parts = []
    if isinstance(cost, Cost):
        if isinstance(cost.number, Decimal):
            parts.append(Amount(cost.number, cost.currency).to_string(dformat))
        elif isinstance(cost.currency, str):
            parts.append(cost.currency)
    else:
        numbers = []
        if isinstance(cost.number_per, Decimal):
            numbers.append(dformat.format(cost.number_per, cost.currency))
        if isinstance(cost.number_total, Decimal):
            numbers.extend(["#", dformat.format(cost.number_total, cost.currency)])
        if numbers:
            if isinstance(cost.currency, str):
                numbers.append(cost.currency)
            parts.append(" ".join(numbers))
    if detail:
        if cost.date:
            parts.append(cost.date.isoformat())
        if cost.label:
            parts.append(f'"{cost.label}"')
        if isinstance(cost, CostSpec) and cost.merge:
            parts.append("*")
    return ", ".join(parts)


def to_string(pos, dformat=DEFAULT_FORMATTER, detail=True):
    result = pos.units.to_string(dformat)
    if pos.cost:
        result += " {" + cost_to_str(pos.cost, dformat, detail) + "}"
    return result


def _read_cost(text, units):
    number = currency = date = label = None
    for component in re.split("[,/]", text):
        item = component.strip()
        money = re.fullmatch(
            rf"({NUMBER_RE})(?:\s*#\s*({NUMBER_RE}))?\s+({CURRENCY_RE})", item
        )
        if money:
            per, total, currency = money.groups()
            number = D(per)
            if total is not None:
                number = (number * units + D(total)) / units
        elif re.fullmatch(r"\d{4}-\d{2}-\d{2}", item):
            date = datetime.date.fromisoformat(item)
        elif len(item) >= 2 and item[0] == item[-1] == '"':
            label = item[1:-1] or None
        elif item == "*":
            raise ValueError("Merge-code not supported in string constructor.")
        else:
            raise ValueError(f"Invalid cost component: '{item}'")
    return Cost(number, currency, date, label)


class Position(namedtuple("Position", "units cost")):
    __slots__ = ()
    cost_types = (Cost, CostSpec)

    def __new__(cls, units, cost=None):
        assert isinstance(units, Amount), (
            f"Expected an Amount for units; received '{units}'"
        )
        assert cost is None or isinstance(cost, cls.cost_types), (
            f"Expected a Cost for cost; received '{cost}'"
        )
        return super().__new__(cls, units, cost)

    def to_string(self, dformat=DEFAULT_FORMATTER, detail=True):
        return to_string(self, dformat, detail)

    def __str__(self):
        return self.to_string()

    __repr__ = __str__
    __hash__ = tuple.__hash__

    def __copy__(self):
        return Position(copy.copy(self.units), copy.copy(self.cost))

    def __eq__(self, other):
        if other is None:
            return self.units.number == ZERO
        return self.units == other.units and self.cost == other.cost

    def __lt__(self, other):
        return self.sortkey() < other.sortkey()

    def sortkey(self):
        currency = self.units.currency
        rank = CURRENCY_ORDER.get(currency, NCURRENCIES + len(currency))
        number, name = (
            (self.cost.number, self.cost.currency) if self.cost else (ZERO, "")
        )
        return rank, number, name, self.units.number

    def currency_pair(self):
        return self.units.currency, self.cost.currency if self.cost else None

    def is_negative_at_cost(self):
        return self.cost is not None and self.units.number < ZERO

    def __neg__(self):
        return Position(-self.units, self.cost)

    get_negative = __neg__

    def __abs__(self):
        return Position(amount_abs(self.units), self.cost)

    def __mul__(self, scalar):
        return Position(amount_mul(self.units, scalar), self.cost)

    @staticmethod
    def from_amounts(units, cost_amount=None):
        cost = Cost(*cost_amount, None, None) if cost_amount else None
        return Position(units, cost)

    @staticmethod
    def from_string(string):
        match = re.fullmatch(
            rf"\s*({NUMBER_RE})\s+({CURRENCY_RE})(?:\s+\{{([^{{}}]*)\}})?\s*", string
        )
        if not match:
            raise ValueError(f"Invalid string for position: '{string}'")
        number, currency, details = match.groups()
        units = Amount(D(number), currency)
        return Position(units, _read_cost(details, units.number) if details else None)


from_amounts = Position.from_amounts
from_string = Position.from_string


def get_position(posting):
    return Position(posting.units, posting.cost)
