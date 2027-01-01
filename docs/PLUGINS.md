# Python Plugins

Only run plugins you trust. Always inspect a ledger's `plugin` and `include` directives as well. Native Python has no sandbox: plugins run with the same permissions as the host application. Folder pickers restrict only file requests routed through the file source bridge; they cannot stop Python from opening files or accessing the network directly. Timeouts and cancellation cannot undo side effects a plugin has already performed.

## Writing a Plugin

Save the following as `mark.py`. Entry functions receive `(entries, options)` and return `(entries, errors)`. When the ledger provides a configuration string, the function receives it as a third argument. This example appends a suffix to transaction narrations:

```python
from beancount.core.data import Transaction

__plugins__ = ["mark"]

def mark(entries, options, suffix="OK"):
    result = []
    for entry in entries:
        if isinstance(entry, Transaction):
            entry = entry._replace(narration=entry.narration + " · " + suffix)
        result.append(entry)
    return result, []
```

Save the following ledger as `main.bean`:

```beancount
plugin "mark" "checked"
2026-01-01 open Assets:Cash USD
2026-01-01 open Equity:Opening USD
2026-01-02 * "Opening balance"
  Assets:Cash  20.00 USD
  Equity:Opening
```

After loading, `SELECT narration FROM #transactions` returns `"Opening balance · checked"`. The source file is never modified. Use `Decimal` for amounts to preserve trailing zeros, update named tuples with `_replace`, and mutate metadata dicts in place when needed. Standard exceptions may preserve in-place mutations made before the exception was raised.

## Running on Each Platform

**Desktop CLI** — Use a [Python-enabled desktop archive](../packages/desktop/README.md) with both binaries in the same trusted directory. Add `option "insert_pythonpath" "TRUE"` before the first line of the ledger to import modules from the ledger's directory. Use `.\superbean.exe` on Windows.

```sh
./superbean check /path/main.bean
./superbean query /path/main.bean "SELECT narration FROM #transactions"
```

From source, set up Python per [crates/python/README.md](../crates/python/README.md), then run `cargo build --locked -p superbean-cli -p superbean-python --features superbean-cli/python`, keeping `superbean-worker` alongside `superbean`.

**iOS and macOS Apps** — Use `SuperbeanWithPython` and the install script described in [packages/apple/README.md](../packages/apple/README.md). Add `mark.py` to your app bundle resources. Assuming `folder` is an authorized `LedgerFolder` and `entry` is the URL of `main.bean`:

```swift
let runner = try PythonPlugins(moduleDirectory: Bundle.main.resourceURL!,
                               deadlineMilliseconds: 1500)
let snapshot = try await folder.load(entry: entry, runner: runner)
let errors = try await snapshot.diagnostics(start: 0, count: 100)
let table = try await snapshot.query("SELECT narration FROM #transactions", today: "2026-01-02")
```

**Android** — Add both AARs per [packages/android/README.md](../packages/android/README.md). Copy `mark.py` into private app storage (`pluginDir`), provide ledger files via `LocalFileSource` or `SafFileSource`, and call from a coroutine:

```kotlin
val runner = PythonRunner(context, pluginDir, timeoutMs = 5000L)
AndroidLedger.load("/ledger/main.bean", source, runner).use { ledger ->
    check(ledger.errors().isEmpty())
    val table = ledger.query("SELECT narration FROM #transactions", "2026-01-02")
    println(table.text)
}
```

**Browser and Node** — Build per [packages/web/README.md](../packages/web/README.md). Read both files as UTF-8 strings into `ledgerText` and `pluginText`:

```js
import { loadLedger, memorySource } from './dist/index.js'

const snapshot = await loadLedger({
  entry: '/main.bean',
  files: memorySource({ 'main.bean': ledgerText }),
  plugins: { files: { 'mark.py': pluginText }, timeoutMs: 10000 },
})
try {
  console.log(await snapshot.errors())
  console.log((await snapshot.query('SELECT narration FROM #transactions')).text)
} finally {
  snapshot.close()
}
```

## Limits and Recovery

- Core packages run standalone. When a ledger requests a Python plugin without a runner, inspect the diagnostics. Sample apps enable Python only for bundled example ledgers.
- Native targets use CPython 3.15.3; Web uses Pyodide's Python 3.14. The compatibility package implements the subset documented in [BRIDGE.md](../crates/python/compat/BRIDGE.md). Bundle pure-Python dependencies alongside plugins. Native extensions must match the target platform and interpreter ABI (or be provided as a Pyodide package on Web).
- Pipeline order: book, `documents`, user plugins, `pad`, `balance`, validate. Results are re-sorted and checkpointed after each plugin. Module state and opaque object handles do not persist across loads.
- Desktop CLI defaults to 30 s per plugin. Android defaults to 5 s with at most one active Python worker process; timeouts terminate the worker and restart cleanly on the next load.
- Apple apps use a dedicated thread defaulting to 1.5 s per plugin. Pure-Python loops stop cooperatively via trace hooks; blocked C calls cannot be forcibly interrupted. If a thread does not stop within 100 ms after timeout or cancellation, Python is disabled until app restart. Clean stops get up to 10 s to reset interpreter state. Built-in compat imports run at startup; user plugin imports and execution are charged to the plugin deadline.
- Web defaults to 30 s startup and 10 s per plugin. Timeouts terminate the Python Worker while retaining the previous committed result. The top-level `signal` cancels the entire load. See the Web README for the COOP/COEP headers required for synchronous browser file callbacks.
