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
  insertBefore(node, next) {
    node.parentNode = this;
    this.children.splice(next ? this.children.indexOf(next) : this.children.length, 0, node);
    return node;
  }
  get nextSibling() { return this.parentNode?.children[this.parentNode.children.indexOf(this) + 1]; }
  addEventListener(type, run) { this.listeners[type] = run; }
  contains(node) { return this === node || this.children.some((c) => c.contains(node)); }
  focus() { FakeNode.focused = this; }
  click() { if (!this.disabled) return this.listeners.click(); }
  dispatchEvent(event) { this.listeners[event.type]?.(event); }
  remove() { this.parentNode?.removeChild(this); }
  all(test) { return [this, ...this.children].flatMap((n, i) => (i === 0 ? (test(n) ? [n] : []) : n.all(test))); }
  action(name) { return this.all((n) => n.attributes["data-action"] === name)[0]; }
}

/* Takes these functions out of app.js. What they call comes from `world`, or else only makes an empty node. */
function pageParts(names, world, lang = "en") {
  const source = asset("app.js");
  const texts = {};
  const dicts = {};
  for (const name of ["I18N", "TEAM_I18N", "HOSTING_I18N"]) {
    const from = source.indexOf(`  const ${name} = {`);
    dicts[name] = vm.runInNewContext(`${source.slice(from, source.indexOf("\n  };", from) + 5)}\n${name}`);
    Object.assign(texts, dicts[name][lang]);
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
    ...dicts,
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
  const state = { bots: [], rooms: [{ id: "r1", members: ["nubi", "tok"] }], sessionDrafts: {}, thinkingLevels: [], composerRole: "coding", lang: "en" };
  const { page, texts } = pageParts([...BASICS, "buildSessionCard", "askInSession", "getRoomById", "roomCallExample", "atBot"], {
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
  assert.deepEqual(calls.splice(0), [["dispatch", 7, "", "poll_once"]]);

  // Enter must not publish what was meant for the bot.
  const enter = (node, more) => node.listeners.keydown({ key: "Enter", preventDefault() {}, ...more });
  field.value = "what is our revenue?";
  enter(field, { isComposing: true });
  assert.deepEqual(calls, [], "a Korean syllable is still being typed");
  enter(field);
  assert.deepEqual(calls.splice(0), [["open", 7], ["chat role"]], "Enter asks the bot and posts nothing");
  assert.equal(dom.promptInput.value, "what is our revenue?");
  field.value = " ";
  enter(field);
  assert.deepEqual(calls.splice(0), [["toast", texts.toastEmptyPrompt, "warn"]]);

  // Touch screens show no tooltips, so each button is explained in the card.
  for (const [button, hint] of [["ask", "sessionAskHint"], ["dispatch", "sessionPostHint"], ["poll", "sessionPollOnceHint"]]) {
    const id = card.action(`session-${button}:7`).getAttribute("aria-describedby");
    const line = card.all((n) => n.id === id)[0];
    assert.ok(line.textContent.endsWith(texts[hint]), hint);
  }

  const own = page.buildSessionCard({ id: 8, kind: "direct", title: "mine", bot_slug: "jeo" });
  assert.equal(own.action("session-dispatch:8").textContent, texts.sessionDispatchBtn);
  assert.equal(own.action("session-ask:8"), undefined, "a normal session has one way to write");
  const talk = own.all((n) => n.placeholder === texts.sessionWrite_direct)[0];
  talk.value = "hello";
  enter(talk);
  assert.deepEqual(calls, [["dispatch", 8, "hello", "send"]], "there Enter still sends");

  // Only the short name calls a bot, so the field shows one.
  const room = page.buildSessionCard({ id: 9, kind: "room", title: "war room", room_id: "r1" });
  assert.ok(room.all((n) => /@nubi/.test(n.placeholder))[0]);
});

test("the toast after a session action says what really happened", async () => {
  const toasts = [];
  let answer = {};
  const { page, texts } = pageParts([...BASICS, "dispatchSession", "toastRoomPosted", "getRoomById", "roomCallExample", "atBot"], {
    state: { executor: {}, rooms: [{ id: "r1", members: ["nubi"] }] },
    apiFetch: async () => ({ ok: true, status: 202, data: answer }),
    showToast: (text, kind) => toasts.push([text, kind])
  });
  const after = async (data, action) => {
    answer = data;
    await page.dispatchSession(7, "", action);
    return toasts.splice(0)[0];
  };
  // The first poll only marks the position: the 25 old messages get no answer.
  const first = { first_poll: true, messages_seen: 25, messages_processed: 0, messages_skipped: 25, replies_sent: 0 };
  assert.deepEqual(await after({ report: first }, "poll_once"), [texts.sessionToastFirstPoll, "success"]);
  // One long answer is posted in three pieces and is still one answer.
  const later = { messages_seen: 4, messages_processed: 1, messages_skipped: 3, replies_sent: 3 };
  assert.match((await after({ report: later }, "poll_once"))[0], /handled: 1, skipped: 3/);
  assert.equal((await after({ report: { ...first, dry_run: true } }, "poll_once"))[0], texts.channelToastDry);

  assert.deepEqual(await after({ room_id: "r1", called: ["nubi"] }, "send"), [texts.roomToastPosted, "success"]);
  const [text, kind] = await after({ room_id: "r1", called: [] }, "send");
  assert.equal(kind, "warn");
  assert.match(text, /nobody answers.*@nubi/);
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
  const { page } = pageParts(["safeStr", "missingForCode"], {});
  assert.equal(page.missingForCode(true, "none"), "both");
  assert.equal(page.missingForCode(true, undefined), "access");
  assert.equal(page.missingForCode(true, "gone"), "access", "the folder comes after the access");
  assert.equal(page.missingForCode(false, "none"), "folder");
  assert.equal(page.missingForCode(false, "gone"), "gone");
  assert.equal(page.missingForCode(false, undefined), "");
  assert.equal(page.missingForCode(false, null), "");

  const opened = [];
  const world = (access, gap, isOwner = true) => ({
    state: { lang: "en", isOwner },
    teamUi: { page: { workers: [], templates: [], no_coding_folder: gap ? { dalkak: gap } : {} } },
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
  const member = (...args) => pageParts([...BASICS, "missingForCode", "buildMember"], world(...args));
  for (const [access, gap, field] of [
    ["readonly", "none", "access_mode"],
    ["readonly", null, "access_mode"],
    ["workspace", "none", "coding_workspace"],
    ["workspace", "gone", "coding_workspace"],
    ["workspace", null, null]
  ]) {
    worker.allow_coding = false;
    member(access, gap).page.buildMember(worker).action("member:dalkak:code").change(true);
    assert.equal(worker.allow_coding, true);
    assert.deepEqual(opened.splice(0), field ? [["dalkak", field, true]] : []);
  }

  // A paired device may not change a bot: it is told so at the switch, and no editor opens.
  worker.allow_coding = true;
  const { page: phone, texts } = member("readonly", "none", false);
  const card = phone.buildMember(worker);
  card.action("member:dalkak:code").change(true);
  assert.deepEqual(opened, []);
  assert.equal(card.action("member:dalkak:access"), undefined);
  assert.ok(card.textContent.includes(texts.teamSetUpThere));
  assert.ok(member("readonly", "none").page.buildMember(worker).action("member:dalkak:access"));
});

test("the editor names a stored project folder that is gone", () => {
  const editor = (folders, coding) => {
    const saved = { workspace: "~/notes", coding_workspace: coding, access_mode: "worktree-write" };
    const body = new FakeNode("div");
    const { page, texts } = pageParts([...BASICS, "buildFolderFields", "makeField", "describeControl", "markField"], {
      botEditor: { slug: "dalkak", saved, draft: { ...saved }, detail: { folders }, refused: null },
      makeText: (action, value) => {
        const input = new FakeNode("input");
        Object.assign(input, { name: action, value, classList: { add() {} } });
        input.setAttribute("data-action", action);
        return input;
      }
    });
    page.buildFolderFields(body);
    return { body, texts, field: body.action("bot-edit:coding_workspace") };
  };
  const fine = { workspace: null, coding_workspace: null };
  const gone = editor({ gap: "gone", problems: { ...fine, coding_workspace: "missing" } }, "~/projects/app");
  assert.equal(gone.field.getAttribute("aria-invalid"), "true");
  assert.ok(gone.body.textContent.includes(gone.texts.botEditFolder_gone));
  const file = editor({ gap: "gone", problems: { ...fine, coding_workspace: "not_a_folder" } }, "~/projects/app");
  assert.ok(file.body.textContent.includes(file.texts.botEditFolder_not_a_folder));

  const starter = editor({ gap: "none", problems: fine }, "");
  assert.equal(starter.field.getAttribute("aria-invalid"), null, "nothing is wrong, it is only empty");
  assert.ok(starter.body.textContent.includes(starter.texts.botEditCodeFolderNeeded));
});

test("a channel that will not answer says why and leads to the setting", () => {
  const opened = [];
  const state = { channelPollDrafts: {}, channelDrafts: {}, expandedChannelAudit: new Set(), lang: "en", isOwner: true };
  const { page, texts } = pageParts([...BASICS, "buildChannelCard", "channelProblemText", "isFixedInBot"], {
    state, botName: (slug) => slug,
    openBotEditor: (...args) => opened.push(args), openAiSetup: () => opened.push(["ai"])
  });
  const problem = (code, agents = [], ready = [], bot = "jeo") => ({ code, bot, agents, ready });
  const card = (...problems) => page.buildChannelCard({ name: "news", kind: "slack", bot_slug: "jeo", problems });
  const fix = (node) => {
    node.action("channel-fix:news").click();
    return opened.splice(0)[0];
  };
  const pinned = card(problem("agent_not_allowed", ["codex"]));
  assert.match(pinned.textContent, /codex/);
  assert.deepEqual(fix(pinned), ["jeo", "mode"]);
  const none = card(problem("no_provider"));
  assert.equal(none.action("channel-fix:news").textContent, texts.channelFixAi);
  assert.deepEqual(fix(none), ["ai"]);
  // With an AI that may answer already connected, connecting one is a dead end.
  assert.deepEqual(fix(card(problem("routes_not_allowed", ["codex"]))), ["ai"]);
  const chosen = card(problem("routes_not_allowed", ["codex"], ["claude"]));
  assert.match(chosen.textContent, /Choose claude for this bot/);
  assert.deepEqual(fix(chosen), ["jeo", "mode"]);
  for (const code of ["webhook_needs_ai", "no_routes"]) {
    const text = card(problem(code, [], ["claude"])).textContent;
    assert.ok(!text.includes("no AI is connected"), text);
    assert.deepEqual(fix(card(problem(code))), ["jeo", "mode"]);
  }
  assert.match(card(problem("no_provider"), problem("no_provider", [], [], "tok")).textContent, /Also not ready here: tok/);
  assert.equal(card().action("channel-fix:news"), undefined);
  state.isOwner = false;
  assert.equal(card(problem("no_provider")).action("channel-fix:news"), undefined, "a paired device can do neither");
});

test("changing a bot warns about the channels it answers in, also through a room", async () => {
  const toasts = [];
  const problem = (bot) => ({ code: "agent_not_allowed", bot, agents: ["codex"], ready: [] });
  const state = {
    rooms: [{ id: "r1", members: ["ops", "helper"] }],
    channels: [
      { name: "news", bot_slug: "ops", room_id: "r1", problems: [problem("ops"), problem("helper")] },
      { name: "other", bot_slug: "tok", problems: [problem("tok")] }
    ]
  };
  const { page } = pageParts([...BASICS, "checkChannelsOf", "getRoomById", "warnAboutChannel", "channelProblemText", "isFixedInBot"], {
    state, botName: (slug) => slug, loadOrch: async () => {}, showToast: (text) => toasts.push(text)
  });
  await page.checkChannelsOf("helper");
  assert.equal(toasts.length, 1);
  assert.match(toasts[0], /^news: helper cannot.*Also not ready here: ops/);
  // Now ops is repaired, but helper still cannot answer.
  toasts.length = 0;
  state.channels[0].problems.shift();
  await page.checkChannelsOf("ops");
  assert.match(toasts[0], /^news: helper cannot/);
  toasts.length = 0;
  await page.checkChannelsOf("nubi");
  assert.deepEqual(toasts, []);
});

test("the first steps show what is left, lead there and can be hidden", () => {
  const store = {};
  const opened = [];
  const state = {
    lang: "en", isOwner: true, agents: null, apiProviders: [], selectedBot: "", bots: [], tasksById: new Map()
  };
  const teamUi = { live: null };
  const { bots } = state;
  const dom = { startSteps: new FakeNode("section"), sessionCreateToggle: new FakeNode("button") };
  const { page } = pageParts([...BASICS, "anAiIsConnected", "teamHostSlug", "hasRealAnswer", "startSteps", "renderStartSteps"], {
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
  const real = { state: "done", dry_run: false, provider: "claude-cli" };
  // None of these is an answer of an AI.
  [{ state: "failed" }, { dry_run: true }, { provider: "mock" }].forEach((change, i) => state.tasksById.set(i, { ...real, ...change }));
  page.renderStartSteps();
  assert.deepEqual(done(), [true, true, false]);
  state.tasksById.set(9, real);
  state.agents = null;
  page.renderStartSteps();
  assert.equal(box.hidden, true, "no flash before the list of AIs is here");
  assert.equal(store.steps, undefined);
  state.agents = { agents: [{ agent: "codex", logged_in: true }] };
  page.renderStartSteps();
  assert.equal(box.hidden, true, "all three are done");
  teamUi.live.enabled = false;
  page.renderStartSteps();
  assert.equal(box.hidden, true, "and that is remembered when the team is switched off");

  // Somebody who has used JeoBts with an own bot needs no starter bots.
  delete store.steps;
  teamUi.live = { enabled: false, host_slug: "", runs: [] };
  state.selectedBot = bots[0];
  page.renderStartSteps();
  assert.equal(box.hidden, true);
  delete store.steps;
  state.tasksById.clear();
  page.renderStartSteps();
  assert.deepEqual(done(), [true, true, false]);
  assert.match(box.textContent, /Add a bot/);
  state.isOwner = false;
  page.renderStartSteps();
  assert.equal(box.hidden, true, "a paired device cannot do these steps");
});

const HANGUL = /[\uac00-\ud7a3]/;

test("the question before files are changed is in the language of the page", () => {
  const world = { state: { pendingConfirm: new Set() } };
  const shown = (task, lang) => pageParts([...BASICS, "isChannelTask", "confirmText", "confirmChoiceText"], world, lang).page.confirmText(task);
  const task = {
    bot_slug: "dalkak",
    confirm_question: "Confirm coding execution for @dalkak using codex/gpt-5.4 in workspace /w/app: Fix the parser",
    confirm_card: {
      kind: "coding", title: "Fix the parser", agent: "codex", model: "gpt-5.4", folder: "/w/app",
      from_channel: true, text: "Fix the parser\nand look at $& too"
    },
    execution_options: { origin: "channel" }
  };
  for (const lang of ["en", "ko"]) {
    const text = shown(task, lang);
    const head = text.slice(0, text.indexOf("\n\n"));
    for (const fact of ["@dalkak", "codex", "gpt-5.4", "/w/app", "Slack", "Fix the parser"]) assert.ok(head.includes(fact), `${lang}: ${fact}`);
    assert.ok(text.endsWith("\n\nFix the parser\nand look at $& too"), "the text itself comes last and whole");
    assert.equal(HANGUL.test(head), lang === "ko");
    assert.ok(!head.includes("Confirm coding"), head);
    assert.ok(!/[{}]/.test(head), "every placeholder is filled");
  }

  // The owner wrote this one, after something that a stranger wrote.
  for (const [lang, before] of [["en", /^The conversation before it contains text from people in a Slack/m], ["ko", /^앞선 대화에 Slack/m]]) {
    assert.match(shown({ ...task, execution_options: {} }, lang), before);
    assert.doesNotMatch(shown(task, lang), before);
  }

  // The agent may only be known when the part starts.
  const later = { ...task, confirm_card: { kind: "coding", title: "Fix it", folder: "/w/app", from_bots: ["@nubi", "@tok"] } };
  const text = shown(later, "ko");
  assert.ok(!/undefined|null|Slack/.test(text), text);
  assert.ok(text.includes("@nubi, @tok"));

  const risky = shown({ ...task, confirm_card: { kind: "risky", title: "Clean up", risky: "rm -rf" } }, "ko");
  assert.match(risky, /rm -rf/);
  assert.ok(!risky.includes("undefined"), risky);

  // What the page does not know is shown as it came.
  assert.equal(shown({ ...task, confirm_card: { ...task.confirm_card, kind: "new_kind" } }, "ko"), task.confirm_question);
  assert.equal(shown({ ...task, confirm_card: undefined }, "ko"), task.confirm_question);
});

test("a message does not follow the task of a stranger by itself", () => {
  const state = { tasksById: new Map(), replyParentId: null, parentClearedAfterId: 0 };
  const world = { state, getSelectedBotObj: () => ({ slug: "tok" }), getActiveSession: () => null, isTeamTask: () => false };
  const { page } = pageParts([...BASICS, "isChannelTask", "resolveComposerParentId"], world);
  const add = (id, options) => state.tasksById.set(id, { id, bot_slug: "tok", state: "done", execution_options: options });
  add(3, {});
  add(4, { origin: "channel" });
  assert.equal(page.resolveComposerParentId(), 3);
  state.replyParentId = 4;
  assert.equal(page.resolveComposerParentId(), 4, "the owner chose it");
  state.replyParentId = null;
  state.tasksById.delete(3);
  assert.equal(page.resolveComposerParentId(), null);
});

test("the choices of a confirmation are translated and keep their numbers", () => {
  const sent = [];
  const world = {
    state: { pendingConfirm: new Set(), pendingCancel: new Set() }, confirmTask: (...args) => sent.push(args),
    appendTeamBrief: () => {}
  };
  world.document = { createElement: (tag) => new FakeNode(tag), createTextNode: (text) => Object.assign(new FakeNode("#text"), { text }), activeElement: null };
  const { page } = pageParts([...BASICS, "isChannelTask", "confirmText", "confirmChoiceText", "buildConfirmCard"], world, "ko");
  const card = page.buildConfirmCard({
    id: 5, bot_slug: "dalkak", title: "Fix it", confirm_card: { kind: "coding", title: "Fix it" },
    confirm_options: ["Proceed as requested", "Run read-only / dry-run instead", "Cancel task", "Ask @kim"]
  }, false);
  const buttons = card.all((n) => n.tag === "button" && /^\[?\d/.test(n.textContent));
  assert.equal(buttons.length, 4);
  const labels = ["요청대로 진행", "파일은 바꾸지 않고 시험 실행", "이 작업만 취소", "Ask @kim"];
  buttons.forEach((button, i) => {
    assert.ok(button.textContent.includes(labels[i]), button.textContent);
    assert.ok(button.textContent.includes(String(i + 1)));
    button.click();
  });
  assert.deepEqual(sent, [[5, 0], [5, 1], [5, 2], [5, 3]]);
  // The guide names the first choice with the same words.
  const readme = readFileSync(new URL("../README.ko.md", import.meta.url), "utf8");
  assert.ok(readme.includes(`[1] = ${labels[0]}`));
});

test("a slug that cannot be used is explained at its field", async () => {
  const input = (name, value = "") => Object.assign(new FakeNode("input"), { name, value });
  const dom = {
    botCreateForm: new FakeNode("form"), botCreateName: input("", "번역 봇"), botCreateSlug: input("bot-slug", "tok"),
    botCreateDesc: input(""), botCreateProvider: input(""), botCreateModel: input(""), botCreateThinking: input(""),
    botCreateAccess: input(""), botCreateSubmit: new FakeNode("button"), botCreateToggle: new FakeNode("button")
  };
  dom.botCreateForm.appendChild(dom.botCreateSlug);
  dom.botCreateForm.reset = () => {};
  let answer = {};
  const toasts = [];
  const { page, texts } = pageParts([...BASICS, "createBot", "markField", "clearMark"], {
    dom, state: {}, Event: class { constructor(type) { this.type = type; } },
    apiFetch: async () => answer, extractErrMsg: (data) => data.error, showToast: (text) => toasts.push(text)
  }, "ko");
  const submit = () => page.createBot({ preventDefault() {} });
  const notes = () => dom.botCreateForm.all((n) => n.className === "msg-error").map((n) => n.textContent);
  for (const reason of ["taken", "invalid", "taken"]) {
    answer = { ok: false, status: 409, data: { error: "bot already exists: tok", field: "slug", reason } };
    await submit();
    assert.deepEqual(notes(), [texts[`botSlugErr_${reason}`]], "one message, and the last one");
    assert.equal(dom.botCreateSlug.getAttribute("aria-invalid"), "true");
    assert.equal(FakeNode.focused, dom.botCreateSlug);
  }
  assert.deepEqual(toasts, []);

  answer = { ok: false, status: 400, data: { error: "no such agent" } };
  await submit();
  assert.deepEqual(toasts.splice(0), ["no such agent"], "any other error is told as before");

  answer = { ok: true, status: 200, data: { bots: [], bot: null } };
  await submit();
  assert.deepEqual(notes(), []);
  assert.equal(dom.botCreateSlug.getAttribute("aria-invalid"), null);
});

test("an address or a number of days that is refused is explained with the words of the page", async () => {
  for (const lang of ["en", "ko"]) {
    let data;
    const toasts = [];
    const { page, texts } = pageParts([...BASICS, "postHosting"], {
      hostingUi: {}, state: { authenticated: true }, apiFetch: async () => ({ ok: false, status: 400, data }),
      showToast: (text) => toasts.push(text)
    }, lang);
    for (const reason of ["https", "port", "host", "ip", "localhost", "days"]) {
      data = { error: "invalid_config", reason, message: "public_origin must look like https://bots.example.com" };
      await page.postHosting("/config", {});
      const [text] = toasts.splice(0);
      assert.ok(text.includes(texts[reason === "days" ? "hostTtlLabel" : "hostAddressLabel"]), `${lang} ${reason}: ${text}`);
      assert.ok(!/public_origin|device_ttl|[{}]/.test(text), text);
      assert.equal(HANGUL.test(text), lang === "ko");
    }
    data = { error: "invalid_config", reason: "file", message: "team.toml: line 3" };
    await page.postHosting("/config", {});
    assert.deepEqual(toasts, ["team.toml: line 3"], "a broken file has its own message");
  }
});

test("names for screen readers and tooltips follow the language of the page", () => {
  const html = asset("index.html");
  const list = asset("app.js").match(/^  const ARIA_LABELS = \[[\s\S]*?^  \];/m)[0];
  const ARIA_LABELS = vm.runInNewContext(`${list}\nARIA_LABELS`);
  const nodes = {};
  const byId = (id) => {
    const tag = html.match(new RegExp(`<[^>]*\\sid="${id}"[^>]*>`));
    assert.ok(tag, `index.html has no #${id}`);
    if (!nodes[id]) {
      nodes[id] = new FakeNode("div");
      const keys = tag[0].match(/aria-keyshortcuts="([^"]*)"/);
      if (keys) nodes[id].setAttribute("aria-keyshortcuts", keys[1]);
    }
    return nodes[id];
  };
  const label = (lang) => {
    const { page, texts } = pageParts(["applyAriaLabels", "viewTitleKey"], { ARIA_LABELS, byId }, lang);
    page.applyAriaLabels();
    return texts;
  };
  const { navChannels, navSessions } = label("ko");
  const labelled = [...html.matchAll(/<[^>]*\s(aria-label|title)="[^>]*>/g)];
  assert.ok(labelled.length > 30);
  for (const [tag, name] of labelled) {
    const id = tag.match(/\sid="([^"]+)"/)?.[1];
    const said = nodes[id]?.getAttribute(name) ?? "";
    assert.ok(HANGUL.test(said) || said.startsWith(navChannels), `${name} in ${tag}`);
  }
  assert.equal(nodes["nav-sessions"].getAttribute("title"), `${navSessions} (1)`);
  const hidden = [...html.matchAll(/<label [^>]*class="sr-only"[^>]*>/g)].map(([tag]) => tag.match(/\sid="([^"]+)"/)[1]);
  assert.equal(hidden.length, 3);
  for (const id of hidden) assert.match(nodes[id].textContent, HANGUL);
  label("en");
  assert.equal(nodes["nav-sessions"].getAttribute("title"), "Bot Sessions (1)");
  assert.ok(Object.values(nodes).every((n) => !HANGUL.test(n.getAttribute("aria-label") ?? "")));
});

test("an open room has its own entry in the list of the chat", () => {
  const select = new FakeNode("select");
  Object.defineProperty(select, "options", { get: () => select.children });
  const dom = { chatSessionSelect: select, chatSessionKindPill: new FakeNode("span") };
  const session = { id: 4, kind: "direct", status: "open", title: "notes" };
  const state = { lang: "en", sessions: [session], selectedSessionId: null, activeRoomDetail: null };
  const { page, texts } = pageParts([...BASICS, "renderChatSessionBar", "kindLabel", "getActiveSession"], {
    state, dom, getSessionById: (id) => state.sessions.find((s) => String(s.id) === String(id)) ?? null
  });
  const shown = () => { page.renderChatSessionBar(); return select.children.map((o) => o.value); };
  assert.deepEqual(shown(), ["", "4"]);
  assert.equal(select.value, "");

  state.activeRoomDetail = { room: { id: "r1", name: "war-room" } };
  assert.deepEqual(shown(), ["", "room:r1", "4"]);
  assert.equal(select.value, "room:r1", "the direct thread is not chosen, so it can be chosen");
  assert.equal(select.children[1].textContent, `[${texts.kindRoom}] war-room`);

  state.activeRoomDetail = null;
  assert.deepEqual(shown(), ["", "4"]);
  assert.equal(select.value, "");
  // The room of a session is that session.
  state.activeRoomDetail = { room: { id: "r1", name: "war-room" } };
  state.selectedSessionId = 4;
  assert.deepEqual(shown(), ["", "4"]);
  assert.equal(select.value, "4");
});

test("choosing the direct thread or the room in that list goes there", () => {
  const source = asset("app.js");
  const from = source.indexOf('dom.chatSessionSelect.addEventListener("change", ');
  const handler = source.slice(from, source.indexOf("\n    });", from) + 8);
  const calls = [];
  const select = new FakeNode("select");
  const state = { selectedSessionId: null, activeRoomDetail: { room: { id: "r1" } }, roomFetchSeq: 0 };
  const { page } = pageParts(["leaveRoom", "openRoomInChat"], {
    dom: { chatSessionSelect: select }, state, setActiveView: (view) => calls.push(view),
    loadRoomDetail: (id) => calls.push(`room ${id}`), openSessionInChat: (id) => calls.push(`session ${id}`)
  });
  vm.runInContext(handler, page);
  const choose = (value) => { select.value = value; select.listeners.change(); };
  choose("");
  assert.equal(state.activeRoomDetail, null);
  assert.deepEqual(calls, []);
  choose("room:r1");
  choose("4");
  assert.deepEqual(calls, ["chat", "room r1", "session 4"]);
});

test("the steps of a run count its parts and do not call that a check", () => {
  const run = {
    state: "done", request: "x", gate: null,
    items: [1, 2, 3].map((id) => ({ id, state: "done", worker_slug: "nubi", route: null }))
  };
  for (const [lang, name] of [["en", "Parts"], ["ko", "부분"]]) {
    const { page, texts } = pageParts(["tf", "safeStr", "runSteps", "unique", "asPercent"], {
      isRunOpen: () => false, runWaits: () => false, botName: (slug) => slug
    }, lang);
    const steps = page.runSteps(run).map((step) => [texts[step[0]], step[1]]);
    assert.equal(steps.filter((step) => /3.*3/.test(step[1])).join(), `${name},${texts.teamStepOf.replace("{done}", 3).replace("{all}", 3)}`);
    assert.ok(!steps.some((step) => /^(Check|확인|검사)$/.test(step[0])));
  }
});

test("trying a request says which bot would fit but is resting", () => {
  const { page } = pageParts([
    ...BASICS, "buildTryResult", "teamWhy", "gateText", "gatePartsText", "bestAway", "reasonInText", "atBot",
    "matchedWords", "pickText"
  ], { teamConfig: () => ({ host_slug: "jeo" }), botName: (slug) => slug, teamUi: { page: {} }, state: { lang: "en" }, TEAM_FIT_MIN: 0.3 });
  const away = { slug: "nubi", eligible: false, score: 0.67, reason: "resting after bad results" };
  const why = (gate) => {
    const out = new FakeNode("div");
    page.buildTryResult(out, { gate });
    return out.all((n) => n.className === "team-why")[0].textContent;
  };
  const resting = { source: "one_job", shape: "direct", route: { source: "fallback_host", detail: "", candidates: [away] } };
  assert.match(why(resting), /@nubi/, "it names the bot that would fit");
  assert.ok(!/one job/i.test(why(resting)), why(resting));
  assert.match(why({ source: "one_job", shape: "direct", route: { source: "skills", detail: "", candidates: [] } }), /one job/i);
});

test("every bot that was asked for and is out keeps its own reason", () => {
  const keys = { "bot is paused": "teamStPaused", "not on the team": "teamReasonNotMember", "its login had trouble, waiting a little": "teamReasonLogin" };
  for (const lang of ["en", "ko"]) {
    const { page } = pageParts([
      ...BASICS, "buildTryResult", "teamWhy", "askedAway", "gateText", "gatePartsText", "bestAway", "reasonText", "reasonInText",
      "atBot", "matchedWords", "pickText"
    ], { teamConfig: () => ({ host_slug: "jeo" }), botName: (slug) => slug, teamUi: { page: {} }, state: { lang }, TEAM_FIT_MIN: 0.3, TEAM_REASON_KEYS: keys }, lang);
    const why = (detail) => {
      const out = new FakeNode("div");
      page.buildTryResult(out, { gate: { source: "mention", shape: "direct", route: { source: "fallback_host", detail, candidates: [], flags: ["rerouted"] } } });
      return out.all((n) => n.className === "team-why")[0].textContent;
    };
    const [paused, away, login] = Object.keys(keys).map((reason) => page.reasonInText(reason));
    assert.notEqual(paused, "bot is paused", "the reason is in the words of the page");
    const expect = lang === "en" ? [
      `You asked for @nubi, but it cannot take work now (${login}), so the host @jeo does it.`,
      `You asked for @nubi (${login}) and @tok (${paused}), but they cannot take work now, so the host @jeo does it.`,
      `You asked for @nubi (${login}), @tok (${paused}) and @memo (${away}), but they cannot take work now, so the host @jeo does it.`
    ] : [
      `@nubi 봇을 지정했지만 지금은 맡을 수 없어(${login}) 대표 봇(@jeo)이 합니다.`,
      `@nubi(${login}), @tok(${paused}) 봇을 지정했지만 지금은 모두 맡을 수 없어 대표 봇(@jeo)이 합니다.`,
      `@nubi(${login}), @tok(${paused}), @memo(${away}) 봇을 지정했지만 지금은 모두 맡을 수 없어 대표 봇(@jeo)이 합니다.`
    ];
    const one = "@nubi: its login had trouble, waiting a little";
    const two = `${one}, @tok: bot is paused`;
    assert.deepEqual([one, two, `${two}, @memo: not on the team`].map((log) => why(`${log}, so @jeo answers`)), expect);
  }
});

test("removing a bot says what the team loses with it", () => {
  const dom = { fleetBotsGrid: new FakeNode("div") };
  const state = { bots: [{ slug: "jeo" }, { slug: "nubi", description: "Slack 채널 요약 봇" }], pendingConfirmKey: "", dirty: {} };
  const teamUi = { live: null };
  const { page, texts } = pageParts([...BASICS, "renderFleetBots", "teamLossText", "truncate", "localHalf", "botDescription"], {
    dom, state, teamUi, isCardHeld: () => false, captureActionFocus: () => () => {}
  });
  const button = (slug) => dom.fleetBotsGrid.action(`bot-remove:${slug}`);
  const warning = (slug) => {
    state.pendingConfirmKey = "";
    page.renderFleetBots();
    assert.ok(!button(slug).getAttribute("aria-describedby"));
    button(slug).click();
    const id = button(slug).getAttribute("aria-describedby");
    return id ? dom.fleetBotsGrid.all((n) => n.id === id)[0].textContent : "";
  };
  const runs = (n) => texts.botRemoveRuns.replace("{n}", n);
  assert.equal(warning("jeo"), "", "without a team");
  assert.ok(dom.fleetBotsGrid.textContent.includes("Slack 채널 요약 봇"), "the owner's own words stay whole");
  teamUi.live = { enabled: true, host_slug: "jeo", led_runs: { jeo: 3 } };
  assert.equal(warning("nubi"), "", "any other bot goes alone");
  assert.equal(warning("jeo"), `${texts.botRemoveHost} ${runs(3)}`);
  teamUi.live = { enabled: true, host_slug: "nubi", led_runs: { jeo: 3 } };
  assert.equal(warning("jeo"), runs(3), "its runs go too when another bot leads now");
  assert.equal(warning("nubi"), texts.botRemoveHost);
  teamUi.live = { enabled: false, host_slug: "jeo", led_runs: { jeo: 1 } };
  assert.equal(warning("jeo"), texts.botRemoveRun, "a team that is off cannot be turned off");
});

test("the editor of a bot shows a starter text in the language of the page", async () => {
  const starter = { name: "Nubi", description: "Researches things. 자료를 찾습니다.", is_starter_text: true };
  const own = { name: "Mina", description: "Slack 채널 요약 봇", is_starter_text: false };
  for (const [lang, bot, half] of [
    ["en", starter, "Researches things."], ["ko", starter, "자료를 찾습니다."],
    // What the owner wrote stays whole, or saving a small change would drop the rest.
    ["en", own, own.description], ["ko", own, own.description]
  ]) {
    const botEditor = { seq: 0 };
    const { page } = pageParts([...BASICS, "localHalf", "botDescription", "openBotEditor", "cloneJson"], {
      state: { lang }, botEditor, botEditorDialog: () => ({ open: true }), byId: () => new FakeNode("div"),
      apiFetch: async () => ({ ok: true, data: { bot } })
    }, lang);
    await page.openBotEditor("nubi");
    assert.equal(botEditor.draft.description, half);
    assert.equal(botEditor.saved.description, half, "nothing counts as changed");
  }
});

/* The declarations of one CSS rule, the last one that has this selector and this indent. */
function cssRule(selector, indent = "") {
  const css = asset("app.css");
  const from = css.lastIndexOf(`\n${indent}${selector} {\n`);
  assert.ok(from >= 0, `app.css has no rule ${selector}`);
  return css.slice(from, css.indexOf(`\n${indent}}`, from));
}

test("above the chat only the text of a waiting card scrolls, never its answers", () => {
  const document = { createElement: (tag) => new FakeNode(tag), createTextNode: (text) => Object.assign(new FakeNode("#text"), { text }), activeElement: null };
  const world = {
    document, state: { pendingConfirm: new Set(), pendingCancel: new Set() },
    makeFold: (_key, head) => { const fold = new FakeNode("details"); fold.appendChild(head); return fold; }
  };
  const names = [...BASICS, "isChannelTask", "isTeamTask", "quotedBots", "unique", "confirmText", "confirmChoiceText", "appendTeamBrief", "buildConfirmCard"];
  for (const lang of ["en", "ko"]) {
    const { page, texts } = pageParts(names, world, lang);
    const long = "A line of the request.\n".repeat(300);
    for (const execution_options of [{}, { delegation: { kind: "item" } }]) {
      const task = {
        id: 5, bot_slug: "dalkak", prompt: long, execution_options, confirm_options: ["Proceed as requested", "Cancel task"],
        confirm_card: { kind: "coding", title: "Fix it", folder: "/w/app", text: long }
      };
      const card = page.buildConfirmCard(task, true);
      const [text] = card.all((n) => n.className === "confirm-card-text");
      const [choices] = card.all((n) => n.className === "confirm-choices");
      assert.ok(text.textContent.includes(long));
      if (execution_options.delegation) assert.ok(text.textContent.includes(texts.teamConfirmBrief), "what the bot is told scrolls too");
      assert.equal(choices.parentNode, card, "the answers are not in the part that scrolls");
      assert.ok(card.children.indexOf(choices) > card.children.indexOf(text));
      assert.equal(text.getAttribute("tabindex"), "0", "the keyboard can scroll it");
      assert.ok(text.getAttribute("aria-label"));
      assert.equal(page.buildConfirmCard(task, false).all((n) => n.className === "confirm-card-text")[0].getAttribute("tabindex"), null);
    }
  }
  assert.match(cssRule(".inline-confirm-banner .confirm-card-text"), /max-height: clamp\([\s\S]*overflow-y: auto/);
  assert.match(cssRule(".inline-confirm-banner .confirm-question"), /max-height: none/);
  // The card gets its room first, and the conversation what is left.
  for (const indent of ["", "  "]) {
    assert.doesNotMatch(cssRule(".inline-confirm-banner", indent), /max-height/);
    assert.match(cssRule(".thread-scroll", indent), /flex: 1 1 0;/);
  }
  // The options of the message box open by themselves for a coding task. That box scrolls first.
  assert.match(cssRule(".inline-confirm-banner:not([hidden]) ~ .composer-dock"), /flex: 0 10 auto;[\s\S]*overflow-y: auto/);
});

test("only as many waiting cards stand above the chat as fit there, also after the window changed", () => {
  const window = {};
  const { page } = pageParts(["maxChatCards"], { window });
  for (const [innerWidth, innerHeight, cards] of [[1280, 1080, 2], [1280, 860, 1], [768, 1100, 1], [390, 844, 1]]) {
    Object.assign(window, { innerWidth, innerHeight });
    assert.equal(page.maxChatCards(), cards, `${innerWidth}x${innerHeight}`);
  }
  assert.match(asset("app.js"), /if \(maxChatCards\(\) !== state\.lastMaxChatCards\) \{\n\s+state\.lastMaxChatCards = maxChatCards\(\);\n\s+if \(state\.activeView === "chat"\) renderThread\(false\);/);
});

test("a message from a channel does not stand under the name of the owner", () => {
  const dom = Object.fromEntries(["roomStatusBar", "roomMentionChips", "threadScroll", "chatConfirmBanner", "threadHeaderMeta", "threadList"].map((n) => [n, new FakeNode("div")]));
  for (const lang of ["en", "ko"]) {
    const state = { tasksById: new Map(), lang };
    ["queued", "running", "needs_confirm", "done", "failed", "cancelled"].forEach((name, i) => {
      state.tasksById.set(i + 1, { id: i + 1, bot_slug: "ops", state: name, prompt: "rename it", execution_options: { origin: "channel" } });
    });
    state.tasksById.set(9, { id: 9, bot_slug: "ops", state: "done", prompt: "my own", execution_options: { origin: "owner_web_ui" } });
    const { page, texts } = pageParts([...BASICS, "renderThread", "getSortedTasks", "isChannelTask", "isTeamRun"], {
      state, dom, window: {}, getSelectedBotObj: () => ({ slug: "ops" }), getActiveSession: () => null, isTeamTask: () => false,
      withTeamRuns: (turns) => turns, captureActionFocus: () => () => {}, withAvatar: (_slug, row) => row, findBot: () => null,
      reconcileChildren: (box, items, _key, sig, build) => { box.textContent = ""; items.forEach((item) => { sig(item); box.appendChild(build(item)); }); }
    }, lang);
    page.renderThread(false);
    const names = dom.threadList.children.map((turn) => turn.all((n) => n.className === "msg-author")[0].textContent);
    assert.deepEqual(names, [...Array(6).fill(texts.channelAuthor), texts.youLabel]);
    assert.match(texts.channelAuthor, /Slack.*Discord/);
    assert.notEqual(texts.channelAuthor, texts.youLabel);
  }
});

const GONE = ["setBots", "dropTask", "isTaskGone"];

test("the tasks of a bot that was removed elsewhere leave the page with it", () => {
  const state = {
    bots: [{ slug: "jeo" }, { slug: "dalkak" }], tasksById: new Map(), taskEventsById: new Map([[44, []]]),
    selectedBot: "jeo", selectedTaskId: 44, replyParentId: 44, thinkingLevels: [], profiles: [], goneBots: new Set()
  };
  let closed = 0;
  let asked = 0;
  const { page } = pageParts([...BASICS, ...GONE, "applySnapshot", "upsertTask"], {
    state, closeInspector: () => { closed += 1; }, connectSse: () => { asked += 1; }
  });
  const add = (id, bot_slug) => state.tasksById.set(id, { id, bot_slug, state: "needs_confirm" });
  add(43, "jeo");
  add(44, "dalkak");
  // The server still lists this task, although it no longer knows its bot.
  add(45, "old");
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "dalkak" }, { slug: "tok" }] }, false);
  assert.deepEqual([...state.tasksById.keys()], [43, 44, 45]);
  page.applySnapshot({ counts: {} }, false);
  assert.equal(state.tasksById.size, 3, "without a list of bots nothing is known about them");
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }], counts: {} }, false);
  assert.deepEqual([...state.tasksById.keys()], [43, 45]);
  assert.equal(state.taskEventsById.size, 0);
  assert.deepEqual([state.selectedTaskId, state.replyParentId, closed], [null, null, 1], "nothing on the page points to it");
  // The file of a bot could not be read for a moment. The page asks for everything once more.
  assert.equal(asked, 0);
  page.applySnapshot({ bots: [{ slug: "tok" }] }, false);
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }] }, false);
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }] }, false);
  assert.equal(asked, 1);
  // Every answer with a list of bots goes the same way.
  assert.doesNotMatch(asset("app.js"), /state\.bots = (res\.data|payload)\.bots/);
});

