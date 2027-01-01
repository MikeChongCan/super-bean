# Architecture

`superbean` is a clean-room Rust implementation of the Beancount v3 ledger engine and BQL query engine, designed to be embedded across Rust, CLI, desktop, Apple (iOS/macOS), Android, and Web/Node applications under `MIT OR Apache-2.0`.

## Crate Graph

```text
  superbean-uniffi     superbean-wasm     superbean-cli
          +-----------------+-----------------+
                            |
                       superbean-api
                       +----+----+
                       |         |
               superbean-engine  superbean-query
                 +-----+-----+     |
                 |     |     |     |
    superbean-syntax  booking  plugin
                 +-----+-----+
                       |
                 superbean-types
```

`superbean-regex` provides Python-compatible regular expression matching shared by `superbean-query` and `superbean-engine`. `superbean-python` implements the plugin runner interface over native CPython and the `beancount` compatibility package.

| Crate | Responsibility | Key Constraint |
| --- | --- | --- |
| `superbean-types` | Core data types, exact decimal, options, diagnostics | No I/O |
| `superbean-regex` | Shared Python-compatible regex engine | Bounded steps and nesting |
| `superbean-syntax` | Lossless parser, formatter, source-range edits | Does not judge account root validity (options can rename roots) |
| `superbean-booking` | Lot matching, missing amount interpolation, tolerances, price map, realization, summarization | Does not read files |
| `superbean-plugin` | Plugin runner trait and BCPL message protocol | Does not depend on `superbean-engine` |
| `superbean-query` | Read-only BQL parser, compiler, evaluator, and renderer | Does not depend on `superbean-engine` |
| `superbean-engine` | Includes, options, pipeline, validation, native plugins | Does not read globals, environment variables, clock, or current directory |
| `superbean-api` | Single public facade for hosts and bindings | Contains no ledger logic |
| `superbean-python` | Desktop CPython worker and `beancount` compat package | Optional; not required by hosts without Python |
| `superbean-uniffi` | Swift, Kotlin, and Python bindings (optional `MPL-2.0` UniFFI layer) | Thin layer over `superbean-api` |
| `superbean-wasm` | Browser and Node WASM bindings | Thin layer over `superbean-api` |
| `superbean-cli` | `check`, `format`, `query`, `doctor`, and `example` commands | Thin layer over `superbean-api` |

## Pausable State-Machine Engine

`superbean-engine` never reads files or blocks waiting for a plugin worker. Instead, `Load::step()` yields a request and returns immediately:

```text
step() -> ReadFile | ListDir | Exists | RunPlugin | Done(Snapshot) | Failed(Error)
```

The host satisfies the request and calls `step()` again. This lets native platforms run a blocking loop on a background thread while browsers drive the exact same engine with `async`/`await` without deadlocking a Web Worker.

## Pipeline Order

Default processing mode (`plugin_processing_mode = "default"`):

```text
read files -> parse -> merge includes -> sort -> book
  -> documents -> user plugins (sort & checkpoint after each)
  -> pad -> balance -> validate -> immutable snapshot
```

In `raw` mode, `documents`, `pad`, and `balance` are skipped unless explicitly declared as plugins or the caller opts into `Request::with_required_validation()`.

## Core Invariants

1. **Exact decimal representation**: Arbitrary-precision signed coefficient and exponent that preserves trailing zeros (`1.0` and `1.00` produce different tolerances). Never uses floating point or `rust_decimal`.
2. **Distinct parsed and booked types**: Missing numbers or currencies on parsed postings are explicitly represented, never coerced to zero.
3. **No ambient state**: Entry path, authorized roots, `today`, and plugin runners are passed explicitly into every load/query.
4. **Checkpointed plugin execution**: Directives are re-sorted and committed after each plugin, so a crash or timeout in a later plugin never loses earlier committed results.
5. **Opaque object handles**: Non-wire Python objects placed in metadata remain in the plugin worker behind opaque handles valid only for the current load; snapshots record their string representation.
6. **Lossless editing**: Edits target unique parsed source byte ranges and carry the original file's SHA-256 hash so callers can detect concurrent modifications before writing.
7. **Deterministic safety bounds**: Account depth/byte limits, container nesting limits, regex step limits, and query nesting limits protect hosts from pathological inputs.

## Packaging Targets

- **Rust library**: Depend directly on `superbean-api` (100% permissive).
- **CLI & Desktop**: Standalone `superbean` binary plus optional `superbean-worker`, Python wheel, and Kotlin/JVM JAR (`packages/desktop/README.md`).
- **Apple (iOS & macOS)**: Local Swift package with `Superbean` (core) and `SuperbeanWithPython` products (`packages/apple/README.md`).
- **Android**: `superbean-core` (`arm64-v8a`, `x86_64`) and optional `superbean-python` (`arm64-v8a`) AARs (`packages/android/README.md`).
- **Web & Node**: WASM package with optional Pyodide Python plugin worker (`packages/web/README.md`).
