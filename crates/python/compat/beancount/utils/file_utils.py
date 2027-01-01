"""Local path and file helpers."""

import logging
import os
import time


def find_files(fords, ignore_dirs=(".hg", ".svn", ".git"), ignore_files=(".DS_Store",)):
    if isinstance(fords, (str, os.PathLike)):
        fords = [fords]
    for name in fords:
        if os.path.isfile(name):
            yield name
        elif os.path.isdir(name):
            for root, dirs, files in os.walk(name):
                dirs[:] = sorted(set(dirs) - set(ignore_dirs))
                for basename in sorted(set(files) - set(ignore_files)):
                    yield os.path.join(root, basename)
        else:
            logging.getLogger(__name__).error(
                "File or directory does not exist: %s", name
            )


def guess_file_format(filename, default=None):
    formats = {
        ".html": "html",
        ".xhtml": "html",
        ".csv": "csv",
        ".txt": "text",
        ".text": "text",
    }
    return formats.get(os.path.splitext(filename)[1], default) if filename else default


def path_greedy_split(filename):
    folder, name = os.path.split(filename)
    stem, dot, ext = name.partition(".")
    return os.path.join(folder, stem), dot + ext if dot else None


def touch_file(filename, *otherfiles):
    previous = max(
        (os.stat(f).st_mtime_ns for f in (filename, *otherfiles) if os.path.exists(f)),
        default=0,
    )
    with open(filename, "ab"):
        pass
    stamp = max(time.time_ns(), previous + 1000000)
    os.utime(filename, ns=(stamp, stamp))
