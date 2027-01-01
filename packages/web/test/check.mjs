import { loadLedger, memorySource, format, edit, applyEdit } from '../dist/index.js';
const entry = '/main.bean';
const open = '2020-01-01 open Assets:A\n';
function assert(value, msg) {
  if (!value) throw Error(msg);
}
export async function run({ entry, files, plugins, queries }) {
  const s = await loadLedger({
    entry,
    files: memorySource(files),
    plugins: {
      files: plugins,
      seed: 1,
      packages: entry.includes('noduplicates_extended') ? ['xxhash'] : [],
    },
  });
  try {
    if (/BOOK-12-(good|bad)\.bean$/.test(entry)) {
      const bad = entry.endsWith('BOOK-12-bad.bean');
      const rows = await s.unresolved(0, 1);
      assert(rows.length === Number(bad) && !(await s.unresolved(1, 1)).length, 'BOOK-12 page');
      if (bad) {
        const [row] = rows;
        assert(
          row.transaction_filename === entry &&
            row.transaction_line === 6 &&
            row.booked &&
            row.index === 0 &&
            row.posting.account === 'Assets:Shares' &&
            row.posting.price.amount.number === null &&
            row.posting.price.amount.currency === 'AUD',
          JSON.stringify(row),
        );
      }
      await checkNestedBooking(entry, files[entry], bad);
    }
    if (entry.endsWith('/EDIT-2-good.bean')) {
      const draft = await s.editable(2);
      assert(
        draft.kind.type === 'ParsedTransaction' &&
          draft.kind.transaction.postings[1].amount === null,
        'missing source amount',
      );
      draft.kind.transaction.narration = 'Changed';
      const patch = await s.edit(2, { type: 'Replace', draft });
      assert(
        (await applyEdit(files[entry], patch)) === files[entry].replace('Change me', 'Changed'),
        'preserve source',
      );
    }
    const tables = [];
    for (const sql of queries)
      try {
        tables.push(await s.query(sql, '2020-01-01'));
      } catch (e) {
        tables.push({ error: e.message.split(' ')[0] });
      }
    const totals = (await s.query('SELECT account, sum(units(position)) GROUP BY account')).rows;
    return {
      totals,
      directives: await s.directives(),
      errors: await s.errors(),
      balances: await s.balances(),
      prices: await s.prices(),
      options: await s.options(),
      tables,
    };
  } finally {
    s.close();
  }
}
async function checkNestedBooking(nested, text, bad) {
  const plugin = `from beancount import loader
from beancount.core.number import MISSING
from beancount.core.position import Cost
__plugins__ = ("check",)
def check(entries, options):
    directives, errors, _ = loader.load_file(${JSON.stringify(nested)})
    postings = directives[-1].postings
    assert len(postings) == 2, postings
    shares = postings[0]
    assert isinstance(shares.cost, Cost), shares.cost
    assert str(shares.cost.date) == "2024-04-02", shares.cost
    assert shares.price.currency == "AUD", shares.price
    assert (shares.price.number is MISSING) == ${bad ? 'True' : 'False'}, shares.price
    assert [type(e).__name__ for e in errors] == ${bad ? '["InterpolationError"]' : '[]'}, errors
    return entries, []
`;
  const s = await loadLedger({
    entry,
    files: memorySource({ [entry]: 'plugin "check"\n' + open, [nested]: text }),
    plugins: { files: { 'check.py': plugin } },
  });
  try {
    const errors = await s.errors();
    assert(!errors.length, JSON.stringify(errors));
  } finally {
    s.close();
  }
}

