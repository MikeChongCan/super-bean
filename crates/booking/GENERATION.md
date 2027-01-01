# Generated booking comparisons

```sh
cd tools/baseline
uv sync --locked
PYTHONHASHSEED=1 .venv/bin/python generate.py 0 --count 20000 \
  --pairs ../../target/booking/pairs.jsonl 2> ../../target/booking/stats.json
.venv/bin/python generate.py 54
```

The corpus uses seeds 0 through 19,999. Each JSONL row holds the seed and the
canonical baseline parse and book results for `generated.bean`. One process
pool uses four workers. The load result is counted and discarded. The first
100 rows matched a second export byte for byte.

The baseline reported 10,946 ledgers with no booking errors (54.73%) and
10,134 with no load errors (50.67%). The latter includes transaction balance,
pad and account balance checks.

`BOOK-90-good` and `BOOK-90-bad` preserve seeds 34 and 54. Both match a lot
by label when another lot has the same unit cost. Seed 54 also books a
label-specific reduction and sells the remaining inventory after an oversell
failed. Seed 34 also covers missing price and cost currencies and a
same-transaction reduction. The original generator fixture is available
through `--legacy`.

## Diagnostic counts

| Class | Book | Load |
|---|---:|---:|
| AmbiguousMatchError | 6,323 | 6,323 |
| BalanceError | 0 | 2,024 |
| CategorizationError | 4,285 | 4,285 |
| InterpolationError | 5,377 | 5,377 |
| PadError | 0 | 2,024 |
| ReductionError | 3,385 | 3,385 |
| ValidationError | 0 | 4,138 |

## Booking methods

| Method | Ledgers |
|---|---:|
| AVERAGE | 2,887 |
| FIFO | 2,746 |
| HIFO | 2,818 |
| LIFO | 2,901 |
| NONE | 2,935 |
| STRICT | 2,854 |
| STRICT_WITH_SIZE | 2,859 |

## Feature counts

These are occurrences in the generated input. A ledger can have several.

| Feature | Count |
|---|---:|
| after failed transaction | 2,311 |
| average reduction | 1,471 |
| bad balance | 2,024 |
| balance | 9,952 |
| close | 20,000 |
| compound cost | 8,818 |
| cross zero | 2,541 |
| full reduction | 3,725 |
| infer tolerance from cost | 10,029 |
| labels | 60,175 |
| lots | 60,175 |
| match cost | 3,579 |
| match currency | 3,554 |
| match date | 3,570 |
| match label | 3,475 |
| missing cost currency | 11,682 |
| missing cost per | 8,763 |
| missing cost units | 8,735 |
| missing price currency | 10,065 |
| missing price number | 8,968 |
| missing units currency | 8,750 |
| missing units number | 8,734 |
| missing whole | 60,175 |
| multi currency | 20,000 |
| multi lot reduction | 8,465 |
| multiple groups | 8,654 |
| multiple missing | 2,040 |
| multiple missing cost | 1,958 |
| multiple missing currencies | 1,980 |
| no match | 3,385 |
| none reduction | 2,935 |
| one posting | 1,933 |
| oversell | 2,311 |
| pad | 9,952 |
| partial reduction | 10,453 |
| postings 1 | 1,933 |
| postings 2 | 163,376 |
| postings 3 | 23,301 |
| postings 4 | 14,431 |
| postings 5 | 14,670 |
| postings 6 | 14,404 |
| price | 20,000 |
| same cost | 26,748 |
| scale 1 | 5,033 |
| scale 2 | 4,970 |
| scale 3 | 4,931 |
| scale 4 | 5,066 |
| self reduction | 6,740 |
| short cover | 5,081 |
| short open | 5,081 |
| tolerance 4 | 8,348 |
| tolerance 5 | 8,362 |
| tolerance 6 | 3,290 |
| tolerance default | 10,022 |
| tolerance multiplier | 9,993 |
| total price | 8,672 |
| unbalanced | 1,933 |
| unused pad | 2,024 |

## Verification

Run from the repository root. Generated pairs stay under the ignored target directory.

```sh
export CARGO_BUILD_JOBS=6 CARGO_TARGET_DIR=target/booking
cargo test --locked -p superbean-booking
SUPERBEAN_BOOKING_PAIRS="$PWD/target/booking/pairs.jsonl" \
  cargo test --release --locked -p superbean-booking --test canonical \
  canonical_generated_pairs -- --ignored --nocapture
cargo run --release --locked -p superbean-booking --example booking_scale
cargo +nightly-2026-08-21 fuzz run --fuzz-dir crates/booking/fuzz \
  --target-dir target/booking/fuzz book -- -max_total_time=60 -max_len=1536
```

The first comparison found 7,762 differing ledgers. Defaults apply to currencies
written in the input. Inferred currencies do not automatically get a named
default. After correction the comparison found zero differences in 20,000
ledgers. Changing LIFO to consume the oldest lot first caused 2,647 differences.
For seed 7 the first posting of directive 8 used 2000-01-02 instead of
2000-01-03. Restoring LIFO restored zero differences.

The release example times booking alone and checks the acquisition dates.
Elapsed times vary with concurrent load.

| Input | 10,000 transactions | 100,000 transactions |
|---|---:|---:|
| Distinct lots added | 0.032 s | 0.435 s |
| FIFO with 3,000 live lots | 0.036 s | 0.374 s |

## Regression evidence

| Plan | Test | Initial failure |
|---|---|---|
| F1 | canonical_ledgers, GROUP-8 | Missing quote currency and wrong diagnostic order |
| F2 | cost_4_total_price_is_per_original_quantity_before_lot_split | Each split received the entire price |
| F3 | canonical_ledgers, BOOK-9 | LIFO reversed equal-date lots |
| F4 | canonical_ledgers, TOL-5 and TOL-6 | Wrong precision and rounding threshold |
| F5 | price_1_projection_uses_exchange_observation_date_for_collisions, real_1_parent_and_child_have_separate_balances | Date collisions and Custom account activity |
| F6 | canonical_generated_pairs | Named defaults on inferred currencies |
| F7 | book fuzz target | No crash observed |

The canonical comparison checks all booking fixtures, including diagnostics,
automatic postings, tolerances, inventory and balances. Cost.date preserves null directly.
