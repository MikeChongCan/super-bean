# Baseline JSON v1

From tools/baseline run `uv run --locked baseline.py FILE [--mode parse|book|load] [-q SQL]...`.
Run trusted ledgers only. Plugins execute arbitrary Python.

One UTF-8 object. Object order is immaterial. Arrays preserve order except as below.
All keys required.

* mode is parse (entry file in source order), book (entry file sorted then booked, no plugins or validation), or load (default, recursive official pipeline).
* directives is an array of records. Each record has type equal to its Python class name and every named tuple field under its original name (Custom.type and Event.type become custom_type). Transaction.postings uses Posting records. meta is null or ordered [key,value] pairs including filename and lineno. Paths use / relative to the entry directory. Synthetic names remain literal.
* errors is an array of objects with file, line (both nullable), class and message. Ignore message in comparisons. On syntax failure compare only the first syntax error file and line.
* options maps public option names to effective values including defaults.
* inventory maps each account with postings to its final Position array. balances uses the same shape summed by units currency without costs. Zero lots disappear. Both maps are empty for parse.
* queries is empty unless -q is repeated or supplied once in load. Each item has sql, ordered (explicit ORDER BY), columns (pairs of name and Python datatype name), rows (arrays of cells). On failure error is the exception class and fields not yet computed are absent. Unordered rows are multisets.

Recursively use JSON null for None, booleans for truth values, strings for text, ISO dates, enum names, class names and all numbers (Python str on int or Decimal including signed zero, exponent and scale). MISSING alone is {"missing":true}. Dictionaries are objects with string keys. Other sequences are arrays. Sets, inventories and unordered rows sort by Python json.dumps with sort_keys=True, ensure_ascii=False and default separators. Other plugin values use str.

Record fields besides type

    Open meta date account currencies booking
    Close meta date account
    Commodity meta date currency
    Pad meta date account source_account
    Balance meta date account amount tolerance diff_amount
    Transaction meta date flag payee narration tags links postings
    Note meta date account comment tags links
    Event meta date type→custom_type description
    Query meta date name query_string
    Price meta date currency amount
    Document meta date account filename tags links
    Custom meta date custom_type values
    ValueType value dtype
    Posting account units cost price flag meta
    CostSpec number_per number_total currency date label merge
    Cost number currency date label
    Amount number currency
    Position units cost

Errors group by (class,file,line) in first
occurrence order, then by message inside each group. Plugin tracebacks are
omitted. Before each export the Python random seed is 1. For snapshot files
PYTHONHASHSEED is also 1. Each file wraps the three results under parse, book
and load. Only BQL fixtures execute their named Query strings, in source order.

The comparison protocol is UTF-8 JSON Lines. Read one object with file
(absolute path), mode and queries (string array), write one result and flush.
Keep serving requests until EOF. Send logs to stderr. The candidate has to
implement the same plugin imports as the baseline for plugin comparisons.
