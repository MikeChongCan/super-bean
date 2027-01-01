# Baseline tools

Run here. Use only trusted ledgers and plugins. The official loader can execute
Python. uv.lock pins dependency archives. python.sha256 lists the stripped
CPython archives for release 20260127 of astral-sh/python-build-standalone.

```sh
uv sync --locked
source .venv/bin/activate
python baseline.py ../../tests/ledgers/bql/BQL-1-good.bean -q 'select account'
python generate.py 42 --count 4 > /tmp/generated.bean
python compare.py 'python baseline.py --stream' ../../tests/ledgers/*/*.bean
python snapshots.py
python -m pytest -p no:cacheprovider test_tools.py
python official.py
```

Generation writes counts of emitted features to stderr. Replace the quoted
command with a JSON Lines candidate (see ../../docs/CANONICAL_JSON.md).
Use `--mode parse` or `--mode book` to isolate one file. With a query-capable
candidate, use repeated `-q` in load mode for BQL. `superbean-conformance`
compares ledgers. To compare the Rust BQL fixtures, run
`cargo test --locked -p superbean-query --test baseline` from the repository root.
One pool uses up to four workers, each with one persistent candidate process.
A difference prints a unified diff and returns 1. A candidate rejection prints
the filename and reason to stderr and returns 2. For snapshots use `--write`
only to update expectations after reviewing baseline changes. The default
check regenerates in memory and rejects changed, missing and extra files.

For a compat package use `python official.py /path/to/parent` where parent
contains beancount/. The runner verifies the import location. It uses the
hashed PyPI source archive only for the upstream tests and their fixtures.
skips.txt accepts one pytest node id per line followed by a space, #, a
space and a reason. Upstream skips and expected failures are kept.

## Third-party plugin manifest

PyPI packages and direct requirements are below. uv.lock pins all versions
and hashes. The fixture column names tests/ledgers/external/NAME.bean and
tests/expected/external/NAME.json. The first directive in each fixture is
the exact module and configuration. Counts include all loaded directives.

| Package | Licence | Requirements |
|---|---|---|
| beancount-reds-plugins 0.4.0 | GPL-3.0 | beancount >=2.2.3 |
| beancount-interpolate 2.5.1 | GPLv3 | beancount >=2.0, beancount-plugin-utils >=0.0.2 |
| beancount-tb-plugins 0.1.0 | GPL-2.0-only | beancount >=3.1.0, xxhash >=3.5.0 |

| Fixture | Package family | Configuration | Expected result |
|---|---|---|---|
| autoclose_tree | reds | absent | child closes, 4 |
| effective_date | reds | {} | holding account, 5 |
| opengroup | reds | {} | two additional opens, 6 |
| rename_accounts | reds | Assets:A to Assets:C | 3 |
| zerosum | reds | Assets:Matched within 30 days | 5 |
| recur | interpolate | Month metadata | 33 |
| split | interpolate | Month metadata | 17 |
| spread | interpolate | Month metadata | 35 |
| depr | interpolate | Month posting metadata | 35 |
| noduplicates_extended | tb | {} | 4, one CompareError |

The interpolate 2.5.1 README names the depreciation module depr.
The installed entry point is beancount_interpolate.depreciate.
