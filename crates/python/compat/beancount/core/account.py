"""Account path operations."""

import os
from unicodedata import category

Account = str
TYPE = "<AccountDummy>"
sep = ":"
ACC_COMP_TYPE_RE = r"[\p{Lu}][\p{L}\p{Nd}\-]*"
ACC_COMP_NAME_RE = r"[\p{Lu}\p{Nd}][\p{L}\p{Nd}\-]*"
ACCOUNT_RE = f"(?:{ACC_COMP_TYPE_RE})(?::{ACC_COMP_NAME_RE})+"


def join(*components):
    return sep.join(components)


def split(account_name):
    return account_name.split(sep)


def root(num_components, account_name):
    return join(*split(account_name)[:num_components])


def parent(account_name):
    return account_name.rpartition(sep)[0] if account_name else None


def leaf(account_name):
    return account_name.rpartition(sep)[2] if account_name else None


def sans_root(account_name):
    return account_name.partition(sep)[2] if account_name else None


def has_component(account_name, component):
    return component in split(account_name)


def parent_matcher(account_name):
    return lambda value: value == account_name or value.startswith(account_name + sep)


def parents(account_name):
    while account_name:
        yield account_name
        account_name = parent(account_name)


def commonprefix(accounts):
    return join(*os.path.commonprefix([split(a) for a in accounts]))


def _part(s):
    return (
        bool(s)
        and category(s[0]) in ("Lu", "Nd")
        and all(c.isalpha() or c.isdecimal() or c == "-" for c in s)
    )


def is_valid_leaf(string):
    return all(map(_part, split(string)))


def is_valid_root(string):
    return _part(string) and not string[0].isdecimal()


def is_valid(string):
    head, _, tail = string.partition(sep)
    return is_valid_root(head) and is_valid_leaf(tail)


def walk(root_directory, followlinks=True):
    for path, dirs, files in os.walk(root_directory, followlinks=followlinks):
        dirs.sort()
        name = os.path.relpath(path, root_directory).replace(os.sep, sep)
        if is_valid(name):
            yield path, name, dirs, sorted(files)


class AccountTransformer:
    def __init__(self, rsep=None):
        self.rsep = rsep or sep

    def parse(self, transformed_name):
        return transformed_name.replace(self.rsep, sep)

    def render(self, account_name):
        return account_name.replace(sep, self.rsep)
