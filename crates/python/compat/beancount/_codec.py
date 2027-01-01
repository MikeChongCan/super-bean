"""Convert between Rust worker records and the compat package objects."""

from collections import namedtuple
from datetime import date
from decimal import Decimal

from .core import account, data, display_context
from .core.amount import Amount
from .core.number import MISSING, ZERO
from .core.position import Cost, CostSpec
from .parser.options import OPTIONS_DEFAULTS
from .utils.defdict import ImmutableDictWithDefault

_SPAN = {"start": 0, "end": 0}
_handles = {}
_handle_ids = {}
_next_handle = 0
_error_classes = {}


class _Meta(dict):
    """Keep source and wire types alongside mutable Python metadata."""

    __slots__ = ("source", "span", "original")

    def __init__(self, pairs, source, span):
        if source is not None:
            self["filename"] = source["filename"]
            self["lineno"] = source["line"]
        self.source = source
        self.span = span
        self.original = ()
        if pairs:
            for key, value in pairs:
                self[key] = decode_value(value)
            self.original = [
                (key, self[key], value) for key, value in pairs if type(self[key]) is str
            ]


class _NativeMeta(dict):
    """Materialize wire locations only when an entry needs a full reply."""

    __slots__ = ("location", "offsets", "absent")

    def __init__(self, location, offsets, absent, tolerances, default):
        self.location = location
        self.offsets = offsets
        self.absent = absent
        if location is not None:
            self["filename"], self["lineno"], _ = location
        if tolerances is not None:
            self["__tolerances__"] = ImmutableDictWithDefault(tolerances, default=default)

    @property
    def source(self):
        if self.location is not None:
            filename, line, generated = self.location
            return {"filename": filename, "line": line, "generated": generated}
        return None

    @property
    def span(self):
        if self.offsets is not None:
            return {"start": self.offsets[0], "end": self.offsets[1]}
        return None


class _Postings(list):
    __slots__ = ("original",)

    def __init__(self, pairs):
        self.original = pairs
        for posting, _ in pairs:
            self.append(posting)


def _date(value):
    return date(*value) if value is not None else None


def _ymd(value):
    return [value.year, value.month, value.day] if value is not None else None


def _number(value):
    return Decimal(value) if value is not None else None


def _text(value):
    return str(value).encode("utf-8", errors="backslashreplace").decode()


def _decode_field(value, convert):
    return MISSING if value == "Missing" else convert(value["Known"])


def _encode_field(value, convert):
    return "Missing" if value is MISSING else {"Known": convert(value)}


def _decode_amount(value, parsed=False):
    if value is None:
        return None
    if parsed:
        return Amount(
            _decode_field(value["number"], Decimal),
            _decode_field(value["currency"], str),
        )
    return Amount(Decimal(value["number"]), value["currency"])


def _encode_amount(value, parsed=False):
    if value is None:
        return None
    if parsed:
        return {
            "number": _encode_field(value.number, str),
            "currency": _encode_field(value.currency, str),
        }
    if not isinstance(value.number, Decimal) or not isinstance(value.currency, str):
        raise TypeError("Expected a booked amount")
    return {"number": str(value.number), "currency": value.currency}


def decode_value(value):
    if value == "Null":
        return None
    ((kind, value),) = value.items()
    if kind in ("String", "Account", "Currency", "Tag", "Bool"):
        return value
    if kind == "Number":
        return Decimal(value)
    if kind == "Amount":
        return _decode_amount(value)
    if kind == "Date":
        return _date(value)
    if kind in ("List", "Tuple"):
        values = map(decode_value, value)
        return list(values) if kind == "List" else tuple(values)
    if kind == "Dict":
        return {key: decode_value(item) for key, item in value}
    if kind == "Opaque":
        global _next_handle
        handle = value["handle"]
        _next_handle = max(_next_handle, handle)
        return _handles.get(handle, value["text"])
    raise ValueError(f"Unknown metadata type {kind}")


