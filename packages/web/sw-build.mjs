import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

export function serviceWorker(assets, read) {
  const hashes = Object.fromEntries(
    assets.map((p) => [p, 'sha256-' + createHash('sha256').update(read(p)).digest('base64')]),
  );
  const hash = createHash('sha256').update(JSON.stringify(hashes)).digest('hex');
  return (
    `const version='${hash}';\nconst integrity=` +
    JSON.stringify(hashes) +
    ';\n' +
    readFileSync(new URL('./example/sw.js', import.meta.url), 'utf8')
  );
}
