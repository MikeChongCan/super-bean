from .. import _bridge

__plugins__ = ("validate_no_duplicates",)


def validate_no_duplicates(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.noduplicates.validate_no_duplicates",
        entries,
        unused_options_map,
    )