test("a task that the server does not have leaves the page", async () => {
  for (const [lang, sentence] of [["en", /does not exist any more/], ["ko", /더 이상 없습니다/]]) {
    let answer;
    const toasts = [];
    const state = { tasksById: new Map(), taskEventsById: new Map(), pendingConfirm: new Set(), pendingCancel: new Set(), selectedTaskId: null, replyParentId: null, taskDetailFetchSeq: 0 };
    const { page } = pageParts([...BASICS, ...GONE, "confirmTask", "cancelTask", "selectTask", "extractErrMsg"], {
      state, apiFetch: async () => answer, showToast: (text) => toasts.push(text)
    }, lang);
    for (const run of [() => page.confirmTask(44, 0), () => page.cancelTask(44), () => page.selectTask(44)]) {
      for (const [status, error, stays] of [[404, "task not found: 44", false], [404, "task_not_found", false], [404, "Tunnel not found", true], [409, "task #44 is not waiting", true], [500, "task not found: 44", true]]) {
        state.tasksById.set(44, { id: 44 });
        answer = { ok: false, status, data: { error } };
        await run();
        assert.equal(state.tasksById.has(44), stays, `${status} ${error}`);
        if (!stays) assert.match(toasts.at(-1), sentence);
      }
    }
  }
});

