from collections import namedtuple

AmbiguousMatchError = namedtuple("AmbiguousMatchError", "source message entry")


def booking_method_AVERAGE(entry, posting, matches):
    raise NotImplementedError("beancount.parser.booking_method.booking_method_AVERAGE")


def booking_method_FIFO(entry, posting, matches):
    raise NotImplementedError("beancount.parser.booking_method.booking_method_FIFO")


def booking_method_HIFO(entry, posting, matches):
    raise NotImplementedError("beancount.parser.booking_method.booking_method_HIFO")


def booking_method_LIFO(entry, posting, matches):
    raise NotImplementedError("beancount.parser.booking_method.booking_method_LIFO")


def booking_method_NONE(entry, posting, matches):
    raise NotImplementedError("beancount.parser.booking_method.booking_method_NONE")


def booking_method_STRICT(entry, posting, matches):
    raise NotImplementedError("beancount.parser.booking_method.booking_method_STRICT")


def booking_method_STRICT_WITH_SIZE(entry, posting, matches):
    raise NotImplementedError(
        "beancount.parser.booking_method.booking_method_STRICT_WITH_SIZE"
    )


def handle_ambiguous_matches(entry, posting, matches, method):
    raise NotImplementedError(
        "beancount.parser.booking_method.handle_ambiguous_matches"
    )
