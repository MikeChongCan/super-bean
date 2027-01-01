import sys
import time
from datetime import date
from decimal import Decimal
from struct import Struct

if sys.version_info[:3] != (3, 15, 3):
    raise RuntimeError(sys.version)

row = Struct("<II8sB")


def plugin(entries):
    for day, amount, meta, label in entries:
        if label is not None or amount.as_tuple().exponent != -2:
            raise ValueError("type mismatch")
        meta["line"] += 1
    return entries


def spin():
    while True:
        pass


def blocking():
    time.sleep(0.6)
    return False


def deadline(fn):
    start = time.monotonic()

    def trace(frame, event, arg):
        if time.monotonic() - start >= 0.1:
            raise TimeoutError
        return trace

    sys.settrace(trace)
    try:
        fn()
    except TimeoutError:
        return round((time.monotonic() - start) * 1000)
    finally:
        sys.settrace(None)
    raise RuntimeError("deadline missed")


def run(data):
    if data.startswith(b"spin"):
        import os
        os.write(int(data[4:]), b"\x07\0\0\0entered")
        spin()
    if data in (b"pure", b"native"):
        return str(deadline(spin if data == b"pure" else blocking)).encode()
    if data[:1] != b"\x01" or len(data) != 1 + 10000 * row.size:
        raise ValueError("bad version or size")
    entries = [(date.fromordinal(day), Decimal(value.decode()), {"line": line},
                None if tag == 0 else tag)
               for line, day, value, tag in row.iter_unpack(data[1:])]
    result = bytearray(b"\x01")
    for day, amount, meta, label in plugin(entries):
        result.extend(row.pack(meta["line"], day.toordinal(),
                               str(amount).rjust(8).encode(), int(label is not None)))
    return bytes(result)
