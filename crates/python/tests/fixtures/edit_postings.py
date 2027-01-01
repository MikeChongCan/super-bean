from decimal import Decimal

from beancount.core.amount import Amount
from beancount.core.data import Transaction
from beancount.parser import booking

__plugins__ = ("apply",)


def apply(entries, options, action):
    if action == "seed":
        booked, errors = booking.book(entries, options)
        assert len(booked) == len(entries) and not errors, errors
        for entry in entries:
            if isinstance(entry, Transaction) and entry.narration == "keep":
                posting = entry.postings[0]
                entry.postings[0] = posting._replace(units=Amount(Decimal("-0.00"), "USD"))
        return entries, []
    result = []
    for entry in entries:
        if isinstance(entry, Transaction):
            postings = entry.postings
            if entry.narration == "keep":
                result.append(entry._replace(narration="copy"))
                entry = entry._replace(narration="kept")
                assert postings is entry.postings
            elif entry.narration == "edit":
                posting = postings[0]
                posting.meta["scale"] = Decimal("1.000")
                posting.meta["nested"] = [Decimal("-0.00")]
                posting.meta["filename"] = "<edited>"
                posting.meta["lineno"] = 7
                entry.meta["changed"] = True
            elif entry.narration == "fields":
                entry = entry._replace(flag="!", payee="Shop", narration="marked")
            elif entry.narration == "tolerance":
                entry.meta["__tolerances__"].update(USD=Decimal("0.00500"))
                entry = entry._replace(tags=frozenset({"changed"}))
            elif entry.narration == "order":
                postings.reverse()
                postings.extend(postings)
        result.append(entry)
    return result, []
