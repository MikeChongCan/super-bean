# Type rules

Black box observations from Python decimal (default context) and Beancount 3.2.3.

* D1. Empty parser input gives Strict booking, default processing, 64 lines,
  multiplier 0.5 and no display overrides. Display precision counts written places.
* D2. Construction is exact. Arithmetic rounds once at precision 28 with
  half-even and minimum exponent -1000026. See generate.py for executable cases.
* D3. Inventory.add_amount returns the previous lot and match kind. New zero
  is ignored. Existing zero delta still adds. Crossings reduce. Cancellation removes.
* D4. entry_sortkey is date, rank, line. Open -2, Balance -1, Document 1,
  Close 2, others 0. Repeating key x then y on Open leaves y.
  On Transaction and Posting it leaves x with an error.
* D5. Preserve Unicode account spelling, generated filenames and signed lines.
  Root selection belongs to the engine.
* I1. Only a complete successful response replaces the previous state.
  Invalid, excessive, truncated and extra data must fail decoding.
* D1a. The parser accepts long_string_maxlines -2 and keeps the legacy
  inferred_tolerance_multiplier at 0.5 when tolerance_multiplier is 0.25.
* D3a. Zero, including negative zero, reduces a short lot and augments a long lot.