test("a page under an address that is no longer the saved one says so", () => {
  for (const [lang, sentence] of [["en", /^The address of this page is not the one saved in JeoBts\./], ["ko", /^이 페이지의 주소가 JeoBts에 저장된 주소와 다릅니다\./]]) {
    const { page } = pageParts([...BASICS, "isTaskGone", "extractErrMsg"], {}, lang);
    assert.match(page.extractErrMsg({ error: "invalid_host" }, 403), sentence);
  }
});

test("the initials of a bot are whole characters", () => {
  const { page } = pageParts(["safeStr", "botMonogram"], {});
  for (const [name, initials] of [
    ["코더 🛠", "코더"], ["🤖 Helper", "HE"], ["🤖 my helper", "MH"], ["👩‍💻", "👩"], ["코더".normalize("NFD"), "코더"],
    ["Jeo", "JE"], ["my-bot_2", "MB"], ["x", "X"], ["", "JB"], ["C++ tutor", "CT"]
  ]) {
    assert.equal(page.botMonogram(name), initials, name);
    assert.ok(page.botMonogram({ name }).isWellFormed());
  }
});

test("the name of the bot in the top bar is never shown empty", () => {
  const flags = (node) => Object.assign(node, { classList: { toggle: (name, on) => node.setAttribute(name, on), add() {}, remove() {} } });
  const nodes = {};
  const dom = new Proxy(nodes, { get: (all, name) => (all[name] ??= flags(new FakeNode("div"))) });
  dom.topbarBotPill.hidden = true;
  const state = { activeView: "team", counts: { needs_confirm: 0 }, dirty: {} };
  const VIEWS = ["sessions", "channels", "chat", "tasks", "jev", "skills", "ontology", "cua", "team"];
  // The first bots were just added on the Team page.
  const { page } = pageParts([...BASICS, "setActiveView", "renderTopbar", "viewTitleKey"], {
    state, dom, VIEWS, window: { innerWidth: 1280 }, getSelectedBotObj: () => ({ slug: "jeo" }), teamQuestions: () => 0
  });
  page.setActiveView("tasks");
  assert.deepEqual([dom.topbarBotPill.hidden, dom.topbarBotPill.textContent], [false, "@jeo"]);
  page.setActiveView("team");
  assert.equal(dom.topbarBotPill.hidden, true);

  // On a narrow phone the name makes room for the number of waiting cards.
  assert.equal(dom.topbarBotPill.getAttribute("is-beside-waiting"), "false");
  state.counts.needs_confirm = 2;
  page.renderTopbar();
  assert.equal(dom.topbarBotPill.getAttribute("is-beside-waiting"), "true");
  assert.match(cssRule(".topbar-bot-pill.is-beside-waiting", "  "), /display: none/);
  assert.match(cssRule(".topbar-right"), /flex-shrink: 0/);
});

