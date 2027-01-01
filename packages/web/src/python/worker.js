import { send, listen, core, node, bytes } from '../runtime.js';
import { loadPyodide } from './pyodide.mjs';
const ready = core();
let wasm, invoke, files;
function hostFile(packet) {
  // Copy the view before re-entering WASM. Growing its memory detaches views.
  packet = packet.slice();
  if (typeof SharedArrayBuffer === 'undefined') {
    try {
      const [kind, path] = JSON.parse(wasm.file_request(packet));
      const bytes = lookup(kind, path);
      return wasm.file_reply(packet, bytes);
    } catch (e) {
      return wasm.file_reply(packet, new Uint8Array(), String(e));
    }
  }
  const shared = new SharedArrayBuffer(65536, { maxByteLength: 512 * 1024 * 1024 + 8 });
  const state = new Int32Array(shared, 0, 2);
  send({ packet, shared });
  Atomics.wait(state, 0, 0);
  const data = new Uint8Array(shared, 8, Atomics.load(state, 0));
  if (state[1]) throw Error(new TextDecoder().decode(data));
  return data.slice();
}
let memory;
function lookup(kind, path) {
  if (!memory) throw Error('Python file callbacks require cross-origin isolation or memorySource');
  if (kind === 'read') {
    const data = memory[path];
    if (data === undefined) throw Error('No such file: ' + path);
    return typeof data === 'string' ? new TextEncoder().encode(data) : (data.bytes ?? data);
  }
  const prefix = path === '/' ? path : path + '/';
  const children = new Map();
  for (const key of Object.keys(memory))
    if (key.startsWith(prefix)) {
      const [name, rest] = key.slice(prefix.length).split('/');
      children.set(name, rest !== undefined);
    }
  if (!children.size) throw Error('No such directory: ' + path);
  return new TextEncoder().encode(
    JSON.stringify(Array.from(children, ([name, directory]) => name + (directory ? '/' : ''))),
  );
}
async function start(message) {
  memory = message.memory;
  files = JSON.stringify(message.files);
  globalThis.__superbeanDispatch = (_kind, payload) => invoke(payload);
  globalThis.__superbeanFile = hostFile;
  const root = new URL('./', import.meta.url);
  const indexURL = node ? (await import('node:url')).fileURLToPath(root) : root.href;
  const [py, source] = await Promise.all([
    loadPyodide({
      indexURL,
      stdout: (line) => console.log(line),
      stderr: (line) => console.error(line),
    }),
    bytes(new URL('compat.json', root)),
  ]);
  const { compat, runner } = JSON.parse(new TextDecoder().decode(source));
  for (const [path, source] of Object.entries(compat)) {
    py.FS.mkdirTree(path.slice(0, path.lastIndexOf('/')));
    py.FS.writeFile(path, source);
  }
  py.registerJsModule('_superbean', { standalone: () => false, dispatch: wasm.dispatch });
  py.runPython("import sys,os\nsys.path.insert(0,'/compat')\nos.chdir('/')");
  if (message.packages?.length) {
    if (message.packages.some((p) => p !== 'xxhash')) throw Error('Package not bundled');
    await py.loadPackage(message.packages);
  }
  if (message.seed !== undefined) {
    if (!Number.isSafeInteger(message.seed)) throw Error('Invalid Python seed');
    py.runPython('import random; random.seed(' + message.seed + ')');
  }
  py.runPython(runner);
  invoke = py.globals.get('invoke');
}
listen(async (message) => {
  try {
    wasm = await ready;
    if (message.init) {
      await start(message);
      send({ value: true });
      return;
    }
    const payload = wasm.invoke(message.frame, files);
    const result = invoke(payload);
    send({ value: wasm.reply(message.frame, result) });
  } catch (e) {
    send({ error: e.stack ?? String(e) });
  }
});
