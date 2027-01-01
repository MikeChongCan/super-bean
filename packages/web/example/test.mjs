import { strict as assert } from 'node:assert';

// The caller provides a fresh Chromium page and the example's HTTP URL.
export async function example(page, url, screenshots) {
  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto(url);
  await page.getByRole('button', { name: 'Open sample ledger' }).press('Enter');
  await page.getByText('Sample ledger loaded', { exact: true }).waitFor({ timeout: 120000 });
  assert.match(await page.locator('#transactions').innerText(), /Coffee \(processed by plugin\)/);
  const assets = page.locator('#balances .row').filter({
    has: page.getByText('Assets', { exact: true }),
  });
  assert.match(await assets.innerText(), /102\.00 USD/);
  assert.equal(
    await assets.locator('.amount').evaluate((e) => getComputedStyle(e).textAlign),
    'right',
  );
  assert.match(await page.locator('#diagnostics').innerText(), /No diagnostics/);
  await page.getByRole('button', { name: 'Run query' }).click();
  await page.getByText('Query complete', { exact: true }).waitFor();
  assert.match(await page.locator('#query-result').innerText(), /account\s+total[\s\S]*Assets:Cash/);
  if (screenshots) {
    await page.setViewportSize({ width: 1280, height: 1000 });
    await page.mouse.move(0, 0);
    await page.screenshot({ path: screenshots + '/web-light.png', fullPage: true });
  }
  const light = await page.locator('html').evaluate((e) => getComputedStyle(e).backgroundColor);
  await page.emulateMedia({ colorScheme: 'dark' });
  const dark = await page.locator('html').evaluate((e) => getComputedStyle(e).backgroundColor);
  assert.notEqual(dark, light);
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (!navigator.serviceWorker.controller)
      await new Promise((resolve) =>
        navigator.serviceWorker.addEventListener('controllerchange', resolve, { once: true }),
      );
  });
  await page.context().setOffline(true);
  try {
    await page.reload();
    await page.getByRole('button', { name: 'Open sample ledger' }).press('Enter');
    await page.getByText('Sample ledger loaded', { exact: true }).waitFor({ timeout: 120000 });
    assert.match(await page.locator('#transactions').innerText(), /Coffee \(processed by plugin\)/);
  } finally {
    await page.context().setOffline(false);
  }
  await page.evaluate(async () => {
    const root = await navigator.storage.getDirectory();
    const handle = await root.getFileHandle('main.bean', { create: true });
    const stream = await handle.createWritable();
    await stream.write(
      `2000-01-01 open Assets:Cash USD
2000-01-01 open Assets:Savings USD
2000-01-01 open Equity:Opening USD
2000-01-01 * "Opening balance"
  Assets:Cash  80.00 USD
  Assets:Savings  20.00 USD
  Equity:Opening  -100.00 USD
2000-01-02 balance Assets:Cash 90.00 USD
`,
    );
    await stream.close();
    window.showDirectoryPicker = async () => root;
  });
  await page.getByRole('button', { name: 'Choose folder' }).click();
  await page.getByText('Ledger loaded', { exact: true }).waitFor();
  assert.match(await page.locator('#diagnostics').innerText(), /main\.bean:8/);
  await page.getByRole('button', { name: 'Run query' }).click();
  await page.getByText('Query complete', { exact: true }).waitFor();
  if (screenshots) {
    await page.mouse.move(0, 0);
    await page.screenshot({ path: screenshots + '/web-dark.png', fullPage: true });
    await page.setViewportSize({ width: 390, height: 844 });
    await page.screenshot({ path: screenshots + '/web-dark-mobile.png', fullPage: true });
  }
}