def encode_value(value, parents=()):
    if value is None:
        return "Null"
    if type(value) is str:
        return {"String": value}
    if type(value) is bool:
        return {"Bool": value}
    if type(value) is Decimal:
        return {"Number": str(value)}
    if type(value) is Amount:
        return {"Amount": _encode_amount(value)}
    if type(value) is date:
        return {"Date": _ymd(value)}
    if id(value) not in parents and len(parents) < 16:
        nested = (*parents, id(value))
        if type(value) in (list, tuple):
            return {
                type(value).__name__.capitalize(): [
                    encode_value(item, nested) for item in value
                ]
            }
        if type(value) in (dict, ImmutableDictWithDefault) and all(
            type(key) is str for key in value
        ):
            return {
                "Dict": [
                    [key, encode_value(item, nested)] for key, item in value.items()
                ]
            }
    handle = _handle_ids.get(id(value))
    if handle is None:
        global _next_handle
        _next_handle += 1
        handle = _next_handle
        _handles[handle] = value
        _handle_ids[id(value)] = handle
    return {"Opaque": {"handle": handle, "text": _text(value)}}


def _encode_meta(meta):
    original = {
        key: (decoded, wire) for key, decoded, wire in getattr(meta, "original", ())
    }
    pairs = []
    for key, value in meta.items():
        if key in ("filename", "lineno"):
            continue
        previous = original.get(key)
        if previous and value is previous[0] and type(value) is str:
            wire = previous[1]
        else:
            wire = encode_value(value)
        pairs.append([key, wire])
    return pairs


def _encode_source(meta):
    previous = getattr(meta, "source", None)
    filename = meta.get("filename", "<plugin>")
    line = meta.get("lineno", 0)
    if previous and previous["filename"] == filename and previous["line"] == line:
        return previous
    return {"filename": filename, "line": line, "generated": True}


def _decode_cost(value, parsed):
    if value is None:
        return None
    if not parsed:
        return Cost(
            Decimal(value["number"]),
            value["currency"],
            _date(value["date"]),
            value["label"],
        )
    total = value["number_total"]
    return CostSpec(
        _decode_field(value["number_per"], Decimal),
        _decode_field(total, Decimal) if total is not None else None,
        _decode_field(value["currency"], str),
        _date(value["date"]),
        value["label"],
        value["merge"],
    )


def _encode_cost(cost, parsed):
    if cost is None:
        return None
    common = {"date": _ymd(cost.date), "label": cost.label}
    if not parsed:
        return dict(common, number=str(cost.number), currency=cost.currency)
    if isinstance(cost, Cost):
        cost = CostSpec(cost.number, None, cost.currency, cost.date, cost.label, False)
    return dict(
        common,
        number_per=_encode_field(cost.number_per, str),
        number_total=(
            _encode_field(cost.number_total, str)
            if cost.number_total is not None
            else None
        ),
        currency=_encode_field(cost.currency, str),
        merge=bool(cost.merge),
    )


def _decode_posting(wire, parsed):
    units, price = wire["units"], wire["price"]
    if parsed:
        units = _decode_field(units, lambda amount: _decode_amount(amount, True))
        if price is not None:
            price = _decode_amount(next(iter(price.values())), True)
    else:
        units = _decode_amount(units)
        if partial_price := wire.get("unresolved_price"):
            price = _decode_amount(partial_price, True)
        else:
            price = _decode_amount(price)
    return data.Posting(
        wire["account"],
        units,
        _decode_cost(wire["cost"], parsed),
        price,
        wire["flag"],
        None
        if wire["meta"] is None and wire["source"] is None
        else _Meta(wire["meta"] or [], wire["source"], wire["span"]),
    )


def _decode_packed_posting(row):
    account, number, currency, cost, price, flag, pairs, source, span = row
    return data.Posting(
        account,
        Amount(Decimal(number), currency),
        _decode_cost(cost, False),
        _decode_amount(price),
        flag,
        None if pairs is None and source is None else _Meta(pairs or (), source, span),
    )


def _encode_posting(posting, parsed, original):
    if type(original) is list:
        pairs, source, span = original[-3:]
        original = {"price": original[4], "meta": pairs, "source": source, "span": span}
    units, price = posting.units, posting.price
    if parsed:
        units = _encode_field(
            MISSING if units is None else units,
            lambda amount: _encode_amount(amount, True),
        )
        if price is not None:
            original_price = original and original["price"]
            kind = "Total" if "Total" in (original_price or {}) else "Unit"
            price = {kind: _encode_amount(price, True)}
    else:
        units, price = _encode_amount(units), _encode_amount(price)
        if units is None:
            raise TypeError("A booked posting must have units")
    meta = posting.meta
    span = getattr(meta, "span", None) or (original and original["span"])
    pairs = _encode_meta(meta) if meta is not None else None
    if pairs == [] and (getattr(meta, "absent", False) or (original and original["meta"] is None)):
        pairs = None
    source = original and original["source"]
    if meta is not None and ("filename" in meta or "lineno" in meta):
        source = _encode_source(meta)
    return {
        "account": posting.account,
        "units": units,
        "cost": _encode_cost(posting.cost, parsed),
        "price": price,
        "flag": posting.flag,
        "meta": pairs,
        "source": source,
        "span": (span or _SPAN) if parsed else span,
    }


