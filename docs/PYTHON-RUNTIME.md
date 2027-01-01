# Python Runtime Architecture

This document summarizes how `superbean` embeds optional Python plugin execution across desktop, Apple (iOS/macOS), Android, and Web/Node targets. Core ledger loading, booking, validation, formatting, editing, and BQL querying do not require Python.

## Runtime Matrix

| Platform | Python Runtime | Isolation Model | Default Deadline | Timeout Recovery |
| --- | --- | --- | --- | --- |
| Desktop CLI & Rust | CPython 3.15.3 (`python-build-standalone`) via PyO3 0.30.1 | Dedicated child process (`superbean-worker`) communicating over pipes using BCPL | 30 s per plugin | Kill worker process; preserve last committed plugin result; spawn fresh worker on next run |
| iOS & macOS (`SuperbeanWithPython`) | CPython 3.15.3 (python.org iOS XCFramework / standalone macOS framework) | Dedicated interpreter thread in-process | 1.5 s per plugin | Cooperative `sys.settrace` stop (100 ms stop grace); if thread stays blocked in C, discard late result and disable Python until app restart; 10 s reset budget after clean stop |
| Android (`superbean-python`) | CPython 3.15.3 (`arm64-v8a`) with compiled `_decimal` and precompiled stdlib ZIP | Separate `:superbean_python` Android `Service` process over two pipes | 5 s per plugin | Kill service process and restart on next load; last committed plugin result is preserved |
| Web & Node (`packages/web`) | Pyodide 314.0.8 (Python 3.14) in Web Worker / Worker thread | Dedicated worker exchanging BCPL messages (optional `xxhash` wheel) | 30 s startup, 10 s per plugin | Terminate worker; preserve last committed plugin result; next plugin starts a fresh worker |

## Key Design Decisions

### Prestart and Lazy Setup

- When the entry ledger declares a Python plugin, the engine starts the worker immediately after parsing the entry file, overlapping interpreter startup with reading `include` files and booking.
- Callers that know Python plugins will be used can opt into earlier startup with `Request::prestart_python`, `Loader.prestartPython()`, or `prestartPython: true` in Swift/Kotlin.
- Final plugin search paths (`insert_pythonpath`) are sent only after all included files have been read.
- Mobile hosts serve one load at a time (`MOBILE-19`). If a host is busy during prestart, prestart is treated as deferred and retried when the first Python plugin actually runs. A load with no Python plugins still releases the prestarted host cleanly.

### Direct PyO3 Object Construction

- Native workers construct compat package `namedtuple` objects directly via PyO3 rather than round-tripping through JSON.
- Numbers and amounts are cached by raw decimal string so values like `1.0`, `1.00`, and `-0.00` never lose trailing zeros or sign.
- Unmodified transactions reuse strong references; changed posting metadata, duplicated lists, subclasses, reordered postings, or new entries fall back to full encoding.
- Each plugin commits independently over BCPL so failures or timeouts roll back only the offending plugin.
- Large requests temporarily raise the Python GC threshold during decoding and restore the previous threshold on return (preserving any threshold explicitly set by the plugin).
- The Web worker (Pyodide) continues to use the JSON BCPL codec.

### Android Runtime Optimizations

- Package the Python standard library (excluding `test/`) as a precompiled bytecode ZIP so cold installs copy and import a single archive.
- Compile and ship the C `_decimal` extension matching the exact CPython 3.15.3 ABI; fail loudly at startup if `_decimal` is missing instead of silently falling back to `_pydecimal`.
- Bind the worker service with `BIND_IMPORTANT` only while a foreground plugin call is active so the OS schedules it with foreground CPU access; unbind immediately after the reply arrives.
- Build all Android shared libraries and APKs with 16 KB ELF page alignment (`-Wl,-z,max-page-size=16384`) and verify with `zipalign -c -P 16 4`.

### Cooperative Cancellation on Apple Platforms

- Apple platforms prohibit spawning arbitrary worker subprocesses on iOS, so Python runs on a dedicated thread.
- Trace callbacks read the cancellation flag directly without blocking on host locks, allowing pure-Python loops to abort promptly on timeout or task cancellation.
- Long-running C calls cannot be forcibly interrupted safely. Once a plugin deadline expires, the host stops waiting, preserves the prior committed result, waits up to 100 ms for the thread to stop, and disables Python until process restart if it has not stopped.
- After a clean stop, the host uses a separate 10 s reset budget to clear module state, decimal context, and random state before the next load.
- The built-in compat package is imported during startup; user plugin imports and execution remain bounded by the per-plugin deadline.

## Security Model

- Only run trusted plugins. Native Python executes with the same OS permissions as the host application.
- Host file-source root restrictions apply only to requests routed through the compat bridge, not to direct Python `open()`, subprocess, or network calls.
- Sample apps enable Python only for bundled example ledgers and load user-selected folders with the core engine only.
- On macOS, code-sign the host binary, `libpython`, and all bundled extensions with the same signing identity so default library validation succeeds.

## Related Documentation

- [Desktop Python Worker](../crates/python/README.md)
- [Desktop Verification Notes](../crates/python/CHECKS.md)
- [Mobile Worker README](../crates/uniffi/mobile/README.md)
- [Native Device Conformance Fixtures](../crates/uniffi/fixtures/README.md)
- [Apple Package Guide](../packages/apple/README.md)
- [Android Package Guide](../packages/android/README.md)
- [Web Package Guide](../packages/web/README.md)
