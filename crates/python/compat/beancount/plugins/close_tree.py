from .. import _bridge

__plugins__ = ("close_tree",)


def close_tree(entries, unused_options_map):
    return _bridge.run(
        "beancount.plugins.close_tree.close_tree", entries, unused_options_map
    )
