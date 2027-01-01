"""Surround public instance methods with invariant checks."""

from functools import wraps
from types import FunctionType


def invariant_check(method, prefun, postfun):
    @wraps(method)
    def checked(self, *args, **kwargs):
        prefun(self)
        result = method(self, *args, **kwargs)
        postfun(self)
        return result

    return checked


def instrument_invariants(klass, prefun, postfun):
    methods = {
        name: method
        for name, method in vars(klass).items()
        if not name.startswith("_") and isinstance(method, FunctionType)
    }
    klass._original_methods = methods
    for name, method in methods.items():
        setattr(klass, name, invariant_check(method, prefun, postfun))


def uninstrument_invariants(klass):
    for name, method in klass._original_methods.items():
        setattr(klass, name, method)
    del klass._original_methods
