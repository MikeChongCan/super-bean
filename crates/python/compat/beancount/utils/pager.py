"""Send long output to an external pager."""

import logging
import os
import sys
from contextlib import contextmanager

DEFAULT_PAGER = "more"


@contextmanager
def flush_only(fileobj):
    try:
        yield fileobj
    finally:
        fileobj.flush()


def create_pager(command, file):
    import shlex
    import subprocess

    try:
        args = shlex.split(command or os.getenv("PAGER") or DEFAULT_PAGER)
        proc = subprocess.Popen(
            args, stdin=subprocess.PIPE, stdout=file, text=True, encoding="utf-8"
        )
        return proc.stdin, proc
    except OSError as error:
        logging.getLogger(__name__).error("Invalid pager: %s", error)
        return file, None


class ConditionalPager:
    def __init__(self, command, minlines=None):
        self.command = command
        self.minlines = minlines
        self.default_file = sys.stdout

    def __enter__(self):
        self.accumulated_data = []
        self.accumulated_lines = 0
        self.file = self.pipe = None
        if not self.minlines:
            self.file, self.pipe = create_pager(self.command, self.default_file)
        return self

    def flush_accumulated(self, file):
        file.write("".join(self.accumulated_data))
        self.accumulated_data.clear()
        self.accumulated_lines = 0

    def write(self, data):
        if self.file:
            self.file.write(data)
        else:
            self.accumulated_data.append(data)
            self.accumulated_lines += data.count("\n")
            if self.accumulated_lines > self.minlines:
                self.file, self.pipe = create_pager(self.command, self.default_file)
                self.flush_accumulated(self.file)

    def __exit__(self, kind, value, tb):
        if self.file is None:
            self.flush_accumulated(self.default_file)
        if self.pipe:
            try:
                self.file.close()
            except BrokenPipeError:
                pass
            self.pipe.wait()
        return kind is BrokenPipeError
