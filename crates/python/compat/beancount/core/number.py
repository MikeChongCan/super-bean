"""Exact ledger numbers. Missing values remain distinct from zero."""

import re
from decimal import Decimal, InvalidOperation

ZERO, HALF, ONE, TEN = map(Decimal, ("0", "0.5", "1", "10"))
NUMBER_RE = r"[+-]?\s*[0-9,]*(?:\.[0-9]*)?"
_CLEAN_NUMBER_RE = re.compile("[, ]")


class MISSING:
    """The class itself is the marker on parsed postings."""


def D(strord=None):
    if strord is None or strord == "":
        return ZERO
    if isinstance(strord, Decimal):
        return strord
    try:
        if isinstance(strord, str):
            return Decimal(_CLEAN_NUMBER_RE.sub("", strord))
        if isinstance(strord, (int, float)):
            return Decimal(strord)
        raise ValueError(f"Invalid value to convert: {strord}")
    except (InvalidOperation, ValueError) as exc:
        raise ValueError(
            f"Impossible to create Decimal instance from {strord}: {exc}"
        ) from exc


def round_to(number, increment):
    return int(number / increment) * increment


def same_sign(number1, number2):
    return (number1 < ZERO) == (number2 < ZERO)


def num_fractional_digits(number):
    return -number.as_tuple().exponent


def auto_quantized_exponent(number, threshold):
    """Find the first power of ten with a small relative remainder."""
    if not number:
        return 1
    power = number.adjusted() + 1
    scaled = number.copy_abs().scaleb(-power)
    places = number.as_tuple().exponent
    while power > places:
        fraction = scaled % ONE
        if fraction <= threshold or fraction >= 1 - threshold:
            break
        power -= 1
        scaled *= TEN
    return power


def auto_quantize(number, threshold):
    exponent = auto_quantized_exponent(number, threshold)
    if exponent == number.as_tuple().exponent:
        return number
    return number.quantize(TEN**exponent).normalize()


def infer_quantum_from_list(numbers, threshold=0.01):
    return -max(num_fractional_digits(auto_quantize(n, threshold)) for n in numbers)
