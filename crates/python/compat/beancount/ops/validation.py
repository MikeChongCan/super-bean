"""Run engine validations and optional Python checks."""

from collections import namedtuple
from time import perf_counter

from .. import _bridge
from ..core import data

ValidationError = namedtuple("ValidationError", "source message entry")
ALLOW_AFTER_CLOSE = (data.Balance, data.Document, data.Note)


def validate_open_close(entries, unused_options_map):
    return _bridge.run(__name__ + ".validate_open_close", entries, unused_options_map)


def validate_active_accounts(entries, unused_options_map):
    return _bridge.run(
        __name__ + ".validate_active_accounts", entries, unused_options_map
    )


def validate_currency_constraints(entries, options_map):
    return _bridge.run(
        __name__ + ".validate_currency_constraints", entries, options_map
    )


def validate_duplicate_balances(entries, unused_options_map):
    return _bridge.run(
        __name__ + ".validate_duplicate_balances", entries, unused_options_map
    )


def validate_duplicate_commodities(entries, unused_options_map):
    return _bridge.run(
        __name__ + ".validate_duplicate_commodities", entries, unused_options_map
    )


def validate_documents_paths(entries, options_map):
    return _bridge.run(__name__ + ".validate_documents_paths", entries, options_map)


def validate_check_transaction_balances(entries, options_map):
    return _bridge.run(
        __name__ + ".validate_check_transaction_balances", entries, options_map
    )


def validate_data_types(entries, options_map):
    errors = []
    for entry in entries:
        try:
            data.sanity_check_types(
                entry, options_map["allow_deprecated_none_for_tags_and_links"]
            )
        except AssertionError as exc:
            errors.append(
                ValidationError(entry.meta, f"Invalid directive type: {exc}", entry)
            )
    return errors


BASIC_VALIDATIONS = [
    validate_open_close,
    validate_active_accounts,
    validate_currency_constraints,
    validate_duplicate_balances,
    validate_duplicate_commodities,
    validate_documents_paths,
    validate_check_transaction_balances,
]
HARDCORE_VALIDATIONS = [validate_data_types]
VALIDATIONS = BASIC_VALIDATIONS


def validate(entries, options_map, log_timings=None, extra_validations=None):
    errors = []
    for check in [*VALIDATIONS, *(extra_validations or ())]:
        start = perf_counter()
        errors.extend(check(entries, options_map))
        if log_timings:
            log_timings(f"{check.__name__} {(perf_counter() - start) * 1000:.1f} ms")
    return errors
