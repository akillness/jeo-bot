// The frame of the page: the joined script, names for screen readers, the top bar.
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
