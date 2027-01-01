from .. import _bridge

__plugins__ = ("auto_insert_open",)


def auto_insert_open(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.auto_accounts.auto_insert_open", entries, unused_options_map
    )