test("the two fields for the AI of a new bot stay inside the form", () => {
  assert.match(cssRule(".sidebar-create-row"), /grid-template-columns: minmax\(0, 1fr\) minmax\(0, 1fr\);/);
  assert.match(cssRule(".sidebar-create-row", "  "), /grid-template-columns: minmax\(0, 1fr\);/);
});

test("the history of a task is told in the language of the page", () => {
  const task = {
    id: 8, bot_slug: "jeo", title: "Plan: Compare two laptops", execution_options: { delegation: { kind: "plan" } },
    confirm_question: "Confirm coding execution for @jeo", confirm_card: { kind: "run", title: "Compare" }
  };
  const lines = [
    ["queued", "Task queued: Plan: Compare two lap..."], ["started", "Task claimed for execution"], ["needs_confirm", task.confirm_question],
    ["stage", "Assembling prompt and recall memory for @jeo"], ["stage", "calling codex-cli (gpt-5.4)"], ["stage", "Finalizing response and recording audit trail"],
    ["confirmed", "Confirmed option 0: Proceed as requested"], ["cancelled", "Cancelled via confirmation option 2: Cancel task"], ["completed", "Task completed"],
    ["confirmed", "Confirmed with answer 1: Proceed as requested"], ["cancelled", "Cancelled with answer 3: Cancel task"],
    ["route_selected", "Selected codex-cli/gpt-5.4 (gpt-5.4)"], ["fallback", "Fallback hop 1: codex-cli/gpt-5.4 -> codex-cli/gpt-5.4 (AI)"]
  ];
  const source = asset("app.js");
  const from = source.indexOf("  const EVENT_TEXTS = [");
  const EVENT_TEXTS = vm.runInNewContext(`${source.slice(from, source.indexOf("\n  ];", from) + 5)}\nEVENT_TEXTS`);
  const names = [...BASICS, "eventText", "taskTitle", "knownText", "isTeamTask", "isChannelTask", "confirmText", "confirmChoiceText"];
  const load = (lang) => pageParts(names, { EVENT_TEXTS }, lang);
  const ko = load("ko");
  const en = load("en");
  for (const [kind, message] of lines) {
    const text = ko.page.eventText(task, { event_kind: kind, message });
    assert.match(text.replace(/Compare.*|@jeo|codex-cli|gpt-5\.4|AI/g, ""), /^[^A-Za-z]+$/, text);
    assert.match(text, HANGUL);
    assert.doesNotMatch(en.page.eventText(task, { event_kind: kind, message }), HANGUL);
    assert.match(ko.page.knownText("taskStep_", kind), HANGUL);
    assert.equal(en.page.knownText("taskStep_", kind), kind.replace("_", " "));
  }
  assert.ok(ko.page.eventText(task, { message: lines[6][1] }).includes(ko.texts.confirmOptProceed));
  assert.equal(ko.page.eventText(task, { message: "disk full" }), "disk full", "an unknown text stays as it is");
  assert.equal(ko.page.knownText("taskStep_", "new_kind"), "new_kind");
  assert.equal(ko.page.taskTitle(task), "계획: Compare two laptops");
  assert.equal(ko.page.taskTitle({ title: "Plan: a trip" }), "Plan: a trip", "the owner's own words stay whole");
});

