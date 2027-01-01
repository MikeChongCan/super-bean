"""Resolve the public API only when a plugin needs it."""
from importlib import import_module

# Bind package roots before test discovery can supply a different package.
from . import core, ops, parser, plugins, utils  # noqa: F401

__version__ = "3.2.3"


def __getattr__(name):
    if name in ("__all__", "api"):
        api = import_module(".api", __name__)
        return api if name == "api" else [*api.__all__, "ops", "plugins"]
    if name == "loader":
        return import_module("." + name, __name__)
    if name.startswith("_"):
        raise AttributeError(name)
    return getattr(import_module(".api", __name__), name)
