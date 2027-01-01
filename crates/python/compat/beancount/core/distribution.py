"""Frequencies for observed decimal precision."""

from collections import defaultdict


class Distribution:
    def __init__(self):
        self.hist = defaultdict(int)

    def empty(self):
        return not self.hist

    def update(self, value):
        self.hist[value] += 1

    def update_from(self, other):
        for value, count in other.hist.items():
            self.hist[value] += count

    def min(self):
        return min(self.hist, default=None)

    def max(self):
        return max(self.hist, default=None)

    def mode(self):
        return max(self.hist, key=lambda n: (self.hist[n], n), default=None)