_DTYPE = {
    name: cls
    for name, cls in (
        ("str", str),
        ("bool", bool),
        ("date", date),
        ("Decimal", Decimal),
        ("Amount", Amount),
        ("NoneType", type(None)),
        (account.TYPE, account.TYPE),
    )
}


def _custom_values(values):
    from .parser import grammar

    return [
        grammar.ValueType(
            decode_value(item["value"]), _DTYPE.get(item["dtype"], item["dtype"])
        )
        for item in values
    ]


def decode_entry(wire, parsed=False, tolerance_default=ZERO):
    ((name, fields),) = wire["entry"].items()
    fields = fields.copy()
    for key in ("amount", "diff_amount"):
        if key in fields:
            fields[key] = _decode_amount(fields[key])
    for key in ("tags", "links"):
        if key in fields:
            fields[key] = frozenset(fields[key])
    if name == "Transaction":
        postings = fields["postings"]
        fields["postings"] = _Postings(
            [
                (
                    _decode_posting(
                        p, parsed or p["units"] == "Missing" or "Known" in p["units"]
                    ),
                    p,
                )
                for p in postings
            ]
        )
    elif name == "Open" and fields["booking"] is not None:
        fields["booking"] = data.Booking[fields["booking"]]
    elif name == "Balance":
        fields["tolerance"] = _number(fields["tolerance"])
    elif name == "Event":
        fields["type"] = fields.pop("event_type")
    elif name == "Custom":
        fields["type"] = fields.pop("custom_type")
        fields["values"] = _custom_values(fields["values"])
    meta = _Meta(wire["meta"], wire["source"], wire["span"])
    _set_tolerances(meta, tolerance_default)
    return getattr(data, name)(meta, _date(wire["date"]), **fields)


def encode_entry(entry, parsed=False, *, reuse_postings=False):
    fields = entry._asdict()
    meta, when = fields.pop("meta"), fields.pop("date")
    kind = type(entry)
    if kind not in data.ALL_DIRECTIVES:
        kind = next((base for base in data.ALL_DIRECTIVES if isinstance(entry, base)), kind)
    name = kind.__name__
    for key in ("amount", "diff_amount"):
        if key in fields:
            fields[key] = _encode_amount(fields[key])
    for key in ("tags", "links"):
        if key in fields:
            fields[key] = sorted(fields[key] or ())
    if name == "Transaction":
        postings = fields["postings"]
        originals = {} if reuse_postings else {
            id(posting): wire for posting, wire in getattr(postings, "original", ())
        }
        fields["postings"] = (
            []
            if reuse_postings
            else [
                _encode_posting(
                    posting, parsed, originals.get(id(posting))
                )
                for posting in postings
            ]
        )
    elif name == "Open" and fields["booking"] is not None:
        fields["booking"] = fields["booking"].name
    elif name == "Balance":
        tolerance = fields["tolerance"]
        fields["tolerance"] = str(tolerance) if tolerance is not None else None
    elif name == "Event":
        fields["event_type"] = fields.pop("type")
    elif name == "Custom":
        fields["custom_type"] = fields.pop("type")
        fields["values"] = [
            {
                "value": {"Account": value}
                if dtype == account.TYPE
                else encode_value(value),
                "dtype": account.TYPE
                if dtype == account.TYPE
                else getattr(dtype, "__name__", dtype),
            }
            for value, dtype in fields["values"]
        ]
    span = getattr(meta, "span", None)
    return {
        "source": _encode_source(meta),
        "span": (span or _SPAN) if parsed else span,
        "meta": _encode_meta(meta),
        "date": _ymd(when),
        "entry": {name: fields},
    }


def _precision_to_python(ctx, wire):
    ctx.has_sign = wire["has_sign"]
    ctx.integer_max = wire["integer_max"]
    ctx.fractional_dist.hist.update(
        (int(k), v) for k, v in wire["fractional_dist"].items()
    )


