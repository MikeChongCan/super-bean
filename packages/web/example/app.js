import { loadLedger, memorySource, directorySource } from './index.js';

const sample = `option "title" "Sample Ledger"
option "operating_currency" "USD"
plugin "sample"

2026-01-01 open Assets:Cash USD
2026-01-01 open Assets:Savings USD
2026-01-01 open Expenses:Food USD
2026-01-01 open Equity:Opening USD
2026-01-01 * "Opening balance"
  Assets:Cash  100.00 USD
  Assets:Savings  20.00 USD
  Equity:Opening  -120.00 USD
2026-01-02 * "Coffee"
  Expenses:Food  18.00 USD
  Assets:Cash  -18.00 USD
`;
const samplePlugin = `__plugins__ = ("mark_coffee",)
def mark_coffee(entries, options_map):
    return [
        entry._replace(narration="Coffee (processed by plugin)")
        if getattr(entry, "narration", None) == "Coffee" else entry
        for entry in entries
    ], []
`;
const $ = (id) => document.getElementById(id);
let snapshot;
let controller;
let generation = 0;

const offlineReady =
  'serviceWorker' in navigator
    ? navigator.serviceWorker
        .register('./sw.js')
        .then(async (registration) => {
          const installing = registration.installing;
          const failed = new Promise((_, reject) => {
            if (!installing) return;
            const check = () => {
              if (installing.state === 'redundant') reject(new Error('Offline cache install failed'));
            };
            installing.addEventListener('statechange', check);
            check();
          });
          await Promise.race([navigator.serviceWorker.ready, failed]);
          if (!navigator.serviceWorker.controller) {
            await new Promise((resolve) =>
              navigator.serviceWorker.addEventListener('controllerchange', resolve, { once: true }),
            );
          }
        })
        .catch((error) => {
          $('status').textContent = `Offline cache unavailable: ${error.message}`;
        })
    : Promise.resolve();

function element(tag, text, className) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (className) node.className = className;
  return node;
}
function list(target, items, render, empty) {
  target.replaceChildren();
  if (!items.length) {
    target.append(element('p', empty, 'empty'));
    return;
  }
  const ul = element('ul', null, 'list');
  for (const item of items) ul.append(render(item));
  target.append(ul);
}
async function allPages(read) {
  const result = [];
  for (let start = 0; ; start += 100) {
    const page = await read(start, 100);
    result.push(...page);
    if (page.length < 100) return result;
  }
}
function render(directives, errors, balances) {
  list(
    $('diagnostics'),
    errors,
    (error) => {
      const li = element('li', null, 'diagnostic');
      li.append(
        element('div', error.message),
        element('small', `${error.filename}:${error.line} · ${error.code}`),
      );
      return li;
    },
    'No diagnostics',
  );
  list(
    $('balances'),
    balances,
    (balance) => {
      const li = element('li');
      const row = element('div', null, 'row');
      row.append(
        element('strong', balance.account),
        element(
          'span',
          balance.lots.map((lot) => `${lot.units.number} ${lot.units.currency}`).join(' · ') || '—',
          'amount',
        ),
      );
      li.append(row);
      return li;
    },
    'No balances',
  );
  list(
    $('transactions'),
    directives.filter((d) => d.kind.type === 'Transaction'),
    (directive) => {
      const transaction = directive.kind.transaction;
      const li = element('li');
      const row = element('div', null, 'row');
      row.append(
        element(
          'span',
          [transaction.payee, transaction.narration].filter(Boolean).join(' · ') || 'No description',
          'transaction-title',
        ),
        element('span', directive.date, 'muted'),
      );
      li.append(row);
      const postings = element('ul', null, 'postings');
      for (const posting of transaction.postings) {
        const line = element('li', null, 'row');
        line.append(
          element('span', posting.account),
          element('span', `${posting.amount.number} ${posting.amount.currency}`, 'amount'),
        );
        postings.append(line);
      }
      li.append(postings);
      return li;
    },
    'No transactions',
  );
}
async function open(files, plugins, label) {
  const current = ++generation;
  controller?.abort();
  controller = new AbortController();
  const previous = snapshot;
  snapshot = undefined;
  if (previous) await previous.close();
  $('results').hidden = true;
  $('status').textContent = 'Loading ledger...';
  try {
    await offlineReady;
    if (current !== generation) return;
    const loaded = await loadLedger({
      entry: '/main.bean',
      files,
      plugins,
      signal: controller.signal,
    });
    if (current !== generation) {
      await loaded.close();
      return;
    }
    snapshot = loaded;
    const [directives, errors, balances] = await Promise.all([
      allPages((start, count) => loaded.directives(start, count)),
      allPages((start, count) => loaded.errors(start, count)),
      allPages((start, count) => loaded.balances(start, count, undefined, true)),
    ]);
    if (current !== generation) return;
    render(directives, errors, balances);
    $('query-result').replaceChildren();
    $('query-status').textContent = '';
    $('results').hidden = false;
    $('status').textContent = `${label} loaded`;
  } catch (error) {
    if (current === generation) $('status').textContent = `Failed to load ledger: ${error.message}`;
  }
}
$('sample').addEventListener('click', () =>
  open(
    memorySource({ '/main.bean': sample }),
    { files: { 'sample.py': samplePlugin } },
    'Sample ledger',
  ),
);
$('folder').addEventListener('click', async () => {
  if (!window.showDirectoryPicker) {
    $('status').textContent = 'This browser does not support folder selection. Please use a browser with File System Access API support.';
    return;
  }
  try {
    await open(
      directorySource(await window.showDirectoryPicker({ mode: 'read' })),
      undefined,
      'Ledger',
    );
  } catch (error) {
    if (error.name !== 'AbortError') $('status').textContent = `Failed to open folder: ${error.message}`;
  }
});
$('query-form').addEventListener('submit', async (event) => {
  event.preventDefault();
  const current = snapshot;
  if (!current) return;
  $('query-status').textContent = 'Querying...';
  $('query-result').replaceChildren();
  try {
    const table = await current.query($('query').value);
    if (snapshot !== current) return;
    $('query-result').append(element('pre', table.text || 'No results'));
    $('query-status').textContent = 'Query complete';
  } catch (error) {
    if (snapshot === current) $('query-status').textContent = `Query failed: ${error.message}`;
  }
});
