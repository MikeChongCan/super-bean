"""Mapping with a fallback that does not create keys."""

NOTFOUND = object()


class ImmutableDictWithDefault(dict):
    def __init__(self, *args, default=None):
        super().__init__(*args)
        self.default = default

    def __setitem__(self, key, value):
        raise NotImplementedError(
            "beancount.utils.defdict.ImmutableDictWithDefault.__setitem__"
        )

    def __missing__(self, key):
        return self.default

    def get(self, key, default=None):
        return self[key]

    def __reduce__(self):
        return type(self), (), (self.default, list(self.items()))

    def __setstate__(self, state):
        self.default, pairs = state
        dict.update(self, pairs)
