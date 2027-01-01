#!/usr/bin/env python3
"""Verify first-party license metadata and third-party dependency boundaries."""

from __future__ import annotations

import json
import pathlib
import re
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
EXPECTED_LICENSE = "MIT OR Apache-2.0"

PERMISSIVE_LICENSES = frozenset(
    {
        "MIT",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Unlicense",
        "Zlib",
        "0BSD",
        "Unicode-3.0",
        "Unicode-DFS-2016",
        "Apache-2.0 WITH LLVM-exception",
        "BSL-1.0",
        "CC0-1.0",
        "NCSA",
    }
)

NPM_PERMISSIVE_LICENSES = frozenset(
    {
        "MIT",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "0BSD",
        "Unlicense",
    }
)

CORE_CRATES = (
    "superbean-types",
    "superbean-regex",
    "superbean-syntax",
    "superbean-booking",
    "superbean-plugin",
    "superbean-query",
    "superbean-engine",
    "superbean-api",
    "superbean-cli",
    "superbean-wasm",
    "superbean-python",
)

STANDALONE_MANIFESTS = (
    "crates/uniffi/mobile/Cargo.toml",
    "crates/uniffi/fixtures/Cargo.toml",
    "crates/uniffi/mobile/tests/desktop/Cargo.toml",
)

FUZZ_MANIFESTS = (
    "crates/booking/fuzz/Cargo.toml",
    "crates/query/fuzz/Cargo.toml",
    "crates/regex/fuzz/Cargo.toml",
    "crates/syntax/fuzz/Cargo.toml",
)

TOKEN_RE = re.compile(r"\(|\)|\bOR\b|\bAND\b|/|[^\s()/]+")


def tokenize_spdx(expr: str) -> list[str]:
    """Tokenize SPDX expressions, keeping '<ID> WITH <EXC>' together."""
    raw = TOKEN_RE.findall(expr.strip())
    tokens: list[str] = []
    i = 0
    while i < len(raw):
        if i + 2 < len(raw) and raw[i + 1] == "WITH":
            tokens.append(f"{raw[i]} WITH {raw[i + 2]}")
            i += 3
        elif raw[i] == "/":
            tokens.append("OR")
            i += 1
        else:
            tokens.append(raw[i])
            i += 1
    return tokens


def evaluate_spdx(expr: str, allow: frozenset[str]) -> bool:
    """Return True if at least one OR branch uses only licenses in allow."""
    tokens = tokenize_spdx(expr)
    if not tokens:
        return False
    pos = 0

    def parse_or() -> bool:
        nonlocal pos
        result = parse_and()
        while pos < len(tokens) and tokens[pos] == "OR":
            pos += 1
            rhs = parse_and()
            result = result or rhs
        return result

    def parse_and() -> bool:
        nonlocal pos
        result = parse_atom()
        while pos < len(tokens) and tokens[pos] == "AND":
            pos += 1
            rhs = parse_atom()
            result = result and rhs
        return result

    def parse_atom() -> bool:
        nonlocal pos
        if pos >= len(tokens):
            raise ValueError(f"Unexpected end of SPDX expression: {expr!r}")
        tok = tokens[pos]
        pos += 1
        if tok == "(":
            val = parse_or()
            if pos >= len(tokens) or tokens[pos] != ")":
                raise ValueError(f"Unclosed parenthesis in SPDX expression: {expr!r}")
            pos += 1
            return val
        if tok in ("OR", "AND", ")"):
            raise ValueError(f"Unexpected token {tok!r} in SPDX expression: {expr!r}")
        return tok in allow

    ok = parse_or()
    if pos != len(tokens):
        raise ValueError(f"Trailing tokens in SPDX expression: {expr!r}")
    return ok


def is_allowed_uniffi_mpl(name: str, expr: str) -> bool:
    return (name == "uniffi" or name.startswith("uniffi_")) and expr.strip() == "MPL-2.0"


def check_license_files(errors: list[str]) -> None:
    for required in ("LICENSE-MIT", "LICENSE-APACHE", "THIRD_PARTY_LICENSES.md"):
        if not (ROOT / required).is_file():
            errors.append(f"Missing required license file: {required}")
    if (ROOT / "LICENSE.md").exists():
        errors.append("Legacy proprietary LICENSE.md must not exist")


def check_cargo_manifests(errors: list[str]) -> None:
    root_data = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    ws_license = root_data.get("workspace", {}).get("package", {}).get("license")
    if ws_license != EXPECTED_LICENSE:
        errors.append(
            f"Cargo.toml [workspace.package].license must be {EXPECTED_LICENSE!r}, got {ws_license!r}"
        )

    for rel in sorted(p.relative_to(ROOT) for p in (ROOT / "crates").glob("*/Cargo.toml")):
        data = tomllib.loads((ROOT / rel).read_text(encoding="utf-8"))
        lic = data.get("package", {}).get("license")
        if lic != EXPECTED_LICENSE and lic != {"workspace": True}:
            errors.append(
                f"{rel}: [package].license must inherit workspace or equal {EXPECTED_LICENSE!r}, got {lic!r}"
            )

    for rel in (*STANDALONE_MANIFESTS, *FUZZ_MANIFESTS):
        data = tomllib.loads((ROOT / rel).read_text(encoding="utf-8"))
        lic = data.get("package", {}).get("license")
        if lic != EXPECTED_LICENSE:
            errors.append(
                f"{rel}: [package].license must be {EXPECTED_LICENSE!r}, got {lic!r}"
            )


