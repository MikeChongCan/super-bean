# Third-Party Licenses and Clean-Room Boundary

## First-Party Code (`MIT OR Apache-2.0`)

All first-party source code, documentation, and original fixtures in this repository are dual-licensed under either:

- MIT License ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option.

First-party code was implemented from scratch using public Beancount v3 / BQL documentation and black-box runs of external baseline binaries. No implementation source code or test suites from `beancount` (GPL-2.0), `beanquery` (GPL-2.0), `rustledger` (GPL-3.0), or `zhang` (Apache-2.0) are copied or translated into this repository.

## Summary by Component Layer

| Layer | Components | License Boundary | Distribution Notes |
| --- | --- | --- | --- |
| Core Rust crates | `superbean-types`, `superbean-regex`, `superbean-syntax`, `superbean-booking`, `superbean-plugin`, `superbean-query`, `superbean-engine`, `superbean-api`, `superbean-cli`, `superbean-wasm`, `superbean-python` | **100% permissive** | Zero GPL, LGPL-only, AGPL, or MPL crates in the resolved dependency graph. Safe to embed in open-source or proprietary software under MIT or Apache-2.0 (preserving third-party notices). |
| Optional UniFFI bindings | `crates/uniffi`, `packages/apple`, `packages/android`, desktop Python wheel and Kotlin/JVM JAR | **MPL-2.0** (`uniffi` 0.33.0, 9 crates) | Weak file-level copyleft. Compatible with MIT, Apache-2.0, and proprietary Larger Works under MPL-2.0 §3.3. Distributors must retain the MPL-2.0 notice and make any modified `uniffi` source files available. Pure Rust and WASM consumers do not depend on `uniffi`. |
| Optional native Python runtime | Desktop, Apple, and Android Python-enabled builds | **PSF-2.0** (CPython 3.15.3 + bundled stdlib dependencies) | CPython is downloaded at build/package time and is not checked into git. Ship `CPython.txt` (included in desktop packages under `licenses/`) and applicable stdlib notices when bundling Python. |
| Optional Web Python runtime | `packages/web` with Python plugin execution enabled | **MPL-2.0** (Pyodide 314.0.8); optional `xxhash` wheel is **BSD-2-Clause** | Core Web WASM (`superbean-wasm`) and runtime npm dependency `ws` (`MIT`) are 100% permissive. Pyodide is only initialized when a caller enables Python plugins. |
| Android Gradle dependencies | `net.java.dev.jna:jna` (`Apache-2.0 OR LGPL-2.1-or-later`), `kotlinx-coroutines-*` (`Apache-2.0`), `material` (`Apache-2.0`), test-only `junit` (`EPL-1.0`) | **Permissive** for shipped deps (`jna` elected under `Apache-2.0`); `junit` is test-only | `junit` is not included in published AARs or APKs. |
| Fuzz targets (dev-only) | `crates/*/fuzz` (`libfuzzer-sys`) | `(MIT OR Apache-2.0) AND NCSA` | Development and fuzzing only; never linked into libraries or release packages. |
| Black-box baseline test harnesses (dev-only) | `tools/baseline/`, `crates/uniffi/fixtures/` | External GPL tools invoked out-of-process at test time only | `beancount`, `beanquery`, `beancount-interpolate`, `beancount-reds-plugins`, and `beancount-tb-plugins` are never stored in this repository and are never linked into any library, CLI, or release artifact. |

## Rust Dependency Licenses (Workspace `Cargo.lock`)

Every external crate in the root workspace `Cargo.lock` falls into one of the following SPDX expressions:

- **Permissive**:
  - `MIT OR Apache-2.0`
  - `Apache-2.0 OR MIT`
  - `MIT/Apache-2.0`
  - `MIT`
  - `Apache-2.0`
  - `Apache-2.0 WITH LLVM-exception`
  - `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT`
  - `Unlicense OR MIT`
  - `BSD-2-Clause OR Apache-2.0 OR MIT`
  - `Zlib OR Apache-2.0 OR MIT`
  - `(MIT OR Apache-2.0) AND Unicode-3.0`
  - `(MIT OR Apache-2.0) AND Unicode-DFS-2016`
  - `MIT OR Apache-2.0 OR LGPL-2.1-or-later` (`r-efi`, elected under `MIT` or `Apache-2.0`)
- **Weak file-level copyleft (optional UniFFI binding crates only)**:
  - `MPL-2.0`: `uniffi`, `uniffi_bindgen`, `uniffi_core`, `uniffi_internal_macros`, `uniffi_macros`, `uniffi_meta`, `uniffi_parse_rs`, `uniffi_pipeline`, `uniffi_udl` (version `0.33.0`)

## npm Dependency Licenses (`packages/web/package-lock.json`)

- **Runtime (`dependencies`)**:
  - `ws` — `MIT`
- **Development / Optional Python (`devDependencies`)**:
  - `@types/emscripten`, `@types/node`, `prettier`, `undici-types` — `MIT`
  - `binaryen`, `playwright`, `playwright-core`, `typescript` — `Apache-2.0`
  - `pyodide` — `MPL-2.0` (copied into `dist/python/` only for optional browser/Node Python plugin execution)

## Automated Enforcement

Run `python3 scripts/audit-licenses.py` (also run by `scripts/check` and `.github/workflows/ci.yml`) to verify:

1. All workspace and standalone manifests declare `MIT OR Apache-2.0`.
2. Every resolved crate across the workspace and standalone mobile/fixture manifests uses an allowlisted permissive license (or `MPL-2.0` strictly for `uniffi*`).
3. Zero `MPL-2.0` crates are reachable from any core crate (`superbean-types`, `superbean-regex`, `superbean-syntax`, `superbean-booking`, `superbean-plugin`, `superbean-query`, `superbean-engine`, `superbean-api`, `superbean-cli`, `superbean-wasm`, `superbean-python`).
4. Every npm package in `packages/web/package-lock.json` uses an allowlisted permissive license (or `MPL-2.0` strictly for `pyodide`).

This document summarizes technical license metadata and does not constitute legal advice. When shipping binaries or packaged runtimes, include the license notices generated for the exact components you distribute.
