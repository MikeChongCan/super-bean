import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { posix as path } from 'node:path';
import { fileURLToPath } from 'node:url';

const ledgers = new URL('../../../tests/ledgers/', import.meta.url);
const expected = new URL('../../../tests/expected/', import.meta.url);
const tools = new URL('../../../tools/baseline/', import.meta.url);
const pluginPackages = [
  'beancount_interpolate',
  'beancount_plugin_utils',
  'beancount_reds_plugins',
  'beancount_tb_plugins',
  'dateutil',
];

async function walk(dir) {
  const result = [];
  for (const item of await readdir(dir, { withFileTypes: true })) {
    const url = new URL(item.name + (item.isDirectory() ? '/' : ''), dir);
    if (item.isDirectory() && item.name !== '__pycache__') {
      result.push(...(await walk(url)));
    } else if (item.isFile()) {
      result.push(url);
    }
  }
  return result.sort((a, b) => compareText(a.href, b.href));
}

function compareText(a, b) {
  return a < b ? -1 : a > b ? 1 : 0;
}

function sorted(values) {
  return values.toSorted((a, b) => compareText(key(a), key(b)));
}

function key(value) {
  if (Array.isArray(value)) return '[' + value.map(key).join(',') + ']';
  if (value !== null && typeof value === 'object') {
    return (
      '{' +
      Object.keys(value)
        .sort()
        .map((k) => JSON.stringify(k) + ':' + key(value[k]))
        .join(',') +
      '}'
    );
  }
  return JSON.stringify(value);
}

function relativeTo(dir, file) {
  return file?.startsWith('/') ? path.relative(dir, file) || '.' : file;
}

function amount(value) {
  return value === null ? null : { type: 'Amount', ...value };
}

function cost(value) {
  return value === null ? null : { type: 'Cost', ...value };
}

function position({ units, cost: basis }) {
  return { type: 'Position', units: amount(units), cost: cost(basis) };
}

function booking(value) {
  if (value === null) return null;
  return value === 'StrictWithSize' ? 'STRICT_WITH_SIZE' : value.toUpperCase();
}

function cell(value, dir) {
  switch (value.type) {
    case 'Null':
      return null;
    case 'Amount':
      return amount(value.value);
    case 'Position':
      return position(value.value);
    case 'Inventory':
      return sorted(value.lots.map(position));
    case 'Sequence':
    case 'Tuple':
      return value.items.map((v) => cell(v, dir));
    case 'Set':
      return sorted(value.items);
    case 'Dict':
      return Object.fromEntries(
        value.items.map(({ key, value }) => [
          key,
          key === 'filename' ? relativeTo(dir, cell(value, dir)) : cell(value, dir),
        ]),
      );
    case 'Object':
      return value.text;
    default:
      assert('value' in value, `unknown value kind ${value.type}`);
      return value.value;
  }
}

function metadata(items, dir) {
  return items.map(({ key, value }) => [
    key,
    key === 'filename' ? relativeTo(dir, cell(value, dir)) : cell(value, dir),
  ]);
}

function directive({ date, filename, line, metadata: items, kind }, dir) {
  const meta = new Map([
    ['filename', relativeTo(dir, filename)],
    ['lineno', String(line)],
  ]);
  for (const [key, value] of metadata(items, dir)) meta.set(key, value);
  const record = { ...kind, date, meta: [...meta] };
  if ('amount' in record) record.amount = amount(record.amount);
  if (record.type === 'Open') record.booking = booking(record.booking);
  if (record.type === 'Balance') record.diff_amount = amount(record.diff_amount);
  if (record.type === 'Document') {
    record.filename = relativeTo(
      dir,
      path.resolve(filename.startsWith('/') ? path.dirname(filename) : dir, record.filename),
    );
  }
  if (record.type === 'Event') {
    record.custom_type = record.event_type;
    delete record.event_type;
  }
  if (record.type === 'Custom') {
    record.values = record.values.length
      ? record.values.map(({ dtype, value }) => ({
          type: 'ValueType',
          dtype,
          value: cell(value, dir),
        }))
      : null;
  }
  if (record.type === 'Transaction') {
    const { postings, ...transaction } = record.transaction;
    Object.assign(record, transaction, {
      postings: postings.map((posting) => ({
        type: 'Posting',
        account: posting.account,
        units: amount(posting.amount),
        cost: cost(posting.cost),
        price: amount(posting.price),
        flag: posting.flag,
        meta: metadata(posting.metadata ?? [], dir),
      })),
    });
    delete record.transaction;
  }
  return record;
}

// The booked web API omits unresolved postings and posting source locations.
function comparableDirective(record) {
  if (record.type !== 'Transaction') return record;
  return {
    ...record,
    postings: record.postings
      .filter((p) => booked(p))
      .map((p) => ({
        ...p,
        price: p.price?.number?.missing ? null : p.price,
        meta: (p.meta ?? []).filter(([key]) => key !== 'filename' && key !== 'lineno'),
      })),
  };
}

