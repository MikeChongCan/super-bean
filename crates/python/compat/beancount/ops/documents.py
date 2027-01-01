"""Use the worker file provider for all document operations."""

from collections import namedtuple

from .. import _bridge

DocumentError = namedtuple("DocumentError", "source message entry")
__plugins__ = ("process_documents", "verify_document_files_exist")


def find_documents(directory, input_filename, accounts_only=None, strict=False):
    return _bridge.run(
        __name__ + ".find_documents", directory, input_filename, accounts_only, strict
    )


def process_documents(entries, options_map):
    return _bridge.run(__name__ + ".process_documents", entries, options_map)


def verify_document_files_exist(entries, unused_options_map):
    return _bridge.run(
        __name__ + ".verify_document_files_exist", entries, unused_options_map
    )
