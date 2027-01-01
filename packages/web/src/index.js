import { spawn } from './runtime.js';
import { request, memoryFiles } from './io.js';
export { memorySource, directorySource } from './io.js';

function python(files, plugins, rpc) {
  let worker, pending;
  function stop(error) {
    const old = worker;
    worker = undefined;
    old?.terminate();
    pending?.reject(error);
    pending = undefined;
  }
  function call(payload, timeout) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => stop(Error('Python plugin timeout')), timeout);
      pending = {
        resolve: (v) => {
          clearTimeout(timer);
          resolve(v);
        },
        reject: (e) => {
          clearTimeout(timer);
          reject(e);
        },
      };
      worker.postMessage(payload);
    });
  }
  async function run(frame, name) {
    if (!plugins) throw Error('Python plugin disabled: ' + name);
    if (!worker) {
      const current = spawn(
        './python/worker.js',
        async (message) => {
          if (current !== worker) return;
          if (message.shared) {
            const { shared, packet } = message;
            const state = new Int32Array(shared, 0, 2);
            let data;
            try {
              const [kind, path] = await rpc('file_request', packet);
              let bytes = new Uint8Array(),
                error;
              try {
                const result = await request(files, kind, path);
                bytes =
                  kind === 'read'
                    ? result.bytes
                    : new TextEncoder().encode(
                        JSON.stringify(result.map((c) => c.name + (c.directory ? '/' : ''))),
                      );
              } catch (e) {
                error = String(e);
              }
              if (current !== worker) return;
              data = await rpc('file_reply', packet, bytes, error);
              if (data.length > shared.byteLength - 8) shared.grow(data.length + 8);
            } catch (e) {
              data = new TextEncoder().encode(String(e)).slice(0, shared.byteLength - 8);
              state[1] = 1;
            }
            new Uint8Array(shared, 8).set(data);
            Atomics.store(state, 0, data.length);
            Atomics.notify(state, 0);
            return;
          }
          if (message.error) return stop(Error(message.error));
          pending?.resolve(message.value);
          pending = undefined;
        },
        (e) => {
          if (current === worker) stop(e);
        },
      );
      worker = current;
      const start = performance.now();
      await call(
        {
          init: true,
          seed: plugins.seed,
          packages: plugins.packages,
          files: plugins.files ?? {},
          memory: typeof SharedArrayBuffer === 'undefined' ? memoryFiles.get(files) : undefined,
        },
        plugins.startupMs ?? 30000,
      );
      plugins.onReady?.(performance.now() - start);
    }
    const abort = () => stop(Error('Python plugin aborted'));
    plugins.signal?.addEventListener('abort', abort, { once: true });
    try {
      plugins.onStart?.(name);
      if (!worker) throw Error('Python plugin aborted');
      const result = call({ frame }, plugins.timeoutMs ?? 10000);
      return await result;
    } finally {
      plugins.signal?.removeEventListener('abort', abort);
    }
  }
  return { run, stop };
}
function engine(files, plugins) {
  let serial = 0,
    closed = false;
  const pending = new Map();
  const py = python(files, plugins, rpc);
  function close(error = Error('Snapshot closed')) {
    if (closed) return;
    closed = true;
    worker.terminate();
    py.stop(error);
    for (const { reject } of pending.values()) reject(error);
    pending.clear();
  }
  const worker = spawn(
    './engine.js',
    async ({ id, kind, key, path, frame, name, error, value }) => {
      if (closed) return;
      if (kind) {
        try {
          value = kind === 'plugin' ? await py.run(frame, name) : await request(files, kind, path);
          if (!closed) worker.postMessage({ id, method: kind, key, value });
        } catch (e) {
          if (!closed) worker.postMessage({ id, method: kind, key, error: String(e) });
        }
        return;
      }
      const task = pending.get(id);
      pending.delete(id);
      if (error !== undefined) task.reject(Error(error));
      else task.resolve(value);
    },
    close,
  );
  function rpc(method, ...args) {
    return new Promise((resolve, reject) => {
      if (closed) throw Error('Snapshot closed');
      const id = ++serial;
      pending.set(id, { resolve, reject });
      worker.postMessage({ id, method, args });
    });
  }
  return {
    rpc,
    close,
    finish: () => py.stop(),
    cancel(reason) {
      worker.postMessage({ method: 'cancel' });
      close(reason);
    },
  };
}
function index(n) {
  if (!Number.isInteger(n) || n < 0 || n > 0xffffffff)
    throw RangeError('Expected unsigned 32-bit index');
  return n;
}
export async function loadLedger({ files, entry, plugins, signal }) {
  signal?.throwIfAborted();
  const host = engine(files, plugins);
  const abort = () => host.cancel(signal.reason);
  signal?.addEventListener('abort', abort, { once: true });
  try {
    const count = await host.rpc('start', entry.startsWith('/') ? entry : '/' + entry);
    host.finish();
    const page =
      (method) =>
      async (start = 0, size = 0xffffffff, date, children = false) =>
        host.rpc('page', method, index(start), index(size), date, children);
    return {
      count,
      directives: page('directives'),
      unresolved: page('unresolved'),
      errors: page('errors'),
      balances: page('balances'),
      prices: page('prices'),
      options: page('options'),
      editable: (i) => host.rpc('editable', index(i)),
      edit: (i, op) => host.rpc('snapshot_edit', index(i), JSON.stringify(op)),
      query: (sql, today = new Date().toISOString().slice(0, 10), numberify = false) =>
        host.rpc('query', sql, today, numberify),
      close: () => host.close(),
    };
  } catch (e) {
    host.close();
    throw e;
  } finally {
    signal?.removeEventListener('abort', abort);
  }
}
async function one(method, ...args) {
  const host = engine();
  try {
    return await host.rpc(method, ...args);
  } finally {
    host.close();
  }
}
export const edit = (text, i, op) => one('edit', text, index(i), JSON.stringify(op));
export const applyEdit = (text, edit) => one('apply', text, JSON.stringify(edit));
export const format = (text, { prefix_width, num_width, currency_column } = {}) =>
  one('format', text, prefix_width, num_width, currency_column);
