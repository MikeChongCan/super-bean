function parts(path) {
  if (
    !path.startsWith('/') ||
    path.includes('\0') ||
    path.split('/').some((p) => p === '.' || p === '..')
  )
    throw Error('Invalid path: ' + path);
  return path.split('/').filter(Boolean);
}
export const memoryFiles = new WeakMap();
export function memorySource(input) {
  const data = Object.fromEntries(
    Object.entries(input).map(([key, v]) => [
      '/' + parts(key.startsWith('/') ? key : '/' + key).join('/'),
      v,
    ]),
  );
  const source = {
    async read(path) {
      if (!Object.hasOwn(data, path)) throw Error('No such file: ' + path);
      return data[path];
    },
    async exists(path) {
      return (
        path === '/' ||
        Object.hasOwn(data, path) ||
        Object.keys(data).some((k) => k.startsWith(path + '/'))
      );
    },
    async list(path) {
      const prefix = path === '/' ? path : path + '/';
      const items = new Map();
      for (const key of Object.keys(data)) {
        if (key.startsWith(prefix)) {
          const [name, rest] = key.slice(prefix.length).split('/');
          items.set(name, rest !== undefined);
        }
      }
      if (!items.size && path !== '/') throw Error('No such directory: ' + path);
      return Array.from(items, ([name, directory]) => ({ name, directory }));
    },
  };
  memoryFiles.set(source, data);
  return source;
}
export function directorySource(root) {
  async function directory(names) {
    let dir = root;
    for (const name of names) dir = await dir.getDirectoryHandle(name);
    return dir;
  }
  return {
    async read(path) {
      const names = parts(path),
        name = names.pop();
      const file = await (await (await directory(names)).getFileHandle(name)).getFile();
      return {
        bytes: new Uint8Array(await file.arrayBuffer()),
        modifiedNs: String(BigInt(file.lastModified) * 1000000n),
      };
    },
    async list(path) {
      const children = [];
      for await (const [name, child] of await directory(parts(path)))
        children.push({ name, directory: child.kind === 'directory' });
      return children;
    },
    async exists(path) {
      try {
        const names = parts(path);
        if (!names.length) return true;
        const name = names.pop(),
          dir = await directory(names);
        try {
          await dir.getFileHandle(name);
        } catch (e) {
          if (e.name !== 'TypeMismatchError') throw e;
          await dir.getDirectoryHandle(name);
        }
        return true;
      } catch (e) {
        if (e.name === 'NotFoundError' || e.name === 'TypeMismatchError') return false;
        throw e;
      }
    },
  };
}
export async function request(files, kind, path) {
  parts(path);
  const data = await files[kind](path);
  if (kind !== 'read') return data;
  if (typeof data === 'string') return { bytes: new TextEncoder().encode(data) };
  return data instanceof Uint8Array ? { bytes: data } : data;
}
