// The service worker: what the page can show while the computer cannot be reached.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { asset } from "./page-parts.mjs";

/* The worker with a pretend network and cache. */
function loadWorker(network) {
  const handlers = {};
  const stores = new Map([["jbs-shell-old", new Map()], ["someone-else", new Map()]]);
  const open = async (name) => {
    if (!stores.has(name)) stores.set(name, new Map());
    const store = stores.get(name);
    return { put: async (key, value) => store.set(key, value), match: async (key) => store.get(key) };
  };
  const self = {
    location: { origin: "https://host.example" },
    addEventListener: (name, fn) => {
      handlers[name] = fn;
    },
    skipWaiting: async () => {},
    clients: { claim: async () => {} }
  };
  vm.runInNewContext(asset("sw.js").replace("__JBS_SHELL_VERSION__", "new"), {
    self,
    caches: { open, keys: async () => [...stores.keys()], delete: async (name) => stores.delete(name) },
    fetch: (request) => network(new URL(request.url, self.location.origin).pathname),
    Request: class {
      constructor(url) {
        this.url = url;
      }
    },
    URL,
    AbortController,
    setTimeout,
    clearTimeout
  });
  const run = async (name) => {
    let work;
    handlers[name]({ waitUntil: (promise) => (work = promise) });
    await work;
  };
  const get = (path, method = "GET", origin = self.location.origin, ids = {}) => {
    let answer;
    handlers.fetch({ request: { url: origin + path, method }, respondWith: (promise) => (answer = promise), ...ids });
    return answer;
  };
  return { run, get, stores };
}

const page = (path, status = 200) => ({ ok: status < 400, status, redirected: false, body: `net ${path}` });

test("the service worker only answers for the static shell", async () => {
  const worker = loadWorker(async (path) => page(path));
  await worker.run("install");
  const stored = [...worker.stores.get("jbs-shell-new").keys()];
  assert.ok(stored.includes("/") && stored.includes("/assets/app.js"));
  assert.ok(stored.every((path) => !path.startsWith("/api")));
  await worker.run("activate");
  assert.deepEqual([...worker.stores.keys()].sort(), ["jbs-shell-new", "someone-else"]);
  for (const path of ["/api/ui/state", "/api/ui/events", "/healthz", "/rpc", "/other", "/?x=1", "/sw.js"]) {
    assert.equal(worker.get(path), undefined, path);
  }
  assert.equal(worker.get("/", "POST"), undefined);
  assert.equal(worker.get("/", "GET", "https://elsewhere.example"), undefined);
  assert.equal((await worker.get("/")).body, "net /");
});

test("the stored shell is used only while the host cannot answer", async () => {
  let mode = "up";
  const worker = loadWorker(async (path) => {
    if (mode === "down") throw new TypeError("offline");
    return page(mode === "gateway" ? "error" : path, mode === "gateway" ? 502 : 200);
  });
  await worker.run("install");
  for (mode of ["down", "gateway"]) {
    assert.equal((await worker.get("/assets/app.js")).body, "net /assets/app.js", mode);
  }
});

test("a tunnel login page or an error never becomes the stored shell", async () => {
  for (const bad of [{ ...page("/"), redirected: true }, page("/", 500)]) {
    const worker = loadWorker(async (path) => (path === "/" ? bad : page(path)));
    await assert.rejects(worker.run("install"));
  }
});

test("a phone with another account sees the page of JeoBts, not a bare refusal", async () => {
  let status = 200;
  const worker = loadWorker(async (path) => page(status === 200 ? path : "refused", status));
  await worker.run("install");
  status = 403;
  assert.equal((await worker.get("/")).body, "net /");
  assert.equal((await worker.get("/assets/app.js")).body, "net /assets/app.js");
  // Without a stored copy the refusal itself is all there is.
  worker.stores.get("jbs-shell-new").delete("/");
  assert.equal((await worker.get("/")).status, 403);
});

test("a page that was opened from the store gets its script from there too, not the one of a newer version", async () => {
  let version = "one";
  let isUp = true;
  const worker = loadWorker(async (path) => {
    if (!isUp) throw new TypeError("offline");
    return page(`${path} ${version}`);
  });
  await worker.run("install");
  const origin = "https://host.example";
  const open = (id) => worker.get("/", "GET", origin, { clientId: "", resultingClientId: id });
  const script = (id) => worker.get("/assets/app.js", "GET", origin, { clientId: id, resultingClientId: "" });
  isUp = false;
  version = "two";
  assert.equal((await open("page-1")).body, "net / one");
  isUp = true;
  assert.equal((await script("page-1")).body, "net /assets/app.js one");
  assert.equal((await open("page-2")).body, "net / two");
  assert.equal((await script("page-2")).body, "net /assets/app.js two");
});
