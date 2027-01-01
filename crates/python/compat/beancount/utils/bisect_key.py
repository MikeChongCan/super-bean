"""Bisection with transformed sequence elements."""

import bisect


def bisect_left_with_key(sequence, value, key=None):
    return bisect.bisect_left(sequence, value, key=key)


def bisect_right_with_key(a, x, key, lo=0, hi=None):
    return bisect.bisect_right(a, x, lo, len(a) if hi is None else hi, key=key)
