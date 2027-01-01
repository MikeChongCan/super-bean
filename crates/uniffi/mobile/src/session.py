import decimal
import importlib
import sys


class Expired(BaseException):
    pass


bounded_codec = {}


def set_bounded_codec(functions):
    bounded_codec.update((id(func.__code__), func.__code__) for func in functions)


def trace(frame, event, arg):
    if expired():
        raise Expired("Python plugin deadline exceeded")
    # Calls made inside a bounded codec function still get their own trace events.
    if event == "call" and id(frame.f_code) in bounded_codec:
        return None
    return trace


def arm():
    sys.settrace(trace)


def reset(plugins=None):
    sys.settrace(None)
    bounded_codec.clear()
    sys.meta_path[:] = finders
    sys.path[:] = paths
    for key in list(sys.modules):
        if key not in baseline:
            sys.modules.pop(key, None)
    decimal.setcontext(context.copy())
    importlib.invalidate_caches()
    if plugins is not None:
        # Initialize the built-in bridge before the plugin deadline starts
        # and before any user module directory is searchable.
        importlib.import_module("beancount._codec")
        importlib.import_module("beancount.loader")
        if plugins:
            sys.path.append(plugins)


context = decimal.getcontext().copy()
finders = sys.meta_path[:]
paths = sys.path[:]
baseline = set(sys.modules)
