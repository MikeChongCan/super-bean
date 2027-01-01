# AGENTS.md

Read this file, `CONTEXT.md`, `docs/ARCHITECTURE.md`, and the relevant section of `docs/SPEC.md` before changing code.

## What This Is

`superbean` is a clean-room Rust implementation of the Beancount v3 ledger engine and BQL, dual-licensed under `MIT OR Apache-2.0`.
"Correct" means matching the directives, lots, balances, and diagnostic files and lines produced by external black-box runs of the baseline.

## Clean-Room & License Policy

`beancount` and `beanquery` are GPL-2.0. `rustledger` is GPL-3.0. All first-party code and tests in this repository must remain clean-room and permissively licensed (`MIT OR Apache-2.0`).

- Do not open, copy, or translate the implementation source of `beancount`, `beanquery`, or `rustledger`.
- Do not copy or translate their tests into this repository.
- You may read public user documentation, run the baseline binaries out-of-process, and run upstream tests unmodified against the compat package (downloaded into a temporary directory, never committed).
- Do not add GPL, AGPL, LGPL-only, or unexpected copyleft dependencies. Run `python3 scripts/audit-licenses.py` (enforced by `scripts/check` and CI) after changing dependencies or manifests.
- Optional `MPL-2.0` dependencies are strictly isolated to `uniffi*` (optional bindings in `crates/uniffi`) and `pyodide` (optional Web Python runtime in `packages/web`). Core Rust crates must never depend on `MPL-2.0` crates.

## Crates

| Crate | Job | Must Not |
| --- | --- | --- |
| `superbean-types` | Data types, decimal, diagnostics | Do I/O |
| `superbean-regex` | Shared Python-compatible regex engine | Exceed step/nesting bounds |
| `superbean-syntax` | Lossless parser, formatter | Judge whether a root account is valid (options can rename it) |
| `superbean-booking` | Lot matching, missing amounts, tolerance | Read files |
| `superbean-plugin` | Plugin trait and message protocol | Depend on `engine` |
| `superbean-query` | BQL | Depend on `engine` |
| `superbean-engine` | Includes, options, pipeline, validation | Read globals, environment, clock, or current directory |
| `superbean-api` | Single public interface | Contain ledger logic |
| `superbean-python` | Python workers and compat package | Be required by an app without Python |
| `superbean-uniffi`, `superbean-wasm`, `superbean-cli` | Thin layers on `api` | Contain ledger logic |

Keep changes to `superbean-types` and the root `Cargo.toml` serialized (one agent at a time).

## Rules That Are Easy to Break

1. Pipeline order: book, `documents`, user plugins, `pad`, `balance`, validate. `pad` runs **after** user plugins.
2. Re-sort directives after each plugin.
3. Parsed and booked postings are different types. Never represent a missing number as zero.
4. Preserve trailing zeros: `1.0` and `1.00` yield different tolerances. Never use floats or `rust_decimal`.
5. WASM is only for the web. iOS, Android, and desktop use native CPython.
6. When public docs and the baseline disagree, the baseline wins. Record the rule in `docs/SPEC.md`.
7. Never commit a real ledger. `private-ledgers/` is ignored by git.
8. The engine is a state machine: `step()` returns a request (file, directory list, exists, plugin) and stops. It never blocks, because the web cannot synchronously wait for another Worker.
9. Commit the result after each plugin so a later plugin that hangs or fails cannot lose it.

## Tests

Follow behavior-first development:

1. Behavior: a numbered rule in `docs/SPEC.md`, verified by running the baseline.
2. Scenario: a ledger in `tests/ledgers/<area>/<rule-id>*.bean` (given), one layer (`parse`, `book`, or `load`), and baseline JSON in `tests/expected` (then), with at least one good and one bad ledger per rule.
3. Run the test and confirm it fails for the expected reason.
4. Implement the smallest clean fix, see the test pass, and refactor while green.

Name Rust tests after the behavior with the rule number (for example `cost_1_merge_cost_is_an_error`). Add a failing scenario before fixing a bug.

- Expected results come from running the baseline, never from memory.
- Official upstream tests run unmodified against the compat package in a temporary directory and are never stored here.
- Run `tools/baseline/harvest.py` after parsing or booking changes.
- Do not weaken or skip tests to make them pass. Every skip requires a written reason in `tools/baseline/skips.txt`.

## Commands

Run:

```sh
scripts/check
```

It runs formatting, `python3 scripts/audit-licenses.py`, `scripts/test-ci-check`, Clippy (`-D warnings`), workspace Rust tests, baseline tool tests, and saved snapshot comparisons.

For individual Cargo commands, run `eval "$(scripts/python-env)"` first because `crates/python` requires the pinned CPython 3.15.3. Limit local builds to 6 jobs (`CARGO_BUILD_JOBS=6`) and use separate `CARGO_TARGET_DIR` paths when running parallel builds.
