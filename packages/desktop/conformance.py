"""Run the same fixture comparisons as cargo test against the shipped worker."""

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    shutil.unpack_archive(sys.argv[1], root)
    worker = root / ("beancore-worker.exe" if os.name == "nt" else "beancore-worker")
    assert worker.is_file()
    data = root / "fixtures"
    subprocess.run(
        [sys.executable, "crates/uniffi/fixtures/stage.py", data], check=True
    )
    plugins = data / "plugins"
    subprocess.run(
        [
            sys.executable,
            "-m",
            "pip",
            "install",
            "--only-binary=:all:",
            "--no-deps",
            "--target",
            plugins,
            "--upgrade",
            "xxhash==4.1.0",
        ],
        check=True,
    )
    if sys.platform == "darwin":
        os.environ["DYLD_LIBRARY_PATH"] = str(root / "python/lib")
    elif sys.platform == "linux":
        os.environ["LD_LIBRARY_PATH"] = str(root / "python/lib")
    subprocess.run(
        [
            "cargo",
            "test",
            "--locked",
            "--release",
            "-p",
            "beancore-conformance",
            "--features",
            "python",
            "--test",
            "fixtures",
        ],
        env=dict(
            os.environ,
            BEANCORE_WORKER=str(worker),
            BEANCORE_PLUGIN_PATH=str(plugins),
            BEANCORE_FIXTURE_DIFF="1",
        ),
        check=True,
    )
