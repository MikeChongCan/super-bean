"""Mutable balances indexed by currency and cost."""

import collections
import enum
import re
from copy import copy

from .amount import Amount
from .display_context import DEFAULT_FORMATTER
from .number import ZERO, Decimal, same_sign
from .position import Cost, Position
from .position import from_string as position_from_string

ASSERTS_TYPES = False


class MatchResult(enum.Enum):
    CREATED = 1
    REDUCED = 2
    AUGMENTED = 3
    IGNORED = 4


class Inventory(dict):
    def __init__(self, positions=None):
        if isinstance(positions, dict):
            self.update(positions)
        elif positions is not None:
            for pos in positions:
                self.add_position(pos)

    def __iter__(self):
        return iter(self.values())

    def __bool__(self):
        raise NotImplementedError("Use explicit is_empty() method instead.")

    def __copy__(self):
        return Inventory(self)

    def __lt__(self, other):
        return sorted(self) < sorted(other)

    def __str__(self):
        return self.to_string()

    __repr__ = __str__

    def to_string(self, dformat=DEFAULT_FORMATTER, parens=True):
        value = ", ".join(pos.to_string(dformat) for pos in sorted(self))
        return f"({value})" if parens else value

    def is_empty(self):
        return len(self) == 0

    def is_small(self, tolerances: Decimal | dict):
        if isinstance(tolerances, dict):
            return all(
                abs(p.units.number) <= tolerances.get(p.units.currency, ZERO)
                for p in self
            )
        return all(abs(p.units.number) <= tolerances for p in self)

    def is_mixed(self):
        signs = {}
        for pos in self:
            n, currency = pos.units
            if not same_sign(signs.setdefault(currency, n), n):
                return True
        return False

    def is_reduced_by(self, ramount):
        return any(
            p.units.currency == ramount.currency
            and p.units.number * ramount.number < ZERO
            for p in self
        )

    def currencies(self):
        return {currency for currency, _ in self.keys()}

    def cost_currencies(self):
        return {cost.currency for _, cost in self.keys() if cost}

    def currency_pairs(self):
        return {p.currency_pair() for p in self}

    def get_currency_units(self, currency):
        return Amount(
            sum((p.units.number for p in self if p.units.currency == currency), ZERO),
            currency,
        )

    def get_only_position(self):
        assert len(self) <= 1, f"Inventory has more than one expected position: {self}"
        return next(iter(self), None)

    def get_positions(self):
        return list(self)

    def segregate_units(self, currencies):
        buckets = {key: Inventory() for key in currencies}
        buckets[None] = Inventory()
        for pos in self:
            buckets.get(pos.units.currency, buckets[None]).add_position(pos)
        return buckets

    def split(self):
        result = {}
        for pos in self:
            result.setdefault(pos.units.currency, Inventory()).add_position(pos)
        return result

    def reduce(self, reducer, *args):
        result = Inventory()
        for pos in self:
            result.add_amount(reducer(pos, *args))
        return result

    def average(self):
        groups = collections.defaultdict(list)
        for pos in self:
            groups[pos.currency_pair()].append(pos)
        result = Inventory()
        for (currency, cost_currency), lots in groups.items():
            units = sum((p.units.number for p in lots), ZERO)
            if not units:
                continue
            cost = None
            if cost_currency:
                total = sum((p.units.number * p.cost.number for p in lots), ZERO)
                date = min((p.cost.date for p in lots if p.cost.date), default=None)
                cost = Cost(total / units, cost_currency, date, None)
            result.add_amount(Amount(units, currency), cost)
        return result

    def add_amount(self, units, cost=None):
        key = (units.currency, cost)
        previous = self.get(key)
        if previous is None:
            if not units.number:
                return None, MatchResult.IGNORED
            self[key] = Position(units, cost)
            return None, MatchResult.CREATED
        old = previous.units.number
        new = old + units.number
        if new:
            self[key] = Position(Amount(new, units.currency), cost)
        else:
            del self[key]
        return previous, MatchResult.AUGMENTED if same_sign(
            old, units.number
        ) else MatchResult.REDUCED

    def add_position(self, position):
        return self.add_amount(position.units, position.cost)

    def add_inventory(self, other):
        if self.is_empty():
            self.update(other)
        else:
            for pos in other:
                self.add_position(pos)
        return self

    def __iadd__(self, other):
        return self.add_inventory(other)

    def __add__(self, other):
        return copy(self).add_inventory(other)

    def __neg__(self):
        return Inventory({key: -pos for key, pos in self.items()})

    def __abs__(self):
        return Inventory({key: abs(pos) for key, pos in self.items()})

    def __mul__(self, scalar):
        return Inventory({key: pos * scalar for key, pos in self.items()})

    @staticmethod
    def from_string(string):
        pattern = r"[+-]?[0-9.,]+\s+[A-Z]+(?:\s*\{[^}]*\})?"
        return Inventory(
            position_from_string(match.group())
            for match in re.finditer(pattern, string)
        )


from_string = Inventory.from_string


def check_invariants(inv):
    for key, pos in inv.items():
        assert key == (pos.units.currency, pos.cost)
        assert pos.units.number != ZERO
