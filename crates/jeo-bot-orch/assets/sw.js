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
  "/assets/avatars/pixel.webp",
  "/assets/mascot/mascot-idle.png",
  "/assets/mascot/mascot-thinking.png",
  "/assets/mascot/mascot-responding-1.png",
  "/assets/mascot/mascot-responding-2.png",
  // What is seen while the computer does not answer.
  "/assets/art/sleep.webp",
  "/assets/art/hello.webp"
];
const NETWORK_WAIT_MS = 5000;
// The pages that were opened from the store. Their parts come from there too: a page of the version of
// yesterday with the script of today would not run, and nobody waits a second time for the computer.
const storedPages = new Set();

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

/* `opens`: the page that this answer becomes. `asks`: the page that wants one of its parts. */
async function fresh(request, path, opens, asks) {
  const cache = await caches.open(CACHE);
  const stored = await cache.match(path);
  if (stored && storedPages.has(asks)) return stored;
  let timer;
  const late = new Promise((resolve) => {
    timer = setTimeout(resolve, NETWORK_WAIT_MS);
  });
  const stop = new AbortController();
  const network = fetch(request, { signal: stop.signal });
  // Awaited below; this only silences a failure that comes after the stored copy was used.
  network.catch(() => {});
  try {
    const response = await Promise.race([network, late]);
    // Tunnels answer 502 to 504 while the host is off, and 403 when this device uses an account that
    // may not come in. The stored page says so; a bare answer has not even a button to try again.
    if (response && response.status < 500 && response.status !== 403) return response;
  } catch (_) {
    // Offline: fall through to the stored copy.
  } finally {
    clearTimeout(timer);
  }
  if (!stored) return network;
  if (opens) storedPages.add(opens);
  // A question that hangs would keep a connection that the page needs to try again.
  stop.abort();
  return stored;
}

self.addEventListener("fetch", (event) => {
  const request = event.request;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin) return;
  if (!SHELL.includes(url.pathname) || url.search) return;
  event.respondWith(fresh(request, url.pathname, event.resultingClientId, event.clientId));
});
