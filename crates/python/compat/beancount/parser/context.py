from collections import Counter

from ..core import compare, data, interpolate
from . import parser


def render_file_context(entries, options_map, filename, lineno):
    entry = data.find_closest(entries, filename, lineno)
    if entry is None:
        raise ValueError("No entry at this location")
    try:
        parsed, _, _ = parser.parse_file(filename)
    except FileNotFoundError:
        parsed = []
    return render_entry_context(
        entries, options_map, entry, data.find_closest(parsed, filename, lineno)
    )


def render_entry_context(entries, options_map, entry, parsed_entry=None):
    from ..core import convert, getters
    from ..core.inventory import Inventory
    from .printer import format_entry

    names = list(
        dict.fromkeys(getattr(getters.GetAccounts(), type(entry).__name__)(entry))
    )
    width = max(map(len, names), default=0)
    before, after = interpolate.compute_entry_context(entries, entry)

    def balance_row(account, pos, changed=False):
        number = str(pos) if pos is not None else ""
        return f"{'*' if changed else ' '} {account:<{width}} {number:>50}"

    def balances(values):
        rows = []
        for account in names:
            for pos in values[account].get_positions() or [None]:
                changed = pos is not None and pos not in before[account].get_positions()
                rows.append(balance_row(account, pos, changed))
            rows.append("")
        return "\n".join(rows)

    def section(title, text):
        return f"** {title} {'-' * 32}\n\n{text}\n"

    result = [
        section(
            "Transaction Id",
            f"Hash:{compare.hash_entry(entry)}\nLocation: {entry.meta['filename']}:{entry.meta['lineno']}\n",
        ),
        section("Balances before transaction", balances(before)),
    ]
    averages = []
    for account in names:
        lots = before[account]
        counts = Counter(pos.currency_pair() for pos in lots)
        positions = [pos for pos in lots.average() if counts[pos.currency_pair()] > 1]
        if positions:
            averages.extend(balance_row(account, pos) for pos in positions)
            averages.append("")
    if averages:
        result.append(section("Average Costs", "\n".join(averages)))
    for title, record in [
        ("Unbooked Transaction", parsed_entry or entry),
        ("Transaction", entry),
    ]:
        result.append(
            section(
                title,
                format_entry(record, options_map["dcontext"], render_weights=True),
            )
        )
    if isinstance(entry, data.Transaction):
        lines = []
        residual = interpolate.compute_residual(entry.postings)
        if not residual.is_empty():
            lines.append(f"Residual: {residual}")
        tolerances = interpolate.infer_tolerances(entry.postings, options_map)
        if tolerances:
            lines.append(
                "Tolerances: "
                + ", ".join(f"{k}={v}" for k, v in sorted(tolerances.items()))
            )
        basis = Inventory()
        for posting in entry.postings:
            if posting.cost:
                basis.add_amount(convert.get_cost(posting))
        if not basis.is_empty():
            lines.append(f"Basis: {basis}")
        result.append(
            section("Residual and Tolerances", "".join(line + "\n" for line in lines))
        )
    result.append(section("Balances after transaction", balances(after)))
    return "\n".join(result)
