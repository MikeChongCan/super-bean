from beancount.core.data import Event, Transaction, new_metadata

__plugins__ = ("check",)


def check(entries, options):
    txns = {entry.narration: entry for entry in entries if isinstance(entry, Transaction)}
    assert set(txns) == {"copy", "kept", "edit", "order", "marked", "tolerance"}
    assert (txns["marked"].flag, txns["marked"].payee) == ("!", "Shop")
    assert txns["tolerance"].tags == {"changed"}
    assert str(txns["tolerance"].meta["__tolerances__"]["USD"]) == "0.00500"
    for name in ("copy", "kept"):
        first, second = txns[name].postings
        assert str(first.units.number) == "-0.00"
        assert str(first.price.number) == "5.000"
        assert str(second.units.number) == "0.000"
        assert txns[name].meta["note"] == "unchanged"
        assert first.meta["lineno"] == 8
    edited = txns["edit"]
    assert edited.meta["changed"] is True
    data = edited.postings[0].meta
    assert str(data["scale"]) == "1.000"
    assert str(data["nested"][0]) == "-0.00"
    assert (data["filename"], data["lineno"]) == ("<edited>", 7)
    assert [p.account for p in txns["order"].postings] == ["Equity:B", "Assets:A"] * 2
    return [*entries, Event(new_metadata("<checked>", 0), edited.date, "checked", "true")], []
