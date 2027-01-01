# Contributing

Thank you for contributing to `superbean`.

## Clean-Room & License Policy (Required)

`superbean` is dual-licensed under **MIT OR Apache-2.0**. To keep the project permissively licensed and embeddable in any open-source or commercial software:

- **Do not** open, copy, paste, or translate implementation code or test suites from `beancount` (GPL-2.0), `beanquery` (GPL-2.0), or `rustledger` (GPL-3.0).
- Derive behavior strictly from public documentation and external black-box runs of the baseline binaries.
- Never add GPL, AGPL, LGPL-only, or unexpected copyleft dependencies. Optional `MPL-2.0` dependencies remain strictly isolated to `uniffi*` (`crates/uniffi`) and `pyodide` (`packages/web`).
- Run `python3 scripts/audit-licenses.py` after any dependency or manifest change.

## Development Workflow

1. Read [AGENTS.md](AGENTS.md), [CONTEXT.md](CONTEXT.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and the relevant section of [docs/SPEC.md](docs/SPEC.md).
2. Add or update a numbered rule and good/bad fixture pair under `tests/ledgers/` and `tests/expected/` before changing ledger semantics.
3. Run checks before opening a pull request:
   - `cargo fmt --all --check`
   - `python3 scripts/audit-licenses.py`
   - `python3 scripts/check-version.py`
   - `cargo clippy --workspace --all-targets --locked -- -D warnings`
   - `cargo test --workspace --locked`
   - Or run `scripts/check` (which also executes `scripts/test-ci-check` and `tools/baseline` checks).
4. Never commit personal or real financial ledgers. Keep local files inside `private-ledgers/` (gitignored).

## Versioning & Releases

- Every non-documentation commit merged to `main` automatically updates the rolling **`canary`** pre-release after CI passes.
- Tagged **`vX.Y.Z`** releases (or `vX.Y.Z-rc.N` pre-releases) must point to a commit on `main`. Use `python3 scripts/bump-version.py <version>`, add a `## [<version>]` entry to [CHANGELOG.md](CHANGELOG.md), commit to `main`, and push the tag.
