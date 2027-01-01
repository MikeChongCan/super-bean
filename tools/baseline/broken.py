__plugins__ = ("fail",)


def fail(entries, options):
    raise ValueError("fixture failure")
