# Native Device Conformance Fixtures

This standalone Cargo project is for QA and conformance testing only. Release libraries and sample apps use their own manifests.

It produces the same UniFFI library name as the release build while adding `runFixtures(root, runner)` and `checkMobilePrestart(holder, runner)`. The latter verifies that loads without Python plugins release the host and that a busy prestart retries cleanly when the first Python plugin runs.

## Staging Test Data

Run from the repository root (requires Python 3.12+):

```sh
crates/uniffi/fixtures/stage.sh target/mobile/qa-data \
  --xxhash-source target/mobile/qa-native
```

The script copies `tests/ledgers` and `tests/expected` and downloads third-party test plugins and their dependencies from `tools/baseline/uv.lock`, verifying SHA-256 digests. Copy `qa-data` into the test app keeping `ledgers/`, `expected/`, and `plugins/` intact, and pass `qa-data/plugins` as the extra import directory for the Python worker. Keep third-party QA plugins strictly in test builds, never in release distributions.

Compile `xxhash` against the target CPython 3.15 headers using `xxhash-4.1.0/src/_xxhash.c` and `xxhash-4.1.0/deps/xxhash/xxhash.c` with `-I.../deps/xxhash`:

- **Android**: Link against `libpython3.15.so` with `-Wl,-z,max-page-size=16384` and place `_xxhash.so` under `qa-data/plugins/xxhash/`.
- **iOS**: Optionally link statically and register `PyImport_AppendInittab("xxhash._xxhash", PyInit__xxhash)` before initializing Python.
- **macOS desktop**: Compile with `-shared -fPIC -undefined dynamic_lookup` and place `_xxhash.so` under `qa-data/plugins/xxhash/`.

## Running

Call `runFixtures` on a background thread with the absolute path to `qa-data` and the test app's native Python runner. It returns JSON; the run passes only when `failures` is empty. The report covers ledger count, comparison count, BQL query count, load duration for each external plugin ledger, and 10,000-transaction load duration (in milliseconds).

Normalization rules:

- Regular diagnostics drop `message` while retaining class, file, line, order, and count.
- Syntax errors compare the first syntax error's class, file, line, and retained directives.
- Ordered BQL queries compare in order; unordered queries compare as multisets retaining duplicates.
- Each entry in `failures` records ledger, mode, first differing JSON Pointer, and up to 240 characters from each side.

To run locally on desktop:

```sh
eval "$(scripts/python-env)"
export SUPERBEAN_QA_FIXTURES="$PWD/target/mobile/qa-data"
export SUPERBEAN_WORKER="$PWD/target/release/superbean-worker"
cargo run --locked --manifest-path crates/uniffi/fixtures/Cargo.toml --example desktop
```

Use separate `CARGO_TARGET_DIR` values for the root workspace and this manifest. On macOS, add CPython's `lib/` directory to `DYLD_LIBRARY_PATH`. Optionally set `SUPERBEAN_QA_REPORT` to write the JSON report to disk.
