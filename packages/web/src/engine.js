import { send, listen, core } from './runtime.js';
const ready = core();
let wasm, load;
function advance(id) {
  const [kind, key, path] = JSON.parse(load.step());
  if (kind === 'done') send({ id, value: key });
  else if (kind === 'plugin') {
    const frame = load.frame();
    send({ id, kind, frame, name: wasm.module_name(frame) });
  } else send({ id, kind, key, path });
}
listen(async ({ id, method, args, key, value, error }) => {
  try {
    wasm = await ready;
    switch (method) {
      case 'start':
        load = new wasm.Load(args[0]);
        return advance(id);
      case 'read':
        load.file(key, value?.bytes ?? new Uint8Array(), value?.modifiedNs ?? '0', error);
        return advance(id);
      case 'exists':
        load.exists(key, value ?? false, error);
        return advance(id);
      case 'list':
        load.directory(key, JSON.stringify(value?.map((c) => [c.name, c.directory]) ?? []), error);
        return advance(id);
      case 'plugin':
        load.plugin(error ? wasm.failure(load.frame(), error) : value);
        return advance(id);
      case 'cancel':
        load?.cancel();
        return;
      case 'page':
      case 'snapshot_edit':
      case 'editable':
      case 'query':
        send({ id, value: JSON.parse(load[method](...args)) });
        return;
      case 'file_request':
        send({ id, value: JSON.parse(wasm.file_request(...args)) });
        return;
      case 'file_reply':
        send({ id, value: wasm.file_reply(...args) });
        return;
      case 'edit':
        send({ id, value: JSON.parse(wasm.edit(...args)) });
        return;
      case 'apply':
      case 'format':
        send({ id, value: wasm[method](...args) });
        return;
      default:
        throw Error('Unknown method');
    }
  } catch (e) {
    send({ id, error: e.message ?? String(e) });
  }
});
