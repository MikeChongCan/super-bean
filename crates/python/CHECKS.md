# Desktop Bridge Verification

Summary of verification runs on macOS arm64. See [README.md](README.md) for reproduction commands.

| Check | Result |
| --- | --- |
| Rust workspace | `fmt`, build, and Clippy (`-D warnings`) pass. Baseline tool tests (8) pass. Use `scripts/check-all` for generated corpora and benchmarks. |
| Official Beancount 3.2.3 suite (Python 3.15.3) | 76 modules, 961 passed, 34 subtests passed, 19 upstream skipped, 137 explicitly excluded, 2 upstream xfails, 0 unexpected failures. |
| Compat package | 6 unit tests pass; 54,085 public API comparisons with 0 differences (including 85 `assertLines` whitespace checks). |
| Release conformance (with Python) | Saved fixtures and streaming tests pass. Mobile fixtures also check 380 ledgers, 145 queries, and 10 external plugins with 0 normalized differences. |
| Generated ledgers | Seed 0, 500 loads with 0 differences (213 additions, 187 deletions, 204 edits, 219 reversals, 223 exceptions, 206 custom errors, 250 `raw` mode). |

## 10,000-Transaction Transport Design

The benchmark ledger contains two `open` directives and 10,000 two-posting transactions; the plugin updates each transaction narration. Native workers and Pyodide share the same compact BCPL framing format:

- Requests encode transactions and booked postings positionally.
- Replies reference unchanged posting lists directly so Rust moves existing records instead of re-allocating them.
- When only `flag`, `payee`, or `narration` changed, replies carry only the index and those three fields.
- Duplicated lists, added/removed/reordered postings, or mutated posting metadata fall back to full encoding.
- Decimal equality compares raw strings so trailing zeros (`0.00500`) and negative zero (`-0.00`) are preserved identically on desktop and Web.
- Large requests temporarily raise Python's garbage collection threshold while decoding and restore the previous threshold on return (preserving any threshold explicitly changed by the plugin).

## Upstream Test Exclusions

The unmodified upstream test suite is downloaded from the verified 3.2.3 archive into a temporary directory during runs. `parser`, `loader`, `core`, `ops`, and `plugins` are served by the compat package; `scripts`, `projects`, and `tools` remain upstream callers invoking the compat package.

[skips.txt](../../tools/baseline/skips.txt) documents all 137 exclusions: 52 `_book`, 31 `categorize_by_currency`, 11 `book_reductions`, 8 `has_self_reduction`, and 6 intermediate inventory/record checks targeting private booking internals; 23 C syntax callback tests; 3 C extension refcount tests; plus 2 upstream-skipped private booking variants and 1 refcount test matched by pytest prefix selection.

Upstream skips (19) cover 15 `Booking.AVERAGE`, 2 self-reductions, 1 sign-crossing transaction, and 1 arithmetic formatting case. Upstream xfails (2) are `TestParserDoc::test_parse_doc__errors` and `TestParserDoc::test_parse_doc__noerrors`.

## Key Regression Checks

- `py_2_raise_preserves_in_place_mutation`: verifies in-place mutations survive `ValueError` with the expected error class and source.
- `pipe_5_opaque_handles_and_module_state`: ensures plugin stdout does not corrupt BCPL framing (separate pipes).
- `py_2_new_load_resets_modules_and_decimal`: verifies module and `Decimal` contexts reset between loads.
- `py_2_included_file_can_add_its_directory`: verifies `insert_pythonpath` collects directories from included files.
- `py_1_posting_reply_preserves_scale_order_and_in_place_metadata`: verifies trailing zeros, negative zero, list aliasing, reordering, and in-place metadata edits.
- `pipe_7_*`: covers crashes, infinite loops, cancellation, stale replies, exception text, and invalid return types.

All numbered rules have good/bad fixture pairs documented in [docs/SPEC.md](../../docs/SPEC.md).
