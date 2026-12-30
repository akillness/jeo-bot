import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

const asset = (name) =>
  readFileSync(new URL(`../crates/jeo-bot-orch/assets/${name}`, import.meta.url), "utf8");

function loadQrMatrix() {
  const source = asset("app.js").split("/* --- QR code: begin")[1].split("/* --- QR code: end")[0];
  const code = source.slice(source.indexOf("*/") + 2);
  return vm.runInNewContext(`${code}\nqrMatrix`, { TextEncoder });
}

/* An independent reader: format bits, unmasking, block order, error codes, then the text. */
function readQr(grid) {
  const size = grid.length;
  const version = (size - 17) / 4;
  let format = 0;
  for (let i = 0; i < 6; i += 1) format |= grid[i][8] << i;
  format |= grid[7][8] << 6;
  format |= grid[8][8] << 7;
  format |= grid[8][7] << 8;
  for (let i = 9; i < 15; i += 1) format |= grid[8][14 - i] << i;
  let copy = 0;
  for (let i = 0; i < 8; i += 1) copy |= grid[8][size - 1 - i] << i;
  for (let i = 8; i < 15; i += 1) copy |= grid[size - 15 + i][8] << i;
  assert.equal(copy, format, "both copies of the format agree");
  assert.equal(grid[size - 8][8], 1, "dark module");
  const plain = format ^ 0x5412;
  let rest = plain;
  for (let i = 14; i >= 10; i -= 1) if ((rest >> i) & 1) rest ^= 0x537 << (i - 10);
  assert.equal(rest, 0, "format bits are a valid code word");
  assert.equal(plain >> 13, 1, "error level L");
  const mask = (plain >> 10) & 7;

  const isFunction = (x, y) =>
    x === 6 ||
    y === 6 ||
    (x < 9 && y < 9) ||
    (x >= size - 8 && y < 9) ||
    (x < 9 && y >= size - 8) ||
    (version > 1 && Math.abs(x - (size - 7)) <= 2 && Math.abs(y - (size - 7)) <= 2);
  const flipped = [
    (i, j) => (i + j) % 2 === 0,
    (i) => i % 2 === 0,
    (i, j) => j % 3 === 0,
    (i, j) => (i + j) % 3 === 0,
    (i, j) => (Math.floor(i / 2) + Math.floor(j / 3)) % 2 === 0,
    (i, j) => ((i * j) % 2) + ((i * j) % 3) === 0,
    (i, j) => (((i * j) % 2) + ((i * j) % 3)) % 2 === 0,
    (i, j) => (((i + j) % 2) + ((i * j) % 3)) % 2 === 0
  ][mask];
  const bits = [];
  let up = true;
  for (let col = size - 1; col > 0; col -= 2) {
    if (col === 6) col = 5;
    for (let n = 0; n < size; n += 1) {
      const row = up ? size - 1 - n : n;
      for (const x of [col, col - 1]) {
        if (!isFunction(x, row)) bits.push(grid[row][x] ^ (flipped(row, x) ? 1 : 0));
      }
    }
    up = !up;
  }
  const words = [];
  for (let i = 0; i + 8 <= bits.length; i += 8) words.push(parseInt(bits.slice(i, i + 8).join(""), 2));

  const [dataLen, errorLen, blocks] = [
    [19, 7, 1],
    [34, 10, 1],
    [55, 15, 1],
    [80, 20, 1],
    [108, 26, 1],
    [68, 18, 2]
  ][version - 1];
  const exp = [1];
  for (let i = 1; i < 255; i += 1) exp.push((exp[i - 1] << 1) ^ (exp[i - 1] & 128 ? 0x11d : 0));
  const times = (a, b) => (a && b ? exp[(exp.indexOf(a) + exp.indexOf(b)) % 255] : 0);
  const data = [];
  for (let b = 0; b < blocks; b += 1) {
    const block = [];
    for (let i = 0; i < dataLen; i += 1) block.push(words[i * blocks + b]);
    data.push(...block);
    for (let i = 0; i < errorLen; i += 1) block.push(words[(dataLen + i) * blocks + b]);
    for (let e = 0; e < errorLen; e += 1) {
      const syndrome = block.reduce((sum, word) => times(sum, exp[e]) ^ word, 0);
      assert.equal(syndrome, 0, `block ${b} is a valid Reed-Solomon word`);
    }
  }
  const stream = data.map((w) => w.toString(2).padStart(8, "0")).join("");
  assert.equal(stream.slice(0, 4), "0100", "byte mode");
  const length = parseInt(stream.slice(4, 12), 2);
  const bytes = [];
  for (let i = 0; i < length; i += 1) bytes.push(parseInt(stream.slice(12 + i * 8, 20 + i * 8), 2));
  return Buffer.from(bytes).toString("utf8");
}

test("the QR encoder writes readable codes in every size it supports", () => {
  const qrMatrix = loadQrMatrix();
  const link = "https://my-mac.example.ts.net/#pair=ABCDE-FGH23";
  assert.equal(readQr(qrMatrix(link)), link);
  for (const length of [1, 17, 18, 32, 33, 53, 54, 78, 79, 106, 107, 134]) {
    const text = Array.from({ length }, (_, i) => String.fromCharCode(33 + ((i * 7) % 90))).join("");
    assert.equal(readQr(qrMatrix(text)), text, `${length} bytes`);
  }
  assert.equal(qrMatrix("x".repeat(135)), null);
});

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
    setTimeout,
    clearTimeout
  });
  const run = async (name) => {
    let work;
    handlers[name]({ waitUntil: (promise) => (work = promise) });
    await work;
  };
  const get = (path, method = "GET", origin = self.location.origin) => {
    let answer;
    handlers.fetch({ request: { url: origin + path, method }, respondWith: (promise) => (answer = promise) });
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
