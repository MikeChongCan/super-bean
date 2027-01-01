#!/usr/bin/env python3
"""Stage device conformance QA assets from tests/ and the baseline lock."""
import argparse
import hashlib
import io
import shutil
import tarfile
import tomllib
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
PLUGINS = (
    "beancount-interpolate",
    "beancount-plugin-utils",
    "beancount-reds-plugins",
    "beancount-tb-plugins",
    "python-dateutil",
    "tzdata",
)


def fetch(record):
    with urllib.request.urlopen(record["url"], timeout=60) as response:
        data = response.read()
    if "sha256:" + hashlib.sha256(data).hexdigest() != record["hash"]:
        raise ValueError("Hash mismatch: " + record["url"])
    return io.BytesIO(data)


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("output", type=Path, help="new or empty staging directory")
    cli.add_argument("--xxhash-source", type=Path, help="unpack the locked native extension source here")
    args = cli.parse_args()

    packages = {
        p["name"]: p
        for p in tomllib.loads((ROOT / "tools/baseline/uv.lock").read_text())["package"]
    }
    if args.output.exists() and any(args.output.iterdir()):
        cli.error("output directory is not empty")
    for name in ("ledgers", "expected"):
        shutil.copytree(
            ROOT / "tests" / name,
            args.output / name,
            ignore=shutil.ignore_patterns("__pycache__", ".DS_Store"),
        )
    plugins = args.output / "plugins"
    plugins.mkdir()
    for name in ("probe", "reverse", "broken", "relative_document"):
        shutil.copy2(ROOT / "tools/baseline" / f"{name}.py", plugins)
    for name in PLUGINS:
        (wheel,) = (w for w in packages[name]["wheels"] if w["url"].endswith("none-any.whl"))
        with zipfile.ZipFile(fetch(wheel)) as archive:
            archive.extractall(plugins)
    xxhash = packages["xxhash"]
    with tarfile.open(fileobj=fetch(xxhash["sdist"])) as archive:
        package = "xxhash-" + xxhash["version"]
        (plugins / "xxhash").mkdir()
        for name in ("__init__.py", "version.py"):
            with archive.extractfile(f"{package}/xxhash/{name}") as src:
                (plugins / "xxhash" / name).write_bytes(src.read())
        if args.xxhash_source:
            archive.extractall(args.xxhash_source, filter="data")


if __name__ == "__main__":
    main()
