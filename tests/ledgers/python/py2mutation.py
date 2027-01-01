__plugins__ = ("mutate",)


def mutate(entries, options, config):
    first = entries[0]
    entries.append(first._replace(account="Assets:B"))
    first.meta["changed"] = "yes"
    if config == "fail":
        raise ValueError("after mutation")
    return entries, []