function booked({ units, cost }) {
  if (cost?.type === 'CostSpec') return false;
  return (
    units?.type === 'Amount' &&
    typeof units.number === 'string' &&
    typeof units.currency === 'string'
  );
}

function comparableErrors(errors) {
  const syntax = errors.find((e) => e.class === 'LexerError' || e.class === 'ParserSyntaxError');
  return syntax ? [syntax] : sorted(errors);
}

function options(actual, reference) {
  const normalized = {
    ...actual,
    booking_method: booking(actual.booking_method),
    plugin_processing_mode: actual.plugin_processing_mode.toLowerCase(),
    long_string_maxlines: String(actual.long_string_maxlines),
  };
  const integer = /^[-+]?\d+$/.test(reference.long_string_maxlines);
  return [
    Object.fromEntries(Object.keys(reference).map((k) => [k, normalized[k]])),
    {
      ...reference,
      long_string_maxlines: integer ? String(BigInt(reference.long_string_maxlines)) : '64',
    },
  ];
}

function queryRows(actual, reference, dir) {
  const entryColumn = (column) =>
    ['ROW(*)', 'open', 'close'].includes(column) || /^(min|max|first|last)\(entry\)$/i.test(column);

  function objects(value, column) {
    if (value === null || typeof value !== 'object' || Array.isArray(value) || !value.type)
      return value;
    if (value.type === 'Amount' || value.type === 'Position') return value;
    if (value.type === 'Cost') {
      const date = value.date
        ? `datetime.date(${value.date.split('-').map(Number).join(', ')})`
        : 'None';
      const label = value.label === null ? 'None' : `'${value.label}'`;
      return `Cost(number=Decimal('${value.number}'), currency='${value.currency}', date=${date}, label=${label})`;
    }
    if (entryColumn(column)) {
      return [value.type, value.date, value.account ?? value.narration ?? value.name];
    }
    return value;
  }

  function queryCell(value, column) {
    if (value.type === 'Object') {
      if (column === 'open.booking')
        return booking(value.text.match(/^Booking\((\w+)\)$/)?.[1] ?? value.text);
      if (entryColumn(column)) {
        const date = value.text.match(/\bdate: Date\((\d+), (\d+), (\d+)\)/);
        const entry = value.text.match(/\bentry: (\w+)/);
        const identity = value.text.match(
          /\bentry: .*?\b(?:account: Account\(|narration: |name: )("(?:(?:\\.)|[^"\\])*")/,
        );
        if (date && entry && identity) {
          return [
            entry[1],
            date
              .slice(1)
              .map((n, i) => n.padStart(i === 0 ? 4 : 2, '0'))
              .join('-'),
            JSON.parse(identity[1]),
          ];
        }
      }
    }
    const decoded = cell(value, dir);
    return ['filename', 'location'].includes(column) && typeof decoded === 'string'
      ? relativeTo(dir, decoded)
      : decoded;
  }

  const got = actual.rows.map((row) =>
    row.map((value, i) => queryCell(value, actual.columns[i].name)),
  );
  const want = reference.rows.map((row) =>
    row.map((value, i) => objects(value, reference.columns[i][0])),
  );
  return reference.ordered ? [got, want] : [sorted(got), sorted(want)];
}

async function externalPlugins() {
  const lib = new URL('.venv/lib/', tools);
  const python = (await readdir(lib)).find((name) => /^python\d+\.\d+$/.test(name));
  assert(python, 'Run uv sync --locked in tools/baseline before testing external plugins');
  const site = new URL(`${python}/site-packages/`, lib);
  return Object.fromEntries(
    (
      await Promise.all(
        pluginPackages.map(async (name) => {
          const files = await walk(new URL(name + '/', site));
          return Promise.all(
            files
              .filter((file) => file.pathname.endsWith('.py'))
              .map(async (file) => [
                fileURLToPath(file).slice(fileURLToPath(site).length),
                await readFile(file, 'utf8'),
              ]),
          );
        }),
      )
    ).flat(),
  );
}

