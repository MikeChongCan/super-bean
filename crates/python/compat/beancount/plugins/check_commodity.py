import re
from collections import namedtuple

from ..core import data
from ..core.amount import CURRENCY_RE

__plugins__ = ("validate_commodity_directives",)
CheckCommodityError = namedtuple("CheckCommodityError", "source message entry")
ConfigError = namedtuple("ConfigError", "source message entry")
PRICE_CONTEXT = "Price Directive Context"
METADATA_CONTEXT = "Metadata Value Context"
ANONYMOUS = {PRICE_CONTEXT, METADATA_CONTEXT}


def get_commodity_map_ex(entries, metadata=False):
    used = set()
    declared = {}

    def add_meta(meta, context):
        if metadata and meta:
            for v in meta.values():
                if isinstance(v, str) and re.fullmatch(CURRENCY_RE, v):
                    used.add((context, v))

    for entry in entries:
        add_meta(entry.meta, METADATA_CONTEXT)
        if isinstance(entry, data.Commodity):
            declared[entry.currency] = entry
        elif isinstance(entry, data.Transaction):
            for p in entry.postings:
                add_meta(p.meta, p.account)
                for value in (p.units, p.cost, p.price):
                    if value is not None:
                        used.add((p.account, value.currency))
        elif isinstance(entry, data.Open):
            used.update((entry.account, c) for c in entry.currencies or ())
        elif isinstance(entry, data.Balance):
            used.add((entry.account, entry.amount.currency))
        elif isinstance(entry, data.Price):
            used.update(
                [
                    (PRICE_CONTEXT, entry.currency),
                    (PRICE_CONTEXT, entry.amount.currency),
                ]
            )
    return used, declared


def validate_commodity_directives(entries, options_map, config_str=None):
    patterns = eval(config_str, {}) if config_str else {}
    if not isinstance(patterns, dict):
        return entries, [
            ConfigError(
                data.new_metadata("<commodity_attr>", 0),
                "Invalid configuration for check_commodity plugin; skipping.",
                None,
            )
        ]

    source = data.new_metadata("<check_commodity>", 0)
    errors = []
    exemptions = []
    for account, currency in patterns.items():
        try:
            exemptions.append((re.compile(account), re.compile(currency)))
        except re.error:
            errors.append(
                CheckCommodityError(
                    source, f"Invalid regexp: '{currency}' for {account}", None
                )
            )

    used, declared = get_commodity_map_ex(entries)
    real_currencies = {currency for context, currency in used if context not in ANONYMOUS}
    reported = set(declared)
    for context, currency in sorted(used):
        if currency in reported:
            continue
        if context in ANONYMOUS:
            if currency in real_currencies:
                continue
        elif any(
            account.search(context) and symbol.match(currency)
            for account, symbol in exemptions
        ):
            continue
        reported.add(currency)
        errors.append(
            CheckCommodityError(
                source,
                f"Missing Commodity directive for '{currency}' in '{context}'",
                None,
            )
        )
    return entries, errors
