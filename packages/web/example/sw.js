const scope = new URL(self.registration.scope);
const prefix = 'superbean-example-' + scope.href + ':';
const CACHE = prefix + version;
self.addEventListener('install', (event) => {
  event.waitUntil(
    (async () => {
      const assets = Object.keys(integrity);
      const cache = await caches.open(CACHE);
      await cache.addAll(
        assets
          .filter(
            (path) => !new URL(path, scope).pathname.startsWith(new URL('python/', scope).pathname),
          )
          .map((path) => new Request(new URL(path, scope), { integrity: integrity[path] })),
      );
    })(),
  );
});
self.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      for (const name of await caches.keys())
        if (name.startsWith(prefix) && name !== CACHE) await caches.delete(name);
      await self.clients.claim();
    })(),
  );
});
self.addEventListener('fetch', (event) => {
  const url = new URL(event.request.url);
  if (
    event.request.method !== 'GET' ||
    url.origin !== scope.origin ||
    !url.pathname.startsWith(scope.pathname)
  )
    return;
  event.respondWith(
    (async () => {
      const cache = await caches.open(CACHE);
      const cached =
        (await cache.match(event.request)) ||
        (event.request.mode === 'navigate' && (await cache.match(new URL('index.html', scope))));
      if (cached) return cached;
      const path = url.pathname.slice(scope.pathname.length);
      const response = await fetch(event.request, { integrity: integrity[path] });
      if (response.ok && url.pathname.startsWith(new URL('python/', scope).pathname))
        await cache.put(event.request, response.clone());
      return response;
    })(),
  );
});
