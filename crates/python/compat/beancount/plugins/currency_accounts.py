from collections import defaultdict

from .. import _bridge
from ..core import convert, data
from ..core.number import ZERO

__plugins__ = ("insert_currency_trading_postings",)
DEFAULT_BASE_ACCOUNT = "Equity:CurrencyAccounts"
META_PROCESSED = "currency_accounts_processed"


def group_postings_by_weight_currency(entry):
    groups = defaultdict(list)
    priced = False
    for posting in entry.postings:
        currency = convert.get_cost(posting).currency
        if posting.price is not None:
            priced = True
            if posting.cost is not None:
                assert posting.price.currency == currency
        groups[currency].append(posting)
    return groups, priced


def get_neutralizing_postings(curmap, base_account, new_accounts):
    postings = []
    for currency, group in curmap.items():
        total = ZERO
        for posting in group:
            postings.append(posting._replace(price=None))
            total += convert.get_cost(posting).number
        if total:
            name = base_account + ":" + currency
            new_accounts.add(name)
            postings.append(data.create_simple_posting(None, name, -total, currency))
    return postings


def insert_currency_trading_postings(entries, options_map, config):
    return _bridge.run(
        __name__ + ".insert_currency_trading_postings", entries, options_map, config
    )
