"""Cache binary input from a file provider."""

import datetime
import io
import threading
from functools import wraps


def now():
    return datetime.datetime.now()


def memoize_recent_fileobj(function, cache_filename, expiration=None):
    import shelve

    lock = threading.RLock()

    @wraps(function)
    def fetch(*args, **kwargs):
        key = repr((args, sorted(kwargs.items())))
        with lock, shelve.open(str(cache_filename)) as cache:
            if key in cache:
                timestamp, content = cache[key]
                if expiration is None or now() - timestamp < expiration:
                    return io.BytesIO(content)
            stream = function(*args, **kwargs)
            if stream is None:
                return None
            data = stream.read()
            cache[key] = (now(), data)
            return io.BytesIO(data)

    return fetch
