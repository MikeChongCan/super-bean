"""Account trees keep references to the original Python directives."""

import io
from collections import defaultdict
from itertools import groupby

from . import account, convert, data, inventory
from .data import (
    Balance,
    Close,
    Custom,
    Document,
    Note,
    Open,
    Pad,
    Posting,
    Transaction,
    TxnPosting,
)

PREFIX_CHILD_1 = "|-- "
PREFIX_CHILD_C = "|   "
PREFIX_LEAF_1 = "`-- "
PREFIX_LEAF_C = "    "


class RealAccount(dict):
    __slots__ = ("account", "balance", "txn_postings")

    def __init__(self, account_name, *args, **kwargs):
        assert isinstance(account_name, str)
        super().__init__(*args, **kwargs)
        self.account = account_name
        self.balance = inventory.Inventory()
        self.txn_postings = []

    def __setitem__(self, key, value):
        if not isinstance(key, str) or not key:
            raise KeyError(f"Invalid RealAccount key: '{key}'")
        if not isinstance(value, RealAccount):
            raise ValueError(f"Invalid RealAccount value: '{value}'")  # noqa: TRY004 - matches the public exception type
        if not value.account.endswith(key):
            raise ValueError(
                f"RealAccount name '{value.account}' inconsistent with key: '{key}'"
            )
        super().__setitem__(key, value)

    def __eq__(self, other):
        return (
            dict.__eq__(self, other)
            and self.account == other.account
            and self.balance == other.balance
            and self.txn_postings == other.txn_postings
        )

    def __ne__(self, other):
        return not self == other

    def copy(self):
        node = RealAccount(self.account, self)
        node.balance = self.balance
        node.txn_postings = self.txn_postings
        return node


def iter_children(real_account, leaf_only=False):
    if not leaf_only or not real_account:
        yield real_account
    for name in sorted(real_account):
        yield from iter_children(real_account[name], leaf_only)


def get(real_account, account_name, default=None):
    if not isinstance(account_name, str):
        raise ValueError  # noqa: TRY004 - matches the public exception type
    node = real_account
    for part in account.split(account_name):
        if part not in node:
            return default
        node = node[part]
    return node


def contains(real_account, account_name):
    return get(real_account, account_name) is not None


def get_or_create(real_account, account_name):
    if not isinstance(account_name, str):
        raise ValueError  # noqa: TRY004 - matches the public exception type
    node = real_account
    parts = account.split(account_name)
    for depth, part in enumerate(parts, 1):
        if part not in node:
            node[part] = RealAccount(account.join(*parts[:depth]))
        node = node[part]
    return node


def postings_by_account(entries):
    result = defaultdict(list)
    for entry in entries:
        if isinstance(entry, Transaction):
            for posting in entry.postings:
                result[posting.account].append(TxnPosting(entry, posting))
        elif isinstance(entry, (Open, Close, Balance, Note, Document, Pad)):
            result[entry.account].append(entry)
            if isinstance(entry, Pad):
                result[entry.source_account].append(entry)
        elif isinstance(entry, Custom):
            for value, dtype in entry.values or ():
                if dtype == account.TYPE:
                    result[value].append(entry)
    return result


def realize(entries, min_accounts=None, compute_balance=True):
    root = RealAccount("")
    for name, postings in postings_by_account(entries).items():
        node = get_or_create(root, name)
        node.txn_postings = postings
        if compute_balance:
            node.balance = compute_postings_balance(postings)
    for name in min_accounts or ():
        get_or_create(root, name)
    return root


def get_postings(real_account):
    result = [
        item for node in iter_children(real_account) for item in node.txn_postings
    ]
    return sorted(result, key=data.posting_sortkey)


def compute_postings_balance(txn_postings):
    balance = inventory.Inventory()
    for item in txn_postings:
        if isinstance(item, TxnPosting):
            item = item.posting
        if isinstance(item, Posting):
            balance.add_position(item)
    return balance


def compute_balance(real_account, leaf_only=False):
    balance = inventory.Inventory()
    for node in iter_children(real_account, leaf_only):
        balance.add_inventory(node.balance)
    return balance


def filter(real_account, predicate):
    result = real_account.copy()
    result.clear()
    for name, child in real_account.items():
        selected = filter(child, predicate)
        if selected is not None:
            result[name] = selected
    if result or predicate(real_account):
        return result
    return None


def find_last_active_posting(txn_postings):
    for item in reversed(txn_postings):
        if isinstance(item, (TxnPosting, Open, Close, Note, Balance, Pad)):
            return item
    return None


def index_key(sequence, value, key, cmp):
    return next(
        (idx for idx, item in enumerate(sequence) if cmp(key(item), value)), None
    )


def iterate_with_balance(txn_postings):
    running = inventory.Inventory()
    previous = None
    for day, items in groupby(txn_postings, lambda item: data.get_entry(item).date):
        assert previous is None or previous < day, (
            f"Invalid date order for postings: {previous} > {day}"
        )
        previous = day
        groups = []
        by_txn = {}
        for item in items:
            if isinstance(item, TxnPosting):
                identity = id(item.txn)
                if identity not in by_txn:
                    by_txn[identity] = []
                    groups.append((item.txn, by_txn[identity]))
                by_txn[identity].append(item.posting)
            else:
                groups.append((item, []))
        for entry, postings in groups:
            change = compute_postings_balance(postings)
            for posting in postings:
                running.add_position(posting)
            yield entry, postings, change, running


def dump(root_account):
    lines = []

    def visit(node, name, prefix, continuation):
        if name:
            lines.append(
                (
                    prefix + name,
                    continuation + (PREFIX_CHILD_C if node else PREFIX_LEAF_C),
                    node,
                )
            )
        keys = sorted(node)
        for idx, key in enumerate(keys):
            last = idx + 1 == len(keys)
            visit(
                node[key],
                key,
                continuation + (PREFIX_LEAF_1 if last else PREFIX_CHILD_1),
                continuation + (PREFIX_LEAF_C if last else PREFIX_CHILD_C),
            )

    visit(root_account, root_account.account, "", "")
    width = max((len(first) for first, _, _ in lines), default=0)
    return [
        (first.ljust(width), rest.ljust(width), node) for first, rest, node in lines
    ]


def dump_balances(real_root, dformat, at_cost=False, fullnames=False, file=None):
    stream = io.StringIO() if file is None else file
    lines = dump(real_root)
    gap = " " * 7
    if fullnames:
        width = max((len(node.account) for _, _, node in lines), default=0)
        lines = [
            (node.account.ljust(width), node.account.ljust(width), node)
            for _, _, node in lines
            if not node or not node.balance.is_empty()
        ]
        gap = " "
    for first, rest, node in lines:
        amounts = node.balance.reduce(
            convert.get_cost if at_cost else convert.get_units
        )
        values = sorted(amounts, key=lambda pos: pos.units.currency)
        if not values and node.balance.is_empty():
            print(first + gap, file=stream)
        for index, pos in enumerate(values):
            print(
                (rest if index else first) + gap + pos.units.to_string(dformat),
                file=stream,
            )
    if file is None:
        return stream.getvalue()
