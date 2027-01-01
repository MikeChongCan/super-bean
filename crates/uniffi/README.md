# Native bindings

Run `crates/uniffi/test-bindings` on macOS. It builds the release library and
uses the library metadata to generate Swift, Kotlin and Python in
`target/uniffi/bindings`. It uses swiftc, Python 3 and a local JDK. Kotlin
2.2.21 and JNA 5.17.0 are checksum verified under `target/tools`.

`Loader.load` blocks. Call it on a background thread. Keep the loader while
the call runs. Another thread can call `cancel`. A pending file callback
must return before cancellation can finish. Use a new loader after cancellation.
A ledger is an immutable snapshot and is safe to share across threads.

File callbacks use absolute slash paths. Check authorized roots after resolving
symlinks. List only immediate children. Return the original bytes and modification
time in nanoseconds. Use zero if the time is unknown. A plugin runner transports
the encoded frames from `superbean-plugin`. Use one runner per concurrent load.
Return null when a poll times out. Omit the runner to report unsupported Python
plugins in the ledger diagnostics.

Check diagnostics even when loading succeeds. Read failures and plugin transport
errors can leave a usable ledger. Fatal errors throw a typed exception. Rust
unwinds and foreign exceptions are caught at the boundary. Process termination,
Swift traps and builds with panic=abort cannot be recovered.

Directive indices and page offsets start at zero. To insert or replace, create
a Draft from a date, ordered metadata and a Kind. Use `edit` with the index in
the same snapshot. Insert at the count to append to the entry file. Other edits
use the indexed directive's file, including included files. Generated directives
have no editable range. Check the SHA-256 against the original bytes immediately
before writing. The range is half-open and counts bytes. The helper `applyEdit`
checks the hash and UTF-8 boundaries and returns the changed text without writing.

The Swift benchmark uses a fresh process, two opens and 10,000 transactions
with two postings each. It reports elapsed time and the process peak resident
size after load and after reading all 10,002 directives in pages of 1,024.
The second peak includes the load.
