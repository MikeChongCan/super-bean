import {
  memorySource,
  loadLedger,
  edit,
  applyEdit,
  format,
  directorySource,
  type Cell,
  type Kind,
  type Snapshot,
  type UnresolvedPosting,
} from '@rockiestar/beancore';
const text = '2020-01-01 open Assets:A\n';
const snapshot: Snapshot = await loadLedger({
  entry: 'main.bean',
  files: memorySource({ 'main.bean': text }),
});
try {
  const kind: Kind = (await snapshot.directives())[0].kind;
  if (kind.type === 'Transaction') {
    const decimal: string = kind.transaction.postings[0].amount.number;
    // @ts-expect-error ledger decimals are never native numbers
    const bad: number = decimal;
  }
  const cell: Cell = (await snapshot.query('SELECT count(*) FROM #entries')).rows[0][0];
  if (cell.type === 'Integer') BigInt(cell.value);
  await snapshot.balances(0, 10, '2025-02-01', true);
  const unresolved: UnresolvedPosting[] = await snapshot.unresolved(0, 10);
  const missing: string | null | undefined = unresolved[0]?.posting.price?.amount.number;
  await snapshot.options();
  await snapshot.errors();
  await snapshot.prices();
  await applyEdit(
    text,
    await edit(text, 0, { type: 'Replace', draft: { date: '2020-02-02', metadata: [], kind } }),
  );
  await format(text);
  if (globalThis.navigator?.storage) directorySource(await navigator.storage.getDirectory());
} finally {
  snapshot.close();
}