export async function fixtures(run) {
  const snapshots = (await walk(expected)).filter((url) => url.pathname.endsWith('.json'));
  const fixtureFiles = await walk(ledgers);
  const ledgerName = (url) => fileURLToPath(url).slice(fileURLToPath(ledgers).length);
  const entries = fixtureFiles.filter((url) => url.pathname.endsWith('.bean'));
  assert(entries.length > 0, 'no ledger fixtures');
  assert.deepEqual(
    entries.map((url) => ledgerName(url).replace(/\.bean$/, '.json')),
    snapshots.map((url) => fileURLToPath(url).slice(fileURLToPath(expected).length)),
  );

  const files = {};
  const localPlugins = new Map();
  for (const url of fixtureFiles) {
    const name = ledgerName(url);
    const [area] = name.split('/');
    const text = await readFile(url, 'utf8');
    if (name.endsWith('.py')) {
      localPlugins.set(area, { ...localPlugins.get(area), [path.basename(name)]: text });
    } else {
      files['/fixtures/' + name] = text;
    }
  }

  const pipelinePlugins = Object.fromEntries(
    await Promise.all(
      ['broken', 'probe', 'relative_document', 'reverse'].map(async (module) => [
        module + '.py',
        await readFile(new URL(module + '.py', tools), 'utf8'),
      ]),
    ),
  );
  let external;
  const failures = [];
  const results = { ledgers: 0, queries: 0 };
  for (const url of entries) {
    const name = ledgerName(url);
    const [area] = name.split('/');
    const entry = '/fixtures/' + name;
    const dir = path.dirname(entry);
    const reference = JSON.parse(
      await readFile(new URL(name.replace(/\.bean$/, '.json'), expected), 'utf8'),
    ).load;
    let plugins = localPlugins.get(area) ?? {};
    if (area === 'pipeline') {
      plugins = pipelinePlugins;
    } else if (area === 'external') {
      external ??= await externalPlugins();
      plugins = external;
    }

    function check(label, got, want) {
      try {
        assert.deepEqual(got, want);
      } catch (error) {
        failures.push(new Error(`${name} ${label}\n${error.message}`));
      }
    }

    const queries = reference.queries.map((q) => q.sql);
    try {
      const actual = await run({ entry, files, plugins, queries });
      results.ledgers++;
      const got = actual.directives.map((d) => directive(d, dir)).map(comparableDirective);
      const want = reference.directives.map(comparableDirective);
      check('directives', got, want);
      check(
        'diagnostics',
        comparableErrors(
          actual.errors.map((e) => ({
            file: relativeTo(dir, e.filename),
            line: String(e.line),
            class: e.error_class,
          })),
        ),
        comparableErrors(
          reference.errors.map(({ file, line, class: kind }) => ({ file, line, class: kind })),
        ),
      );
      check('options', ...options(actual.options, reference.options));
      const inventories = Object.fromEntries(
        actual.balances.map(({ account, lots }) => [account, sorted(lots.map(position))]),
      );
      const expectedInventory = Object.fromEntries(
        Object.entries(reference.inventory).map(([name, lots]) => [
          name,
          sorted(lots.filter(booked)),
        ]),
      );
      for (const [account, lots] of Object.entries(expectedInventory)) {
        check(`lots in ${account}`, inventories[account] ?? [], lots);
      }
      check(
        'accounts with lots',
        Object.keys(inventories)
          .filter((name) => inventories[name].length > 0)
          .sort(),
        Object.keys(expectedInventory)
          .filter((name) => expectedInventory[name].length > 0)
          .sort(),
      );
      const totals = Object.fromEntries(
        actual.totals.map(([account, inventory]) => [account.value, cell(inventory, dir)]),
      );
      for (const [account, positions] of Object.entries(reference.balances)) {
        const bookedCurrencies = new Set(
          reference.inventory[account].filter(booked).map((p) => p.units.currency),
        );
        check(
          'units in ' + account,
          totals[account] ?? [],
          sorted(positions.filter((p) => bookedCurrencies.has(p.units.currency))),
        );
      }
      if (name === 'booking/PRICE-1-good.bean') {
        check(
          'forward prices',
          actual.prices.map((p) => [p.base, p.quote, p.date, p.rate]),
          [
            ['HOOL', 'USD', '2000-01-05', '10'],
            ['HOOL', 'USD', '2000-01-06', '8'],
            ['EUR', 'CAD', '2000-01-06', '0'],
            ['BBB', 'CCC', '2000-01-11', '2'],
            ['BBB', 'CCC', '2000-01-13', '3'],
            ['AAA', 'BBB', '2000-01-12', '4'],
            ['AAA', 'BBB', '2000-01-13', '2'],
            ['AAA', 'BBB', '2000-01-14', '1'],
            ['AAA', 'CCC', '2000-01-12', '1'],
            ['AAA', 'CCC', '2000-01-13', '9'],
          ],
        );
      }
      check('query count', actual.tables.length, queries.length);
      for (const [i, q] of reference.queries.entries()) {
        const table = actual.tables[i];
        // BQL-19. The web API renders PRINT. The baseline cursor only returns its rows.
        if (
          /^print\b/i.test(q.sql) &&
          q.rows?.some(([d]) => d.type === 'Custom' && d.values === null)
        ) {
          check(q.sql, table?.error, 'TypeError');
        } else if ('error' in q || !table || 'error' in table) {
          check(q.sql, table?.error, q.error);
        } else {
          check(
            `${q.sql} columns`,
            table.columns.map((c) => [c.name, c.datatype]),
            q.columns,
          );
          check(`${q.sql} rows`, ...queryRows(table, q, dir));
        }
        results.queries++;
      }
    } catch (error) {
      failures.push(new Error(`${name}\n${error.stack ?? error}`));
    }
  }
  if (failures.length) {
    throw new AggregateError(
      failures,
      `${failures.length} fixture comparisons failed\n${failures.map((e) => e.message).join('\n\n')}`,
    );
  }
  return results;
}
