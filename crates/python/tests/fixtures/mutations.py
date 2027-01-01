"""Run with tools/baseline/.venv/bin/python to refresh mutations.sha256."""
from datetime import date
from decimal import Decimal
from hashlib import sha256
import json
from random import Random

from beancount.core import data
from beancount.core.amount import Amount

__plugins__ = ("run",)


class SubTransaction(data.Transaction):
    __slots__ = ()


class SubPosting(data.Posting):
    __slots__ = ()


def generate(seed):
    rng = Random(seed)
    result = []
    for i in range(200):
        line = i + 1
        meta = data.new_metadata("test", line)
        if i % 3 == 0:
            meta["nested"] = {"x": [Decimal("1.0")]}
        elif i % 3 == 1:
            meta["__tolerances__"] = {"USD": Decimal("0.05")}
        day = date(2020, 1, rng.randrange(1, 29))
        amount = rng.choice(["1.0", "1.00", "0", "-0", "25.22"])
        postings = [
            data.Posting(account, Amount(number, "USD"), None, None, None,
                         data.new_metadata("test", line))
            for account, number in zip(("Assets:A", "Equity:B"),
                                       (Decimal(amount), -Decimal(amount)))
        ]
        result.append(data.Transaction(meta, day, "*", None, str(rng.randrange(999)),
                                       frozenset({"a"}), frozenset(), postings))
    return sorted(result, key=data.entry_sortkey)


def change(entries, seed):
    rng = Random(seed + 100)
    result = []
    for entry in entries:
        for _ in range(rng.randrange(1, 7)):
            p = entry.postings[0]
            action = rng.randrange(14)
            if action == 0:
                entry.meta.setdefault("nested", {"x": []})["x"].append(Decimal("-0"))
            elif action == 1:
                entry.postings.reverse()
                entry.postings[0].meta["test"] = "edited"
            elif action == 2:
                entry = entry._replace(tags=set(entry.tags), links=set(entry.links))
                entry.tags.add("new")
                entry.links.update(("a", "b"))
            elif action == 3:
                entry.postings[0] = p._replace(units=Amount(Decimal("1.00"), "USD"))
            elif action == 4:
                entry.postings[0] = SubPosting(*p)._replace(units=Amount(Decimal("-0"), "USD"))
            elif action == 5:
                entry = SubTransaction(*entry)._replace(narration="sub")
            elif action == 6:
                entry = entry._replace(meta=dict(entry.meta, replaced=True))
            elif action == 7:
                result.append(entry._replace(narration="shared"))
                p.meta["shared"] = True
            elif action == 8:
                entry.postings.insert(1, p)
            elif action == 9:
                entry.postings.pop()
                if not entry.postings:
                    entry.postings.append(p)
            elif action == 10:
                entry = entry._replace(flag="!", payee="店")
            elif action == 11:
                result.append(entry._replace(postings=list(reversed(entry.postings))))
            elif action == 12:
                entry.meta.setdefault("__tolerances__", {}).update(USD=Decimal("0.0500"))
            else:
                break
        else:
            result.append(entry)
    return sorted(result, key=data.entry_sortkey)


def digest(entries):
    def normalize(value):
        if isinstance(value, (set, frozenset)):
            return sorted(value)
        if isinstance(value, (Decimal, date)):
            return str(value)
        raise TypeError(type(value))
    return sha256(json.dumps(entries, default=normalize, sort_keys=True).encode()).hexdigest()


def run(entries, options, config):
    mode, seed = config.split()
    if mode == "generate":
        return generate(int(seed)), []
    if mode == "change":
        return change(entries, int(seed)), []
    return [data.Event(data.new_metadata("test", 1), date(2020, 1, 1),
                       "digest", digest(entries))], []


if __name__ == "__main__":
    for seed in range(100):
        print(digest(change(generate(seed), seed)))
