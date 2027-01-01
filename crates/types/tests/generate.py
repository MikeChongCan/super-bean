"""Run with Python 3 to regenerate decimal.tsv beside this script."""
import decimal as d
import random
from pathlib import Path

d.setcontext(d.DefaultContext.copy())
rng = random.Random(20261225)
edge = """0 -0 0.000 -0E+9 1 -1 3 2 5 -2.50 1.00 1E-6 1E-7
1e999999 1e1000000 -0e1000001 0e-1000030 1e-999999 1e-1000026
5e-1000027 15e-1000027 1e-1000100 9.999999999999999999999999999e999999
12345678901234567890123456785 12345678901234567890123456795
99999999999999999999999999995 .00300 10000000000000000000000000000""".split()


def number():
    if rng.randrange(4) == 0:
        return rng.choice(edge)
    size = rng.choice([1, 2, 6, 12, 27, 28, 29, 30, 44, 105])
    digits = "".join(rng.choices("0123456789", k=size))
    exponent = rng.choice([rng.randint(-90, 90), -size, 0, rng.randint(-1000100, 1000100)])
    return rng.choice(["-", ""]) + digits + "e" + str(exponent)


def case(x, y):
    a, b = d.Decimal(x), d.Decimal(y)
    yield from [x, y, str(a), str(b), str((a > b) - (a < b))]
    for op in (lambda: a+b, lambda: a-b, lambda: a*b, lambda: a/b,
               lambda: -a, lambda: abs(a), lambda: a.quantize(b), a.normalize):
        try:
            yield str(op())
        except d.DecimalException as exc:
            yield type(exc).__name__
    sign, digits, exponent = a.as_tuple()
    yield f"{sign}:{''.join(map(str, digits))}:{exponent}"


with Path(__file__).with_name("decimal.tsv").open("w", encoding="ascii", newline="") as out:
    for x in edge:
        for y in edge:
            print(*case(x, y), sep="\t", file=out)
    for _ in range(20000):
        print(*case(number(), number()), sep="\t", file=out)
