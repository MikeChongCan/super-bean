"""Collect account and directive information from plugin records."""

from collections import Counter, OrderedDict

from . import account, data


class GetAccounts:
    def Open(self, entry):
        return (entry.account,)

    Close = Balance = Note = Document = Open

    def Commodity(self, entry):
        return ()

    Event = Query = Price = Custom = Commodity

    def Pad(self, entry):
        return entry.account, entry.source_account

    def Transaction(self, entry):
        return (p.account for p in entry.postings)

    def get_entry_accounts(self, entry):
        return set(getattr(self, type(entry).__name__)(entry))

    def get_accounts_use_map(self, entries):
        first, last = {}, {}
        for e in entries:
            for name in self.get_entry_accounts(e):
                first.setdefault(name, e.date)
                last[name] = e.date
        return first, last


_getter = GetAccounts()
get_accounts_use_map = _getter.get_accounts_use_map
get_entry_accounts = _getter.get_entry_accounts


def get_accounts(entries):
    return set(get_accounts_use_map(entries)[0])


def get_account_components(entries):
    return sorted({c for name in get_accounts(entries) for c in account.split(name)})


def get_all_links(entries):
    return sorted({v for e in data.filter_txns(entries) for v in e.links})


def get_all_tags(entries):
    return sorted({v for e in data.filter_txns(entries) for v in e.tags})


def get_all_payees(entries):
    return sorted({e.payee for e in data.filter_txns(entries) if e.payee})


def get_active_years(entries):
    prev = None
    for e in entries:
        if e.date.year != prev:
            prev = e.date.year
            yield prev


def get_min_max_dates(entries, types=None):
    dates = [e.date for e in entries if types is None or isinstance(e, types)]
    return (dates[0], dates[-1]) if dates else (None, None)


def get_account_open_close(entries):
    result = {}
    for e in entries:
        if isinstance(e, (data.Open, data.Close)):
            pair = result.setdefault(e.account, [None, None])
            i = int(isinstance(e, data.Close))
            if pair[i] is None or e.date < pair[i].date:
                pair[i] = e
    return result


def get_commodity_directives(entries):
    return {e.currency: e for e in entries if isinstance(e, data.Commodity)}


def get_values_meta(name_to_entries_map, *meta_keys, default=None):
    def values(e):
        vs = tuple(e.meta.get(k, default) if e else default for k in meta_keys)
        return vs[0] if len(vs) == 1 else vs

    return {name: values(e) for name, e in name_to_entries_map.items()}


def get_dict_accounts(account_names):
    tree = OrderedDict()
    for name in account_names:
        node = tree
        for c in account.split(name):
            node = node.setdefault(c, OrderedDict())
        node["__root__"] = True
    return tree


def get_leveln_parent_accounts(account_names, level, nrepeats=0):
    counts = Counter(
        parts[level]
        for parts in map(account.split, account_names)
        if level < len(parts)
    )
    return sorted(k for k, v in counts.items() if v > nrepeats)


get_dict_accounts.ACCOUNT_LABEL = "__root__"
