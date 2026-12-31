// The frame of the page: the joined script, names for screen readers, the head, the popup.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { BASICS, FakeNode, HANGUL, asset, cssRule, pageConst, pageParts } from "./page-parts.mjs";

test("the parts of the script are one valid script together", () => {
  // They stand inside one function, so no part can be checked alone.
  assert.doesNotThrow(() => new vm.Script(asset("app.js"), { filename: "app.js" }));
});

test("the script calls only functions that are there", () => {
  // Texts, comments and patterns away: they hold words that only look like a call.
  const code = asset("app.js").replace(/\/\*[\s\S]*?\*\/|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|(^|[\s(,=:!&|?])\/\/.*$|(?<=[[(=,:!&|?]\s*)\/(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\\n[])+\/[a-z]*/gm, " ");
  const known = new Set([...code.matchAll(/\bfunction\s+(\w+)/g), ...code.matchAll(/\b(?:const|let|var)\s+(\w+)/g)].map(([, name]) => name));
  for (const [, given] of code.matchAll(/\bfunction\s*\w*\(([^)]*)\)/g)) for (const name of given.match(/\w+/g) ?? []) known.add(name);
  const called = new Set([...code.matchAll(/(?<![\w.$])(\w+)\s*\(/g)].map(([, name]) => name));
  for (const word of ["function", "if", "for", "while", "switch", "catch", "return", "typeof", "await", "of", "in", "delete", "void", "throw", "else", "async"]) known.add(word);
  const ofBrowser = ["MutationObserver", "Notification", "EventSource", "Image", "Audio", "FileReader", "ResizeObserver", "IntersectionObserver"];
  assert.ok(called.size > 500, `${called.size} calls`);
  assert.deepEqual([...called].filter((name) => !known.has(name) && !(name in globalThis) && !ofBrowser.includes(name)), []);
});

test("names for screen readers and tooltips follow the language of the page", () => {
  const html = asset("index.html");
  const table = (name) => vm.runInNewContext(`${asset("app.js").match(new RegExp(`^  const ${name} = \\[[\\s\\S]*?^  \\];`, "m"))[0]}\n${name}`);
  const tables = { ARIA_LABELS: table("ARIA_LABELS"), ICON_LABELS: table("ICON_LABELS"), NAV_LABELS: table("NAV_LABELS") };
  const nodes = {};
  const byId = (id) => {
    const tag = html.match(new RegExp(`<[^>]*\\sid="${id}"[^>]*>`));
    assert.ok(tag, `index.html has no #${id}`);
    if (!nodes[id]) {
      nodes[id] = new FakeNode("div");
      for (const [, name, value] of tag[0].matchAll(/ (title|aria-keyshortcuts)="([^"]*)"/g)) nodes[id].setAttribute(name, value);
    }
    return nodes[id];
  };
  const state = { isOwner: true };
  const label = (lang) => {
    const { page, texts } = pageParts(["applyAriaLabels"], { ...tables, byId, state, deviceKey: (key) => key }, lang);
    page.applyAriaLabels();
    return texts;
  };
  const { pageJev, pageChannels, navActivity, navThisPhone } = label("ko");
  const labelled = [...html.matchAll(/<[^>]*\s(aria-label|title)="[^>]*>/g)];
  assert.ok(labelled.length >= 20, `${labelled.length} names`);
  for (const [tag, name] of labelled) {
    const id = tag.match(/\sid="([^"]+)"/)?.[1];
    const said = nodes[id]?.getAttribute(name) ?? "";
    assert.ok(HANGUL.test(said) || said.startsWith(pageChannels) || said === pageJev, `${name} in ${tag}`);
  }
  assert.equal(nodes["nav-tasks"].getAttribute("title"), `${navActivity} (4)`);
  const hidden = [...html.matchAll(/<label [^>]*class="sr-only"[^>]*>/g)].map(([tag]) => tag.match(/\sid="([^"]+)"/)[1]);
  assert.equal(hidden.length, 2);
  // The name of the message field says to whom it goes, see page-composer.
  for (const id of hidden.filter((id) => id !== "prompt-input-label")) assert.match(nodes[id].textContent, HANGUL);
  state.isOwner = false;
  label("ko");
  assert.equal(nodes["nav-phone-label"].textContent, navThisPhone, "a paired phone is not used from another phone");
  state.isOwner = true;
  label("en");
  assert.equal(nodes["nav-tasks"].getAttribute("title"), "Activity (4)");
  assert.ok(Object.values(nodes).every((n) => !HANGUL.test(n.getAttribute("aria-label") ?? "")));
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

test("the head says who you talk to, also before the bots are there", () => {
  const nodes = {};
  const dom = new Proxy(nodes, { get: (all, name) => (all[name] ??= new FakeNode("div")) });
  const state = { bots: [] };
  let chat = null;
  let waiting = [];
  const history = { tasks: new Map([[1, { state: "running", bot_slug: "jeo" }]]), runs: new Map() };
  const { page, texts } = pageParts([...BASICS, "renderChatHead", "chatStatus", "talkingBots", "unique"], {
    state, dom, renderedSigs: new WeakMap(), currentChatKey: () => "bot:jeo", chatInfo: () => chat, waitingItems: () => waiting,
    historyOf: () => history, isRunOpen: (run) => run.state === "running", findBot: () => ({ slug: "jeo" }), botName: (slug) => slug
  });
  page.renderChatHead();
  assert.deepEqual([dom.topbarTitle.textContent, dom.chatNameBtn.disabled, dom.listBadge.hidden], ["JeoBts", true, true]);

  chat = { name: "Jeo", title: "", kind: "bot", bot: "jeo", row: "bot:jeo", faces: ["jeo"] };
  page.renderChatHead();
  assert.deepEqual([dom.topbarTitle.textContent, dom.chatStatus.textContent, dom.chatNameBtn.disabled], ["Jeo", texts.rowWorking, false]);
  // It counts the bots: two messages in a row are still for one of them.
  history.tasks.set(2, { state: "queued", bot_slug: "jeo" });
  page.renderChatHead();
  assert.equal(dom.chatStatus.textContent, texts.rowWorking);
  const parts = (...items) => ({ state: "running", host_slug: "jeo", items: items.map(([worker_slug, state]) => ({ worker_slug, state })) });
  history.tasks.clear();
  history.runs.set("r1", parts(["nubi", "running"], ["tok", "running"], ["memo", "queued"]));
  page.renderChatHead();
  assert.equal(dom.chatStatus.textContent, texts.headWorkingBots.replace("{n}", "2"));
  history.runs.set("r1", parts(["nubi", "queued"]));
  history.runs.set("r2", { ...parts(["tok", "running"]), state: "completed" });
  page.renderChatHead();
  assert.equal(dom.chatStatus.textContent, texts.rowWorking, "the host plans, and a run that has ended does not count");
  // In a group, too: two bots called the same one.
  const bots = chat;
  chat = { ...bots, kind: "room", room: { id: "g1", active_handoff_count: 2 } };
  page.renderChatHead();
  assert.equal(dom.chatStatus.textContent, texts.headWorkingBots.replace("{n}", "2"), "its messages are not there yet");
  state.activeRoomDetail = { room: { id: "g1" }, handoffs: [["nubi", "done"], ["kkom", "running"], ["kkom", "queued"]].map(([to_bot, status]) => ({ to_bot, status })) };
  page.renderChatHead();
  assert.equal(dom.chatStatus.textContent, texts.rowWorking);
  chat = bots;
  waiting = [{ key: "bot:jeo" }, { key: "bot:nubi" }];
  page.renderChatHead();
  assert.equal(dom.chatStatus.textContent, texts.headWaits, "a question goes before work");
  assert.deepEqual([dom.listBadge.hidden, dom.listBadge.textContent], [false, "2"]);

  // On a narrow phone a long name makes room for the two buttons beside it.
  assert.match(cssRule(".chat-name"), /text-overflow: ellipsis/);
  assert.match(cssRule(".icon-btn"), /flex-shrink: 0/);
});

/* One element of index.html with everything inside it. */
function element(id) {
  const html = asset("index.html");
  const from = html.search(new RegExp(`<\\w+[^>]*\\sid="${id}"`));
  assert.ok(from >= 0, `index.html has no #${id}`);
  const tag = html.slice(from).match(/^<(\w+)/)[1];
  let depth = 0;
  for (const found of html.slice(from).matchAll(new RegExp(`<(/?)${tag}\\b[^>]*>`, "g"))) {
    depth += found[1] ? -1 : 1;
    if (depth === 0) return html.slice(from, from + found.index + found[0].length);
  }
  assert.fail(`#${id} is not closed`);
}

test("the page has six controls at rest, one popup and every container once", () => {
  // A part that is hidden at the start does not count.
  let main = element("main-column");
  for (const [, id] of main.matchAll(/<\w+[^>]*\sid="([^"]+)"[^>]*\shidden>/g)) if (main.includes(`id="${id}"`)) main = main.replace(element(id), "");
  const controls = [...main.matchAll(/<(?:button|input|select|textarea|a)\b[^>]*\sid="([^"]+)"/g)].map(([, id]) => id);
  assert.deepEqual(controls, ["mobile-menu-btn", "chat-name-btn", "chat-new-session-btn", "plus-btn", "prompt-input", "send-btn"]);

  const html = asset("index.html");
  assert.equal([...html.matchAll(/role="dialog"/g)].length, 2, "the popup and the sign-in");
  assert.doesNotMatch(html, /<dialog/);
  const ids = [...html.matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id);
  assert.equal(new Set(ids).size, ids.length, "no id twice");
  const popup = element("popup-body");
  for (const id of [
    "pg-menu", "pg-about", "view-sessions", "pg-newbot", "starter-bots", "pg-newgroup", "pg-newchannel", "pg-thread", "bot-editor", "view-tasks",
    "pg-details", "pg-run", "pg-phone", "pg-hosting", "hosting-section", "pg-settings", "tab-evolve", "nav-jev-mode", "logout-btn", "pg-ai",
    "agents-router-section", "view-jev", "view-team", "view-channels", "view-skills", "view-ontology", "view-cua", "pg-look", "key-list", "pg-status",
    "pg-plus", "coding-workspace-bar", "mode-control-wrap", "thinking-control-wrap", "dry-run-wrap", "require-confirm-wrap"
  ]) assert.ok(popup.includes(` id="${id}"`), `#${id} is not in the popup`);
  assert.ok(!element("app-shell").includes('id="say"'), "it speaks while the rest of the page is off");
});

test("the script asks only for elements that are there", () => {
  const html = asset("index.html");
  const source = asset("app.js");
  const asked = new Set([...source.matchAll(/byId\("([^"]+)"\)/g)].map(([, id]) => id));
  assert.ok(asked.size > 200, `${asked.size} elements`);
  for (const id of asked) assert.ok(html.includes(` id="${id}"`) || source.includes(`.id = "${id}"`), `no #${id}`);
});

/* The pages as they are registered in the script. */
function registeredPages(world, lang) {
  const { page, texts } = pageParts([...BASICS, "setActiveView"], { PAGES: {}, ...world }, lang);
  const source = asset("app.js");
  for (const [block] of source.matchAll(/^  PAGES\.\w+ = \{\n[\s\S]*?\n  \};/gm)) vm.runInContext(block, page);
  vm.runInContext(source.match(/^  const PAGE_OF_VIEW = \{[\s\S]*?^  \};/m)[0], page);
  return { page, texts };
}

test("every page has a place and a title in both languages, and the old names still open them", () => {
  const state = { isOwner: true, lang: "en" };
  const chatInfo = () => ({ name: "Jeo" });
  const world = { state, chatInfo, botName: (slug) => slug, currentChatKey: () => "bot:jeo", dom: {} };
  const en = registeredPages(world, "en").page.PAGES;
  const ko = registeredPages(world, "ko").page.PAGES;
  assert.deepEqual(Object.keys(en).sort(), [
    "about", "activity", "add", "ai", "botedit", "channels", "details", "earlier", "hosting", "jev", "look", "memory", "msg", "newbot", "newchannel",
    "newgroup", "phone", "plus", "run", "screen", "settings", "skills", "status", "team", "thread"
  ]);
  const { texts } = pageParts([], {});
  for (const [name, page] of Object.entries(en)) {
    assert.ok(["page", "menu"].includes(page.size), name);
    assert.ok(element("popup-body").includes(` id="${page.node}"`), `${name} has no container`);
    assert.ok(page.title("jeo"), name);
    assert.ok(!page.tip || texts[page.tip], `${name}: no text ${page.tip}`);
    assert.equal(Boolean(page.dirty), Boolean(page.drop), `${name}: what can be unsaved can be thrown away`);
    if (!["about", "jev", "channels"].includes(name)) assert.match(ko[name].title("jeo"), HANGUL, name);
  }
  assert.equal(ko.about.title(), "Jeo");
  assert.deepEqual(
    Object.keys(en).filter((name) => en[name].looks).sort(),
    ["ai", "botedit", "channels", "jev", "memory", "screen", "skills", "team"], "a paired device only looks there"
  );

  const opened = [];
  const { page } = registeredPages({ ...world, openPopup: (name) => opened.push(name), showChat: () => opened.push("chat") }, "en");
  for (const view of ["sessions", "channels", "tasks", "jev", "skills", "ontology", "cua", "team", "chat"]) page.setActiveView(view);
  assert.deepEqual(opened, ["earlier", "channels", "activity", "ai", "skills", "memory", "screen", "team", "chat"]);
});

/* The popup with a history that answers later, as the one of a browser does. */
function popupWorld() {
  const trips = [];
  const entries = [null];
  let at = 0;
  const popup = { layers: [], target: null, after: [], timer: null, asked: null };
  const history = {
    pushState: (entry) => { entries.splice(at + 1, Infinity, entry); at += 1; },
    replaceState: (entry) => { entries[at] = entry; },
    go: (steps) => trips.push(steps)
  };
  const state = { dirty: {}, page: "" };
  const { page } = pageParts([
    "goTo", "travel", "runAfter", "arriveAt", "onPopState", "pushLayer", "backPopup", "lowestLayer", "listLayers", "closePopup", "showChat", "isNarrow",
    "leavePage", "unsavedBelow", "closeByOwner"
  ], {
    popup, state, LIST_LAYER: "list:", window: { innerWidth: 1280, history, setTimeout: () => 1, clearTimeout: () => {} },
    PAGES: {}, dom: { popupAskKeep: new FakeNode("button") }, isEditableElement: () => false, paintLayers: () => { state.page = popup.layers.at(-1)?.name ?? ""; }
  });
  const arrive = () => {
    at += trips.shift();
    assert.ok(at >= 0, "it left JeoBts");
    page.onPopState({ state: entries[at] });
  };
  const open = (...names) => names.forEach((name) => page.pushLayer({ name }));
  return { page, popup, trips, arrive, open, names: () => popup.layers.map((layer) => layer.name), place: () => at };
}

test("closing twice at once does not leave the page", () => {
  const { page, popup, trips, arrive, open, names, place } = popupWorld();
  open("settings", "ai");
  page.closePopup();
  page.closePopup();
  page.backPopup();
  assert.deepEqual(trips, [-2], "one travel at a time");
  arrive();
  assert.deepEqual([names(), place(), popup.target, trips], [[], 0, null, []]);

  // Two steps back while the first is still under way: the second one lowers the target.
  open("settings", "ai", "hosting");
  page.backPopup();
  page.backPopup();
  arrive();
  arrive();
  assert.deepEqual([names(), place(), trips], [["settings"], 1, []]);

  // What comes after closing waits until the browser has arrived.
  const order = [];
  page.closePopup(() => order.push("then"));
  assert.deepEqual(order, []);
  arrive();
  assert.deepEqual([order, names()], [["then"], []]);
  page.closePopup(() => order.push("now"));
  assert.deepEqual([order, trips], [["then", "now"], []], "nothing is open, so nothing travels");
});

test("Back takes one page away, and Forward does not open it again", () => {
  const { page, trips, arrive, open, names, place } = popupWorld();
  open("settings", "ai");
  trips.push(-1);
  arrive();
  assert.deepEqual([names(), place()], [["settings"], 1]);
  trips.push(1);
  arrive();
  assert.deepEqual([names(), trips], [["settings"], [-1]], "it goes back by itself");
  arrive();
  assert.deepEqual([names(), place()], [["settings"], 1]);

  // On a phone the list lies under the pages. X closes the pages, a chat closes both.
  page.window.innerWidth = 390;
  page.closePopup();
  arrive();
  open("list:", "activity", "details");
  page.closePopup();
  arrive();
  assert.deepEqual([names(), place()], [["list:"], 1]);
  page.showChat();
  arrive();
  assert.deepEqual([names(), place()], [[], 0]);
});

test("a list that is below the pages goes away when the window has grown", () => {
  const { page, trips, arrive, open, names, place } = popupWorld();
  open("list:", "activity");
  trips.push(-1);
  arrive();
  assert.deepEqual([names(), trips], [["list:"], [-1]], "it would only be a dead step back");
  arrive();
  assert.deepEqual([names(), place(), trips], [[], 0, []]);
  // On a phone it stays.
  page.window.innerWidth = 390;
  open("list:", "activity");
  trips.push(-1);
  arrive();
  assert.deepEqual([names(), trips], [["list:"], []]);
});

test("X over a page with unsaved edits comes back to it and asks", () => {
  const { page, popup, trips, arrive, open, names } = popupWorld();
  let dirty = true;
  page.PAGES.team = { dirty: () => dirty };
  page.PAGES.activity = {};
  open("settings", "team", "activity");
  page.state.page = "activity";
  page.closeByOwner();
  assert.deepEqual(trips, [-1]);
  arrive();
  assert.deepEqual([names(), typeof popup.asked, trips], [["settings", "team"], "function", []]);
  // Thrown away: now it leaves as it was asked to.
  dirty = false;
  popup.asked();
  arrive();
  assert.deepEqual(names(), []);
});

test("a paired device sees everything of a page and changes nothing", () => {
  const node = new FakeNode("section");
  node.querySelectorAll = (rule) => node.all((n) => (rule === ".is-locked" ? n.classList.contains("is-locked") : ["button", "input"].includes(n.tag)));
  const control = (tag, action, more = {}) => {
    const made = node.appendChild(new FakeNode(tag));
    made.setAttribute("data-action", action);
    return Object.assign(made, more);
  };
  const save = control("button", "save");
  const name = control("input", "team-host");
  const works = [control("button", "info:team-host"), control("button", "copy:address"), control("button", "team-try"), control("input", "team-try-text")];
  const PAGES = { team: { node: "view-team", looks: /^team-try/ }, skills: { node: "view-team", looks: true }, plus: { node: "view-team" } };
  const state = { page: "team", isOwner: true };
  const { page } = pageParts(["lockPage"], { state, PAGES, LOOKS_ANYWHERE: pageConst("LOOKS_ANYWHERE"), byId: () => node });
  const locked = () => node.children.filter((n) => n.disabled && n.classList.contains("is-locked"));
  page.lockPage();
  assert.deepEqual(locked(), []);
  state.isOwner = false;
  page.lockPage();
  assert.deepEqual(locked(), [save, name]);
  state.isOwner = true;
  page.lockPage();
  assert.ok(node.children.every((n) => !n.disabled), "the owner signs in on the same page");
  Object.assign(state, { isOwner: false, page: "plus" });
  page.lockPage();
  assert.deepEqual(locked(), [], "only pages that say so");
  state.page = "skills";
  page.lockPage();
  assert.deepEqual(locked(), [save, name, ...works.slice(2)], "what explains and what copies always works");
  assert.match(cssRule(".popup-page button.is-locked:not([aria-pressed])"), /display: none/);
});

test("the pages that make something new open only for the owner, except a group", () => {
  const state = { isOwner: false, lang: "en" };
  const { PAGES } = registeredPages({ state, chatInfo: () => null, botName: (slug) => slug, currentChatKey: () => "", dom: {} }, "en").page;
  assert.deepEqual(Object.keys(PAGES).filter((name) => PAGES[name].owner).sort(), ["newbot", "newchannel", "thread"]);
  const popup = { layers: [], target: null };
  const { page } = pageParts(["openPopup"], {
    state, PAGES, popup, dom: { authOverlay: { hidden: true } }, topLayer: () => null, pushLayer: (layer) => popup.layers.push(layer.name)
  });
  page.openPopup("newbot");
  assert.deepEqual(popup.layers, []);
});

test("the second click of a double click does not hit what the first one brought up", () => {
  let now = 1000;
  let seen = null;
  const popup = {};
  const { page } = pageParts(["controlOf", "isSameControl", "isStrayClick", "onAnyClick"], {
    popup, lastClick: null, Date: { now: () => now }, document: { elementFromPoint: () => seen }
  });
  const button = (id, textContent) => ({ id, textContent, localName: "button", getAttribute: () => null, closest() { return this; } });
  /* Clicks on `node` after `wait` ms while `screen` lies at that point. Tells whether the click counts. */
  const click = (node, { wait = 100, detail = 1, x = 50, screen = node } = {}) => {
    now += wait;
    seen = screen;
    let stopped = 0;
    page.onAnyClick({ target: node, detail, clientX: x, clientY: 50, preventDefault: () => { stopped += 1; }, stopImmediatePropagation: () => { stopped += 1; } });
    assert.ok(stopped === 0 || stopped === 2, "stopped as a whole");
    return stopped === 0;
  };
  const activity = button("nav-tasks", "Activity");
  const confirm = button("yes", "Go on");
  assert.ok(click(activity));
  assert.ok(!click(confirm), "a question that came up under the finger is not answered");
  assert.ok(!click(confirm, { detail: 2, wait: 700 }), "nor by a slow double click of the system");
  assert.equal(popup.clicked, activity, "it is not remembered as the opener");
  assert.ok(click(confirm, { wait: 600 }), "a click on purpose counts");

  assert.ok(click(activity, { wait: 900 }));
  assert.ok(click(confirm, { x: 90, screen: confirm }), "quick clicks at two places count");
  assert.ok(click(activity, { wait: 900 }));
  assert.ok(click(confirm, { x: 60, screen: activity }), "two buttons side by side");
  assert.ok(click(activity, { wait: 900 }));
  assert.ok(click(confirm, { detail: 0 }), "keys and screen readers");

  const more = button("more", "Show more");
  assert.ok(click(more, { wait: 900 }));
  assert.ok(click(button("more", "Show more")), "the same button, drawn again");
  const remove = button("remove", "Remove");
  assert.ok(click(remove, { wait: 900 }));
  remove.textContent = "Delete it";
  assert.ok(!click(remove), "the last question before removing needs a click of its own");

  // The name of a switch clicks the switch by itself.
  const box = button("dry", "");
  const name = { ...button("", "Only a test"), localName: "label", control: box, closest() { return this; } };
  assert.ok(click(name, { wait: 900 }));
  assert.ok(click(box, { wait: 0, screen: name }));
  assert.ok(click(name));
});

test("a held Enter key is one press", () => {
  const { page } = pageParts(["onHeldEnter"], {});
  const stopped = (localName, more = {}) => {
    let no = false;
    page.onHeldEnter({ key: "Enter", repeat: true, target: { localName }, preventDefault: () => { no = true; }, ...more });
    return no;
  };
  assert.ok(stopped("button"), "the first press turned Remove into the last question; the second one must be a new one");
  assert.ok(stopped("input"), "nor does it send a form again and again");
  assert.ok(!stopped("button", { repeat: false }));
  assert.ok(!stopped("textarea"), "new lines go on");
  assert.ok(!stopped("button", { key: "ArrowDown" }));
  assert.match(asset("app.js"), /\n    document\.addEventListener\("keydown", onHeldEnter, true\);\n/);
});

test("one step back leads to the button that opened the page", () => {
  const dom = { popupBody: new FakeNode("div"), popupTitle: new FakeNode("h2"), promptInput: new FakeNode("textarea") };
  const row = dom.popupBody.appendChild(new FakeNode("button"));
  let opener = row;
  const { page } = pageParts(["focusAfterClosing", "focusOpened"], {
    dom, state: { page: "activity" }, PAGES: { activity: { size: "page" } }, isNarrow: () => false, findOpener: () => opener, LIST_LAYER: "list:"
  });
  Object.defineProperty(page.document, "activeElement", { get: () => FakeNode.focused });
  const back = () => { FakeNode.focused = null; page.focusAfterClosing({ name: "details", from: {} }); return FakeNode.focused; };
  assert.equal(back(), row);
  opener = null;
  assert.equal(back(), dom.popupTitle, "the row is gone");
  opener = new FakeNode("button");
  assert.equal(back(), dom.popupTitle, "a button outside of the page did not lead away from it");
  // Closing the last page is as it was.
  page.state.page = "";
  assert.equal(back(), opener);
  opener = null;
  assert.equal(back(), dom.promptInput);
});

test("a menu opens beside its button, also when that was scrolled out of sight", () => {
  const dom = new Proxy({}, { get: (all, name) => (all[name] ??= new FakeNode("div")) });
  const popup = { layers: [], anchor: null };
  const seen = [];
  const opener = Object.assign(new FakeNode("button"), { scrollIntoView: (how) => seen.push(how.block) });
  const { page } = pageParts(["paintLayers", "topLayer", "listLayers"], {
    dom, popup, state: {}, LIST_LAYER: "list:", byId: (id) => dom[id], findOpener: () => opener,
    PAGES: { msg: { size: "menu", node: "pg-menu" }, activity: { size: "page", node: "pg-activity" } }
  });
  popup.layers = [{ name: "activity", from: {}, scroll: 0 }];
  page.paintLayers();
  assert.deepEqual([seen, popup.anchor], [[], null], "a page has its own place");
  popup.layers = [{ name: "msg", from: {}, scroll: 0 }];
  page.paintLayers();
  assert.deepEqual([seen, popup.anchor], [["nearest"], opener]);
});

test("with the colours of a contrast theme a switch still shows whether it is on", () => {
  const css = asset("app.css");
  const from = css.indexOf("@media (forced-colors: active) {");
  assert.ok(from >= 0);
  const block = css.slice(from, css.indexOf("\n}", from));
  const rule = (selector) => block.slice(block.indexOf(selector)).match(/\{([^}]*)\}/)[1];
  assert.match(rule('input[role="switch"]:checked,'), /background: Highlight;\s+forced-color-adjust: none/);
  assert.match(rule('input[role="switch"]::after,'), /background: ButtonText;\s+forced-color-adjust: none/);
  assert.match(rule('button[aria-pressed="true"]'), /outline: 2px solid Highlight/);
});

test("the name of a tick box is big enough for a finger everywhere", () => {
  // In 130-narrow.css it gets 44 px. A stronger rule elsewhere would take that back.
  assert.doesNotMatch(asset("app.css"), /[^\s,] \.checkbox-label \{[^}]*min-height/);
});

test("Tab stops at a fold and not at what is inside a closed one", () => {
  const { page } = pageParts(["getFocusableElements"], {});
  const fold = { summary: null };
  const node = (name, more) => ({ name, localName: "button", disabled: false, closest: () => null, checkVisibility: () => true, ...more });
  const inFold = (open) => (rule) => (rule === "details:not([open])" && !open ? fold : null);
  const summary = node("summary", { localName: "summary", parentElement: fold, closest: inFold(false) });
  const all = [
    node("first"), node("off", { disabled: true }), node("hidden", { closest: (rule) => (rule === "[hidden]" ? {} : null) }),
    node("not shown", { checkVisibility: () => false }), node("in an open fold", { closest: inFold(true) }), summary, node("in a closed fold", { closest: inFold(false) })
  ];
  let asked = "";
  const found = page.getFocusableElements({ querySelectorAll: (rule) => { asked = rule; return all; } });
  assert.equal(found.map((n) => n.name).join(), "first,in an open fold,summary");
  assert.match(asked, /summary/);
});

const BUBBLE = [...BASICS, "infoDot", "explain", "staysVisible", "describeControl", "addName", "makeField", "makeSwitch"];
function bubbleWorld(more, lang) {
  return pageParts(BUBBLE.filter((name) => !more[name]), {
    bubbleCount: 0, hasPopover: () => true, STAYS: pageConst("STAYS"), STAYS_LIKE: pageConst("STAYS_LIKE"),
    nameControl: (node, name) => { node.name = name; node.setAttribute("data-action", name); }, ...more
  }, lang);
}

/* Who does not read one of these could lose something, send something out, let somebody in, or not
   get on. `*`: every text whose name begins, ends or goes on like that. */
const MUST_STAY = `
  confirmAsk_* confirmAgent confirmFolder confirmTitle confirmFromChannel confirmAfterChannel confirmFromBots teamConfirmFrom
  teamAskOutcome teamAskNoBot teamAskReported
  codingModeHint teamMayChangeHint teamApprovalHint botEditAccessUp botEditCodeFolderNeeded botEditMcpHint teamPlannerRulesHint
  botEditFolderHint botEditToolsHint botEditAccessFull
  sessionPostHint sessionPollOnceHint teamJevHint teamMemoryHint teamJevElsewhere chipPost
  channelSecurityNote aiKeyNote providersVaultErrorHint
  hostPairHint hostPairLocalOnly hostPairIosHint hostPairSubtitle hostTunnelHint hostNoAddress authSubtitle
  botRemoveHost botRemoveRun botRemoveRuns teamRemoveAlso teamRemovedNote teamOffWarn hideOlderNote startAgainNote aboutDeleteNote
  evolveRollbackPrompt*
  uncheckedNote teamReportNote evolveCuaDisabledDesc evolveCuaEnabledDesc teamJevStrictNote testDone lookOnly
  channelEmpty noAiLine
  *Err* channelProblem_* botEditFolder_* botEditNeed_* teamNeed_* botEditSoulLocked botEditFolderLocked botAccessHint teamConflict
  teamClash teamBad* hostOwnerOnly hostRemoteNote startAiHint startBotsHint`.trim().split(/\s+/);

test("what could cost the owner something is never hidden in a bubble", () => {
  const { page, texts } = bubbleWorld({ tf: (key) => key });
  const like = (name) => new RegExp(`^${name.replaceAll("*", ".*")}$`);
  // Some of these texts come with a later part of the work. Their names are kept already.
  const names = MUST_STAY.flatMap((name) => (name.includes("*") ? Object.keys(texts).filter((key) => like(name).test(key)) : [name]));
  assert.ok(names.length > 100, `${names.length} texts`);
  for (const key of names) {
    const control = new FakeNode("input");
    const line = page.explain(control, "Name", key);
    assert.deepEqual([line.tag, line.className, line.textContent], ["p", "form-hint", key]);
    assert.equal(line.all((n) => n.tag === "button").length, 0, key);
    assert.equal(control.getAttribute("aria-describedby"), line.id, key);
  }
  for (const key of ["teamOnHint", "teamJevModeHint_off", "tipTeam", "tipPhone", "botEditSoulHint", "botEditCodeFolderHint", "jevModeCardSubtitle"]) {
    const control = new FakeNode("input");
    control.id = "it";
    const made = page.explain(control, "Name", key);
    const [button, bubble] = made.children;
    assert.deepEqual([button.tag, button.className, bubble.className, bubble.textContent], ["button", "info", "tip", key]);
    assert.equal(button.getAttribute("popovertarget"), bubble.id);
    assert.deepEqual([bubble.getAttribute("popover"), bubble.getAttribute("role")], ["auto", "note"]);
    assert.equal(control.getAttribute("aria-describedby"), bubble.id, "it is read without opening anything");
    assert.equal(button.getAttribute("data-action"), "info:it", "the focus finds it again when the page is drawn anew");
  }
});

test("a field has its name for screen readers, and the i stands beside it", () => {
  for (const lang of ["en", "ko"]) {
    const { texts } = pageParts([], {}, lang);
    const { page } = bubbleWorld({ t: (key) => texts[key] ?? key }, lang);
    const control = (name) => Object.assign(new FakeNode("input"), { name });
    const input = control("team:priority 1");
    const field = page.makeField(texts.teamPriority, input, "teamPriorityHint");
    const label = field.all((n) => n.tag === "label")[0];
    const dot = field.all((n) => n.className === "info")[0];
    assert.equal(field.tag, "div", "a click on the i must not go to the field");
    assert.deepEqual([label.htmlFor, label.textContent], [input.id, texts.teamPriority]);
    assert.ok(input.id && !label.contains(dot) && label.parentNode.contains(dot));
    assert.equal(dot.getAttribute("aria-label"), texts.aboutTip.replace("{name}", texts.teamPriority));

    const box = page.makeSwitch("team-jev", texts.teamJev, "teamJevHint", true, () => {});
    assert.equal(box.all((n) => n.className === "info").length, 0);
    assert.ok(box.textContent.includes(texts.teamJevHint), "this one is always seen");
    // A text that is no key, and a key with a value in it.
    assert.ok(page.makeField("Name", control("a"), "Just words.").textContent.includes("Just words."));
    const command = page.makeField("Name", control("b"), ["botEditAccessFull", { slug: "nubi" }]);
    assert.ok(command.textContent.includes("jbs edit nubi"));
  }
});

/* What stands between the brackets of every call of `name` in the script. */
function callsOf(name) {
  const source = asset("app.js");
  return [...source.matchAll(new RegExp(`(?<!function )\\b${name}\\(`, "g"))].map((found) => {
    let depth = 0;
    let at = found.index + name.length;
    do {
      if (source[at] === "(") depth += 1;
      if (source[at] === ")") depth -= 1;
      at += 1;
    } while (depth > 0);
    return source.slice(found.index, at);
  });
}

test("every explanation has a text in both languages", () => {
  const html = asset("index.html");
  const source = asset("app.js");
  const asked = new Set();
  for (const name of ["infoDot", "explain", "makeField", "makeSwitch", "describeControl", "addName"]) {
    const calls = callsOf(name);
    assert.ok(calls.length > 0, name);
    for (const [, key] of calls.join("\n").matchAll(/"([a-z]+[A-Z]\w*)"/g)) asked.add(key);
  }
  for (const [, key] of source.matchAll(/^ .* tip: "(\w+)"/gm)) asked.add(key);
  for (const [, key] of html.matchAll(/ data-(?:tip|name)="(\w+)"/g)) asked.add(key);
  // Some come from a list: these names are only given to texts.
  for (const [, key] of source.matchAll(/"((?:tip|team|botEdit)[A-Z]\w*Hint|tip[A-Z]\w*)"/g)) asked.add(key);
  assert.ok(asked.size > 45, `${asked.size} names`);
  for (const lang of ["en", "ko"]) {
    const { texts } = pageParts([], {}, lang);
    for (const key of asked) {
      assert.ok(key.endsWith("_") ? Object.keys(texts).some((name) => name.startsWith(key)) : texts[key], `${lang}: no text ${key}`);
    }
  }
  // Each "i" of the page itself belongs to a control.
  for (const [tag] of html.matchAll(/<span[^>]* data-tip="[^>]*>/g)) assert.ok(html.includes(` id="${tag.match(/data-for="([^"]+)"/)?.[1]}"`), tag);
});

test("the i at the end of a sentence keeps the last words with it", () => {
  const { page } = pageParts([...BASICS, "textWithDot"], { infoDot: () => Object.assign(new FakeNode("button"), { text: "(i)" }) });
  for (const [text, end] of [["Nobody can open JeoBts with it.", "JeoBts with it."], ["Two words", "Two words"]]) {
    const line = page.textWithDot("phone-text", text, "Phone", "aTip");
    assert.equal(line.textContent, `${text}(i)`);
    assert.equal(line.lastChild.textContent, `${end}(i)`);
    assert.equal(line.lastChild.className, "text-end");
  }
  assert.match(cssRule(".text-end"), /white-space: nowrap/);
  assert.match(cssRule(".text-end .tip"), /white-space: normal/, "the bubble stands in it");
});

test("Escape closes only the bubble, then only the page", () => {
  let bubble = true;
  let closed = 0;
  let steps = 0;
  const popup = { layers: [{ name: "team" }] };
  const world = { popup, state: {}, dom: {}, isBubbleOpen: () => bubble, hasPopover: () => true, closeBubble: () => { closed += 1; }, stepBack: () => { steps += 1; } };
  const { page } = pageParts(["onEscape"], world);
  const key = { target: null, preventDefault() {} };
  page.onEscape(key);
  assert.deepEqual([closed, steps], [0, 0], "the browser closes it, and nothing else happens");
  page.hasPopover = () => false;
  page.onEscape(key);
  assert.deepEqual([closed, steps], [1, 0]);
  bubble = false;
  for (const no of [{ repeat: true }, { isComposing: true }, { keyCode: 229 }, { defaultPrevented: true }]) page.onEscape({ ...key, ...no });
  assert.equal(steps, 0, "a held key and Korean input close nothing");
  page.onEscape(key);
  assert.equal(steps, 1);
  // The field for a model of one's own stands in "+". What was left open there takes no Escape away.
  let own = 0;
  Object.assign(page, { state: { customPinnedOpen: true }, isPage: (name) => name === popup.layers[0].name, closeCustomPinned: () => { own += 1; } });
  page.onEscape(key);
  assert.deepEqual([steps, own], [2, 0]);
  popup.layers = [{ name: "plus" }];
  page.onEscape(key);
  assert.deepEqual([steps, own], [2, 1]);
});

test("an error stays until it is closed, and the next one waits for that", () => {
  const box = new FakeNode("div");
  const timers = [];
  let line = null;
  const { page, texts } = pageParts([...BASICS, "showToast", "drawToast", "endToast"], {
    dom: { toastContainer: box, promptInput: new FakeNode("textarea") }, state: { page: "" }, laterErrors: [], TOAST_TTL_MS: 4000,
    keepThreadEnd: (change) => change(), window: { setTimeout: (run, ms) => timers.push(ms) }, connectionNote: () => line
  });
  Object.defineProperty(FakeNode.prototype, "isConnected", { configurable: true, get() { return box.contains(this); } });
  box.querySelector = () => box.all((n) => n.tag === "button")[0];
  const seen = () => box.children.map((toast) => [toast.getAttribute("role"), toast.firstChild.textContent].join(" "));
  const close = () => box.all((n) => n.tag === "button")[0].click();

  page.showToast("Saved", "success");
  page.showToast("Copied", "success");
  assert.deepEqual(seen(), ["status Copied"], "one at a time");
  assert.ok(timers.length === 2 && timers.every((ms) => ms > 4000), "it goes by itself, a longer one later");

  page.showToast("No answer", "error");
  page.showToast("Not saved", "error");
  page.showToast("Not saved", "error");
  page.showToast("No answer", "error");
  assert.deepEqual([seen(), timers.length], [["alert No answer"], 2]);
  assert.equal(box.all((n) => n.tag === "button")[0].getAttribute("aria-label"), texts.popupClose);
  close();
  assert.deepEqual(seen(), ["alert Not saved"]);
  close();
  assert.deepEqual(seen(), [], "each error once");

  line = ["lost", "JeoBts is not running."];
  page.showToast("JeoBts is not running.", "error");
  assert.deepEqual(seen(), [], "the line under the head says it already");
  page.showToast("Not saved", "error");
  assert.deepEqual(seen(), ["alert Not saved"]);
  delete FakeNode.prototype.isConnected;
});

test("a question is said once, and not when it was there before", () => {
  const said = [];
  let waits = [{ kind: "task", id: 1, face: "kkom" }];
  const state = { knowsQuestions: false, hasTasksSnapshot: false, notifiedConfirmIds: new Set() };
  const { page, texts } = pageParts(["safeStr", "tf", "sayNewQuestions"], { state, waitingItems: () => waits, botName: () => "Kkom", say: (text) => said.push(text) });
  page.sayNewQuestions();
  state.hasTasksSnapshot = true;
  page.sayNewQuestions();
  assert.deepEqual(said, []);
  waits = [...waits, { kind: "run", id: 1, face: "jeo" }, { kind: "skill", id: 1, face: "jeo" }];
  page.sayNewQuestions();
  page.sayNewQuestions();
  assert.deepEqual(said, [texts.sayWaits.replace("{bot}", "Kkom")]);
  // Answered, and the same one waits again.
  waits = [];
  page.sayNewQuestions();
  waits = [{ kind: "task", id: 1, face: "kkom" }];
  page.sayNewQuestions();
  assert.equal(said.length, 2);
});

test("a screen reader does not read a whole conversation that was only opened", () => {
  const list = new FakeNode("div");
  list.setAttribute("aria-live", "polite");
  let chat = "bot:jeo";
  let frame = null;
  const state = { hasTasksSnapshot: true, roomDetailLoadingId: null, activeRoomDetail: null, readThread: "", threadHush: 0 };
  const { page } = pageParts(["hushThread", "hushNewThread"], {
    state, dom: { threadList: list }, teamUi: { live: true }, currentChatKey: () => chat, window: { requestAnimationFrame: (run) => { frame = run; } }
  });
  const now = () => [list.getAttribute("aria-live"), list.getAttribute("aria-busy")];
  const nextFrame = () => { frame?.(); frame = null; };
  page.hushNewThread();
  assert.deepEqual(now(), ["off", "true"]);
  nextFrame();
  assert.deepEqual(now(), ["polite", null]);
  page.hushNewThread();
  assert.deepEqual([now(), frame], [["polite", null], null], "a new message of the same conversation is read");
  chat = "room:2";
  page.hushNewThread();
  assert.deepEqual(now(), ["off", "true"]);
  nextFrame();
  // A group that is loaded again while it is open stays loud.
  Object.assign(state, { roomDetailLoadingId: 2, activeRoomDetail: { id: 2 } });
  page.hushNewThread();
  assert.deepEqual(now(), ["polite", null]);
});

test("unsaved edits are asked about, and Keep editing goes back to the field", () => {
  let dirty = true;
  let left = 0;
  let dropped = 0;
  const nodes = {};
  const dom = new Proxy(nodes, { get: (all, name) => (all[name] ??= new FakeNode("div")) });
  const field = dom.popupBody.appendChild(new FakeNode("input"));
  field.isConnected = true;
  const popup = { target: null, asked: null, edited: null };
  const { page } = pageParts(["leavePage", "keepEditing", "dropEdits", "renderPopupFoot", "stepBack"], {
    popup, dom, state: { page: "team" }, byId: (id) => dom[id], isNarrow: () => false, isEditableElement: () => true, backPopup: () => { left += 1; },
    PAGES: { team: { foot: "bar", dirty: () => dirty, drop: () => { dropped += 1; dirty = false; } } }
  });
  page.document.activeElement = field;
  page.renderPopupFoot();
  assert.deepEqual([dom.popupFoot.hidden, dom.bar.hidden, dom.popupAsk.hidden], [false, false, true]);
  page.stepBack();
  assert.deepEqual([left, dom.bar.hidden, dom.popupAsk.hidden], [0, true, false]);
  assert.equal(FakeNode.focused, dom.popupAskKeep, "Enter keeps the edits");
  // Escape a second time means: no, stay.
  page.stepBack();
  assert.deepEqual([left, dom.bar.hidden, dom.popupAsk.hidden], [0, false, true]);
  assert.equal(FakeNode.focused, field);
  page.stepBack();
  page.dropEdits();
  assert.deepEqual([left, dropped, dom.popupFoot.hidden], [1, 1, true]);
  page.stepBack();
  assert.equal(left, 2, "nothing is unsaved, so nothing is asked");
});

test("the names that several parts of the page share keep their arguments", () => {
  const js = asset("app.js");
  for (const [name, args] of Object.entries({
    openPopup: "name, arg, opts", backPopup: "", closePopup: "then", isPage: "name",
    infoDot: "nameText, key, vars", explain: "control, nameText, key, vars", say: "text",
    makeField: "label, control, hint", makeSwitch: "action, label, hint, checked, onChange, disabled",
    waitingItems: "", chatKey: "kind, id", currentChatKey: "", openChat: "key, messageId", chatInfo: "key", startNewChat: "slug",
    taskById: "id", historyOf: "key", loadConversation: "key", loadOlder: "key", draftOf: "key", keepDraft: "key, change",
    ensureChannelSession: "name", setConnection: "next",
    buildConfirmCard: "task, compactMode", buildRunCard: "run, where", buildSessionCard: "s", buildChannelCard: "ch",
    missingForCode: "readOnly, gap", openBotEditor: "slug, focusField, forCode", openInspector: "taskId, triggerEl"
  })) assert.equal(js.match(new RegExp(`\\n  (?:async )?function ${name}\\((.*?)\\) \\{`))?.[1], args, name);
});

test("a stored conversation holds its messages by id, and the tasks of a run only in the run", () => {
  const tasks = [
    { id: 1, bot_slug: "jeo" }, { id: 2, bot_slug: "nubi" }, { id: 3, bot_slug: "jeo", session_id: "s1" },
    { id: 4, bot_slug: "jeo", execution_options: { delegation: { id: "r1" } } }
  ];
  const { page } = pageParts(["historyOf", "isTeamTask"], {
    state: { tasksById: new Map(tasks.map((task) => [task.id, task])) },
    teamRunList: () => [{ id: "r1", host_slug: "jeo" }, { id: "r2", host_slug: "jeo", session_id: "s1" }]
  });
  const ids = (key) => {
    const { tasks: own, runs, more, state } = page.historyOf(key);
    return [[...own.keys()].join(), [...runs.keys()].join(), more, state].join("|");
  };
  assert.deepEqual(["bot:jeo", "bot:nubi", "s1"].map(ids), ["1|r1|false|ready", "2||false|ready", "3|r2|false|ready"]);
});
