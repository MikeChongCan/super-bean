#!/usr/bin/env python3
"""Build, smoke-test, and package the standalone core-only superbean CLI (zero Python)."""

from __future__ import annotations

import argparse
import os
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
LICENSE_FILES = ("LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_LICENSES.md", "README.md")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--platform",
        required=True,
        help="Target archive suffix (e.g. macos-arm64, linux-x86_64, linux-aarch64, windows-x86_64)",
    )
    parser.add_argument("--out", required=True, type=pathlib.Path, help="Output directory")
    args = parser.parse_args()

    out_dir = args.out.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    target_dir = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()

    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "superbean-cli"],
        cwd=ROOT,
        check=True,
    )

    is_windows = args.platform.startswith("windows") or os.name == "nt"
    exe_name = "superbean.exe" if is_windows else "superbean"
    bin_path = target_dir / "release" / exe_name
    if not bin_path.is_file():
        raise FileNotFoundError(f"Expected built CLI binary at {bin_path}")

    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = pathlib.Path(tmp)
        sample = tmp_path / "sample.bean"
        example = subprocess.run(
            [str(bin_path), "example", "--seed", "7", "--start", "2026-01-01", "--end", "2026-01-31"],
            check=True,
            capture_output=True,
            text=True,
        )
        sample.write_text(example.stdout, encoding="utf-8")
        subprocess.run([str(bin_path), "check", str(sample)], check=True)
        query = subprocess.run(
            [str(bin_path), "query", str(sample), "SELECT count(*) FROM #accounts"],
            check=True,
            capture_output=True,
            text=True,
        )
        if not query.stdout.strip():
            raise RuntimeError("Smoke query returned empty output")

        stem = f"superbean-cli-{args.platform}"
        stage = tmp_path / stem
        stage.mkdir()
        shutil.copy2(bin_path, stage / exe_name)
        for doc in LICENSE_FILES:
            shutil.copy2(ROOT / doc, stage / doc)

        if is_windows:
            archive = out_dir / f"{stem}.zip"
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zf:
                for path in sorted(stage.rglob("*")):
                    if path.is_file():
                        zf.write(path, path.relative_to(tmp_path))
        else:
            archive = out_dir / f"{stem}.tar.gz"
            with tarfile.open(archive, "w:gz") as tf:
                tf.add(stage, arcname=stem)

    print(f"Packaged core CLI: {archive} ({archive.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
