from collections import namedtuple

from .. import _bridge

LexerError = namedtuple("LexerError", "source message entry", defaults=[None])


class LexBuilder:
    def __init__(self):
        self.errors = []

    def build_lexer_error(self, filename, lineno, message):
        self.errors.append(
            LexerError({"filename": filename, "lineno": lineno}, str(message))
        )


def lex_iter(file, builder=None):
    return _bridge.run("beancount.parser.lexer.lex_iter", file, builder)


def lex_iter_string(string, builder=None, **kwargs):
    return _bridge.run(
        "beancount.parser.lexer.lex_iter_string", string, builder, **kwargs
    )
