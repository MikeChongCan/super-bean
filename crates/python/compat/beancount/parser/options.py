"""Options visible to Python plugins."""

import re
from collections import namedtuple

from beancount.core import account, account_types, data, display_context
from beancount.core.number import D

UNSET = object()
OptDesc = namedtuple(
    "OptDesc", "name default_value example_value converter deprecated alias"
)
OptGroup = namedtuple("OptGroup", "description options")


def Opt(
    name, default_value, example_value=UNSET, converter=None, deprecated="", alias=None
):
    if example_value is UNSET:
        example_value = default_value
    return OptDesc(name, default_value, example_value, converter, deprecated, alias)


def options_validate_root_account(value):
    if not account.is_valid_root(value):
        raise ValueError(f"Invalid root account name: {value!r}")
    return value


def options_validate_leaf_account(value):
    if not account.is_valid_leaf(value):
        raise ValueError(f"Invalid leaf account name: {value!r}")
    return value


def options_validate_boolean(value):
    return value.lower() in ("true", "yes", "1")


def options_validate_plugin(value):
    module, colon, param = value.rpartition(":")
    return (module, param) if colon else (value, None)


def options_validate_processing_mode(value):
    if value not in ("raw", "default"):
        raise ValueError(f"Invalid value {value!r}")
    return value


def options_validate_tolerance(value):
    return D(value)


def options_validate_tolerance_map(value):
    match = re.match(r"(.*):([.0-9]+)", value)
    if not match:
        raise ValueError(f"Invalid value {value!r}")
    return match[1], D(match[2])


def options_validate_booking_method(value):
    try:
        return data.Booking[value]
    except KeyError as e:
        raise ValueError(str(e)) from e


def _group(description, *options):
    return OptGroup(description, list(options))


OUTPUT_OPTION_GROUPS = [
    _group("Primary input path.", Opt("filename", None)),
    _group("Included files.", Opt("include", [], "some-other-file.beancount")),
    _group("Input fingerprint.", Opt("input_hash", "", "841ee3be9acef165feba2342")),
    _group(
        "Observed currency precision.",
        Opt("dcontext", display_context.DisplayContext()),
    ),
    _group("Currency symbols in the ledger.", Opt("commodities", set())),
    _group(
        "Plugin declarations.",
        Opt("plugin", [], "beancount.plugins.module_name", options_validate_plugin),
    ),
]
_roots = account_types.DEFAULT_ACCOUNT_TYPES
PUBLIC_OPTION_GROUPS = [
    _group("Ledger title.", Opt("title", "Beancount", "Personal ledger")),
    _group(
        "Names of the five root accounts.",
        *(
            Opt("name_" + field, root, converter=options_validate_root_account)
            for field, root in zip(_roots._fields, _roots)
        ),
    ),
    *[
        _group(
            description,
            Opt("account_" + name, default, converter=options_validate_leaf_account),
        )
        for name, default, description in [
            ("previous_balances", "Opening-Balances", "Opening balance transfers."),
            (
                "previous_earnings",
                "Earnings:Previous",
                "Earnings from earlier periods.",
            ),
            (
                "previous_conversions",
                "Conversions:Previous",
                "Conversions from earlier periods.",
            ),
            ("current_earnings", "Earnings:Current", "Earnings in the current period."),
            (
                "current_conversions",
                "Conversions:Current",
                "Conversions in the current period.",
            ),
            ("unrealized_gains", "Earnings:Unrealized", "Unrealized income."),
        ]
    ],
    _group(
        "Rounding differences.",
        Opt("account_rounding", None, "Rounding", options_validate_leaf_account),
    ),
    _group("Currency for conversion postings.", Opt("conversion_currency", "NOTHING")),
    _group(
        "Display increment per currency.",
        Opt("display_precision", {}, "CHF:0.01", options_validate_tolerance_map),
    ),
    _group(
        "Default tolerance per currency.",
        Opt(
            "inferred_tolerance_default",
            {},
            "CHF:0.005",
            options_validate_tolerance_map,
        ),
    ),
    _group(
        "Scale inferred tolerances.", Opt("tolerance_multiplier", D("0.5"), "0.5", D)
    ),
    _group(
        "Former tolerance multiplier.",
        Opt(
            "inferred_tolerance_multiplier",
            D("0.5"),
            "0.5",
            D,
            "Renamed to 'tolerance_multiplier'.",
            "tolerance_multiplier",
        ),
    ),
    _group("Include cost precision.", Opt("infer_tolerance_from_cost", False, True)),
    _group(
        "Scan documents under this directory.",
        Opt("documents", [], "/path/to/your/documents/archive"),
    ),
    _group("Reporting currency.", Opt("operating_currency", [], "USD")),
    _group(
        "Group digits with commas.",
        Opt("render_commas", False, "TRUE", options_validate_boolean),
    ),
    _group(
        "Select default or raw processing.",
        Opt(
            "plugin_processing_mode", "default", "raw", options_validate_processing_mode
        ),
    ),
    _group("Line count limit for strings.", Opt("long_string_maxlines", 64)),
    _group(
        "Default lot selection method.",
        Opt(
            "booking_method",
            data.Booking.STRICT,
            "STRICT",
            options_validate_booking_method,
        ),
    ),
    _group(
        "Enable the old separator.",
        Opt(
            "allow_pipe_separator",
            False,
            "TRUE",
            options_validate_boolean,
            "Pipe separator is deprecated.",
        ),
    ),
    _group(
        "Enable old empty fields.",
        Opt(
            "allow_deprecated_none_for_tags_and_links",
            False,
            "TRUE",
            options_validate_boolean,
            "None tags and links are deprecated.",
        ),
    ),
    _group(
        "Use the smaller tolerance for interpolation.",
        Opt("use_precise_interpolation", False, "TRUE", options_validate_boolean),
    ),
    _group(
        "Search for local plugins.",
        Opt("insert_pythonpath", False, "TRUE", options_validate_boolean),
    ),
]
OPTION_GROUPS = OUTPUT_OPTION_GROUPS + PUBLIC_OPTION_GROUPS
OPTIONS = {opt.name: opt for group in OPTION_GROUPS for opt in group.options}
OPTIONS_DEFAULTS = {name: opt.default_value for name, opt in OPTIONS.items()}
READ_ONLY_OPTIONS = {"filename", "plugin"}


def get_account_types(options):
    return account_types.AccountTypes(
        *(options["name_" + name] for name in _roots._fields)
    )


def get_current_accounts(options):
    return tuple(
        account.join(options["name_equity"], options["account_current_" + name])
        for name in ("earnings", "conversions")
    )


def get_previous_accounts(options):
    return tuple(
        account.join(options["name_equity"], options["account_previous_" + name])
        for name in ("earnings", "balances", "conversions")
    )


def get_unrealized_account(options):
    return account.join(options["name_income"], options["account_unrealized_gains"])


def list_options():
    return "".join(
        "".join(f'option "{opt.name}" "{opt.example_value}"\n' for opt in group.options)
        + "  "
        + group.description
        + "\n\n"
        for group in PUBLIC_OPTION_GROUPS
    )
