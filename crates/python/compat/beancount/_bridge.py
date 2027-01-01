"""Entry points supplied by the host in a connected worker."""

import codecs
import json
import os
import sys
from errno import ENOENT
from time import perf_counter
from typing import Any, NoReturn


class Disconnected(RuntimeError):
    pass


def _offline(name: str) -> NoReturn:
    raise Disconnected(f"bridge not connected: {name}")


def _dispatch(op, **request):
    try:
        from _superbean import dispatch
    except ModuleNotFoundError as exc:
        if exc.name != "_superbean":
            raise
        _offline(request.get("name", op))
    return json.loads(dispatch(json.dumps(dict(op=op, **request))))


def _wire_source(source, file, options):
    if isinstance(source, os.PathLike):
        return os.fspath(source), file
    if file and (source is None or source == "-"):
        if source == "-" and options.get("report_filename") is None:
            options["report_filename"] = "<stdin>"
        source = getattr(sys.stdin, "buffer", sys.stdin)
    if hasattr(source, "read"):
        if options.get("report_filename") is None:
            name = getattr(source, "name", "")
            options["report_filename"] = name if isinstance(name, str) else ""
        source = source.read()
        file = False
    if isinstance(source, (bytes, bytearray)):
        source = list(source)
    if not isinstance(source, (str, list)):
        raise TypeError("Expected a source string, path, or file object")
    return source, file


def _decode_errors(wire, entries=(), records=()):
    from ._codec import decode_error

    if not wire:
        return []

    def key(record):
        source = record["source"]
        return source["filename"], source["line"], next(iter(record["entry"]))

    by_source = {}
    for record, entry in zip(records, entries):
        by_source.setdefault(key(record), []).append((record, entry))

    def related(record):
        return next(
            (
                entry
                for previous, entry in by_source.get(key(record), ())
                if previous == record
            ),
            None,
        )

    return [decode_error(error, related) for error in wire]


def _decode_pair(wire, parsed=False, tolerance_default=None):
    from ._codec import decode_entry
    from .core.number import ZERO

    records, errors = wire
    if tolerance_default is None:
        tolerance_default = ZERO
    entries = [
        decode_entry(record, parsed=parsed, tolerance_default=tolerance_default)
        for record in records
    ]
    return entries, _decode_errors(errors, entries, records)


def _decode_triple(wire, parsed=False):
    from ._codec import decode_options

    entries, errors, options = wire
    options = decode_options(options)
    default = options["inferred_tolerance_default"].get("*")
    return (*_decode_pair((entries, errors), parsed, default), options)


def _lex(name, source, builder, **kwargs):
    from ._codec import decode_value

    offset = kwargs.pop("lineno", 1) - 1
    if (filename := kwargs.pop("filename", None)) is not None:
        kwargs["report_filename"] = filename
    wire_source, file = _wire_source(source, name.endswith(".lex_iter"), kwargs)
    tokens, errors = _dispatch(
        "run", name=name, args=[wire_source], file=file, kwargs=kwargs
    )
    if builder is not None:
        diagnostics = iter(_decode_errors(errors))
        current = next(diagnostics, None)
    else:
        current = None
    for kind, line, text, value in tokens:
        while current is not None and current.source["lineno"] <= line:
            builder.build_lexer_error(
                current.source["filename"],
                current.source["lineno"] + offset,
                current.message,
            )
            current = next(diagnostics, None)
        yield (
            kind,
            line + offset,
            bytes(text),
            decode_value(value) if value is not None else None,
        )