export async function check(postingReply) {
  const postingSnapshot = await loadLedger({
    entry,
    files: memorySource({ [entry]: postingReply.ledger }),
    plugins: { files: postingReply.plugins },
  });
  try {
    const errors = await postingSnapshot.errors();
    assert(!errors.length, JSON.stringify(errors));
    assert(
      (await postingSnapshot.directives()).some((row) => row.kind.event_type === 'checked'),
      'posting reply check plugin',
    );
  } finally {
    postingSnapshot.close();
  }
  const input = '; é\r\n2020-01-02 close Assets:A\r\n2020-01-01 open Assets:A\r\n';
  const included = await loadLedger({
    entry,
    files: memorySource({ [entry]: 'include "part.bean"\n', 'part.bean': input }),
  });
  try {
    const draft = {
      date: '2020-01-01',
      metadata: [],
      kind: { type: 'Commodity', currency: 'USD' },
    };
    assert((await included.editable(0)).kind.account === 'Assets:A', 'sorted editable draft');
    const replacement = await included.edit(0, { type: 'Replace', draft });
    assert(replacement.filename === '/part.bean', 'included path');
    assert(
      (await applyEdit(input, replacement)) === input.replace('open Assets:A', 'commodity USD'),
      'included edit',
    );
    const append = await included.edit(included.count, { type: 'Insert', draft });
    assert(append.filename === entry, 'append to entry');
  } finally {
    included.close();
  }
  const changes = await edit(open, 0, { type: 'Delete' });
  assert((await applyEdit(open, changes)) === '\n', 'delete');
  await applyEdit(open + ' ', changes).then(
    () => {
      throw Error('stale accepted');
    },
    (e) => assert(e.message.includes('Changed'), e),
  );
  assert((await format(open)).includes('Assets:A'), 'format');
  await Promise.all(
    ['A', 'B'].map(async (a) => {
      const s = await loadLedger({
        entry,
        files: memorySource({ [entry]: 'plugin "same"\n' + open.replace(':A', ':' + a) }),
        plugins: {
          files: {
            'same.py': `__plugins__=['run']
def run(entries, options):
    assert entries[0].account == "Assets:${a}"
    return entries, []
`,
          },
        },
      });
      try {
        assert(
          !(await s.errors()).length &&
            (await s.directives(0, 1))[0].kind.account === 'Assets:' + a &&
            !(await s.directives(1, 1)).length,
          'paging',
        );
      } finally {
        s.close();
      }
    }),
  );
  const bad = await loadLedger({
    entry,
    files: {
      ...memorySource({}),
      read: async () => {
        throw Error('no access');
      },
    },
  });
  assert((await bad.errors()).length, 'read failure');
  bad.close();
  const plugin = `from beancount.parser import parser
from beancount import loader
__plugins__=['run']
def run(entries,opts,name):
    if name=='first':
        other,errors,_=loader.load_file('/nested.bean')
        assert not errors,errors
    else:
        assert entries[-1].account=='Assets:B'
        other,errors,_=parser.parse_string('2020-01-03 open Assets:C\\n')
        assert not errors,errors
    return entries+other,[]
`;
  const files = memorySource({
    [entry]: 'plugin "add" "first"\nplugin "hang"\nplugin "add" "last"\n' + open,
    '/nested.bean': '2020-01-02 open Assets:B\n',
  });
  const plugins = { files: { 'add.py': plugin, 'hang.py': 'while True: pass' }, timeoutMs: 700 };
  const s = await loadLedger({ entry, files, plugins });
  try {
    const errors = await s.errors();
    assert(
      s.count === 3 && errors.length === 1 && /timeout/i.test(errors[0].message),
      JSON.stringify(errors),
    );
  } finally {
    s.close();
  }
  const interrupt = new AbortController();
  const interrupted = await loadLedger({
    entry,
    files,
    plugins: {
      ...plugins,
      signal: interrupt.signal,
      onStart: (name) => {
        if (name === 'hang') setTimeout(() => interrupt.abort(), 50);
      },
    },
  });
  try {
    const errors = await interrupted.errors();
    assert(
      interrupted.count === 3 && errors.length === 1 && /abort/i.test(errors[0].message),
      JSON.stringify(errors),
    );
  } finally {
    interrupted.close();
  }
  const controller = new AbortController();
  await loadLedger({
    entry,
    files,
    plugins: {
      ...plugins,
      onStart: (name) => {
        if (name === 'hang') setTimeout(() => controller.abort(), 50);
      },
    },
    signal: controller.signal,
  }).then(
    (s) => {
      s.close();
      throw Error('abort ignored');
    },
    (e) => assert(e.name === 'AbortError', e),
  );
}

export async function bench() {
  const loads = [],
    starts = [];
  const data =
    open +
    '2020-01-01 open Equity:B\n' +
    '2020-01-02 * "t"\n  Assets:A 1.00 USD\n  Equity:B\n'.repeat(10000);
  for (let i = 0; i < 20; i++) {
    const start = performance.now();
    const s = await loadLedger({ entry, files: memorySource({ [entry]: data }) });
    loads.push(Math.round(performance.now() - start));
    try {
      assert(s.count === 10002 && !(await s.errors()).length, 'benchmark ledger');
    } finally {
      s.close();
    }
  }
  for (let i = 0; i < 2; i++) {
    const s = await loadLedger({
      entry,
      files: memorySource({ [entry]: 'plugin "noop"\n' + open }),
      plugins: {
        files: { 'noop.py': '__plugins__=[]' },
        onReady: (t) => starts.push(Math.round(t)),
      },
    });
    try {
      const errors = await s.errors();
      assert(!errors.length, JSON.stringify(errors));
    } finally {
      s.close();
    }
  }
  return { loadP95ms: loads.sort((a, b) => a - b)[18], pythonMs: starts };
}
