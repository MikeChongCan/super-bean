# @rockiestar/beancore

Browser and Node.js bindings for `beancore` (dual-licensed `MIT OR Apache-2.0`). Core WASM and the runtime dependency `ws` (`MIT`) are 100% permissive; optional Python plugin support bundles Pyodide (`MPL-2.0`).

Ledger amounts, prices, and BQL integers are returned as strings; line numbers, indices, page sizes, and byte offsets are JavaScript numbers.

## Build and Run

Requires Node 26, Rust 1.95, `wasm32-unknown-unknown`, and the pinned Python environment (`scripts/python-env`). Run from the repository root:

```sh
(cd tools/baseline && uv sync --locked)
cd packages/web
npm ci
npm run build
npm test
python3 -m http.server 8080 --bind 127.0.0.1 --directory dist
```

Open <http://127.0.0.1:8080/> and click **Open sample ledger**. After seeing **"Coffee (processed by plugin)"**, go offline, reload, and open the sample ledger again to verify Service Worker caching. You can also select a local folder containing `main.bean` (read-only; the example does not execute Python plugins from user-selected folders).

On Apple Silicon macOS, `build.sh` downloads and checksum-verifies `wasm-bindgen 0.2.131`; other hosts require that exact version on `PATH`. Optimization runs `wasm-opt -Oz` from Binaryen. Dependencies and integrity hashes are pinned in `package-lock.json`, and `xxhash` wheel checksums come from Pyodide 314.0.8's lock manifest.

Tests run against isolated headless Chromium (`node test/run.mjs --node`, `node test/run.mjs --browser`, and `npm run typecheck`).

## Loading and Querying

```ts
import { loadLedger, memorySource, applyEdit } from '@rockiestar/beancore'

const text = '2026-01-01 open Assets:Bank\n'
const files = memorySource({ 'main.bean': text })
const snapshot = await loadLedger({ files, entry: '/main.bean' })
try {
  console.log(await snapshot.errors(0, 100))
  console.log(await snapshot.directives(0, 100))
  console.log(await snapshot.balances(0, 100, undefined, true))
  console.log(await snapshot.unresolved(0, 100))
  console.log(await snapshot.prices(0, 100))
  console.log((await snapshot.query('SELECT account FROM #accounts')).text)
  const draft = await snapshot.editable(0)
  draft.date = '2026-01-02'
  const change = await snapshot.edit(0, { type: 'Replace', draft })
  console.log(change.filename, await applyEdit(text, change))
} finally {
  snapshot.close()
}
```

Snapshots are immutable. Pagination starts at `0` with optional max count (omitting reads all records). Always call `close()` when finished to release the engine worker. Ledger diagnostics appear in `errors()`; fatal failures reject the Promise.

`snapshot.unresolved` returns postings that still have missing fields after booking, including source file, line, and posting index. When `booked` is `true`, the lot has already updated inventory and only its price number is missing. Passing `true` as the fourth argument to `balances()` rolls child accounts into parents.

`snapshot.editable` reads the fields as written in the source file (`ParsedTransaction` preserves missing amounts). Snapshot indices follow booked order across included files; generated directives are not editable. Standalone `edit(text, index, operation)` indexes a single file in parse order (`Insert` and `Replace` require `draft`; `Delete` does not). `applyEdit` verifies the SHA-256 hash and returns updated text without performing disk I/O. Use `format(text)` to format ledger text.

## Files and Plugins

In browsers, pass `directorySource(await window.showDirectoryPicker())` from a user gesture, or implement a custom `FileSource` with async `read`, `list`, and `exists` (paths start at `/`, `list` returns immediate children only, `exists` does not read contents, and custom implementations must verify symlink targets stay within authorized roots).

```ts
const signal = new AbortController()
const snapshot = await loadLedger({
  entry: '/main.bean',
  files: memorySource({ 'main.bean': 'plugin "sample"\n2026-01-01 open Assets:Bank\n' }),
  plugins: {
    files: { 'sample.py': '__plugins__=["run"]\ndef run(entries, options):\n    return entries, []\n' },
    timeoutMs: 10000,
  },
  signal: signal.signal,
})
snapshot.close()
```

Only run trusted plugins. Omit `plugins` to disable Python. Paths under `plugins.files` are relative to the plugin directory and may include packages and pure-Python dependencies. Pass `packages: ['xxhash']` when `xxhash` is required. Pyodide starts lazily only when a ledger requests a Python plugin (default 30 s startup timeout, 10 s per plugin). Timeouts or `plugins.signal` terminate the worker while preserving the previous committed result; the top-level `signal` cancels the entire load. Module globals do not persist across restarted workers.

The Python worker uses the shared BCPL codec. `parser.parse_string` and `loader.load_file` run WASM inside the worker. Memory sources work without special headers; synchronous directory or custom-source callbacks from browser plugins require:

```http
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
```

Deploy `dist/` with its directory structure intact over HTTPS or `localhost` serving `.wasm` as `application/wasm`. The example `sw.js` verifies integrity digests and caches app assets in Cache API, caching Python assets only after the first plugin run (ledgers are never cached). Cache names include scope and asset digests so open tabs stay on their original version until closed. Node uses packaged assets directly.

## Verification Scope

Tests load every `.bean` file under `tests/ledgers` and compare against `tests/expected` (`load` mode), checking public fields, diagnostics, lots, balances, prices, and BQL results. Syntax recovery compares only the first syntax error location; unresolved fields are checked via `unresolved`. Opaque BQL directive objects compare by type, date, and identity fields. Parse and booking layers are checked separately by `beancore-conformance`.

Benchmarks create fresh engines for 10,000-transaction ledgers and report P95 across 20 runs. Python startup measures worker creation until compat package readiness (excluding plugin execution).
