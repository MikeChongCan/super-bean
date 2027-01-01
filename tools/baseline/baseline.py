import argparse
import enum
import json
import os
import random
import sys
from collections import defaultdict
from pathlib import Path

import beanquery
from beancount import loader
from beancount.core import data
from beancount.core.inventory import Inventory
from beancount.core.number import MISSING
from beancount.parser import booking, options, parser

PUBLIC = {o.name for g in options.PUBLIC_OPTION_GROUPS for o in g.options}


def dump(x):
    return json.dumps(x, ensure_ascii=False, sort_keys=True)


def export(file, mode="load", queries=(), *, source=None):
    random.seed(1)
    file = Path(file).resolve()
    root = file.parent

    def path(s):
        return os.path.relpath(s, root) if s and os.path.isabs(s) else s

    def encode(v):
        if v is MISSING:
            return {"missing": True}
        if v is None or isinstance(v, (str, bool)):
            return v
        if isinstance(v, enum.Enum):
            return v.name
        if isinstance(v, type):
            return v.__name__
        if isinstance(v, Inventory):
            return sorted(map(encode, v.get_positions()), key=dump)
        if hasattr(v, "_fields"):
            fields = {}
            for k, val in v._asdict().items():
                if k == "meta" and val is not None:
                    fields[k] = [
                        [a, path(b) if a == "filename" else encode(b)]
                        for a, b in val.items()
                    ]
                elif k == "filename":
                    fields[k] = path(val)
                else:
                    fields["custom_type" if k == "type" else k] = encode(val)
            return {"type": type(v).__name__, **fields}
        if isinstance(v, dict):
            return {
                str(k): path(b) if k == "filename" else encode(b) for k, b in v.items()
            }
        if isinstance(v, (set, frozenset)):
            return sorted(map(encode, v), key=dump)
        if isinstance(v, (list, tuple)):
            return list(map(encode, v))
        return str(v)

    if mode == "load":
        entries, errors, opts = (
            loader.load_file(str(file)) if source is None else loader.load_string(source)
        )
    else:
        entries, errors, opts = parser.parse_file(str(file))
        if mode == "book":
            entries, more = booking.book(data.sorted(entries), opts)
            errors.extend(more)
    result = dict(
        mode=mode,
        directives=encode(entries),
        options=encode({k: opts[k] for k in PUBLIC if k in opts}),
        errors=[],
        inventory={},
        balances={},
        queries=[],
    )
    for e in errors:
        src = e.source or {}
        result["errors"].append(
            dict(
                file=path(src.get("filename")),
                line=encode(src.get("lineno")),
                **{"class": type(e).__name__},
                message=e.message.split("Traceback")[0]
                .strip()
                .replace(str(root) + "/", "")
                .replace(str(root.parent) + "/", "../"),
            )
        )
    # Separate validators may visit the same set of accounts in any order.
    groups = defaultdict(list)
    for error in result["errors"]:
        groups[error["class"], error["file"], error["line"]].append(error)
    result["errors"] = [e for group in groups.values() for e in sorted(group, key=dump)]
    if mode != "parse":
        accounts = defaultdict(Inventory)
        for entry in entries:
            if isinstance(entry, data.Transaction):
                for p in entry.postings:
                    if p.units is not None:
                        accounts[p.account].add_position(p)
        for name, inv in accounts.items():
            result["inventory"][name] = encode(inv)
            result["balances"][name] = encode(inv.reduce(lambda p: p.units))
    if queries:
        if mode != "load":
            raise ValueError("BQL requires load")
        c = beanquery.connect(
            "beancount:", entries=entries, errors=errors, options=opts
        )
        for sql in queries:
            q = dict(sql=sql)
            result["queries"].append(q)
            try:
                q["ordered"] = bool(getattr(c.parse(sql), "order_by", None))
                cur = c.execute(sql)
                q["columns"] = [
                    [col.name, col.datatype.__name__] for col in cur.description
                ]
                rows = cur.fetchall()
                q["rows"] = [
                    [
                        path(value)
                        if col.name in ("filename", "location")
                        and isinstance(value, str)
                        else encode(value)
                        for col, value in zip(cur.description, row, strict=True)
                    ]
                    for row in rows
                ]
                if not q["ordered"]:
                    q["rows"].sort(key=dump)
            except Exception as e:
                q["error"] = type(e).__name__
    return result


if __name__ == "__main__" and sys.argv[1:] == ["--stream"]:
    for line in sys.stdin:
        print(dump(export(**json.loads(line))), flush=True)
elif __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("file")
    cli.add_argument("--mode", choices=["parse", "book", "load"], default="load")
    cli.add_argument("-q", "--query", action="append", dest="queries")
    print(dump(export(**vars(cli.parse_args()))))
