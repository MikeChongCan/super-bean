"""Temporary files, call recording and assertions for plugin tests."""

import builtins
import io
import os
import re
import shutil
import sys
import tempfile
import textwrap
import unittest
from collections import namedtuple
from contextlib import contextmanager
from functools import wraps
from pathlib import Path

__test__ = False


def find_python_lib():
    return str(Path(__file__).resolve().parents[2])


def find_repository_root(filename=None):
    for parent in Path(filename or __file__).resolve().parents:
        if (parent / "pyproject.toml").exists() or (parent / ".git").exists():
            return str(parent)
    raise ValueError("Failed to find the root directory.")


def subprocess_env():
    return {"PATH": os.environ.get("PATH", ""), "PYTHONPATH": find_python_lib()}


@contextmanager
def tempdir(delete=True, **kw):
    kw.setdefault("prefix", "beancount-test-tmpdir.")
    root = tempfile.mkdtemp(**kw)
    try:
        yield root
    finally:
        if delete:
            shutil.rmtree(root)


@contextmanager
def temp_file(prefix="", suffix=".txt"):
    with tempdir() as root:
        yield Path(root) / (prefix + "-temp_file-" + suffix)


def create_temporary_files(root, contents_map):
    for name, text in contents_map.items():
        dest = Path(root, name)
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(
            textwrap.dedent(text).replace("{root}", str(root)), encoding="utf-8"
        )


def docfile(function, contents=None, prefix="", suffix=".beancount", encoding="utf-8"):
    @wraps(function)
    def with_file(self, *args, **kwargs):
        text = function.__doc__ if contents is None else contents
        with temp_file(prefix, suffix) as filename:
            filename.write_text(textwrap.dedent(text), encoding=encoding)
            return function(self, str(filename), *args, **kwargs)

    return with_file


def docfile_extra(**kwargs):
    return lambda function: docfile(function, **kwargs)


@contextmanager
def patch(obj, attributes, replacement_type):
    saved = {key: getattr(obj, key) for key in attributes}
    replacements = [replacement_type() for key in saved]
    try:
        for name, value in zip(saved, replacements):
            setattr(obj, name, value)
        yield replacements
    finally:
        for name, value in saved.items():
            setattr(obj, name, value)


@contextmanager
def capture(*attributes):
    with patch(sys, attributes or ("stdout",), io.StringIO) as streams:
        yield streams[0] if len(streams) == 1 else streams


@contextmanager
def environ(varname, newvalue):
    previous = os.environ.get(varname)

    def assign(value):
        if value is None:
            os.environ.pop(varname, None)
        else:
            os.environ[varname] = value

    assign(newvalue)
    try:
        yield
    finally:
        assign(previous)


def make_failing_importer(*removed_module_names):
    importer = builtins.__import__

    def load(name, *args, **kwargs):
        if name in removed_module_names:
            raise ImportError(name)
        return importer(name, *args, **kwargs)

    return load


def nottest(func):
    func.__test__ = False
    return func


@contextmanager
def skipIfRaises(*exc_types):
    try:
        yield
    except exc_types as exc:
        raise unittest.SkipTest(str(exc)) from exc


RCall = namedtuple("RCall", "args kwargs return_value")


def record(fun):
    @wraps(fun)
    def run(*args, **kwargs):
        result = fun(*args, **kwargs)
        run.calls.append(RCall(args, kwargs, result))
        return result

    run.calls = []
    return run


def search_words(words, line):
    return re.search(
        ".*".join(
            r"\b" + word + r"\b"
            for word in (words.split() if isinstance(words, str) else words)
        ),
        line,
    )


class TestCase(unittest.TestCase):
    def assertLines(self, text1, text2, message=None):
        def lines(text):
            return [
                re.sub(r" {5,}", "    ", line.strip())
                for line in text.strip().splitlines()
            ]

        self.assertEqual(lines(text1), lines(text2), message)

    @contextmanager
    def assertOutput(self, expected_text):
        with capture() as output:
            yield
        self.assertLines(expected_text, output.getvalue())


class TestTempdirMixin:
    def setUp(self):
        super().setUp()
        self.prefix = type(self).__name__
        self.tempdir = tempfile.mkdtemp(prefix=self.prefix + ".")

    def tearDown(self):
        shutil.rmtree(self.tempdir)
        super().tearDown()


class TmpFilesTestBase(unittest.TestCase):
    @staticmethod
    def create_file_hierarchy(test_files, subdir="root"):
        tmp = tempfile.mkdtemp(prefix="beancount-test-tmpdir.")
        root = os.path.join(tmp, subdir)
        for name in test_files:
            filename = Path(tmp, name.lstrip("/"))
            filename.parent.mkdir(parents=True, exist_ok=True)
            if name.endswith("/"):
                filename.mkdir(exist_ok=True)
            else:
                filename.touch()
        return tmp, root

    def setUp(self):
        super().setUp()
        self.tempdir, self.root = self.create_file_hierarchy(self.TEST_DOCUMENTS)

    def tearDown(self):
        shutil.rmtree(self.tempdir)
        super().tearDown()


class ClickTestCase(TestCase):
    def run_with_args(self, function, *args):
        from contextlib import redirect_stderr, redirect_stdout
        from types import SimpleNamespace

        output = io.StringIO()
        with redirect_stdout(output), redirect_stderr(output):
            try:
                value = function.main(args=list(args))
            except SystemExit as exit:
                self.assertEqual(exit.code or 0, 0)
                value = None
        text = output.getvalue()
        return SimpleNamespace(
            exit_code=0,
            output=text,
            stdout=text,
            stdout_bytes=text.encode(),
            return_value=value,
            exception=None,
        )
