# BQL Verification Notes

Verified against external black-box runs of Beancount 3.2.3 and beanquery 0.2.0 using only public interfaces and CLI tools.

## Interface

- `execute(sql, entries, options, today)` accepts sorted booked directives and never reads the system clock.
- `execute_with` accepts a reusable `Ledger` backed by `superbean-booking`'s `PriceMap` and period functions.
- `Output.columns` preserves column names and static types; `Output.rows` preserves typed values. Pass the ledger `DisplayContext` when rendering `text` or `csv`. Diagnostic offsets are UTF-8 byte offsets into the query string.
- Queries are read-only; stateful statements (`CREATE TABLE`, `INSERT INTO`) are out of scope. Known differences for regexes, date parsing, set ordering, and input limits are documented in [docs/SPEC.md](../../docs/SPEC.md).

## Coverage Summary

- 32 good/bad fixture ledgers covering 145 queries matched baseline JSON snapshots (column names, static types, row values, and error classes; unordered rows sorted as multisets).
- Text and CSV rendering verified byte-for-byte across 19 queries (38 outputs) in `tests/render.rs`.
- Differential generation (seed 42, 122 synthetic ledgers, 20,000 queries, 4,474 distinct SQL strings) produced 0 differences across all 116 cataloged signatures plus `coalesce` (18,318 `ok`, 1,097 `CompilationError`, 244 `ParseError`, 219 `ValueError`, 122 `PatternError`).
- Negative control (temporarily incrementing `count` by 2) caught 459 differences across the 20,000-query corpus.
- Release benchmark (`select account,sum(number),count(*) where number > 0 group by account` over 50,000 transactions / 100,000 postings, 20 runs): median 15.80 ms, P95 18.73 ms, max 19.55 ms (target < 200 ms).
- Full query fuzz target (ASan, 61 s): 197,928 executions with 0 crashes or timeouts.

## Reproduction

Run from the repository root after setting up `tools/baseline` per [tools/baseline/README.md](../../tools/baseline/README.md):

```sh
export CARGO_BUILD_JOBS=6 CARGO_TARGET_DIR=target/query
mkdir -p target/query
tools/baseline/.venv/bin/python tools/baseline/gen_bql.py --seed 42 --count 20000 \
  >target/query/generated.jsonl 2>target/query/counts.log
cargo test --release --locked -p superbean-query --test baseline -- \
  --include-ignored --nocapture --test-threads=1 <target/query/generated.jsonl
cargo test --locked -p superbean-query
mkdir -p target/query/corpus
tools/baseline/.venv/bin/python - <<'PY'
import json
from pathlib import Path
for path in Path("tests/expected/bql").glob("*.json"):
    for i, query in enumerate(json.loads(path.read_text())["load"]["queries"]):
        Path("target/query/corpus", f"{path.stem}-{i}").write_text(query["sql"])
PY
cargo +nightly-2026-08-21 fuzz run --fuzz-dir crates/query/fuzz query target/query/corpus \
  -- -max_total_time=60 -timeout=10 -max_len=4096
```
