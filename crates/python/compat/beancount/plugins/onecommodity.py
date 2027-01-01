import re
from collections import namedtuple

from ..core import data

__plugins__ = ("validate_one_commodity",)

OneCommodityError = namedtuple("OneCommodityError", "source message entry")


def validate_one_commodity(entries, unused_options_map, config=None):
    pattern = re.compile(config) if config is not None else None
    skipped = {
        entry.account
        for entry in entries
        if isinstance(entry, data.Open)
        and (len(entry.currencies or ()) > 1 or not entry.meta.get("onecommodity", True))
    }
    units = {}
    costs = {}

    def record(seen, account, currency, entry):
        currencies = seen[account][0] if account in seen else set()
        currencies.add(currency)
        seen[account] = (currencies, entry)

    def check(account):
        return account not in skipped and (pattern is None or pattern.match(account))

    for entry in entries:
        if isinstance(entry, data.Transaction):
            for posting in entry.postings:
                if check(posting.account):
                    record(units, posting.account, posting.units.currency, entry)
                    if posting.cost is not None:
                        record(costs, posting.account, posting.cost.currency, entry)
        elif isinstance(entry, data.Balance) and check(entry.account):
            record(units, entry.account, entry.amount.currency, entry)

    errors = []
    for kind, observations in (("currency", units), ("cost currency", costs)):
        for account, (currencies, last) in observations.items():
            if len(currencies) > 1:
                errors.append(
                    OneCommodityError(
                        last.meta,
                        f"More than one {kind} in account '{account}': "
                        + ",".join(sorted(currencies)),
                        None,
                    )
                )
    return entries, errors
