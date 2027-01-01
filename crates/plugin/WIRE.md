# Worker wire format v1

One transport packet contains ASCII BCPL, one byte 01, then exactly one
canonical MessagePack object. The transport supplies packet boundaries.
Maximum 512 MiB including the header. Metadata allows 16 nested containers.
Each dictionary adds three MessagePack levels. The deepest metadata path adds
16 fixed levels in Run, so the maximum frame depth is 64 with the root at zero.
Reject other versions, extra bytes, unknown fields, duplicate keys and
noncanonical encodings.

The schema is the public Rust declarations in superbean-plugin and
superbean-types, in field declaration order. The reference encoder is
rmp-serde 1.3.1 compact mode. Changing field order or tags requires a new
version. Specifically,

* Message is the array [load, call, body]. All records and tuples are
  fixed-length arrays. Single-field newtypes and boxes are transparent.
  Date is [year, month, day]. Cost.date is nil or a Date. Span is [start, end].
* Unit variants are strings. Other variants are one-entry maps from
  variant name to payload (record payloads are arrays, single arguments
  unwrapped). Use Rust spellings except Booking uses SCREAMING_SNAKE_CASE,
  ProcessingMode uses lowercase and ErrorCode uses its text id. ReductionError uses reduction with nil plugin_class.
* Integers and lengths use the shortest representation, unsigned for
  nonnegative integers, big-endian as specified by MessagePack. Use
  UTF-8 strings for text, chars, accounts, currencies and Decimal display
  strings including scale and sign. File data and Contents use binary.
  Use native booleans and nil for None, an unwrapped value for Some.
  Value::Null is the string tag Null. Field::Missing is the tag Missing.
* Vectors are arrays. Sets are ascending arrays. Ordered maps in options
  are maps sorted by key. Metadata and Dict payloads are arrays of
  [string, Value] pairs in insertion order. Inventory is a position array.
  No extension or floating point tags are accepted.

For example Cancel for load 1 call 2 is hex
42 43 50 4c 01 93 01 02 a6 43 61 6e 63 65 6c.

Use one worker environment per load. Send one Run at a time and use a
fresh call id. Allow one outstanding Read or List at a time. The host
checks authorization before returning Contents, Directory or FileError.
On Success, commit and sort before sending another Run. Failure, Cancel,
timeout or transport loss leaves the previous commit intact. Retire the
call id before accepting another result. Handles expire with the load.

The desktop pipes use a four-byte big-endian packet size followed by that
many BCPL bytes. If the desktop host sets SUPERBEAN_LEDGER_PATHS to `pipe`,
it sends one Directory packet with call id zero before the first Run. This
packet lists the final Python search paths collected from the ledger,
including files read while the worker starts. In regular file replies,
a Directory item ends in a slash for a directory. Other
items are file names. File replies retain the active load and call IDs.
A caught plugin exception can produce Success with a LoadError and in-place
edits. A worker failure has no replacement state. Desktop Cancel terminates
the process even when Python cannot return to the message loop.
If encoding a reply fails, send a Failure with the encoding reason and the
same IDs. The worker can accept the next Run.
