"""Check the worker parser interface against the version loaded by the host."""

import hashlib
import warnings
from pathlib import Path

PARSER_SOURCE_FILES = ("grammar.py", "lexer.py", "parser.py")


def hash_parser_source_files():
    digest = hashlib.md5(usedforsecurity=False)
    for filename in PARSER_SOURCE_FILES:
        digest.update(Path(__file__).with_name(filename).read_bytes())
    return digest.hexdigest()


def check_parser_source_files(parser_module):
    expected = parser_module.SOURCE_HASH
    if expected and hash_parser_source_files() != expected:
        warnings.warn(
            "The parser interface is out-of-date. Rebuild the worker.", stacklevel=2
        )


def gen_include():
    raise NotImplementedError("beancount.parser.hashsrc.gen_include")


def main():
    raise NotImplementedError("beancount.parser.hashsrc.main")
