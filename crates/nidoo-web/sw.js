// Nidoo service worker: makes the app installable and fast to reopen.
// - Trunk's content-hashed files (wasm, js, css) never change: cache-first.
// - The page (index.html, any navigation) is network-first, so an update is picked up as soon
//   as the hub is reachable; the cached copy only serves when it is not.
// - Everything live (API, WebSocket, MCP) is left to the network untouched.
// Bump CACHE to drop everything cached by an older worker.
const CACHE = "nidoo-shell-v1";
const BYPASS = ["/api/", "/ws", "/mcp/"];
const SHELL = "/index.html";

self.addEventListener("install", () => self.skipWaiting());

self.addEventListener("activate", (event) => {
  event.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim())
  );
});

// A Trunk hash: `-` then at least eight hex digits (nidoo-web-836a2c4c498c2ec4_bg.wasm).
const HASHED = /-[0-9a-f]{8,}[._]/;

async function networkFirst(request, key) {
  const cache = await caches.open(CACHE);
  try {
    const response = await fetch(request);
    if (response.ok) cache.put(key, response.clone());
    return response;
  } catch (err) {
    const cached = await cache.match(key);
    if (cached) return cached;
    throw err;
  }
}

async function cacheFirst(request) {
  const cache = await caches.open(CACHE);
  const cached = await cache.match(request);
  if (cached) return cached;
  const response = await fetch(request);
  if (response.ok) cache.put(request, response.clone());
  return response;
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  if (request.method !== "GET") return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  if (BYPASS.some((p) => url.pathname.startsWith(p))) return;
  if (request.mode === "navigate") {
    event.respondWith(networkFirst(request, SHELL));
  } else if (HASHED.test(url.pathname)) {
    event.respondWith(cacheFirst(request));
  } else {
    event.respondWith(networkFirst(request, request));
  }
});
