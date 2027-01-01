"""Worker-facing ledger loading and plugin composition."""

import functools
import os
import time
from collections import namedtuple

from .core import data  # noqa: F401 - public export

LoadError = namedtuple("LoadError", "source message entry", defaults=[None])
PLUGINS_PRE = [("beancount.ops.documents", None)]
PLUGINS_POST = [("beancount.ops.pad", None), ("beancount.ops.balance", None)]
DEFAULT_PLUGINS_AUTO = [("beancount.plugins.auto", None)]
PLUGINS_AUTO = []
RENAMED_MODULES = {}
PICKLE_CACHE_FILENAME = ".{filename}.picklecache"
PICKLE_CACHE_THRESHOLD = 1.0


def load_file(
    filename, log_timings=None, log_errors=None, extra_validations=None, encoding=None
):
    result = _load_file(
        os.path.abspath(os.path.expanduser(filename)),
        log_timings,
        extra_validations,
        encoding,
    )
    _log_errors(result[1], log_errors)
    return result


def _log_errors(errors, log_errors):
    if log_errors and errors:
        from .parser.printer import print_errors

        if callable(log_errors):
            import io

            output = io.StringIO()
            print_errors(errors, file=output)
            log_errors(output.getvalue())
        else:
            print_errors(errors, file=log_errors)


def load_string(
    string,
    log_timings=None,
    log_errors=None,
    extra_validations=None,
    dedent=False,
    encoding=None,
):
    import textwrap

    source = textwrap.dedent(string) if dedent else string
    result = _load([(source, False)], log_timings, extra_validations, encoding)
    _log_errors(result[1], log_errors)
    return result


def load_encrypted_file(
    filename,
    log_timings=None,
    log_errors=None,
    extra_validations=None,
    dedent=False,
    encoding=None,
):
    from . import _bridge

    return _bridge.load(
        filename,
        file=True,
        encrypted=True,
        log_timings=log_timings,
        log_errors=log_errors,
        extra_validations=extra_validations,
        dedent=dedent,
        encoding=encoding,
    )


def load_doc(expect_errors=False):
    def decorate(fn):
        @functools.wraps(fn)
        def test(self):
            result = load_string(fn.__doc__, dedent=True)
            if expect_errors is not None:
                self.assertEqual(bool(result[1]), expect_errors, result[1])
            return fn(self, *result)

        return test

    return decorate


def combine_plugins(*plugin_modules):
    return [
        getattr(m, f) if isinstance(f, str) else f
        for m in plugin_modules
        for f in m.__plugins__
    ]


def run_transformations(entries, parse_errors, options_map, log_timings):
    from . import _bridge

    return _bridge.run(
        "beancount.loader.run_transformations",
        entries,
        parse_errors,
        options_map,
        log_timings,
    )


def get_cache_filename(pattern, filename):
    return os.path.abspath(
        os.path.join(
            os.path.dirname(filename),
            pattern.format(filename=os.path.basename(filename)),
        )
    )


def compute_input_hash(filenames):
    import hashlib
    import struct

    digest = hashlib.md5(usedforsecurity=False)
    for path in sorted(filenames):
        digest.update(os.fsencode(path))
        try:
            stat = os.stat(path)
        except OSError:
            continue
        digest.update(struct.pack("<dd", stat.st_mtime_ns, stat.st_size))
    return digest.hexdigest()


def needs_refresh(options_map):
    return not options_map or options_map.get("input_hash") != compute_input_hash(
        options_map.get("include", [])
    )


def aggregate_options_map(options_map, other_options_map):
    options_map = options_map.copy()
    paths = []
    currencies = []
    for opts in [options_map, *other_options_map]:
        if opts["insert_pythonpath"] and opts["filename"]:
            paths.append(os.path.dirname(opts["filename"]))
        currencies.extend(opts["operating_currency"])
    options_map["operating_currency"] = list(dict.fromkeys(currencies))
    options_map["pythonpath"] = sorted(set(paths))
    return options_map


def _load(sources, log_timings=None, extra_validations=None, encoding=None):
    source, file = sources[0] if len(sources) == 1 else (sources, False)
    from . import _bridge

    return _bridge.load(
        source,
        file=file,
        log_timings=log_timings,
        extra_validations=extra_validations,
        encoding=encoding,
    )


def _uncached_load_file(filename, *args, **kw):
    return _load([(filename, True)], *args, **kw)


def delete_cache_function(cache_getter, function):
    @functools.wraps(function)
    def wrapper(filename, *args, **kw):
        try:
            os.remove(cache_getter(filename))
        except FileNotFoundError:
            pass
        return function(filename, *args, **kw)

    return wrapper


def pickle_cache_function(cache_getter, time_threshold, function):
    import logging
    import pickle

    @functools.wraps(function)
    def wrapper(filename, *args, **kw):
        path = cache_getter(filename)
        if os.path.isfile(path):
            try:
                with open(path, "rb") as f:
                    result = pickle.load(f)
                if not needs_refresh(result[2]):
                    return result
            except (
                OSError,
                EOFError,
                pickle.PickleError,
                ValueError,
                AttributeError,
                ImportError,
            ) as exc:
                logging.error("Cache file is corrupted: %s; recomputing.", exc)  # noqa: LOG015
            try:
                os.remove(path)
            except OSError as exc:
                logging.warning("Could not remove picklecache file %s: %s", path, exc)  # noqa: LOG015
        start = time.monotonic()
        result = function(filename, *args, **kw)
        if time.monotonic() - start >= time_threshold:
            try:
                with open(path, "wb") as f:
                    pickle.dump(result, f)
            except (OSError, pickle.PickleError, TypeError) as exc:
                logging.warning("Could not write to picklecache file %s: %s", path, exc)  # noqa: LOG015
        return result

    return wrapper


def initialize(use_cache, cache_filename=None):
    global _load_file
    pattern = (
        cache_filename
        or os.getenv("BEANCOUNT_LOAD_CACHE_FILENAME")
        or PICKLE_CACHE_FILENAME
    )
    getter = functools.partial(get_cache_filename, pattern)
    _load_file = (
        pickle_cache_function(getter, PICKLE_CACHE_THRESHOLD, _uncached_load_file)
        if use_cache
        else delete_cache_function(getter, _uncached_load_file)
    )


_load_file = _uncached_load_file
