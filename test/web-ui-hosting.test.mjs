import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

// Git on Windows may check the files out with CRLF.
const asset = (name) =>
  readFileSync(new URL(`../crates/jeo-bot-orch/assets/${name}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");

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

/* --- Parts of the page, run without a browser --- */

/* Just enough of a DOM node to build a card, read it and press its buttons. */
class FakeNode {
  constructor(tag) {
    Object.assign(this, { tag, children: [], attributes: {}, listeners: {}, text: "", value: "", disabled: false, hidden: false });
  }
  get firstChild() { return this.children[0]; }
  get textContent() { return this.text + this.children.map((c) => c.textContent).join(""); }
  set textContent(value) { this.text = value; this.children = []; }
  appendChild(node) {
    node.parentNode?.removeChild(node);
    node.parentNode = this;
    this.children.push(node);
    return node;
  }
  replaceChild(node, old) {
    node.parentNode = this;
    this.children[this.children.indexOf(old)] = node;
    old.parentNode = null;
  }
  removeChild(node) {
    this.children.splice(this.children.indexOf(node), 1);
    node.parentNode = null;
  }
  setAttribute(name, value) { this.attributes[name] = String(value); }
  getAttribute(name) { return this.attributes[name] ?? null; }
  removeAttribute(name) { delete this.attributes[name]; }
  addEventListener(type, run) { this.listeners[type] = run; }
  contains(node) { return this === node || this.children.some((c) => c.contains(node)); }
  focus() { FakeNode.focused = this; }
  click() { if (!this.disabled) return this.listeners.click(); }
  all(test) { return [this, ...this.children].flatMap((n, i) => (i === 0 ? (test(n) ? [n] : []) : n.all(test))); }
  action(name) { return this.all((n) => n.attributes["data-action"] === name)[0]; }
}

/* Takes these functions out of app.js. What they call comes from `world`, or else only makes an empty node. */
function pageParts(names, world, lang = "en") {
  const source = asset("app.js");
  const texts = {};
  for (const name of ["I18N", "TEAM_I18N"]) {
    const from = source.indexOf(`  const ${name} = {`);
    const dict = vm.runInNewContext(`${source.slice(from, source.indexOf("\n  };", from) + 5)}\n${name}`);
    Object.assign(texts, dict[lang]);
  }
  const code = names.map((name) => {
    const from = source.search(new RegExp(`^  (async )?function ${name}\\(`, "m"));
    assert.ok(from >= 0, `app.js has no function ${name}`);
    return source.slice(from, source.indexOf("\n  }\n", from) + 5);
  });
  const stubs = {};
  for (const [, name] of source.matchAll(/^  (?:async )?function (\w+)\(/gm)) stubs[name] = () => new FakeNode("div");
  const context = vm.createContext({
    ...stubs,
    document: { createElement: (tag) => new FakeNode(tag), activeElement: null },
    t: (key) => { assert.ok(texts[key], `no text ${key}`); return texts[key]; },
    ...world
  });
  vm.runInContext(code.join("\n"), context);
  return { page: context, texts };
}

const BASICS = ["el", "clearNode", "safeStr", "tf", "makeButton"];

test("in a channel session, posting and asking the bot are two different buttons", async () => {
  const calls = [];
  const note = (name) => (...args) => { calls.push([name, ...args]); return true; };
  const dom = { promptInput: new FakeNode("textarea"), roleChatBtn: { click: note("chat role") } };
  const state = { bots: [], sessionDrafts: {}, thinkingLevels: [], composerRole: "coding", lang: "en" };
  const { page, texts } = pageParts([...BASICS, "buildSessionCard", "askInSession"], {
    state, dom, DEFAULT_THINKING: [],
    dispatchSession: note("dispatch"), openSessionInChat: note("open"), showToast: note("toast")
  });
  const card = page.buildSessionCard({ id: 7, kind: "slack", title: "news", bot_slug: "jeo" });
  const field = card.all((n) => n.placeholder === texts.sessionWrite_channel)[0];
  field.value = "Release at 5";
  field.listeners.input();

  const ask = card.action("session-ask:7");
  assert.equal(ask.textContent, "Ask the bot");
  ask.click();
  assert.deepEqual(calls.splice(0), [["open", 7], ["chat role"]], "asking posts nothing");
  assert.equal(dom.promptInput.value, "Release at 5");
  assert.equal(FakeNode.focused, dom.promptInput);

  const post = card.action("session-dispatch:7");
  assert.equal(post.textContent, "Post to channel");
  await post.click();
  assert.deepEqual(calls.splice(0), [["dispatch", 7, "Release at 5", "send"]]);
  card.action("session-poll:7").click();
  assert.deepEqual(calls, [["dispatch", 7, "", "poll_once"]]);

  const own = page.buildSessionCard({ id: 8, kind: "direct", title: "mine", bot_slug: "jeo" });
  assert.equal(own.action("session-dispatch:8").textContent, texts.sessionDispatchBtn);
  assert.equal(own.action("session-ask:8"), undefined, "a normal session has one way to write");
});

test("session cards keep the order of the list when one is added", () => {
  const dom = Object.fromEntries(["sessionsKpiBar", "sessionsFilterBar", "sessionsGrid"].map((n) => [n, new FakeNode("div")]));
  const session = (id) => ({ id, kind: "direct", status: "active" });
  const state = {
    channels: [], bots: [], rooms: [], sessions: [session(2), session(1)],
    sessionFilter: "all", archivedSessions: [], dirty: {}
  };
  let held = "";
  const { page } = pageParts([...BASICS, "renderSessionsView"], {
    state, dom, SESSION_FILTERS: ["all"],
    captureActionFocus: () => () => {},
    isCardHeld: (card) => card.getAttribute("data-session-card") === held,
    buildSessionCard: (s) => {
      const card = new FakeNode("div");
      card.setAttribute("data-session-card", s.id);
      return card;
    }
  });
  const order = () => dom.sessionsGrid.children.map((c) => c.getAttribute("data-session-card")).join();
  page.renderSessionsView();
  assert.equal(order(), "2,1");
  state.sessions.unshift(session(3));
  held = "1";
  page.renderSessionsView();
  assert.equal(order(), "2,1,3", "nothing jumps while the owner writes in a card");
  held = "";
  page.renderSessionsView();
  assert.equal(order(), "3,2,1");
});

test("a member that may change files but cannot leads to the missing setting", () => {
  const { page } = pageParts(["missingForCode"], {});
  assert.equal(page.missingForCode(true, true), "both");
  assert.equal(page.missingForCode(true, false), "access");
  assert.equal(page.missingForCode(false, true), "folder");
  assert.equal(page.missingForCode(false, false), "");

  const opened = [];
  const world = (access, noFolder) => ({
    state: { lang: "en" },
    teamUi: { page: { workers: [], templates: [], no_coding_folder: noFolder ? ["dalkak"] : [] } },
    openBotEditor: (...args) => opened.push(args),
    editMember: (_slug, edit) => edit(worker),
    findBot: () => ({ access_mode: access }),
    makeSwitch: (action, _label, _hint, _on, change) => {
      const node = new FakeNode("switch");
      node.setAttribute("data-action", action);
      node.change = change;
      return node;
    },
    TEAM_MAX: {}
  });
  const worker = { slug: "dalkak", skills: [], enabled: true, allow_coding: false, title: "", use_when: "", avoid_when: "" };
  for (const [access, noFolder, field] of [
    ["readonly", true, "access_mode"],
    ["readonly", false, "access_mode"],
    ["workspace", true, "coding_workspace"],
    ["workspace", false, null]
  ]) {
    worker.allow_coding = false;
    const card = pageParts([...BASICS, "missingForCode", "buildMember"], world(access, noFolder)).page.buildMember(worker);
    card.action("member:dalkak:code").change(true);
    assert.equal(worker.allow_coding, true);
    assert.deepEqual(opened.splice(0), field ? [["dalkak", field, true]] : []);
  }
});

test("a channel that will not answer says why and leads to the setting", () => {
  const opened = [];
  const { page, texts } = pageParts([...BASICS, "buildChannelCard", "channelProblemText"], {
    state: { channelPollDrafts: {}, channelDrafts: {}, expandedChannelAudit: new Set(), lang: "en" },
    botName: (slug) => slug,
    openBotEditor: (...args) => opened.push(args), openAiSetup: () => opened.push(["ai"])
  });
  const channel = (problem) => ({ name: "news", kind: "slack", bot_slug: "jeo", problem });
  const pinned = page.buildChannelCard(channel({ code: "agent_not_allowed", bot: "jeo", agents: ["codex"] }));
  assert.match(pinned.textContent, /codex/);
  pinned.action("channel-fix:news").click();
  const none = page.buildChannelCard(channel({ code: "no_provider", bot: "jeo", agents: ["codex"] }));
  assert.equal(none.action("channel-fix:news").textContent, texts.channelFixAi);
  none.action("channel-fix:news").click();
  assert.deepEqual(opened, [["jeo", "mode"], ["ai"]]);
  assert.equal(page.buildChannelCard(channel(null)).action("channel-fix:news"), undefined);
});

test("the first steps show what is left, lead there and can be hidden", () => {
  const store = {};
  const opened = [];
  const state = {
    lang: "en", isOwner: true, agents: null, apiProviders: [], selectedBot: "", tasksById: new Map(),
    counts: { done: 0, failed: 0 }
  };
  const teamUi = { live: null };
  const bots = [];
  const dom = { startSteps: new FakeNode("section"), sessionCreateToggle: new FakeNode("button") };
  const { page } = pageParts([...BASICS, "anAiIsConnected", "teamHostSlug", "startSteps", "renderStartSteps"], {
    state, teamUi, dom, STORAGE_START_KEY: "steps",
    safeStorageGet: (key) => store[key] ?? null, safeStorageSet: (key, value) => { store[key] = value; },
    captureActionFocus: () => () => {},
    findBot: (slug) => bots.find((b) => b === slug), botName: (slug) => slug.toUpperCase(),
    openAiSetup: () => opened.push("ai"), openStarterBots: () => opened.push("bots"),
    openChatWith: (slug) => opened.push(slug)
  });
  const box = dom.startSteps;
  const done = () => box.all((n) => n.tag === "li").map((n) => n.className.includes("is-done"));

  page.renderStartSteps();
  assert.equal(box.hidden, false);
  assert.deepEqual(done(), [false, false, false]);
  assert.equal(box.action("start-talk").disabled, true, "there is nobody to talk to yet");
  box.action("start-ai").click();
  box.action("start-bots").click();

  state.agents = { agents: [{ agent: "codex", logged_in: true }] };
  bots.push("jeo");
  teamUi.live = { enabled: false, host_slug: "jeo", runs: [] };
  page.renderStartSteps();
  assert.deepEqual(done(), [true, false, false], "the team is not on yet");
  assert.match(box.textContent, /Talk to JEO/);
  box.action("start-talk").click();
  assert.deepEqual(opened, ["ai", "bots", "jeo"]);

  teamUi.live.enabled = true;
  page.renderStartSteps();
  assert.deepEqual(done(), [true, true, false]);

  box.action("start-hide").click();
  assert.equal(box.hidden, true);
  assert.equal(FakeNode.focused, dom.sessionCreateToggle, "the focus does not get lost");
  page.renderStartSteps();
  assert.equal(box.hidden, true, "it stays hidden");

  delete store.steps;
  state.counts.done = 1;
  page.renderStartSteps();
  assert.equal(box.hidden, true, "all three are done");
  state.agents = null;
  page.renderStartSteps();
  assert.equal(box.hidden, true, "no flash before the list of AIs is here");
  state.counts.done = 0;
  state.isOwner = false;
  page.renderStartSteps();
  assert.equal(box.hidden, true, "a paired device cannot do these steps");
});
