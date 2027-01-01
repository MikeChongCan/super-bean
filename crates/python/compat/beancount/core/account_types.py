import re
from collections import namedtuple

AccountTypes = namedtuple("AccountTypes", "assets liabilities equity income expenses")
DEFAULT_ACCOUNT_TYPES = AccountTypes(
    "Assets", "Liabilities", "Equity", "Income", "Expenses"
)


def get_account_type(account_name):
    return account_name.partition(":")[0]


def get_account_sort_key(account_types, account_name):
    return account_types.index(get_account_type(account_name)), account_name


def is_account_type(account_type, account_name):
    return account_name.startswith(account_type + ":")


def is_balance_sheet_account(account_name, account_types):
    return get_account_type(account_name) in account_types[:3]


def is_income_statement_account(account_name, account_types):
    return get_account_type(account_name) in account_types[3:]


def is_equity_account(account_name, account_types):
    return get_account_type(account_name) == account_types.equity


def is_inverted_account(account_name, account_types):
    return get_account_type(account_name) in account_types[1:4]


def get_account_sign(account_name, account_types=None):
    types = account_types or DEFAULT_ACCOUNT_TYPES
    return 1 if get_account_type(account_name) in (types.assets, types.expenses) else -1


def is_root_account(account_name):
    return bool(re.fullmatch("[A-Z][a-zA-Z0-9-]+", account_name))
