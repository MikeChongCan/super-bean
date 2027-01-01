"""Stable entry IDs for compatibility with saved references."""

import hashlib
from collections import namedtuple

from . import data

CompareError = namedtuple("CompareError", "source message entry")
IGNORED_FIELD_NAMES = {"meta", "diff_amount"}


def _digest(text):
    return hashlib.md5(text.encode(), usedforsecurity=False).hexdigest()


def stable_hash_namedtuple(objtuple, ignore=frozenset()):
    pieces = []
    for name, value in zip(objtuple._fields, objtuple):
        if name in ignore:
            continue
        if isinstance(value, (list, set, frozenset)):
            pieces.extend(
                sorted(
                    stable_hash_namedtuple(x, ignore)
                    if isinstance(x, tuple)
                    else _digest(str(x))
                    for x in value
                )
            )
        else:
            pieces.append(str(value))
    return _digest("".join(pieces))


def hash_entry(entry, exclude_meta=False):
    return stable_hash_namedtuple(entry, IGNORED_FIELD_NAMES if exclude_meta else ())


def hash_entries(entries, exclude_meta=False):
    index = {}
    errors = []
    for entry in entries:
        key = hash_entry(entry, exclude_meta)
        if key in index and not isinstance(entry, data.Price):
            errors.append(
                CompareError(
                    entry.meta, f"Duplicate entry: {entry} == {index[key]}", entry
                )
            )
        index[key] = entry
    return index, errors


def _index(entries):
    result, errors = hash_entries(entries, True)
    if errors:
        raise ValueError(errors[0].message)
    return result


def _select(mapping, keys):
    return data.sorted(mapping[k] for k in keys)


def compare_entries(entries1, entries2):
    a, b = _index(entries1), _index(entries2)
    return (
        a.keys() == b.keys(),
        _select(a, a.keys() - b.keys()),
        _select(b, b.keys() - a.keys()),
    )


def includes_entries(subset_entries, entries):
    a, b = _index(subset_entries), _index(entries)
    missing = _select(a, a.keys() - b.keys())
    return not missing, missing


def excludes_entries(subset_entries, entries):
    a, b = _index(subset_entries), _index(entries)
    common = _select(a, a.keys() & b.keys())
    return not common, common