test("the sessions page has no English words left in Korean, and no count that nobody knows", () => {
  const dom = Object.fromEntries(["sessionsKpiBar", "sessionsFilterBar", "sessionsGrid"].map((n) => [n, new FakeNode("div")]));
  const session = { id: 1, kind: "room", status: "active", title: "회의", bot_slug: "nubi", task_count: 7, room: { name: "회의실" } };
  const state = {
    channels: [{}], bots: [], rooms: [], sessions: [session], sessionFilter: "all", archivedSessions: [], dirty: {},
    thinkingLevels: [], sessionDrafts: {}
  };
  const { page } = pageParts([...BASICS, "renderSessionsView", "buildSessionCard", "knownText", "kindLabel", "makeStatCard"], {
    state, dom, SESSION_FILTERS: ["all", "archived"], DEFAULT_THINKING: [], captureActionFocus: () => () => {}, isCardHeld: () => false,
    formatTimestamp: () => "", roomCallExample: () => "@nubi"
  }, "ko");
  const archived = () => dom.sessionsFilterBar.action("session-filter:archived").all((n) => n.className === "filter-tab-count").map((n) => n.textContent);
  page.renderSessionsView();
  const shown = dom.sessionsGrid.all((n) => n.children.length === 0).flatMap((n) => [n.textContent, n.placeholder ?? ""]).join("|");
  assert.match(shown, /활성.*룸: 회의실.*작업 7개.*모드.*기본값/s);
  assert.doesNotMatch(shown.replaceAll("@nubi", ""), /[A-Za-z]/);
  assert.ok(dom.sessionsKpiBar.textContent.includes("채널 1개"));
  assert.deepEqual(archived(), []);
  state.archivedSessionsLoaded = true;
  page.renderSessionsView();
  assert.deepEqual(archived(), ["0"]);
});
