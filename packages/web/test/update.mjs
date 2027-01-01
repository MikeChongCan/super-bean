import { strict as assert } from 'node:assert';
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { serviceWorker } from '../sw-build.mjs';

function release(version, fixture) {
  const ledger = readFileSync(
    new URL('../../../tests/ledgers/safety/SAFE-14-' + fixture + '.bean', import.meta.url),
    'utf8',
  );
  const assets = {
    'index.html': '<title>' + version + '</title>',
    'worker.js': `import { ledger } from './ledger.js'; postMessage([${version}, ledger]);`,
    'ledger.js': 'export const ledger = ' + JSON.stringify(ledger),
  };
  const paths = Object.keys(assets);
  assets['sw.js'] = serviceWorker(paths, (path) => assets[path]);
  return { assets, expected: [version, ledger] };
}

async function readWorker(page) {
  return page.evaluate(
    () =>
      new Promise((resolve, reject) => {
        const worker = new Worker('./worker.js', { type: 'module' });
        worker.onmessage = (event) => {
          worker.terminate();
          resolve(event.data);
        };
        worker.onerror = () => reject(Error('worker load failed'));
      }),
  );
}

// SAFE-14. Keep one client open across a deploy and start a fresh worker in it.
export async function update(browser) {
  const first = release(1, 'good');
  const second = release(2, 'bad');
  let current = first;
  const server = createServer((req, res) => {
    res.setHeader('Cache-Control', 'no-store');
    if (req.url.endsWith('.js')) res.setHeader('Content-Type', 'text/javascript');
    res.end(current.assets[req.url.slice('/app/'.length)]);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const context = await browser.newContext();
  try {
    const url = 'http://127.0.0.1:' + server.address().port + '/app/index.html';
    const old = await context.newPage();
    await old.goto(url);
    await old.evaluate(async () => {
      window.registration = await navigator.serviceWorker.register('./sw.js');
      await navigator.serviceWorker.ready;
    });
    await old.waitForFunction(() => navigator.serviceWorker.controller);
    current = second;
    await old.evaluate(() => window.registration.update().then(() => {}));
    await old.waitForFunction(() => !window.registration.installing);
    assert.equal(await old.title(), '1');
    assert.deepEqual(await readWorker(old), first.expected);
    assert.equal(await old.evaluate(async () => (await caches.keys()).length), 2);
    const next = await context.newPage();
    await next.goto(new URL('/observer', url).href);
    await next.evaluate(async () => {
      const registration = await navigator.serviceWorker.getRegistration('/app/');
      window.upgrade = registration.waiting;
    });
    await old.close();
    await next.waitForFunction(() => window.upgrade.state === 'activated');
    assert.equal(await next.evaluate(async () => (await caches.keys()).length), 1);
    await next.goto(url);
    assert.equal(await next.title(), '2');
    assert.deepEqual(await readWorker(next), second.expected);
  } finally {
    await context.close();
    server.close();
  }
}
