"""Select and group transactions."""

from collections import defaultdict

from ..core import data


def filter_link(link, entries):
    return (txn for txn in data.filter_txns(entries) if link in txn.links)


def filter_tag(tag, entries):
    return (txn for txn in data.filter_txns(entries) if tag in txn.tags)


def group_entries_by_link(entries):
    groups = defaultdict(list)
    for txn in data.filter_txns(entries):
        for link in txn.links:
            groups[link].append(txn)
    return groups


def get_common_accounts(entries):
    result = None
    for txn in entries:
        assert isinstance(txn, data.Transaction)
        names = {p.account for p in txn.postings}
        result = names if result is None else result & names
    return result or set()
