import re
from collections import namedtuple

from ..core.data import EMPTY_SET  # noqa: F401 - public export
from .lexer import LexBuilder

ParserError = namedtuple("ParserError", "source message entry", defaults=[None])
DeprecatedError = namedtuple("DeprecatedError", "source message entry", defaults=[None])
ParserSyntaxError = namedtuple(
    "ParserSyntaxError", "source message entry", defaults=[None]
)
CompoundAmount = namedtuple("CompoundAmount", "number_per number_total currency")
KeyValue = namedtuple("KeyValue", "key value")
TagsLinks = namedtuple("TagsLinks", "tags links")
ValueType = namedtuple("ValueType", "value dtype")
MERGE_COST = "***"


def valid_account_regexp(options):
    roots = "|".join(
        re.escape(options["name_" + n])
        for n in ("assets", "liabilities", "equity", "income", "expenses")
    )
    return re.compile(r"(?:" + roots + r")(?::[A-Z0-9][^\W_]*(?:-[^\W_]*)*)+")


class Builder(LexBuilder):
    def __init__(self):
        super().__init__()
        from copy import deepcopy

        from .options import OPTIONS_DEFAULTS

        self.options = deepcopy(OPTIONS_DEFAULTS)
        self.entries = []

    def get_entries(self):
        return self.entries

    def get_options(self):
        return self.options

    def get_long_string_maxlines(self):
        return self.options["long_string_maxlines"]

    def store_result(self, filename, lineno, entries):
        self.entries = entries

    def finalize(self):
        return self.entries, self.errors, self.options

    def account(self, filename, lineno, account):
        raise NotImplementedError("beancount.parser.grammar.Builder.account")

    def amount(self, filename, lineno, number, currency):
        raise NotImplementedError("beancount.parser.grammar.Builder.amount")

    def balance(self, filename, lineno, date, account, amount, tolerance, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.balance")

    def build_grammar_error(
        self, filename, lineno, exc_value, exc_type=None, exc_traceback=None
    ):
        raise NotImplementedError(
            "beancount.parser.grammar.Builder.build_grammar_error"
        )

    def close(self, filename, lineno, date, account, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.close")

    def commodity(self, filename, lineno, date, currency, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.commodity")

    def compound_amount(self, filename, lineno, number_per, number_total, currency):
        raise NotImplementedError("beancount.parser.grammar.Builder.compound_amount")

    def cost_merge(self, filename, lineno, _):
        raise NotImplementedError("beancount.parser.grammar.Builder.cost_merge")

    def cost_spec(self, filename, lineno, cost_comp_list, is_total):
        raise NotImplementedError("beancount.parser.grammar.Builder.cost_spec")

    def custom(self, filename, lineno, date, dir_type, custom_values, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.custom")

    def custom_value(self, filename, lineno, value, dtype=None):
        raise NotImplementedError("beancount.parser.grammar.Builder.custom_value")

    def document(
        self, filename, lineno, date, account, document_filename, tags_links, kvlist
    ):
        raise NotImplementedError("beancount.parser.grammar.Builder.document")

    def event(self, filename, lineno, date, event_type, description, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.event")

    def handle_list(self, filename, lineno, object_list, new_object):
        raise NotImplementedError("beancount.parser.grammar.Builder.handle_list")

    def include(self, filename, lineno, include_filename):
        raise NotImplementedError("beancount.parser.grammar.Builder.include")

    def key_value(self, filename, lineno, key, value):
        raise NotImplementedError("beancount.parser.grammar.Builder.key_value")

    def note(self, filename, lineno, date, account, comment, tags_links, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.note")

    def open(self, filename, lineno, date, account, currencies, booking_str, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.open")

    def option(self, filename, lineno, key, value):
        raise NotImplementedError("beancount.parser.grammar.Builder.option")

    def pad(self, filename, lineno, date, account, source_account, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.pad")

    def pipe_deprecated_error(self, filename, lineno):
        raise NotImplementedError(
            "beancount.parser.grammar.Builder.pipe_deprecated_error"
        )

    def plugin(self, filename, lineno, plugin_name, plugin_config):
        raise NotImplementedError("beancount.parser.grammar.Builder.plugin")

    def popmeta(self, filename, lineno, key):
        raise NotImplementedError("beancount.parser.grammar.Builder.popmeta")

    def poptag(self, filename, lineno, tag):
        raise NotImplementedError("beancount.parser.grammar.Builder.poptag")

    def posting(self, filename, lineno, account, units, cost, price, istotal, flag):
        raise NotImplementedError("beancount.parser.grammar.Builder.posting")

    def price(self, filename, lineno, date, currency, amount, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.price")

    def pushmeta(self, filename, lineno, key_value):
        raise NotImplementedError("beancount.parser.grammar.Builder.pushmeta")

    def pushtag(self, filename, lineno, tag):
        raise NotImplementedError("beancount.parser.grammar.Builder.pushtag")

    def query(self, filename, lineno, date, query_name, query_string, kvlist):
        raise NotImplementedError("beancount.parser.grammar.Builder.query")

    def tag_link_LINK(self, filename, lineno, tags_links, link):
        raise NotImplementedError("beancount.parser.grammar.Builder.tag_link_LINK")

    def tag_link_TAG(self, filename, lineno, tags_links, tag):
        raise NotImplementedError("beancount.parser.grammar.Builder.tag_link_TAG")

    def tag_link_new(self, filename, lineno):
        raise NotImplementedError("beancount.parser.grammar.Builder.tag_link_new")

    def transaction(
        self, filename, lineno, date, flag, txn_strings, tags_links, posting_or_kv_list
    ):
        raise NotImplementedError("beancount.parser.grammar.Builder.transaction")
