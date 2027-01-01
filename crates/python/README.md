# Desktop Python Plugins

Uses the regular ABI of CPython 3.15.3 with PyO3 0.30.1. Only run trusted plugins. Plugins have the same OS permissions as the host application; file callbacks only restrict requests routed through the compat package, not direct Python file I/O.

## Build

Run from the repository root. `scripts/python-env` downloads and verifies the pinned CPython 3.15.3 toolchain for Apple Silicon macOS and Linux x86-64. CI uses the same script.

```sh
eval "$(scripts/python-env)"
cargo build --workspace --locked
cargo test --locked -p beancore-python -p beancore-plugin
```

Do not mix mismatched interpreter versions and shared libraries.

`cargo build -p beancore-api` and the default CLI do not require Python. Hosts enabling Python instantiate `beancore_python::Runner::new(worker_path, plugin_dirs, time_limit)` and pass it to `load`, using a separate `Runner` per concurrent load. Packaged distributions must include the worker binary, `libpython`, stdlib, and the `compat` directory. After relocating the bundle, set `BEANCORE_PYTHON_HOME` to the Python root, `BEANCORE_COMPAT` to the directory containing `beancount`, and configure the OS shared library search path.

## Lifecycle

- The first `Run` spawns a worker process. Plugins may come from `Request.files` or host-configured directories; `insert_pythonpath` collects ledger directories. Interpreter state and handles are released when the load ends.
- Every `Run` carries the last committed directives. Standard exceptions preserve in-place mutations made before the exception and return `LoadError`. Crashes, cancellations, or timeouts prevent the old worker from committing; the next `Run` spawns a fresh worker, replaces expired opaque handles with text, and resets module and `Decimal` state.
- Callers read merged stdout/stderr via `take_output`, retaining the first 1 MiB between reads while continuing to drain additional bytes. Desktop processes exchange [BCPL](../plugin/WIRE.md) frames over dedicated pipes.
- The [compat bridge](compat/BRIDGE.md) invokes the Rust engine inside the worker. A standalone extension is used when running the upstream test suite directly against test files. Because BCPL v1 `Contents` contains bytes without modification times, nested loads cannot reconstruct host file cache hashes.

## Verification

```sh
crates/python/official
cargo test -p beancore-python --locked --release --test desktop desktop_release_p95 -- --ignored --nocapture
cargo build --locked --release -p beancore-python -p beancore-conformance --features beancore-conformance/python
plugins="$(mktemp -d)"
uv pip install --python "$PYO3_PYTHON" --target "$plugins" --no-deps \
  beancount-interpolate==2.5.1 beancount-reds-plugins==0.4.0 \
  beancount-tb-plugins==0.1.0 beancount-plugin-utils==0.0.4 \
  python-dateutil==4.0.0 xxhash==4.1.0
export BEANCORE_PLUGIN_PATH="$PWD/tools/baseline:$plugins"
export BEANCORE_WORKER="$PWD/$CARGO_TARGET_DIR/release/beancore-worker"
cargo test -p beancore-conformance --locked --release --features python
tools/baseline/.venv/bin/python crates/conformance/generate_load.py \
  "$CARGO_TARGET_DIR/release/beancore-conformance" --mode plugin --count 500
```

Prepare the separate baseline environment per [tools/baseline/README.md](../../tools/baseline/README.md). Running the official upstream test suite requires `uv`, network access, and GnuPG. The script installs test dependencies into a temporary directory, loads the standalone extension, and runs `official.py` unmodified. That extension resolves Python symbols from the running interpreter and must not be loaded into a statically linked interpreter. See [skips.txt](../../tools/baseline/skips.txt) for documented exclusions.

The desktop benchmark runs 20 fresh processes timing first-transaction load, 10,000-transaction load without Python, and 10,000-transaction load with a plugin modifying narrations, reporting the 19th sorted value (P95).
