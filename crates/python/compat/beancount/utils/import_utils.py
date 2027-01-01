"""Resolve a name in an importable module."""

import importlib


def import_symbol(dotted_name):
    module, _, name = dotted_name.rpartition(".")
    return getattr(importlib.import_module(module), name)
