# Changelog

All notable changes to `beancore` (`MikeChongCan/super-bean`) are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and Semantic Versioning. Release workflows extract the matching `## [X.Y.Z]` section when publishing tagged releases.

## [Unreleased]

### Added
- Multi-platform GitHub-hosted CI covering license auditing, version alignment, Python-free core crate tests (Linux, macOS, Windows), full workspace tests with Clippy, baseline conformance snapshots, Web WASM smoke tests, and Apple SwiftPM core tests.
- Reusable release artifact pipeline publishing standalone core CLI binaries, Python-enabled desktop bundles, Python wheels, Kotlin/JVM JAR, Apple XCFrameworks (`BeancoreFFI`, `BeancorePythonFFI`, `Python`) with SwiftPM checksums, release-only Android Maven AARs (excluding QA fixtures), and Web WASM bundles.
- Automated `canary` rolling pre-release on every non-documentation commit to `main` and immutable `vX.Y.Z` stable/RC releases with `SHA256SUMS.txt` and SLSA build provenance attestations.
- Repository governance docs (`CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`) and `.github/dependabot.yml`.

## [0.1.1] - 2027-01-01

### Added
- Initial clean-room open-source release dual-licensed under `MIT OR Apache-2.0`.
- Complete Rust ledger engine matching external black-box runs of Beancount 3.2.3 and beanquery 0.2.0 across parsing, booking, validation, formatting, SHA-256-guarded editing, BQL querying, and built-in native plugins.
- Optional Python plugin execution across Desktop (CPython 3.15.3), Apple iOS/macOS, Android (`:beancore_python` service with 16 KB ELF alignment), and Web/Node (Pyodide).
- Automated license firewall (`scripts/audit-licenses.py`) enforcing permissive dependencies across all core crates and isolating `MPL-2.0` strictly to optional `uniffi*` and `pyodide`.
