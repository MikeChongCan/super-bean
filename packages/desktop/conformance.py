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
    worker = root / ("superbean-worker.exe" if os.name == "nt" else "superbean-worker")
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
            "superbean-conformance",
            "--features",
            "python",
            "--test",
            "fixtures",
        ],
        env=dict(
            os.environ,
            SUPERBEAN_WORKER=str(worker),
            SUPERBEAN_PLUGIN_PATH=str(plugins),
            SUPERBEAN_FIXTURE_DIFF="1",
        ),
        check=True,
    )
