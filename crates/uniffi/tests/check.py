from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event
import superbean_uniffi as b

sample = Path(__file__).with_name("sample.bean").read_text()
number = "12345678901234567890123456.00"


class Files(b.FileSource):
    def __init__(self, text, gate=None):
        self.text = text
        self.gate = gate

    def read(self, path):
        if self.gate:
            entered, release = self.gate
            entered.set()
            assert release.wait(10)
        if self.text is None:
            raise RuntimeError("foreign failure")
        return b.FileData(bytes=(sample if path == "/part" else self.text).encode(), modified_ns=0)

    def list(self, path):
        return [b.Child(name="part", directory=False)]

    def exists(self, path):
        return path == "/part"


def load(text):
    return b.Loader().load("/root", ["/"], Files(text), None)


s = load('include "pa*"\nplugin "missing_plugin"\n')
assert [e.code for e in s.errors(0, 10)] == ["plugin-unavailable"], s.errors(0, 10)
d, = s.directives(2, 1)
tx = d.kind.transaction
assert tx.narration == "東京 ☕" and tx.postings[0].amount.number == number
assert s.query("select position limit 1", d.date, False).rows[0][0].value.units.number == number
draft = b.Draft(date=d.date, metadata=[], kind=b.Kind.COMMODITY("CAD"))
for op in (b.Operation.INSERT(draft), b.Operation.REPLACE(draft), b.Operation.DELETE()):
    e = s.edit(d.index, op)
    assert e.filename == "/part" and len(e.hash) == 32
    out = b.apply_edit(e, sample)
    assert ("commodity CAD" in out) == (not op.is_delete())
    assert ("東京" in out) == op.is_insert()
    try:
        b.apply_edit(e, sample + " ")
        raise AssertionError("stale edit")
    except b.LedgerError.Changed:
        pass
assert "foreign failure" in load(None).errors(0, 1)[0].message
loader = b.Loader()
entered, release = Event(), Event()
with ThreadPoolExecutor(1) as worker:
    future = worker.submit(loader.load, "/root", ["/"], Files(sample, (entered, release)), None)
    assert entered.wait(10)
    loader.cancel()
    release.set()
    try:
        future.result(timeout=10)
        raise AssertionError("not cancelled")
    except b.LedgerError.Cancelled:
        pass
large = load('2025-01-01 event "a" "b"\n' * 100_000)
assert large.count() == 100_000
for i in range(0, 100_000, 1024):
    page = large.directives(i, 1024)
    assert len(page) == min(1024, 100_000 - i)
    assert all(d.index == i + j and d.line == i + j + 1 for j, d in enumerate(page))
assert not large.directives(100_000, 1)


class Runner(b.PluginRunner):
    def __init__(self):
        self.calls = []

    def prestart(self):
        self.calls.append("prestart")

    def begin_load(self, paths):
        self.calls.append("begin")

    def send(self, frame):
        assert isinstance(frame, bytes) and frame
        self.calls.append("send")

    def poll(self, timeout_ms):
        assert timeout_ms > 0
        self.calls.append("poll")
        raise RuntimeError("transport failure")

    def end_load(self):
        self.calls.append("end")


runner = Runner()
transport = b.Loader().load("/root", ["/"], Files('plugin "foreign"\n' + sample), runner)
assert runner.calls == ["prestart", "begin", "send", "poll", "end"]
assert "transport failure" in transport.errors(0, 1)[0].message
assert transport.count() == 3
runner = Runner()
loader = b.Loader()
loader.prestart_python()
loader.load("/root", ["/"], Files(sample), runner)
assert runner.calls == ["prestart", "end"]
assert s.options().include == ["/part", "/root"], s.options().include
assert any(row.account == "Assets:A" and row.lots[0].units.number == number
           for row in s.accounts(None, False, 0, 10))


class FailedPaths(Runner):
    def begin_load(self, paths):
        super().begin_load(paths)
        raise b.LedgerError.Io("cannot configure search paths")


runner = FailedPaths()
try:
    b.Loader().load("/root", ["/"], Files('plugin "foreign"\n' + sample), runner)
    raise AssertionError("missing runner failure")
except b.LedgerError.Io:
    pass
assert runner.calls == ["prestart", "begin", "end"]
print("Python passed")
