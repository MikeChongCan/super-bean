# Mobile Python Worker

Core libraries do not depend on this crate. Platform packages link its static library and `mobile.h`, passing only trusted paths and BCPL messages. Apps and plugins share the same OS permissions—do not run untrusted plugins.

When the entry file declares a Python plugin, the worker starts immediately after parsing the entry file, overlapping with reading includes and booking. When callers know Python will be needed, they can call UniFFI `Loader.prestartPython()` (or pass `prestartPython: true` to Swift `LedgerFolder.load` / Kotlin `AndroidLedger.load`) to start even before reading the entry file.

Custom UniFFI runners must implement `prestart`, returning immediately after initiating startup. `beginLoad` receives the final search paths after all includes are read. After a successful prestart, `endLoad` is called even if no Python plugin executes.

- **Apple** (`python,apple-core`): One static library contains both UniFFI and the Python interface and accepts one active load at a time. Call `bc_prestart` + `bc_wait_ready` or `bc_begin`, followed by `bc_end` once (also call `bc_end` if cancelled after prestart). Failed readiness waits release the load automatically. Polling never waits on the GIL. After a deadline expires, late results are discarded and Python is disabled until restart if the thread does not stop within 100 ms (C calls may keep running).
- **Android** (`python`): Call `bc_serve` in the worker process with read/write file descriptors. Each frame starts with a 4-byte big-endian length. The host owns deadlines and process termination.
- **Fixtures** (`python,fixtures`): Resets random seeds per load to match the baseline. Apple QA builds use a dedicated UniFFI interface. Third-party plugins are downloaded only during QA staging.
- **Relocation test**: Desktop relocation, signing, and kill tests live in `tests/desktop/desktop`.

Run unit tests from the repository root:

```sh
eval "$(scripts/python-env)"
export CARGO_TARGET_DIR="$PWD/target/mobile" CARGO_BUILD_JOBS=6
export DYLD_LIBRARY_PATH="${PYO3_PYTHON%/bin/python3}/lib"
cargo test --locked --manifest-path crates/uniffi/mobile/Cargo.toml --features python
```

After staging fixtures per [crates/uniffi/fixtures/README.md](../fixtures/README.md):

```sh
cargo run --release --locked --manifest-path crates/uniffi/mobile/Cargo.toml \
  --features python,fixtures --example apple-fixtures -- "$PWD/target/mobile/qa-data" \
  > target/mobile/mac.json
jq -e '.failures == []' target/mobile/mac.json
```

## Concurrency Stress Test (macOS)

Runs three concurrent processes alongside a CPU burner, rotating CPython hash seeds and ledger order while keeping plugin order within each ledger and comparing every run against baseline snapshots without retries:

```sh
python3 crates/uniffi/mobile/tests/stress.py "$CARGO_TARGET_DIR/release/examples/apple-fixtures" \
  "$PWD/target/mobile/qa-data" "$CARGO_TARGET_DIR/stress" --count 200
```

After a clean plugin reply, interpreter reset uses the 10 s startup budget; only interrupting an in-flight call uses the 100 ms stop grace. Trace callbacks read the cancellation flag directly without waiting for the host lock. Pure-Python loops stop promptly; C calls stop once they return.
