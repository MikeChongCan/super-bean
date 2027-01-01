# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in `beancore`, please report it privately via GitHub Security Advisories on [`MikeChongCan/super-bean`](https://github.com/MikeChongCan/super-bean/security/advisories/new) rather than opening a public issue.

## Security Model & Known Boundaries

- **Trusted plugins only**: Native Python plugin execution (desktop CLI, Apple, and Android) is **not sandboxed**. Plugins run with the same operating system, filesystem, and network permissions as the host application.
- **Root restrictions**: Host `--root` flags and `FileSource` root checks apply to ledger reads, includes, document checks, and compat-bridge requests. They cannot restrict direct Python `open()`, subprocess execution, or network calls.
- **Core-only embedding**: If you process untrusted ledgers, use the core Rust engine (`beancore-api` without a Python runner), the standalone core CLI (`beancore-cli-*`), or the core Apple (`Beancore`) / Android (`beancore-core`) libraries.
- **Release verification**: Published Canary and tagged releases include `SHA256SUMS.txt` and GitHub Actions SLSA build provenance attestations (`gh attestation verify <file> --repo MikeChongCan/super-bean`).
- **Private ledgers**: Never include real financial data in issues, pull requests, or security reports.
