# superbean CLI

Build with `cargo build -p superbean-cli --locked`. The examples below assume `superbean` is on your `PATH`. Run `superbean <command> --help` for full flags.

```sh
superbean example --seed 7 --start 2025-01-01 --end 2025-03-31 > sample.bean
superbean check sample.bean
superbean check --json sample.bean
superbean check --root . --root ../shared sample.bean
superbean format sample.bean
superbean format -i sample.bean
superbean query sample.bean 'select account, position'
superbean query -f csv -o result.csv sample.bean 'select account, position'
superbean doctor lex sample.bean
superbean doctor parse sample.bean
superbean doctor context sample.bean 9
superbean doctor missing-open sample.bean
```

- By default, files are read with the current user's filesystem permissions, including parent-directory includes. Pass one or more `--root DIR` flags to restrict authorized input directories. Real paths of the entry file, included files, documents, existing cache files, and existing format targets are checked against authorized roots. This does not sandbox Python plugins.
- `example` generates a deterministic ledger with opening balances, salary, rent, and expenses covering both start and end dates. Identical dates and seeds produce identical output.
- `check` validates a ledger. `-v` prints timings and `-a` enables `auto_accounts` and `implicit_prices`. Caching is off by default; `-C` disables it explicitly, and `--cache-filename` caches successful single-file checks (invalidated for external dependencies or auto plugins).
- `format` writes to stdout by default and reads stdin when given `-`. `-w` and `-W` set prefix and numeric widths; `-c` sets a 1-based currency column; `-o` writes to a file; `-i` formats multiple files in place. Output uses LF line endings. Writes go through a same-directory temporary file and atomically replace the target after verifying unchanged contents.
- `query` uses the local date. Omit the query string for interactive line-by-line BQL input (type `quit` to exit). `-q` hides load diagnostics, `-m` splits amount columns by currency, and `-f` selects `text`, `csv`, or `beancount` (for `PRINT`), defaulting from the output extension. With `-o`, all queries run before atomically replacing the target; ledger inputs cannot be overwritten.
- `doctor lex` prints lexer tokens. `parse` prints parsed directives and diagnostics. `context` shows the directive at a line with before/after balances (also accepts `file:line`). `missing-open` prints missing `open` directives.

Closed stdout pipes exit quietly with status `141`. Success returns `0`, check errors or query failures return `1`, and usage errors return `2`. Matching the baseline, `query` can succeed despite ledger diagnostics, and missing files in `format` return `2`.

## Python Plugins

Default builds report a diagnostic when a ledger requests a Python plugin. Enable Python only for trusted ledgers because plugins can execute arbitrary native code.

Build with pinned CPython 3.15.3:

```sh
cargo build -p superbean-python -p superbean-cli --features superbean-cli/python
```

Place `superbean-worker` alongside `superbean`. To import plugins from the ledger's own directory, add `option "insert_pythonpath" "TRUE"` to the ledger. Each plugin invocation has a 30-second timeout.
