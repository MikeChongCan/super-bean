# Terms

Use these words in code, docs and commits.

| Term | Meaning |
|---|---|
| baseline | beancount 3.2.3 and beanquery 0.2.0, run as external programs to get the expected result |
| ledger | the entry file and all files it includes |
| directive | one dated entry: `open`, `balance`, a transaction, and so on |
| parsed posting | a posting as written; its number, currency or cost can be missing |
| booked posting | a posting after booking; nothing is missing |
| lot | units held at one cost, with a date and an optional label |
| weight | the amount a posting adds to the balance of its transaction |
| booking | lot matching and filling in missing amounts |
| pipeline | the ordered steps from files to snapshot |
| snapshot | the immutable result of one load |
| diagnostic | an error or warning with a stable code, a file and a line |
| native plugin | a plugin written in Rust, in this repository |
| Python plugin | a user's `.py` plugin, run by CPython (Pyodide on the web) |
| worker | the process, thread or Web Worker that runs Python plugins |
| compat package | our own Python package with the module name `beancount` |
| difference | a result that is not the same as the baseline; a bug unless `docs/SPEC.md` lists it |