def run(name: str, *args, **kwargs) -> Any:
    """Apply a named native operation to Python arguments."""
    from ._codec import encode_entry, encode_error, encode_options

    kwargs.setdefault("cwd", os.getcwd())
    if name.startswith("beancount.parser.lexer."):
        return _lex(name, *args, **kwargs)
    if name == "beancount.ops.documents.find_documents":
        directory, filename, accounts, strict = args
        wire_args = [
            os.fspath(directory),
            os.fspath(filename),
            sorted(accounts) if accounts is not None else None,
            strict,
        ]
    elif name == "beancount.loader.run_transformations":
        from . import loader

        kwargs["auto"] = loader.PLUGINS_AUTO
        entries, errors, options, timings = args
        start = perf_counter()
        result = _decode_pair(
            _dispatch(
                "run",
                name=name,
                args=[
                    [encode_entry(e) for e in entries],
                    [encode_error(e) for e in errors],
                    encode_options(options),
                ],
                kwargs=kwargs,
            )
        )
        if timings:
            timings(f"transformations {(perf_counter() - start) * 1000:.1f} ms")
        return result
    else:
        entries, options, *tail = args
        wire_args = [
            [encode_entry(entry) for entry in entries],
            encode_options(options),
            *tail,
        ]
    wire = _dispatch("run", name=name, args=wire_args, kwargs=kwargs)
    if name.startswith("beancount.ops.validation."):
        return _decode_errors(wire)
    return _decode_pair(wire)


def load(source, *, file: bool, **options) -> tuple[list, list, dict]:
    """Load a path or ledger text through the worker's file provider."""
    from . import loader

    timings = options.pop("log_timings", None)
    log_errors = options.pop("log_errors", None)
    validations = options.pop("extra_validations", None)
    options.setdefault("cwd", os.getcwd())
    options["auto"] = loader.PLUGINS_AUTO
    encoding = options.get("encoding")
    if isinstance(source, bytes) and encoding is not None:
        source = source.decode(encoding)
    if isinstance(source, list):
        source = {"batch": [_wire_source(text, path, options) for text, path in source]}
    else:
        source, file = _wire_source(source, file, options)
    start = perf_counter()
    entries, errors, opts = _decode_triple(
        _dispatch("load", source=source, file=file, options=options)
    )
    from _superbean import standalone

    if standalone():
        opts["input_hash"] = loader.compute_input_hash(opts["include"])
    for validate in validations or ():
        errors.extend(validate(entries, opts))
    if timings:
        timings(f"load {(perf_counter() - start) * 1000:.1f} ms")
    loader._log_errors(errors, log_errors)
    return entries, errors, opts


def parse(source, *, file: bool, **options) -> tuple[list, list, dict]:
    """Parse one input without processing includes or booking."""
    builder = options.pop("builder", None)
    options.setdefault("cwd", os.getcwd())
    encoding = options.get("encoding")
    if encoding is not None and codecs.lookup(encoding).name != "utf-8":
        raise ValueError("Only UTF-8 encoded files are supported.")
    source, file = _wire_source(source, file, options)
    try:
        result = _dispatch("parse", source=source, file=file, options=options)
    except RuntimeError as exc:
        if file and str(exc).startswith("No such file or directory"):
            raise FileNotFoundError(ENOENT, os.strerror(ENOENT), source) from exc
        raise
    entries, errors, opts = _decode_triple(result, parsed=True)
    if builder is not None:
        builder.entries = entries
        builder.errors.extend(errors)
        builder.options = opts
    return entries, errors, opts


def book(
    entries, options_map, initial_balances=None, *, methods=None
) -> tuple[list, list]:
    """Book all directives, starting with optional account inventories."""
    from ._codec import encode_entry, encode_inventory, encode_options
    from .core.data import filter_txns
    from .core.position import CostSpec
    from .parser.parser import is_posting_incomplete

    booked, errors = _decode_pair(
        _dispatch(
            "book",
            entries=[encode_entry(entry, parsed=True) for entry in entries],
            options=encode_options(options_map),
            initial_balances={
                account: encode_inventory(inv)
                for account, inv in (initial_balances or {}).items()
            },
            methods={
                account: method.name for account, method in (methods or {}).items()
            },
        )
    )
    if initial_balances is not None:
        for entry in filter_txns(booked):
            for posting in entry.postings:
                if (
                    posting.units is not None
                    and not isinstance(posting.cost, CostSpec)
                    and not is_posting_incomplete(posting)
                ):
                    initial_balances[posting.account].add_position(posting)
    return booked, errors