def cargo_metadata(manifest: str) -> dict:
    cmd = [
        "cargo",
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--manifest-path",
        str(ROOT / manifest),
    ]
    out = subprocess.check_output(cmd, text=True)
    return json.loads(out)


def audit_cargo_graph(manifest: str, check_core_mpl: bool, errors: list[str]) -> tuple[int, int]:
    meta = cargo_metadata(manifest)
    pkg_by_id = {pkg["id"]: pkg for pkg in meta["packages"]}
    external_count = 0
    mpl_crates: set[str] = set()

    for pkg in meta["packages"]:
        if not pkg.get("source"):
            continue
        external_count += 1
        name = pkg["name"]
        ver = pkg["version"]
        lic = (pkg.get("license") or "").strip()
        if not lic:
            errors.append(f"{manifest}: {name}@{ver} has no SPDX license field")
            continue
        if is_allowed_uniffi_mpl(name, lic):
            mpl_crates.add(pkg["id"])
            continue
        if not evaluate_spdx(lic, PERMISSIVE_LICENSES):
            errors.append(f"{manifest}: disallowed license for {name}@{ver}: {lic!r}")

    if check_core_mpl:
        nodes = {node["id"]: node for node in meta.get("resolve", {}).get("nodes", [])}
        id_by_name = {
            pkg["name"]: pkg["id"] for pkg in meta["packages"] if not pkg.get("source")
        }
        for crate_name in CORE_CRATES:
            start = id_by_name.get(crate_name)
            if not start:
                errors.append(f"{manifest}: expected core crate {crate_name} not found")
                continue
            visited: set[str] = set()
            stack = [start]
            reached_mpl: set[str] = set()
            while stack:
                cur = stack.pop()
                if cur in visited:
                    continue
                visited.add(cur)
                if cur in mpl_crates:
                    reached_mpl.add(pkg_by_id[cur]["name"])
                for dep in nodes.get(cur, {}).get("dependencies", []):
                    if dep not in visited:
                        stack.append(dep)
            if reached_mpl:
                errors.append(
                    f"{manifest}: core crate {crate_name} reaches MPL-2.0 crates: {sorted(reached_mpl)}"
                )

    return external_count, len(mpl_crates)


def audit_npm(errors: list[str]) -> tuple[int, int]:
    pkg_json_path = ROOT / "packages/web/package.json"
    pkg_json = json.loads(pkg_json_path.read_text(encoding="utf-8"))
    if pkg_json.get("license") != EXPECTED_LICENSE:
        errors.append(
            f"packages/web/package.json license must be {EXPECTED_LICENSE!r}, got {pkg_json.get('license')!r}"
        )

    lock_path = ROOT / "packages/web/package-lock.json"
    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    packages = lock.get("packages", {})
    root_entry = packages.get("", {})
    if root_entry.get("license") != EXPECTED_LICENSE:
        errors.append(
            f"packages/web/package-lock.json root package license must be {EXPECTED_LICENSE!r}, got {root_entry.get('license')!r}"
        )

    count = 0
    mpl_count = 0
    for key, info in packages.items():
        if not key:
            continue
        count += 1
        name = key.split("node_modules/")[-1]
        lic = (info.get("license") or "").strip()
        if name == "pyodide" and lic == "MPL-2.0":
            mpl_count += 1
            continue
        if not lic or not evaluate_spdx(lic, NPM_PERMISSIVE_LICENSES):
            errors.append(f"packages/web/package-lock.json: disallowed license for {name}: {lic!r}")
    return count, mpl_count


def main() -> int:
    errors: list[str] = []
    check_license_files(errors)
    check_cargo_manifests(errors)

    ws_ext, ws_mpl = audit_cargo_graph("Cargo.toml", check_core_mpl=True, errors=errors)
    extra_summary = []
    for manifest in STANDALONE_MANIFESTS:
        ext, mpl = audit_cargo_graph(manifest, check_core_mpl=False, errors=errors)
        extra_summary.append(f"{manifest}={ext}({mpl} MPL-2.0 uniffi)")

    npm_count, npm_mpl = audit_npm(errors)

    if errors:
        print("LICENSE AUDIT FAILED:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(
        "License audit passed: "
        f"workspace={ws_ext} external crates ({ws_mpl} MPL-2.0 uniffi, 0 reachable from {len(CORE_CRATES)} core crates); "
        f"{', '.join(extra_summary)}; "
        f"npm={npm_count} packages ({npm_mpl} MPL-2.0 pyodide)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
