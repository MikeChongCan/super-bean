"""Execute one module in the current load's interpreter."""

import gc
import importlib
import importlib.util
import os
import sys
import warnings

import _superbean
from beancount import _codec, loader
from beancount.core import data


class Modules:
    def __init__(self):
        self.files = {}

    def find_spec(self, fullname, path, target=None):
        base = fullname.replace(".", "/")
        for suffix in ("/__init__.py", ".py"):
            name = base + suffix
            if name in self.files:
                return importlib.util.spec_from_loader(
                    fullname, self, origin=name, is_package=suffix != ".py"
                )
        return None

    def create_module(self, spec):
        return None

    def exec_module(self, module):
        name = module.__spec__.origin
        module.__file__ = name
        exec(compile(self.files[name], name, "exec"), module.__dict__)


ledger_paths = getattr(_superbean, "ledger_paths", [])
modules = Modules()
sys.meta_path.insert(0, modules)


if (session := sys.modules.get("_bc_session")) is not None:
    session.set_bounded_codec(
        (
            _codec._Meta.__init__,
            _codec._NativeMeta.__init__,
            _codec._decode_packed_posting,
            _codec._decode_cost,
            _codec._decode_amount,
            _codec._encode_source,
            _codec._date,
            _codec._ymd,
        )
    )


def invoke(payload):
    # The wire tree and compat objects stay live until the reply. Allow
    # space for both without repeatedly scanning the entire batch.
    previous = gc.get_threshold()
    if not previous[0] or len(payload) < 256_000:
        return _invoke(payload)
    limit = (max(previous[0], len(payload) // 4), *previous[1:])
    try:
        gc.set_threshold(*limit)
        return _invoke(payload)
    finally:
        if gc.get_threshold() == limit:
            gc.set_threshold(*previous)


def _invoke(payload):
    import json

    request = json.loads(payload)
    entries, options, origins = _codec.decode_state(request.pop("state"))
    entries, errors = apply(request, entries, options)
    return json.dumps(
        _codec.encode_reply(entries, options, errors, origins), ensure_ascii=False
    )


def apply(request, entries, options):
    for file in request["files"]:
        modules.files[file["path"]] = bytes(file["data"])
    name = request["module"]
    if name in loader.RENAMED_MODULES:
        replacement = loader.RENAMED_MODULES[name]
        warnings.warn(
            f"Plugin {name} has been renamed to {replacement}", DeprecationWarning
        )
        name = replacement
    config = request["config"]
    extra = () if config is None else (config,)
    errors = []
    original = sys.path[:]
    try:
        paths = list(ledger_paths)
        if options["insert_pythonpath"] and options["filename"] and not paths:
            paths.append(os.path.dirname(options["filename"]))
        options["pythonpath"] = paths
        sys.path[:0] = paths
        module = importlib.import_module(name)
        for func in getattr(module, "__plugins__", ()):
            if isinstance(func, str):
                func = getattr(module, func)
            try:
                result, reported = func(entries, options, *extra)
                if not isinstance(result, list):
                    raise TypeError("Expected a list of directives")
                reported = list(reported)
                result.sort(key=data.entry_sortkey)
                entries = result
                errors.extend(reported)
            except Exception:
                import traceback

                entries.sort(key=data.entry_sortkey)
                errors.append(
                    loader.LoadError(
                        data.new_metadata("<load>", 0),
                        f'Error applying plugin "{name}": {traceback.format_exc()}',
                        None,
                    )
                )
    finally:
        sys.path[:] = original
    return entries, errors
