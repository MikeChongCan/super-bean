# Python worker bridge

`beancount._bridge` sends JSON requests to `_superbean.dispatch`. The desktop
worker binds it with PyO3 and forwards file requests over BCPL. For the official
suite, the standalone extension reads local files. The Pyodide adapter
binds the same operations to the local WASM instance. When the binding is absent,
an operation raises `Disconnected` with `bridge not connected: <operation>`.
Unsupported helpers outside this contract raise `NotImplementedError` with the
qualified Python name.

## Calls

| Python signature | Result | Meaning |
| --- | --- | --- |
| `parse(source, *, file: bool, **options)` | `tuple[list[Directive], list[BeancountError], dict]` | Parse a single path or binary stream when file is true, otherwise a string or bytes. Keep MISSING and CostSpec. No includes. |
| `load(source, *, file: bool, **options)` | `tuple[list[Directive], list[BeancountError], dict]` | Load a path or ledger text. For a batch, source is a list of (source, file) pairs. Run the pipeline. |
| `book(entries, options_map, initial_balances=None, *, methods=None)` | `tuple[list[Directive], list[BeancountError]]` | Book a whole list of parsed entries. Optional mappings are account to Inventory and account to Booking. |
| `run(name: str, *args, **kwargs)` | See below | Dispatch an allowlisted operation by its full Python name. |

The triples contain entries, diagnostics and the options map in that order.
A diagnostic exposes source, message and entry. Preserve source filenames and
line numbers, mutable metadata, Decimal scale, dates, sets and record types.
Store plugin objects that have no wire type as handles for the current load.
Keep the Python callbacks in the worker. Resolve paths through the host file
provider. The optional pickle cache helper is for trusted local files only.
It is disabled on import.

Parser options include report_filename, report_firstline, encoding, debug
and a low-level builder. Loader options include encoding, encrypted, dedent,
log_timings, log_errors and extra_validations. Apply the default pipeline in
the order book, documents, user plugins, pad, balance, validation. Sort after
each plugin and save its result before invoking the next plugin.

## Named operations

All names below start with `beancount.`. The wrapper in the named module
defines argument order and defaults. No arbitrary module lookup is required.

| Name after prefix | Arguments | Result |
| --- | --- | --- |
| `parser.lexer.lex_iter`, `parser.lexer.lex_iter_string` | file or text, builder, optional lexer keywords | iterator of (token name, line, bytes, value) |
| `loader.run_transformations` | entries, parse errors, options map, timing callback | (entries, errors) |
| `ops.documents.find_documents` | directory, input filename, optional accounts, strict | (Document list, errors) |
| `ops.documents.process_documents`, `ops.documents.verify_document_files_exist`, `ops.pad.pad`, `ops.balance.check` | entries, options map | (entries, errors) |
| `ops.validation.validate_{open_close,active_accounts,currency_constraints,duplicate_balances,duplicate_commodities,documents_paths,check_transaction_balances}` | entries, options map | list of errors |
| `plugins.<module>.<function>` | entries, options map, configuration if present | (entries, errors) |

The Python implementations of check_average_cost, check_commodity, commodity_attr
and onecommodity can run without the bridge. Other plugin operations require it.

The 16 single-plugin modules declare the function name in `__plugins__`.
The two groups, auto and pedantic, expose ordered callables from those
modules. An empty configuration string is a supplied value. Native code
must distinguish it from None.

## Verification

Run from the repository root after syncing the pinned baseline environment.

```sh
cd crates/python/compat
python3.14 -S -m unittest discover tests
python3.15 -S -m unittest discover tests
python3.14 tests/differential.py
python3.15 tests/differential.py
cd ../../..
PYO3_PYTHON=/absolute/path/to/python3.15 crates/python/official
```

The last command builds the standalone extension and runs the upstream suite on
CPython 3.15.3. See `tools/baseline/skips.txt` for the test exclusions and their
reasons.
