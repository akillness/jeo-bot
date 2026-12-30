// JeoBts service worker: keeps a copy of the static app shell so the installed app opens even
// while the host is unreachable. It answers nothing else: API calls, the event stream and any
// address that is not on the list go straight to the network.
"use strict";

// A new release has another version, so it installs beside the old shell and replaces it whole.
const CACHE = "jbs-shell-__JBS_SHELL_VERSION__";
const SHELL = [
  "/",
  "/assets/app.css",
  "/assets/app.js",
  "/manifest.webmanifest",
  "/assets/icons/favicon-32.png",
  "/assets/icons/icon-192.png",
  "/assets/icons/apple-touch-icon.png",
  "/assets/avatars/jeo.webp",
  "/assets/avatars/nubi.webp",
  "/assets/avatars/dalkak.webp",
  "/assets/avatars/kkom.webp",
  "/assets/avatars/tok.webp",
  "/assets/avatars/jaekkak.webp",
  "/assets/avatars/memo.webp",
  "/assets/avatars/pixel.webp"
];
const NETWORK_WAIT_MS = 5000;

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(CACHE);
      await Promise.all(
        SHELL.map(async (path) => {
          const response = await fetch(new Request(path, { cache: "reload" }));
          // A tunnel login page or an error must never become the app.
          if (!response.ok || response.redirected) throw new Error("shell file unavailable");
          await cache.put(path, response);
        })
      );
      await self.skipWaiting();
    })()
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      for (const name of await caches.keys()) {
        if (name.startsWith("jbs-shell-") && name !== CACHE) await caches.delete(name);
      }
      await self.clients.claim();
    })()
  );
});

async function fresh(request, path) {
  const cache = await caches.open(CACHE);
  let timer;
  const late = new Promise((resolve) => {
    timer = setTimeout(resolve, NETWORK_WAIT_MS);
  });
  const network = fetch(request);
  // Awaited below; this only silences a failure that comes after the stored copy was used.
  network.catch(() => {});
  try {
    const response = await Promise.race([network, late]);
    // Tunnels answer 502 to 504 while the host is off.
    if (response && response.status < 500) return response;
  } catch (_) {
    // Offline: fall through to the stored copy.
  } finally {
    clearTimeout(timer);
  }
  return (await cache.match(path)) || network;
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  if (!SHELL.includes(url.pathname) || url.search) return;
  event.respondWith(fresh(request, url.pathname));
});
