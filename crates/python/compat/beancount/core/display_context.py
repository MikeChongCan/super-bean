"""Collect decimal precision and build per-currency formatters."""

from collections import defaultdict
from decimal import Decimal
from enum import Enum

from . import distribution

_DEFAULT = "__default__"


class Align(Enum):
    NATURAL = 1
    DOT = 2
    RIGHT = 3


class Precision(Enum):
    MOST_COMMON = 1
    MAXIMUM = 2


class _ContextBase:
    def __init__(self):
        self.integer_max = 1
        self.has_sign = True

    def update(self, number):
        _, digits, exponent = number.as_tuple()
        self.integer_max = max(self.integer_max, len(digits) + exponent)

    def update_from(self, other):
        self.integer_max = max(self.integer_max, other.integer_max)
        self.has_sign |= other.has_sign

    def get_fractional(self, precision):
        raise NotImplementedError(
            "beancount.core.display_context._ContextBase.get_fractional"
        )

    def get_fractional_digits_common(self):
        value = self.get_fractional(Precision.MOST_COMMON)
        return "_" if value is None else value

    def get_fractional_digits_max(self):
        value = self.get_fractional(Precision.MAXIMUM)
        return "_" if value is None else value

    def __str__(self):
        common = self.get_fractional_digits_common()
        maximum = self.get_fractional_digits_max()

        def example(precision):
            value = "-" * self.has_sign + "0" * self.integer_max
            if precision == "_":
                value += ".*"
            elif precision > 0:
                value += "." + "0" * precision
            return f'"{value}"'

        return (
            f"sign={int(self.has_sign):<4}integer_max={self.integer_max:<4}"
            f"fractional_common={common!s:<4}fractional_max={maximum!s:<4}"
            f"{example(common)} {example(maximum)}"
        )


class _CurrencyContext(_ContextBase):
    def __init__(self):
        super().__init__()
        self.fractional_dist = distribution.Distribution()

    def update(self, number):
        super().update(number)
        self.fractional_dist.update(-number.as_tuple().exponent)

    def update_from(self, other):
        super().update_from(other)
        self.fractional_dist.update_from(other.fractional_dist)

    def get_fractional(self, precision):
        if self.fractional_dist.empty():
            return None
        if precision is Precision.MAXIMUM:
            return self.fractional_dist.max()
        if precision is Precision.MOST_COMMON:
            return self.fractional_dist.mode()
        raise ValueError(f"Unknown precision: {precision}")


class _FixedPrecisionContext(_ContextBase):
    def __init__(self, fractional_digits):
        super().__init__()
        self.fractional_digits = fractional_digits

    def update(self, number):
        if number is not None:
            super().update(number)

    def get_fractional(self, precision):
        return self.fractional_digits


def _fraction_width(places):
    return places + 1 if places else 0


def _int_width(context, commas):
    return context.integer_max + (context.integer_max // 3 if commas else 0)


class DisplayContext:
    DEFAULT_UNINITIALIZED_PRECISION = 8

    def __init__(self):
        self.commas = False
        self.ccontexts = defaultdict(_CurrencyContext, {_DEFAULT: _CurrencyContext()})

    def __str__(self):
        return "".join(
            f"{name:<16}: {context}\n"
            for name, context in sorted(self.ccontexts.items())
        )

    def update(self, number, currency=_DEFAULT):
        self.ccontexts[currency].update(number)

    def update_from(self, other):
        for currency, context in other.ccontexts.items():
            self.ccontexts[currency].update_from(context)

    def set_commas(self, commas):
        self.commas = commas

    def set_fixed_precision(self, currency, fractional_digits):
        self.ccontexts[currency] = _FixedPrecisionContext(fractional_digits)

    def quantize(self, number, currency, precision=Precision.MOST_COMMON):
        places = self.ccontexts[currency].get_fractional(precision)
        if places is None:
            return number
        return number.quantize(Decimal((0, (1,), -places)))

    def build(
        self,
        alignment=Align.NATURAL,
        precision=Precision.MOST_COMMON,
        commas=None,
        reserved=0,
    ):
        builders = {
            Align.NATURAL: self._build_natural,
            Align.RIGHT: self._build_right,
            Align.DOT: self._build_dot,
        }
        if alignment not in builders:
            raise ValueError(f"Unknown alignment: {alignment}")
        formats = builders[alignment](
            precision, self.commas if commas is None else commas, reserved
        )
        return DisplayFormatter(self, precision, formats)

    def _build_natural(self, precision, commas, unused_reserved):
        result = {}
        for currency, context in self.ccontexts.items():
            digits = context.get_fractional(precision)
            spec = "" if digits is None else f".{digits}"
            result[currency] = "{:" + ("," if commas else "") + spec + "f}"
        return result

    def _build_right(self, precision, commas, reserved):
        width = max(
            c.has_sign
            + _int_width(c, commas)
            + _fraction_width(c.get_fractional(precision))
            for c in self.ccontexts.values()
        )
        prefix = "{:" + str(reserved + width) + ("," if commas else "")
        result = {}
        for currency, context in self.ccontexts.items():
            digits = context.get_fractional(precision)
            result[currency] = prefix + ("" if digits is None else f".{digits}f") + "}"
        return result

    def _build_dot(self, precision, commas, reserved):
        places = {k: c.get_fractional(precision) for k, c in self.ccontexts.items()}
        maximum = max((n for n in places.values() if n is not None), default=-1)
        left = reserved + max(
            c.has_sign + _int_width(c, commas) for c in self.ccontexts.values()
        )
        if maximum < 0:
            maximum = self.DEFAULT_UNINITIALIZED_PRECISION
            left -= 1
        result = {}
        for currency, digits in places.items():
            if digits is None:
                digits = maximum
            width = left + _fraction_width(digits)
            extra = _fraction_width(maximum) - _fraction_width(digits)
            result[currency] = (
                "{: "
                + str(width)
                + ("," if commas else "")
                + f".{digits}f}}"
                + " " * extra
            )
        return result


class DisplayFormatter:
    def __init__(self, dcontext, precision, fmtstrings):
        self.dcontext = dcontext
        self.precision = precision
        self.fmtstrings = fmtstrings
        self.fmtfuncs = {key: pattern.format for key, pattern in fmtstrings.items()}

    def __str__(self):
        return f"DisplayFormatter({self.fmtstrings})"

    def format(self, number, currency=_DEFAULT):
        return self.fmtfuncs.get(currency, self.fmtfuncs[_DEFAULT])(number)

    __call__ = format

    def quantize(self, number, currency=_DEFAULT):
        return self.dcontext.quantize(number, currency, self.precision)


DEFAULT_DISPLAY_CONTEXT = DisplayContext()
DEFAULT_FORMATTER = DEFAULT_DISPLAY_CONTEXT.build()
