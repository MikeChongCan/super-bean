#!/usr/bin/env python3
"""Bump release version atomically across Cargo, lockfiles, npm, Gradle, and Android README."""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
SEMVER_RE = re.compile(r"^\d+\.\d+\.\d+(-(?:alpha|beta|rc|dev)\.\d+)?$")
LOCKFILE_MANIFESTS = (
    "Cargo.toml",
    "crates/uniffi/mobile/Cargo.toml",
    "crates/uniffi/fixtures/Cargo.toml",
)


def replace_once(rel: str, pattern: str, replacement: str) -> None:
    path = ROOT / rel
    text = path.read_text(encoding="utf-8")
    updated, count = re.subn(pattern, replacement, text, count=1, flags=re.M)
    if count != 1:
        raise ValueError(f"{rel}: expected 1 match for {pattern!r}, found {count}")
    path.write_text(updated, encoding="utf-8")


def main() -> int:
    if len(sys.argv) != 2 or not SEMVER_RE.fullmatch(sys.argv[1]):
        print(
            f"Usage: {sys.argv[0]} <X.Y.Z[-(alpha|beta|rc|dev).N]>",
            file=sys.stderr,
        )
        return 2

    new_ver = sys.argv[1]
    old_ver = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    escaped_old = re.escape(old_ver)

    replace_once("Cargo.toml", rf'^version = "{escaped_old}"$', f'version = "{new_ver}"')
    for rel in ("crates/uniffi/fixtures/Cargo.toml", "crates/uniffi/mobile/Cargo.toml"):
        replace_once(rel, rf'^version = "{escaped_old}"$', f'version = "{new_ver}"')

    for rel in ("packages/web/package.json", "packages/web/package-lock.json"):
        path = ROOT / rel
        data = json.loads(path.read_text(encoding="utf-8"))
        data["version"] = new_ver
        if rel.endswith("package-lock.json"):
            data["packages"][""]["version"] = new_ver
        path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")

    replace_once(
        "packages/android/core/build.gradle",
        rf"version = '{escaped_old}'",
        f"version = '{new_ver}'",
    )
    replace_once(
        "packages/android/python/build.gradle",
        rf"version = '{escaped_old}'",
        f"version = '{new_ver}'",
    )
    replace_once(
        "packages/android/sample/build.gradle",
        rf"versionName '{escaped_old}'",
        f"versionName '{new_ver}'",
    )

    readme = ROOT / "packages/android/README.md"
    readme.write_text(
        readme.read_text(encoding="utf-8").replace(
            f"io.github.mikechongcan.superbean:superbean-core:{old_ver}",
            f"io.github.mikechongcan.superbean:superbean-core:{new_ver}",
        ).replace(
            f"io.github.mikechongcan.superbean:superbean-python:{old_ver}",
            f"io.github.mikechongcan.superbean:superbean-python:{new_ver}",
        ),
        encoding="utf-8",
    )

    for manifest in LOCKFILE_MANIFESTS:
        subprocess.run(
            ["cargo", "update", "--workspace", "--offline", "--manifest-path", manifest],
            cwd=ROOT,
            check=True,
        )

    subprocess.run([sys.executable, "scripts/check-version.py"], cwd=ROOT, check=True)
    subprocess.run([sys.executable, "scripts/audit-licenses.py"], cwd=ROOT, check=True)

    print(f"Bumped version {old_ver} -> {new_ver} (Cargo.lock files refreshed and verified)")
    print(f"Next: update CHANGELOG.md with '## [{new_ver}]', commit on main, then tag v{new_ver}.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
