"""Low-level access uses the same host parser as the public interface."""

from .. import (
    __version__,  # noqa: F401 - public export
    _bridge,
)
from .hashsrc import hash_parser_source_files


class Parser:
    def __init__(self, builder, debug=False):
        self.builder = builder
        self.debug = debug

    def parse(self, file, **kwargs):
        filename = kwargs.pop("filename", None)
        lineno = kwargs.pop("lineno", 1)
        _bridge.parse(
            file,
            file=True,
            builder=self.builder,
            debug=self.debug,
            report_filename=filename,
            report_firstline=lineno,
            **kwargs,
        )

    def lex(self, file, **kwargs):
        yield from _bridge.run(
            "beancount.parser.lexer.lex_iter", file, self.builder, **kwargs
        )


SOURCE_HASH = hash_parser_source_files()
