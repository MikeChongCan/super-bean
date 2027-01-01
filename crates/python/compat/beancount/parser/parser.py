"""Parse requests are handled by the native syntax crate."""

import sys
import textwrap
from functools import wraps

from .. import _bridge
from ..core.data import Transaction
from ..core.number import MISSING
from .grammar import DeprecatedError, ParserError, ParserSyntaxError  # noqa: F401
from .lexer import LexerError  # noqa: F401


def parse_file(
    file, report_filename=None, report_firstline=1, encoding=None, debug=False, **kw
):
    if file is None:
        raise TypeError("expected str, bytes or os.PathLike object, not NoneType")
    return _bridge.parse(
        file,
        file=True,
        report_filename=report_filename,
        report_firstline=report_firstline,
        encoding=encoding,
        debug=debug,
        **kw,
    )


def parse_string(string="", report_filename=None, dedent=False, **kw):
    if string is None:
        string = ""
    return _bridge.parse(
        textwrap.dedent(string) if dedent else string,
        file=False,
        report_filename=report_filename,
        **kw,
    )


def parse_many(string, level=0):
    variables = sys._getframe(level + 1).f_locals
    entries, errors, _ = parse_string(string.format(**variables), dedent=True)
    assert not errors, errors
    return entries


def parse_one(string):
    (entry,) = parse_many(string, 1)
    return entry


def is_posting_incomplete(posting):
    for item in (posting.units, posting.price, posting.cost):
        if item is MISSING or (item is not None and any(v is MISSING for v in item)):
            return True
    return False


def is_entry_incomplete(entry):
    return isinstance(entry, Transaction) and any(
        map(is_posting_incomplete, entry.postings)
    )


def parse_doc(expect_errors=False, allow_incomplete=False):
    def wrap(fn):
        @wraps(fn)
        def test(self):
            entries, errors, opts = parse_string(
                fn.__doc__,
                report_filename=fn.__code__.co_filename,
                report_firstline=fn.__code__.co_firstlineno + 2,
                dedent=True,
            )
            if expect_errors is not None:
                self.assertEqual(bool(errors), expect_errors, errors)
            if not allow_incomplete:
                self.assertFalse(any(map(is_entry_incomplete, entries)))
            return fn(self, entries, errors, opts)

        return test

    return wrap
