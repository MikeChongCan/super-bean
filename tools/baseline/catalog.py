"""Print BQL public table columns and function signatures."""

import beanquery
from beanquery.query_compile import FUNCTIONS

from snapshots import ROOT


def name(t):
    return getattr(t, "__name__", type(t).__name__)


def catalog():
    c = beanquery.connect("beancount:" + str(ROOT / "ledgers/bql/BQL-1-good.bean"))
    for table, obj in c.tables.items():
        if table:
            yield (
                table
                + "  "
                + ", ".join(k + ":" + name(v.dtype) for k, v in obj.columns.items())
            )
    yield ""
    examples = dict(
        str="account",
        int="1",
        Decimal="number",
        date="date",
        any="account",
        object="meta('x')",
        bool="TRUE",
        Position="position",
        Amount="weight",
        Inventory="balance",
        set="tags",
        dict="meta",
        relativedelta="interval('1 month')",
    )
    for n, overloads in sorted(FUNCTIONS.items()):
        for f in overloads:
            types = [name(t) for t in f.__intypes__]
            sql = n + "(" + ",".join(examples.get(t, t) for t in types) + ")"
            if types == ["list"]:
                out = "int"
            else:
                out = name(
                    c.compile(c.parse("select " + sql)).c_targets[0].c_expr.dtype
                )
            if types == ["any"] and n in ("min", "max", "first", "last"):
                out = "any"
            yield n + "(" + ", ".join(types) + ") → " + out


if __name__ == "__main__":
    print(*catalog(), sep="\n")