def _precision_to_wire(ctx):
    if isinstance(ctx, display_context._FixedPrecisionContext):
        dist = {ctx.fractional_digits: 1}
    else:
        dist = dict(ctx.fractional_dist.hist)
    return {
        "has_sign": ctx.has_sign,
        "integer_max": ctx.integer_max,
        "fractional_dist": dist,
    }


_MAP_DECIMALS = ("display_precision", "inferred_tolerance_default")
_DECIMALS = ("tolerance_multiplier", "inferred_tolerance_multiplier")


def decode_options(wire):
    options = wire.copy()
    for key in _MAP_DECIMALS:
        options[key] = {k: Decimal(v) for k, v in options[key].items()}
    for key in _DECIMALS:
        options[key] = Decimal(options[key])
    options["booking_method"] = data.Booking[options["booking_method"]]
    options["commodities"] = set(options["commodities"])
    options["plugin"] = list(map(tuple, options["plugin"]))
    ctx = display_context.DisplayContext()
    wire_ctx = options["dcontext"]
    ctx.set_commas(wire_ctx["commas"])
    _precision_to_python(ctx.ccontexts[display_context._DEFAULT], wire_ctx["default"])
    for currency, precision in wire_ctx["currencies"].items():
        _precision_to_python(ctx.ccontexts[currency], precision)
    ctx._wire_fixed = {}
    for currency, increment in options["display_precision"].items():
        ctx._wire_fixed[currency] = wire_ctx["currencies"].get(currency)
        ctx.set_fixed_precision(currency, -increment.as_tuple().exponent)
    options["dcontext"] = ctx
    return options


def encode_options(options):
    wire = {key: options.get(key, default) for key, default in OPTIONS_DEFAULTS.items()}
    for key in _MAP_DECIMALS:
        wire[key] = {k: str(v) for k, v in wire[key].items()}
    for key in _DECIMALS:
        wire[key] = str(wire[key])
    wire["booking_method"] = wire["booking_method"].name
    wire["commodities"] = sorted(wire["commodities"])
    ctx = wire["dcontext"]
    fixed = getattr(ctx, "_wire_fixed", {})
    currencies = {}
    for currency, precision in ctx.ccontexts.items():
        if currency == display_context._DEFAULT:
            continue
        original = fixed.get(currency)
        if currency in fixed and isinstance(
            precision, display_context._FixedPrecisionContext
        ):
            if original is not None:
                currencies[currency] = original
        else:
            currencies[currency] = _precision_to_wire(precision)
    wire["dcontext"] = {
        "commas": ctx.commas,
        "default": _precision_to_wire(ctx.ccontexts[display_context._DEFAULT]),
        "currencies": currencies,
    }
    return wire


def decode_error(wire, related_entry=None):
    from . import loader, plugins
    from .core import compare, interpolate
    from .parser import booking_full, booking_method, grammar, lexer
    from .ops import documents, pad, validation

    known = {
        "document": documents.DocumentError,
        "pad": pad.PadError,
        "validation": validation.ValidationError,
        "lexer": lexer.LexerError,
        "syntax": grammar.ParserSyntaxError,
        "parser": grammar.ParserError,
        "duplicate-metadata": grammar.ParserError,
        "invalid-account": grammar.ParserError,
        "invalid-option": grammar.ParserError,
        "decimal": grammar.ParserError,
        "cost": grammar.ParserError,
        "deprecated-option": grammar.DeprecatedError,
        "categorization": booking_full.CategorizationError,
        "booking": booking_method.AmbiguousMatchError,
        "reduction": booking_full.ReductionError,
        "interpolation": booking_full.InterpolationError,
        "balance": interpolate.BalanceError,
    }
    cls = known.get(wire["code"], loader.LoadError)
    name = wire["plugin_class"]
    if name:
        cls = _error_classes.get(name) or {
            "CompareError": compare.CompareError,
        }.get(name)
        if cls is None:
            for module in list(plugins.__dict__.values()):
                candidate = getattr(module, name, None)
                if isinstance(candidate, type) and getattr(
                    candidate, "_fields", ()
                ) == ("source", "message", "entry"):
                    cls = candidate
                    break
        if cls is None:
            cls = _error_classes.setdefault(
                name, namedtuple(name, "source message entry")
            )
    related = wire["entry"]
    entry = None
    if related:
        ((stage, record),) = related.items()
        entry = related_entry(record) if related_entry is not None else None
        if entry is None:
            entry = decode_entry(record, parsed=stage == "Parsed")
    source = wire["source"]
    meta = data.new_metadata(source["filename"], source["line"])
    if entry is not None and all(entry.meta.get(k) == v for k, v in meta.items()):
        meta = entry.meta
    return cls(meta, wire["message"], entry)


