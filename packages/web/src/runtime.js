export const node = typeof process !== 'undefined' && !!process.versions?.node;
const threads = node ? await import('node:worker_threads') : null;
export function spawn(path, onmessage, onerror) {
  const url = new URL(path, import.meta.url);
  const worker = node
    ? new threads.Worker(url, { execArgv: [] })
    : new Worker(url, { type: 'module' });
  if (node) {
    worker.on('message', onmessage);
    worker.on('error', onerror);
    worker.on('exit', (code) => onerror(Error('Worker exited: ' + code)));
  } else {
    worker.onmessage = (e) => onmessage(e.data);
    worker.onerror = (e) => onerror(Error(e.message || 'Worker failed: ' + path));
  }
  return worker;
}
export function listen(fn) {
  if (node) threads.parentPort.on('message', fn);
  else globalThis.onmessage = (e) => fn(e.data);
}
export function send(data) {
  if (node) threads.parentPort.postMessage(data);
  else postMessage(data);
}
export async function bytes(url) {
  if (node) return (await import('node:fs/promises')).readFile(url);
  const response = await fetch(url);
  if (!response.ok) throw Error(url + ' ' + response.status);
  return new Uint8Array(await response.arrayBuffer());
}
export async function core() {
  const wasm = await import('./core.js');
  const url = new URL('./core_bg.wasm', import.meta.url);
  await wasm.default({ module_or_path: node ? await bytes(url) : url });
  return wasm;
}
