"""Run the upstream suite without importing its bundled implementation."""

import hashlib
import os
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
from pathlib import Path

URL = "https://files.pythonhosted.org/packages/eb/21/ed48e671a5e474c620762a7ea9c6b7f402f847d74dd2b73ceb5d2dec79a3/beancount-3.2.3.tar.gz"
SHA = "f52c4d237bcb092cbf02a29373d3e59d95349c2828a91491818ae437ee220f74"
COMMAND = """import beancount, pytest, sys
from pathlib import Path
import os
base = os.environ["PYTHONPATH"]
if base and not Path(beancount.__file__).resolve().is_relative_to(Path(base)):
    raise RuntimeError("chosen package was not imported")
print(beancount.__file__, flush=True)
"""


def skips():
    result = []
    for line in Path(__file__).with_name("skips.txt").read_text().splitlines():
        if line and not line.startswith("#"):
            node, reason = line.split(" # ", 1)
            if not reason.strip():
                raise ValueError(line)
            result.append("--deselect=" + node)
    return result


def run(package="", options=(), prelude="", extra_env=None):
    """Run the unmodified suite. `prelude` is Python that runs before pytest."""
    env = dict(
        os.environ,
        PYTHONPATH=str(Path(package).resolve()) if package else "",
        PYTEST_DISABLE_PLUGIN_AUTOLOAD="1",
        **(extra_env or {}),
    )
    with tempfile.TemporaryDirectory() as tmp:
        archive = Path(tmp) / "suite.tar.gz"
        urllib.request.urlretrieve(URL, archive)
        if hashlib.sha256(archive.read_bytes()).hexdigest() != SHA:
            raise ValueError("archive hash")
        with tarfile.open(archive) as tar:
            tar.extractall(tmp, filter="data")
        pkg = Path(tmp) / "beancount-3.2.3" / "beancount"
        tests = sorted(pkg.rglob("*_test.py"))
        print(len(tests), "modules", flush=True)
        if not tests:
            raise RuntimeError("empty suite")
        return subprocess.call(
            [
                sys.executable,
                "-P",
                "-c",
                COMMAND + prelude + "\nsys.exit(pytest.main(sys.argv[1:]))",
                "-q",
                "--tb=no",
                "-p",
                "no:cacheprovider",
                "--import-mode=importlib",
                "--rootdir=.",
                "-c",
                os.devnull,
                *options,
                *(str(t.relative_to(pkg.parent)) for t in tests),
            ],
            cwd=pkg.parent,
            env=env,
        )


if __name__ == "__main__":
    sys.exit(run(sys.argv[1] if len(sys.argv) > 1 else "", skips()))