def encode_error(error, parsed=False):
    name = type(error).__name__
    _error_classes[name] = type(error)
    entry = error.entry
    return {
        "code": "plugin-check",
        "plugin_class": name,
        "severity": "Error",
        "source": _encode_source(error.source or {}),
        "message": _text(error.message),
        "entry": None
        if entry is None
        else {("Parsed" if parsed else "Booked"): encode_entry(entry, parsed)},
    }


def _set_tolerances(meta, tolerance_default):
    if isinstance(tolerances := meta.get("__tolerances__"), dict):
        meta["__tolerances__"] = ImmutableDictWithDefault(
            tolerances, default=tolerance_default
        )


def decode_state(state):
    options = decode_options(state["options"])
    default = options["inferred_tolerance_default"].get("*", ZERO)
    entries = []
    origins = {}
    for index, wire in enumerate(state["entries"]):
        if type(wire) is not list:
            entries.append(decode_entry(wire, tolerance_default=default))
            continue
        source, span, pairs, when, flag, payee, text, tags, links, rows = wire
        meta = _Meta(pairs, source, span)
        postings = _Postings([(_decode_packed_posting(row), row) for row in rows])
        _set_tolerances(meta, default)
        entry = data.Transaction(
            meta, date(*when), flag, payee, text,
            frozenset(tags) if tags else data.EMPTY_SET,
            frozenset(links) if links else data.EMPTY_SET,
            postings,
        )
        entries.append(entry)
        origins[id(postings)] = (index, entry, rows, wire)
    return entries, options, origins


def _same_postings(postings, wires):
    if not postings or len(postings) != len(wires):
        return False
    if len(postings.original) != len(wires):
        return False
    for posting, (original, wire) in zip(postings, postings.original):
        if original is not posting:
            return False
        # Only metadata is mutable inside an original booked posting.
        meta = posting.meta
        if meta is not None:
            pairs, source, span = wire[-3:]
            filename, line = meta.get("filename"), meta.get("lineno")
            if (
                pairs
                or source is None
                or meta.source is not source
                or meta.span is not span
                or len(meta) != 2
                or type(filename) is not str
                or type(line) is not int
                or filename != source["filename"]
                or line != source["line"]
            ):
                return False
    return True


def _same_transaction(entry, before, wire):
    source, span, pairs = wire[:3]
    meta = entry.meta
    if (
        meta is not before.meta
        or entry.date is not before.date
        or entry.tags is not before.tags
        or entry.links is not before.links
        or meta.span is not span
        or meta.source is not source
        or meta.get("filename") is not source["filename"]
        or meta.get("lineno") is not source["line"]
    ):
        return False
    if not pairs:
        return len(meta) == 2
    if len(meta) != 3 or len(pairs) != 1:
        return False
    key, original = pairs[0]
    if (
        key != "__tolerances__"
        or type(original) is not dict
        or "Dict" not in original
    ):
        return False
    current = meta.get(key)
    if type(current) is not ImmutableDictWithDefault or len(current) != len(original["Dict"]):
        return False
    for (currency, amount), (name, value) in zip(current.items(), original["Dict"]):
        if currency != name or type(amount) is not Decimal or value != {"Number": str(amount)}:
            return False
    return True


def encode_reply(entries, options, errors, origins):
    encoded = []
    for entry in entries:
        origin = (
            origins.pop(id(entry.postings), None)
            if type(entry) is data.Transaction
            else None
        )
        if (
            origin is not None
            and origin[1].postings is entry.postings
            and _same_postings(entry.postings, origin[2])
        ):
            if _same_transaction(entry, origin[1], origin[3]):
                fields = [origin[0], entry.flag, entry.payee, entry.narration]
                encoded.append({"TransactionFields": fields})
            else:
                encoded.append(
                    {"ReusePostings": [origin[0], encode_entry(entry, reuse_postings=True)]}
                )
        else:
            encoded.append({"Full": encode_entry(entry)})
    return {
        "entries": encoded,
        "options": encode_options(options),
        "diagnostics": [encode_error(error) for error in errors],
    }


def encode_inventory(inventory):
    return [
        {
            "units": _encode_amount(position.units),
            "cost": _encode_cost(position.cost, False),
        }
        for position in inventory
    ]
