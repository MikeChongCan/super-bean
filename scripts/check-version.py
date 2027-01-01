#!/usr/bin/env python3
"""Verify that release versions agree across Cargo, npm, Gradle, and an optional git tag."""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent

GRADLE_PATTERNS = (
    ("packages/android/core/build.gradle", re.compile(r"version = '([^']+)'")),
    ("packages/android/python/build.gradle", re.compile(r"version = '([^']+)'")),
    ("packages/android/sample/build.gradle", re.compile(r"versionName '([^']+)'")),
)

STANDALONE_CARGO = (
    "crates/uniffi/fixtures/Cargo.toml",
    "crates/uniffi/mobile/Cargo.toml",
)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", help="Git tag to validate (e.g. v0.1.1 or v0.2.0-rc.1)")
    args = parser.parse_args()

    errors: list[str] = []
    root_cargo = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    version = root_cargo["workspace"]["package"]["version"]

    for rel in STANDALONE_CARGO:
        data = tomllib.loads((ROOT / rel).read_text(encoding="utf-8"))
        found = data["package"]["version"]
        if found != version:
            errors.append(f"{rel}: version {found!r} != Cargo.toml {version!r}")

    pkg_json = json.loads((ROOT / "packages/web/package.json").read_text(encoding="utf-8"))
    if pkg_json["version"] != version:
        errors.append(
            f"packages/web/package.json: version {pkg_json['version']!r} != Cargo.toml {version!r}"
        )

    pkg_lock = json.loads((ROOT / "packages/web/package-lock.json").read_text(encoding="utf-8"))
    if pkg_lock["version"] != version:
        errors.append(
            f"packages/web/package-lock.json: version {pkg_lock['version']!r} != Cargo.toml {version!r}"
        )
    if pkg_lock["packages"][""]["version"] != version:
        errors.append(
            f"packages/web/package-lock.json packages['']: version {pkg_lock['packages']['']['version']!r} != Cargo.toml {version!r}"
        )

    for rel, pattern in GRADLE_PATTERNS:
        text = (ROOT / rel).read_text(encoding="utf-8")
        match = pattern.search(text)
        if not match:
            errors.append(f"{rel}: version marker not found")
        elif match.group(1) != version:
            errors.append(f"{rel}: version {match.group(1)!r} != Cargo.toml {version!r}")

    if args.tag is not None:
        if not re.fullmatch(r"v\d+\.\d+\.\d+(-(alpha|beta|rc|dev)\.\d+)?", args.tag):
            errors.append(
                f"Tag {args.tag!r} must match vX.Y.Z or vX.Y.Z-(alpha|beta|rc|dev).N"
            )
        elif args.tag[1:] != version:
            errors.append(f"Tag {args.tag!r} does not match Cargo.toml version {version!r}")

    if errors:
        print("VERSION CHECK FAILED:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"Version check passed: {version}" + (f" (matches tag {args.tag})" if args.tag else ""))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
