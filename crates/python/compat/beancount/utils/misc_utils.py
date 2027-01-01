"""Small tools for sequences and output streams."""

from collections import defaultdict
from contextlib import contextmanager
from itertools import groupby as group_runs
from itertools import islice, pairwise
from operator import le
from time import time

UNSET = object()


def groupby(keyfun, elements):
    groups = defaultdict(list)
    for item in elements:
        groups[keyfun(item)].append(item)
    return groups


def filter_type(elist, types):
    yield from (item for item in elist if isinstance(item, types))


def skipiter(iterable, num_skip):
    yield from islice(iterable, None, None, num_skip)


def uniquify(iterable, keyfunc=None, last=False):
    seen = set()
    kept = []
    for item in reversed(list(iterable)) if last else iterable:
        key = item if keyfunc is None else keyfunc(item)
        if key not in seen:
            seen.add(key)
            if last:
                kept.append(item)
            else:
                yield item
    if last:
        yield from reversed(kept)


def sorted_uniquify(iterable, keyfunc=None, last=False):
    for _, items in group_runs(sorted(iterable, key=keyfunc), keyfunc):
        item = next(items)
        if last:
            for item in items:
                pass
        yield item


def is_sorted(iterable, key=lambda x: x, cmp=le):
    return all(cmp(left, right) for left, right in pairwise(map(key, iterable)))


def import_curses():
    import curses

    return curses


def _screen(dimension, default):
    try:
        curses = import_curses()
    except ImportError:
        return 0
    if curses is not None:
        try:
            curses.setupterm()
            size = curses.tigetnum(dimension)
            if size > 0:
                return size
        except (curses.error, OSError):
            pass
    return default


def get_screen_width():
    return _screen("cols", 80)


def get_screen_height():
    return _screen("lines", 24)


def escape_string(string):
    return string.replace("\\", "\\\\").replace('"', '\\"')


@contextmanager
def log_time(operation_name, log_timings, indent=0):
    start = time()
    try:
        yield start
    finally:
        if log_timings:
            elapsed = (time() - start) * 1000
            log_timings(
                f"Operation: {operation_name!r:<49}Time: {elapsed:{6 + 6 * indent}.0f} ms"
            )


class LineFileProxy:
    def __init__(self, line_writer, prefix=None, write_newlines=False):
        self.writer = line_writer
        self.prefix = prefix or ""
        self.suffix = "\n" if write_newlines else ""
        self.pending = ""

    def write(self, text):
        *lines, self.pending = (self.pending + text).split("\n")
        for line in lines:
            self.writer(self.prefix + line + self.suffix)

    def flush(self):
        # Only a complete line can be sent to the callback.
        pass

    def close(self):
        self.pending = ""
