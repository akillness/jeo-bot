// The frame of the page: the joined script, names for screen readers, the head, the popup.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { BASICS, FakeNode, HANGUL, asset, cssRule, pageParts } from "./page-parts.mjs";

test("the parts of the script are one valid script together", () => {
  // They stand inside one function, so no part can be checked alone.
  assert.doesNotThrow(() => new vm.Script(asset("app.js"), { filename: "app.js" }));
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
    const { page, texts } = pageParts(["applyAriaLabels"], { ...tables, byId, state }, lang);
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
  assert.equal(hidden.length, 3);
  for (const id of hidden) assert.match(nodes[id].textContent, HANGUL);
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
  const { page, texts } = pageParts([...BASICS, "renderChatHead", "chatStatus"], {
    state, dom, renderedSigs: new WeakMap(), currentChatKey: () => "bot:jeo", chatInfo: () => chat, waitingItems: () => waiting,
    historyOf: () => ({ tasks: [{ state: "running" }], runs: [] }), isTeamTask: () => false, isRunOpen: () => true, findBot: () => ({ slug: "jeo" }), botName: (slug) => slug
  });
  page.renderChatHead();
  assert.deepEqual([dom.topbarTitle.textContent, dom.chatNameBtn.disabled, dom.listBadge.hidden], ["JeoBts", true, true]);

  chat = { name: "Jeo", title: "", kind: "bot", bot: "jeo", row: "bot:jeo", faces: ["jeo"] };
  page.renderChatHead();
  assert.deepEqual([dom.topbarTitle.textContent, dom.chatStatus.textContent, dom.chatNameBtn.disabled], ["Jeo", texts.rowWorking, false]);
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
  assert.match(html, /<div id="old-parts" hidden inert>/);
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
  const { page } = pageParts(["goTo", "travel", "runAfter", "arriveAt", "onPopState", "pushLayer", "backPopup", "lowestLayer", "listLayers", "closePopup", "showChat", "isNarrow"], {
    popup, state: { dirty: {} }, LIST_LAYER: "list:", window: { innerWidth: 1280, history, setTimeout: () => 1, clearTimeout: () => {} }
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
