// The conversation: messages, waiting cards, the first steps and the actions on a task.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { BASICS, FakeNode, GONE, HANGUL, asset, cssRule, pageParts } from "./page-parts.mjs";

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
