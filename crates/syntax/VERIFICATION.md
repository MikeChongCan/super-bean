# Syntax Verification Notes

Verified against external black-box runs of Beancount 3.2.3 using only public interfaces and CLI tools. No upstream implementation source or tests were read.

## Reproduction

Run from the repository root into an empty temporary directory:

```sh
export CARGO_TARGET_DIR="$PWD/target/syntax" CARGO_BUILD_JOBS=6
cargo build --release --locked -p superbean-conformance
cargo test --locked -p superbean-syntax -p superbean-conformance
cargo run --release --locked -p superbean-syntax --example throughput
dir=$(mktemp -d)
cd tools/baseline
uv sync --locked
.venv/bin/python gen_syntax.py 42 --count 20000 --output "$dir" --baseline-counts > "$dir/counts.json"
.venv/bin/python compare.py "$CARGO_TARGET_DIR/release/superbean-conformance" --mode parse "$dir"/*.bean
cd ../../crates/syntax
for t in parse format; do
    mkdir -p "fuzz/corpus/$t"
    cp ../../tests/ledgers/syntax/*.bean "fuzz/corpus/$t/"
    cargo +nightly-2026-08-21 fuzz run "$t" -- -max_total_time=60 -timeout=10
done
```

## Results

- [coverage.json](coverage.json) records 247 generation counters and diagnostic totals.
- Seed 42, 20,000 generated files (5,935 mutated 1–3 times, 11,722 diagnostic-free; baseline reported 5,858 `LexerError`, 3,828 `ParserSyntaxError`, 4,349 `ParserError`, 426 `DeprecatedError`): `compare.py` exited 0 with 0 differences, including checks on first syntax error class and retained directives.
- Negative control (temporarily changing binary addition to subtraction in `money.rs`): caught 45 differences in the first 100 files.
- Fuzzing (61 s per target): `parse` executed 953,319 iterations, `format` executed 880,364 iterations, with 0 crashes or timeouts.
- Formatting comparison against `bean-format` across 600 mixed inputs: 0 differences.
- Release parse throughput (10,000 two-posting transactions, 930,000 bytes, including lossless tree construction, excluding I/O): median 8.634 ms across 11 runs.

## Layering Notes

- The baseline file API returns directives sorted by `(date, type, lineno)`. `superbean-syntax` preserves source order; `superbean-conformance` sorts before comparing.
- `document` paths remain verbatim in `superbean-syntax` and are resolved relative to the containing file's directory by the engine.
- `superbean-syntax` records active account root names at each usage site; root validity is checked by the engine.
- `allow_pipe_separator` applies only to subsequent transactions and emits `DeprecatedError`. `allow_deprecated_none_for_tags_and_links` does not convert empty sets to `null`. `long_string_maxlines` does not restrict the current parse. `display_precision` overrides observed precision at end of file.
- Division by zero in ledger expressions emits a diagnostic in Rust instead of crashing (the baseline exited 139 on `1 / 0 USD`). Default limits: expression depth 48, tokens per logical line / lines per directive body 65,536, inherited data expansion budget 64 MiB.
