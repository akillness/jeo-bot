// The conversation: messages, old ones too, questions, the first steps and the actions on a task.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { BASICS, FakeNode, GONE, HANGUL, asset, cssRule, pageConst, pageParts } from "./page-parts.mjs";

test("the first steps show what is left, lead there and can be hidden", () => {
  const store = {};
  const opened = [];
  const state = {
    lang: "en", isOwner: true, agents: null, apiProviders: [], selectedBot: "", bots: [], tasksById: new Map()
  };
  const teamUi = { live: null };
  const aiUi = { failed: {}, doing: "" };
  const { bots } = state;
  let addBots = null;
  const dom = { startSteps: new FakeNode("section"), promptInput: new FakeNode("textarea"), threadList: { querySelector: () => addBots } };
  const { page } = pageParts([...BASICS, "anAiIsConnected", "connectedAis", "agentList", "apiWorks", "aiName", "teamHostSlug", "hasRealAnswer", "startSteps", "renderStartSteps"], {
    state, teamUi, dom, aiUi, STORAGE_START_KEY: "steps",
    safeStorageGet: (key) => store[key] ?? null, safeStorageSet: (key, value) => { store[key] = value; },
    captureActionFocus: () => () => {}, isNarrow: () => false,
    findBot: (slug) => bots.find((b) => b === slug), botName: (slug) => slug.toUpperCase(),
    openAiSetup: () => opened.push("ai"), openStarterBots: () => opened.push("bots"),
    openChatWith: (slug) => opened.push(slug), flushRender: () => page.renderStartSteps()
  });
  const box = dom.startSteps;
  page.renderStartSteps();
  assert.equal(box.hidden, true, "step 1 would look open until the list of AIs is here");
  state.agents = { agents: [] };
  const done = () => box.all((n) => n.tag === "li").map((n) => n.className.includes("is-done"));

  page.renderStartSteps();
  assert.equal(box.hidden, false);
  assert.deepEqual(done(), [false, false, false]);
  assert.equal(box.action("start-talk").disabled, true, "there is nobody to talk to yet");
  assert.match(box.textContent, /Choose who should help you/);
  box.action("start-ai").click();
  box.action("start-bots").click();

  // A key that was tried and does not work is no connected AI, here as little as on the page AI.
  state.apiProviders = [{ provider: "openai", available: true }];
  aiUi.failed.openai = "wrong key";
  page.renderStartSteps();
  assert.deepEqual(done(), [false, false, false]);
  delete aiUi.failed.openai;
  page.renderStartSteps();
  assert.deepEqual(done(), [true, false, false]);
  state.apiProviders = [];

  state.agents = { agents: [{ agent: "codex", logged_in: true }] };
  bots.push("jeo", "nubi");
  teamUi.live = { enabled: false, host_slug: "jeo", runs: [] };
  page.renderStartSteps();
  assert.deepEqual(done(), [true, false, false], "the team is not on yet");
  assert.match(box.textContent, /Switch on the team.*Turn on "Use the team" and save\. Then JEO/, "the bots are here, so the button leads to the team");
  assert.match(box.textContent, /Talk to JEO/);
  box.action("start-talk").click();
  assert.deepEqual(opened, ["ai", "bots", "jeo"]);

  teamUi.live.enabled = true;
  page.renderStartSteps();
  assert.deepEqual(done(), [true, true, false]);

  box.action("start-hide").click();
  assert.equal(box.hidden, true);
  assert.equal(FakeNode.focused, dom.promptInput, "the focus does not get lost");
  page.renderStartSteps();
  assert.equal(box.hidden, true, "it stays hidden");

  delete store.steps;
  page.renderStartSteps();
  addBots = new FakeNode("button");
  box.action("start-hide").click();
  assert.equal(FakeNode.focused, addBots, "without a bot the button for the starter bots comes next");

  delete store.steps;
  const real = { state: "done", dry_run: false, provider: "claude-cli" };
  // None of these is an answer of an AI.
  [{ state: "failed" }, { dry_run: true }, { provider: "mock" }].forEach((change, i) => state.tasksById.set(i, { ...real, ...change }));
  page.renderStartSteps();
  assert.deepEqual(done(), [true, true, false]);
  state.tasksById.set(9, real);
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

test("the first steps stand under an empty conversation with a bot, and nowhere else", () => {
  const dom = { startSteps: new FakeNode("section"), threadList: { querySelector: () => null } };
  let key = "";
  const { page } = pageParts(["syncStartSteps"], {
    dom, renderStartSteps: () => { dom.startSteps.hidden = false; }, currentChatKey: () => key,
    chatInfo: (of) => (of.startsWith("bot:") ? { kind: "bot" } : of === "room:r1" ? { kind: "room" } : null),
    historyOf: (of) => ({ state: of === "bot:slow" ? "loading" : "ready" })
  });
  const shown = (of) => { key = of; page.syncStartSteps(); return !dom.startSteps.hidden; };
  assert.equal(shown(""), true, "no bot at all");
  assert.equal(shown("bot:jeo"), true);
  assert.equal(shown("bot:slow"), false);
  assert.equal(shown("room:r1"), false);
  assert.equal(shown("room:lost"), false, "a group that could not be loaded");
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
  const world = {
    state, getSelectedBotObj: () => ({ slug: "tok" }), getActiveSession: () => null,
    historyOf: () => ({ tasks: state.tasksById }), taskById: (id) => state.tasksById.get(id) ?? null
  };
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
  const { page, texts } = pageParts([...BASICS, "isChannelTask", "confirmText", "confirmChoiceText", "isCancelChoice", "truncate", "buildConfirmCard"], world, "ko");
  const card = page.buildConfirmCard({
    id: 5, bot_slug: "dalkak", title: "Fix it", confirm_card: { kind: "coding", title: "Fix it" },
    confirm_options: ["Proceed as requested", "Run read-only / dry-run instead", "Cancel task", "Ask @kim"]
  }, false);
  const buttons = card.all((n) => n.tag === "button" && /^\d/.test(n.textContent));
  assert.equal(buttons.length, 4);
  const labels = ["요청대로 진행", "바꾸지 않고 시험만 하기", "이 작업만 취소", "Ask @kim"];
  buttons.forEach((button, i) => {
    assert.ok(button.textContent.includes(labels[i]), button.textContent);
    assert.ok(button.textContent.includes(String(i + 1)));
    button.click();
  });
  assert.deepEqual(sent, [[5, 0], [5, 1], [5, 2], [5, 3]]);
  // "Cancel" is added only when no choice does that already.
  assert.equal(card.action("confirm-cancel:5"), undefined);
  const plain = page.buildConfirmCard({ id: 6, bot_slug: "dalkak", title: "Go on?", confirm_question: "Go on?", confirm_options: ["Yes", "Later"] }, true);
  assert.equal(plain.action("confirm-cancel:6").textContent, texts.cancel);
  // The guide names the first choice with the same words.
  const readme = readFileSync(new URL("../README.ko.md", import.meta.url), "utf8");
  assert.ok(readme.includes(`[1] = ${labels[0]}`));
});

test("a question is shown whole, with its answers below it", () => {
  const world = {
    state: { pendingConfirm: new Set(), pendingCancel: new Set() },
    makeFold: (_key, head) => { const fold = new FakeNode("details"); fold.appendChild(head); return fold; }
  };
  const names = [...BASICS, "isChannelTask", "isTeamTask", "quotedBots", "unique", "confirmText", "confirmChoiceText", "appendTeamBrief", "buildConfirmCard"];
  const part = (card, name) => card.all((n) => n.className === name)[0];
  for (const lang of ["en", "ko"]) {
    const { page, texts } = pageParts(names, world, lang);
    const long = "A line of the request.\n".repeat(300);
    for (const execution_options of [{}, { delegation: { kind: "item" } }]) {
      const task = {
        id: 5, bot_slug: "dalkak", prompt: long, execution_options, confirm_options: ["Proceed as requested", "Cancel task"],
        confirm_card: { kind: "coding", title: "Fix it", folder: "/w/app", text: long }
      };
      // The same card in the conversation, in Activity and in the details.
      for (const compact of [true, false]) {
        const card = page.buildConfirmCard(task, compact);
        const text = part(card, "confirm-card-text");
        const choices = part(card, "confirm-choices");
        assert.ok(text.textContent.includes(long));
        for (const fact of ["Fix it", "/w/app"]) assert.ok(text.textContent.includes(fact));
        if (execution_options.delegation) assert.ok(text.textContent.includes(texts.teamConfirmBrief), "what the bot is told is there too");
        assert.equal(choices.parentNode, card);
        assert.ok(card.children.indexOf(choices) > card.children.indexOf(text));
        // Nothing in it scrolls by itself, so it is no stop for the keyboard.
        for (const quiet of [text, part(card, "confirm-question")]) assert.equal(quiet.getAttribute("tabindex"), null);
        assert.equal(Boolean(card.action("confirm-detail:5")), !compact, "in the conversation the details are in the menu of the message");
        if (!compact) assert.equal(card.lastChild, card.action("confirm-detail:5"), "the details come after the answers and take no room from the question");
      }
    }
  }
  assert.doesNotMatch(cssRule(".confirm-question"), /max-height|overflow(-y)?:/, "the whole question is read before it is answered");
  assert.match(cssRule(".confirm-choices"), /flex-direction: column/);
  assert.match(cssRule(".confirm-choices", "  "), /flex-direction: row/);
});

test("a new question that is higher than the window is read from its beginning", () => {
  const box = { scrollHeight: 3000, scrollTop: 0, clientHeight: 600, getBoundingClientRect: () => ({ top: 100 }) };
  const ask = (key, top, height) => {
    const turn = { getAttribute: () => key, querySelector: () => (height ? card : null) };
    const card = { parentNode: turn, offsetHeight: height, getBoundingClientRect: () => ({ top: 100 + top - box.scrollTop }) };
    return turn;
  };
  const threadList = { lastElementChild: null, children: [], querySelector: () => null };
  const { page } = pageParts(["holdPlace", "lastQuestion", "threadNode"], { dom: { threadScroll: box, threadList }, state: {} });
  const draw = (turn, toEnd = false) => { page.holdPlace(toEnd, () => { threadList.lastElementChild = turn; }); return box.scrollTop; };
  assert.equal(draw(ask("turn:4", 2000, 0), true), 3000, "an answer: the end");
  assert.equal(draw(ask("turn:5", 1800, 1100)), 1792, "its first line is in sight");
  assert.equal(draw(ask("turn:5", 1800, 1100), true), 1792, "also when the chat is opened with it");
  box.scrollTop = 2400;
  assert.equal(draw(ask("turn:5", 1800, 1100)), 3000, "whoever read on to the answers stays there");
  assert.equal(draw(ask("turn:6", 2700, 250)), 3000, "a short one is there with its answers");
});

test("a question has the whole width of a phone, with the name and the menu above it", () => {
  const { page } = pageParts([...BASICS, "buildSaid", "buildCardSaid"], {
    botName: (slug) => slug.toUpperCase(),
    withAvatar: (_slug, row) => { const wrap = new FakeNode("div"); wrap.className = "msg-row-with-avatar"; wrap.appendChild(new FakeNode("img")); wrap.appendChild(row); return wrap; }
  });
  const more = new FakeNode("button");
  const row = page.buildCardSaid("ops", new FakeNode("div"), more);
  assert.ok(row.className.split(" ").includes("is-card"));
  assert.equal(row.lastChild, more);
  const name = row.children.find((n) => n.className === "msg-name");
  assert.equal(name.textContent, "OPS");
  assert.equal(name.getAttribute("aria-hidden"), "true", "the row says the name to a screen reader already");
  assert.match(cssRule(".is-card > .msg-name"), /display: none/);
  assert.match(cssRule(".thread-list .is-card > .msg-name", "  "), /display: block/);
  assert.match(cssRule(".thread-list .is-card > .msg-row", "  "), /grid-column: 1 \/ -1/);
});

test("a question that has just appeared does not take a tap that was meant for something else", () => {
  let now = 1000;
  const { page } = pageParts(["noteQuestion", "mayAnswer"], { QUESTION_WAIT_MS: pageConst("QUESTION_WAIT_MS"), questionsDrawn: new Map(), Date: { now: () => now } });
  page.noteQuestion(5);
  now += 399;
  assert.equal(page.mayAnswer(5, { detail: 1 }), false);
  assert.equal(page.mayAnswer(5, { detail: 0 }), true, "the keyboard and a screen reader");
  assert.equal(page.mayAnswer(5), true);
  page.noteQuestion(5);
  now += 1;
  assert.equal(page.mayAnswer(5, { detail: 1 }), true, "drawing it again does not start the wait again");
});

test("a message from a channel does not stand on the side of the owner", () => {
  const dom = Object.fromEntries(["roomStatusBar", "roomMentionChips", "threadScroll", "threadList"].map((n) => [n, new FakeNode("div")]));
  for (const lang of ["en", "ko"]) {
    const tasks = new Map();
    ["queued", "running", "needs_confirm", "done", "failed", "cancelled"].forEach((name, i) => {
      tasks.set(i + 1, { id: i + 1, bot_slug: "ops", state: name, prompt: "rename it", created_at: "2026-01-05T10:00:00.000Z", execution_options: { origin: "channel" } });
    });
    tasks.set(9, { id: 9, bot_slug: "ops", state: "done", prompt: "my own", created_at: "2026-01-05T10:00:00.000Z", execution_options: { origin: "owner_web_ui" } });
    const { page, texts } = pageParts([
      ...BASICS, "renderThread", "drawThread", "withTimes", "needsTime", "chatTime", "buildTimeRow", "buildTaskTurn", "buildTaskAnswer", "buildAsked",
      "buildSaid", "isChannelTask", "isTeamRun", "isTestOnly", "stateWord", "isHiddenByOwner", "taskSig", "unique"
    ], {
      keptOpen: new Set(),
      state: { notices: new Map(), pendingConfirm: new Set(), pendingCancel: new Set(), lang }, teamUi: {}, dom, renderedSigs: new WeakMap(),
      getSelectedBotObj: () => ({ slug: "ops" }), getActiveSession: () => null, currentChatKey: () => "bot:ops",
      historyOf: () => ({ tasks, runs: new Map(), more: false, state: "ready" }), holdPlace: (_end, change) => change(), threadNodeOf: () => null,
      isTeamTask: () => false, findBot: () => null, isTerminalState: () => false, withAvatar: (_slug, row) => row,
      reconcileChildren: (box, items, key, sig, build) => { box.textContent = ""; items.forEach((item) => { assert.ok(key(item)); sig(item); box.appendChild(build(item)); }); }
    }, lang);
    page.renderThread(false);
    const turns = dom.threadList.children.filter((n) => n.className === "thread-turn");
    const asked = turns.map((turn) => turn.all((n) => (n.className ?? "").startsWith("msg-row is-user"))[0]);
    const from = asked.map((row) => row.all((n) => n.className === "msg-from")[0]?.textContent);
    assert.deepEqual(from, [...Array(6).fill(texts.fromChannel), undefined]);
    assert.deepEqual(asked.map((row) => row.className.includes("is-stranger")), [...Array(6).fill(true), false]);
    // Only a screen reader hears who wrote it.
    const said = asked.map((row) => row.all((n) => n.className === "sr-only")[0].textContent);
    assert.ok(said[6].startsWith(`${texts.youLabel}, `));
    assert.ok(said.slice(0, 6).every((text) => !text.includes(texts.youLabel)));
    assert.equal(dom.threadList.children.length, 8, "the time stands once");
  }
});

test("a test run is marked, alone and in a group, and a real answer stays as it is", () => {
  const { page, texts } = pageParts([
    ...BASICS, "buildTaskAnswer", "isTestLine", "isTestOnly", "stateWord", "buildReason", "makeErrorNote", "noAiKeys", "connectAiButton", "stopReason", "makeDots",
    "buildRoomMessage", "buildTeamAnswer", "buildTeamLine", "buildTeamWork", "checkOf", "unique", "spokenText"
  ], {
    state: { lang: "en", isOwner: true, pendingCancel: new Set() }, buildSaid: (_slug, _at, nodes) => nodes.at(-1), botName: (slug) => slug,
    makeSvgIcon: () => new FakeNode("svg"), makeBotAvatar: () => new FakeNode("span"), openAiSetup: () => {}, teamUi: { busy: new Set(), cancelAsk: null },
    document: { createElement: (tag) => new FakeNode(tag), createTextNode: (text) => Object.assign(new FakeNode("#text"), { text }) }
  });
  const words = (node) => node.children.map((n) => [n.className, n.textContent]);
  const task = { id: 1, bot_slug: "ops", state: "done", dry_run: true, result_text: "[dry-run:ops] acknowledged: hello" };
  assert.deepEqual(words(page.buildTaskAnswer(task)), [["msg-word", texts.testDone]]);
  assert.deepEqual(words(page.buildTaskAnswer({ ...task, result_text: "[dry-run] Planned coding run: codex-cli (gpt-5.4) in .../website" })), [["msg-word", texts.testDone]]);
  assert.deepEqual(words(page.buildTaskAnswer({ ...task, dry_run: false, confirm_choice_label: "Run read-only / dry-run instead", result_text: "I only looked." })),
    [["msg-body", "I only looked."], ["msg-word", texts.testDone]]);
  assert.deepEqual(words(page.buildTaskAnswer({ ...task, dry_run: false, result_text: "[dry-run: what is it?]" })), [["msg-body", "[dry-run: what is it?]"]]);
  assert.deepEqual(words(page.buildRoomMessage({ sender: "ops", text: task.result_text })), [["msg-word", texts.testDone]]);
  assert.deepEqual(words(page.buildRoomMessage({ sender: "ops", text: "Hello" })), [["msg-body", "Hello"]]);
  assert.deepEqual(words(page.buildRoomMessage({ slug: "ops", handoff: "h", stopped: true, error: "" })), [["msg-word", texts.stStopped]], "a stopped bot does not go away without a word");
  // The button "..." reads what the bubble shows.
  assert.deepEqual([page.spokenText(task.result_text, "ops"), page.spokenText("Hello", "ops"), page.spokenText(null, "ops")], [texts.testDone, "Hello", ""]);

  // Not only at the end: a test that works, was stopped or failed says so as well.
  for (const [name, key] of [["queued", "stWaiting"], ["running", "stWorking"], ["cancelled", "stStopped"], ["failed", "stFailed"]]) {
    const word = (dry_run) => page.buildTaskAnswer({ ...task, state: name, dry_run, result_text: "" }).all((n) => /^msg-word/.test(n.className ?? ""))[0].textContent;
    assert.equal(word(true), `${texts.testOnly} · ${texts[key]}`);
    assert.equal(word(false), texts[key]);
  }
  // Without an AI the way out stands beside "Details".
  const failed = page.buildTaskAnswer({ ...task, state: "failed", dry_run: false, result_text: "", error_text: "no AI is connected" });
  assert.deepEqual(failed.all((n) => n.className === "msg-buttons")[0].children.map((n) => n.textContent), [texts.teamNoAiGo, texts.steerRetry, texts.steerFallback, texts.msgDetails]);
  // Whatever else belongs to the reason stays at it.
  page.makeErrorNote = () => { const note = page.el("div", "note"); note.appendChild(page.el("details", "")); note.appendChild(page.makeButton("go", "", "Go", () => {})); return note; };
  const folded = page.buildTaskAnswer({ ...task, state: "failed", dry_run: false, result_text: "", error_text: "odd" });
  assert.deepEqual(folded.all((n) => n.className === "note")[0].children.map((n) => n.tag), ["details"]);
  assert.deepEqual(folded.all((n) => n.className === "msg-buttons")[0].children.map((n) => n.textContent), ["Go", texts.steerRetry, texts.steerFallback, texts.msgDetails]);

  // The host passes on the line of another bot, and nobody helped.
  const run = { id: "r", host_slug: "jeo", state: "done", dry_run: true, items: [{ state: "done", worker_slug: "ops" }], result: "[dry-run:ops] acknowledged: hello" };
  assert.deepEqual(words(page.buildTeamAnswer(run)), [["msg-word", texts.testDone]]);
  assert.equal(page.buildTeamLine(run).getAttribute("aria-label"), texts.howDone);
  assert.deepEqual(words(page.buildTeamAnswer({ ...run, dry_run: false, result: "Done." })), [["msg-body", "Done."]]);
  // Without a word of the server about a check nobody wanted one.
  const line = (more) => page.buildTeamLine({ ...run, dry_run: false, items: [{ ...run.items[0], acceptance: "unverified" }], ...more }).getAttribute("aria-label");
  assert.ok(!line({ items: run.items }).includes(texts.uncheckedNote));
  assert.ok(line().includes(texts.uncheckedNote), line());
  assert.ok(!line({ dry_run: true }).includes(texts.uncheckedNote));
  assert.match(page.buildTeamAnswer({ ...run, state: "failed", result: "" }).textContent, new RegExp(`${texts.testOnly} · ${texts.stFailed}`));
  assert.match(page.buildTeamWork({ ...run, state: "running" }).textContent, new RegExp(texts.testOnly));
});

test("a question is never hidden with the older messages, and its answer stays as well", () => {
  const { page } = pageParts(["isHiddenByOwner", "isTeamRun"], {
    keptOpen: new Set(), isTerminalState: (name) => name === "done", isRunOpen: (run) => run.state !== "done"
  });
  assert.equal(page.isHiddenByOwner({ id: 3, state: "done" }, 5), true);
  assert.equal(page.isHiddenByOwner({ id: 6, state: "done" }, 5), false);
  assert.equal(page.isHiddenByOwner({ id: 4, state: "needs_confirm" }, 5), false);
  assert.equal(page.isHiddenByOwner({ id: 4, state: "done" }, 5), false, "it was answered here a moment ago");
  assert.equal(page.isHiddenByOwner({ id: 4, state: "done" }, 7), true, "hidden once more");
  const run = (name) => ({ id: "run-1", state: name, items: [{ task_id: 4 }, { task_id: null }], plan_task_id: 3 });
  assert.equal(page.isHiddenByOwner(run("done"), 5), true);
  assert.equal(page.isHiddenByOwner(run("running"), 5), false);
  assert.equal(page.isHiddenByOwner({ ...run("done"), items: [], plan_task_id: null }, 5), false, "nobody knows how old it is");
});

test("the line above the field counts what cannot be seen, and leads to it", () => {
  const seen = { "turn:1": 0, "turn:2": -1, "turn:3": -1 };
  let items = [];
  const looked = [];
  let session = null;
  const { page, texts } = pageParts([...BASICS, "waitingLine", "closedLine", "lookAtWaiting"], {
    state: { lang: "en" }, waitingItems: () => items, currentChatKey: () => "bot:jeo", answerPlace: (item) => `turn:${item.id}`, placeInThread: (node) => seen[node],
    botName: (slug) => slug, chatInfo: () => ({ session }), updateSession: (id, patch) => looked.push(`${id} ${patch.status}`), openChat: (key, id) => looked.push(`${key} ${id}`), openPopup: (name) => looked.push(name),
    lookHere: (item) => looked.push(`here ${item.id}`), dom: {}
  });
  const item = (id, key = "bot:jeo") => ({ id, key, kind: "task", face: key.slice(4), title: `q${id}`, run: "" });
  const line = () => { const now = page.waitingLine(); if (now) now.look(); return now && now.text; };
  assert.equal(line(), null);
  items = [item(1), { ...item(9), kind: "skill" }];
  assert.equal(line(), null, "it is in sight");
  items = [item(2), item(3)];
  assert.equal(line(), texts.waitHere);
  items = [item(1), item(2), item(7, "bot:tok")];
  assert.equal(line(), "tok: q7", "one of this chat is in sight, so the line leads to the other chat");
  items = [item(2), item(7, "bot:tok")];
  assert.equal(line(), "2 waiting · tok: q7", "both are out of sight");
  assert.deepEqual(looked.splice(0), ["here 2", "bot:tok turn:7", "activity"]);
  // Nobody can write in a conversation that is paused or archived: the way back stands there too.
  items = [];
  for (const [status, text, button] of [["paused", texts.chatPaused, texts.sessionResume], ["archived", texts.chatArchived, texts.sessionRestore]]) {
    session = { id: "s1", status };
    assert.deepEqual([page.waitingLine().button, line()], [button, text]);
  }
  session = { id: "s1", status: "active" };
  assert.deepEqual([line(), looked], [null, ["s1 active", "s1 active"]]);
});

test("each of two questions in one card of the team is looked for at its own answers", () => {
  const asked = [];
  const run = { querySelector: (selector) => { asked.push(selector); return { closest: () => `answers of ${/\d+/.exec(selector)}` }; } };
  const { page } = pageParts(["answerPlace"], { threadNode: (key) => (key === "run:r1" ? run : null) });
  assert.equal(page.answerPlace({ kind: "task", id: 42, run: "r1" }), "answers of 42");
  assert.equal(page.answerPlace({ kind: "task", id: 43, run: "r1" }), "answers of 43");
  page.answerPlace({ kind: "team", id: "r1", run: "r1" });
  assert.match(asked.at(-1), /run-approve:/);
  assert.ok(!asked[0].includes("run-approve"));
  assert.equal(page.answerPlace({ kind: "task", id: 42, run: "" }), null, "not drawn yet");
});

test("a group that could not be loaded stays open and is asked for again", async () => {
  const answers = [];
  const asked = [];
  const state = { selectedBot: "tok", rooms: [], sessions: [], roomFetchSeq: 0, roomDetailLoadingId: null, activeRoomDetail: null };
  const { page } = pageParts([...BASICS, "leaveRoom", "reloadActiveRoom", "loadRoomDetail", "groupNotLoaded", "isGroupFailed", "currentChatKey", "chatKey"], {
    state, getActiveSession: () => null, apiFetch: async (path) => { asked.push(path); return answers.shift(); }, markDirty: () => {}, flushRender: () => {}, showHistory: () => {},
    showToast: () => { throw new Error("the page says it itself"); }
  });
  const detail = { room: { id: "r1" }, messages: [], handoffs: [] };
  answers.push({ ok: false, status: 500, data: {} }, { ok: true, status: 200, data: detail });
  await page.loadRoomDetail("r1");
  assert.equal(page.isGroupFailed(), true);
  assert.equal(page.currentChatKey(), "room:r1", "the next message does not go to another chat");
  const again = page.reloadActiveRoom();
  assert.equal(page.isGroupFailed(), false, "it is loading");
  await again;
  assert.equal(state.activeRoomDetail, detail);
  assert.deepEqual(asked, ["/api/ui/rooms/r1", "/api/ui/rooms/r1"]);
  page.leaveRoom();
  assert.equal(page.currentChatKey(), "bot:tok");
  await page.reloadActiveRoom();
  assert.equal(asked.length, 2, "a group that was left is not asked for");
});

test("a screen reader hears a message once, when its work has ended", () => {
  const list = new FakeNode("div");
  let frames = [];
  const state = { endedIds: new Set(), threadHush: 0 };
  const { page } = pageParts(["hushThread", "hushSteps", "isTeamRun", "isTerminalState"], {
    state, dom: { threadList: list }, isRunOpen: (run) => run.state === "running", window: { requestAnimationFrame: (run) => { frames.push(run); } }
  });
  /* One frame with these drawings, each a list of messages. Tells whether it is read. */
  const isRead = (...drawings) => {
    drawings.forEach((entries) => (entries === "opened" ? page.hushThread() : page.hushSteps(entries)));
    const loud = list.getAttribute("aria-live") === "polite";
    assert.equal(list.getAttribute("aria-busy"), loud ? null : "true");
    frames.splice(0).forEach((run) => run());
    assert.deepEqual([list.getAttribute("aria-live"), list.getAttribute("aria-busy")], ["polite", null]);
    return loud;
  };
  const task = (id, now) => ({ id, state: now });
  const run = (now, ...items) => ({ id: "r1", state: now, items });
  assert.equal(isRead("opened", [task(1, "done")]), false);
  assert.deepEqual(["queued", "running", "running", "done", "done"].map((now) => isRead([task(1, "done"), task(2, now)])), [false, false, false, true, false]);
  const old = [task(1, "done"), task(2, "done")];
  assert.equal(isRead([...old, run("running", 1)]), false);
  assert.equal(isRead([...old, run("running", 1, 2)]), false, "every small step of the team");
  old.push(run("completed", 1, 2));
  assert.equal(isRead(old), true);
  assert.equal(isRead([...old, task(3, "needs_confirm")]), false, "a question is said on its own");
  assert.equal(isRead([...old, task(3, "needs_confirm")], [...old, task(3, "cancelled")], [...old, task(3, "cancelled")]), true, "answered at once: three drawings in one frame");
  assert.equal(isRead([...old, task(3, "cancelled"), task(4, "failed")]), true, "over before it was ever drawn");
  assert.equal(isRead([task(4, "failed")]), false, "the older ones were hidden");
  assert.equal(isRead("opened", [task(5, "running")], [task(5, "done")]), false, "another conversation");
  assert.match(asset("app.js"), /\n    hushSteps\(entries\);\n    const shown = withTimes\(entries\);/);
});

test("the time stands once for messages less than ten minutes apart, and at every new day", () => {
  const { page } = pageParts(["needsTime"], {});
  const at = (day, hour, minute) => new Date(2026, 0, day, hour, minute).toISOString();
  assert.equal(page.needsTime("", at(5, 10, 0)), true);
  assert.equal(page.needsTime(at(5, 10, 0), at(5, 10, 9)), false);
  assert.equal(page.needsTime(at(5, 10, 0), at(5, 10, 10)), true);
  assert.equal(page.needsTime(at(5, 23, 58), at(6, 0, 1)), true);
});

/* The store of old messages, with a server that answers with `pages`. */
function historyPage(pages, more = {}) {
  const asked = [];
  const state = {
    tasksById: new Map(), histories: new Map(), bots: [{ slug: "jeo" }], selectedBot: "jeo", authenticated: true, sseSource: { id: 1 },
    replyParentId: null, parentClearedAfterId: 0, latestEventId: 0
  };
  const runs = [];
  const { page } = pageParts([
    ...BASICS, "applySnapshot", "upsertTask", "historyOf", "takeLive", "newerRun", "runStamp", "isSameStep", "runStep", "hasHistory", "openHistory", "historyPath", "loadConversation", "isHistoryPage",
    "askNewest", "putNewest", "loadOlder", "tryHistoryAgain", "taskById", "runById", "isTeamTask", "isChannelTask", "isTerminalState", "resolveComposerParentId"
  ], {
    state, HISTORIES_KEPT: 5, HISTORY_PAGE: 50, HISTORY_AGAIN_MS: 10000, wholeRuns: new WeakSet(),
    window: { setTimeout: () => 0 }, setBots: () => {}, teamRunList: () => runs, isRunOpen: (run) => run.state === "running",
    getSelectedBotObj: () => state.bots[0], getActiveSession: () => ({ id: "sess-old" }), currentChatKey: () => "sess-old",
    apiFetch: async (path) => { asked.push(path); return pages.shift() ?? { ok: false, status: 500, data: {} }; }, ...more
  });
  return { page, state, asked, runs };
}
const clock = (n) => `2026-01-05T10:${String(n).padStart(2, "0")}:00.000Z`;
const oldTask = (id, more = {}) => ({ id, bot_slug: "jeo", session_id: "sess-old", state: "done", prompt: `m${id}`, created_at: clock(id), ...more });
const answer = (tasks, runs = [], next = "") => ({ ok: true, status: 200, data: { tasks, runs, more: Boolean(next), next } });

test("the old messages of the open chat stay when a new live connection empties the list of tasks", async () => {
  const { page, state, asked } = historyPage([answer([oldTask(7), oldTask(6)])]);
  page.openHistory("sess-old");
  page.openHistory("sess-old");
  assert.equal(page.historyOf("sess-old").state, "loading");
  await page.loadConversation("sess-old");
  assert.deepEqual(asked, ["/api/ui/tasks?conversation=sess-old&limit=50"], "a second call shares the request");
  assert.equal(state.tasksById.size, 0, "they are never put into the live list");

  page.applySnapshot({ tasks: [oldTask(8, { state: "running" }), { id: 90, bot_slug: "nubi", state: "done", created_at: clock(9) }] }, true);
  const ids = () => [...page.historyOf("sess-old").tasks.keys()].sort((a, b) => a - b);
  assert.deepEqual(ids(), [6, 7, 8]);
  // An answer goes on from a message that only the store knows.
  assert.equal(state.tasksById.has(7), false);
  assert.equal(page.resolveComposerParentId(), 7);
  state.replyParentId = 6;
  assert.equal(page.resolveComposerParentId(), 6);
  state.replyParentId = null;
  // The newer one wins, and what came in live stays too.
  page.applySnapshot({ tasks: [oldTask(8, { result_text: "done now" })] }, true);
  assert.equal(page.historyOf("sess-old").tasks.get(8).result_text, "done now");
  page.applySnapshot({ tasks: [] }, true);
  assert.deepEqual(ids(), [6, 7, 8]);
});

test("after a new live connection the open chat asks again, and a gap is never hidden", async () => {
  const { page, state, asked } = historyPage([
    answer([oldTask(20)], [], `${clock(20)}~t20`), answer([oldTask(10)]),
    answer([oldTask(21), oldTask(20)], [], `${clock(20)}~t20`), answer([oldTask(40)], [], `${clock(40)}~t40`)
  ]);
  const ids = () => [...page.historyOf("sess-old").tasks.keys()].sort((a, b) => a - b);
  await page.loadConversation("sess-old");
  await page.loadOlder("sess-old");
  assert.equal(asked.at(-1), `/api/ui/tasks?conversation=sess-old&limit=50&before=${encodeURIComponent(`${clock(20)}~t20`)}`);
  assert.deepEqual([ids(), page.historyOf("sess-old").more], [[10, 20], false]);

  page.openHistory("sess-old");
  assert.equal(asked.length, 2, "the same connection: nothing was missed");
  state.sseSource = { id: 2 };
  await page.openHistory("sess-old");
  await page.loadConversation("sess-old");
  assert.equal(asked.length, 3);
  assert.deepEqual([ids(), page.historyOf("sess-old").more], [[10, 20, 21], false], "the older ones stay");

  // More happened than one page holds: the older ones would stand next to it as if nothing was missing.
  state.sseSource = { id: 3 };
  page.openHistory("sess-old");
  await page.loadConversation("sess-old");
  assert.deepEqual([ids(), page.historyOf("sess-old").more], [[40], true]);
  state.tasksById.set(30, oldTask(30));
  state.tasksById.set(31, oldTask(31, { state: "needs_confirm" }));
  assert.deepEqual(ids(), [31, 40], "what is older waits for its page, except a question");
  // It was answered: the message goes on to its end and does not stand there as "Working" for ever.
  state.tasksById.set(31, oldTask(31, { state: "running" }));
  assert.equal(page.historyOf("sess-old").tasks.get(31).state, "running");
  state.tasksById.set(31, oldTask(31, { result_text: "here it is" }));
  assert.equal(page.historyOf("sess-old").tasks.get(31).result_text, "here it is");
});

test("a question that was answered elsewhere while the connection was down does not stay", async () => {
  const { page, state } = historyPage([
    answer([oldTask(40)], [], `${clock(40)}~t40`), answer([oldTask(41), oldTask(40)], [], `${clock(40)}~t40`)
  ]);
  state.tasksById.set(31, oldTask(31, { state: "needs_confirm" }));
  await page.loadConversation("sess-old");
  const ids = () => [...page.historyOf("sess-old").tasks.keys()].sort((a, b) => a - b);
  assert.deepEqual(ids(), [31, 40]);
  // The new connection does not name it any more, and it is older than the newest page.
  page.applySnapshot({ tasks: [oldTask(41), oldTask(40)] }, true);
  state.sseSource = { id: 2 };
  await page.loadConversation("sess-old");
  assert.deepEqual([ids(), page.historyOf("sess-old").more], [[40, 41], true]);
});

test("messages that did not come are never shown as an empty conversation", async () => {
  const failed = { ok: false, status: 500, data: {} };
  const { page, state } = historyPage([failed, answer([oldTask(7)], [], `${clock(7)}~t7`), failed, answer([oldTask(6)])]);
  await page.loadConversation("sess-old");
  assert.equal(page.historyOf("sess-old").state, "failed");
  page.tryHistoryAgain("sess-old");
  assert.equal(page.historyOf("sess-old").state, "loading");
  await page.loadConversation("sess-old");
  assert.deepEqual([page.historyOf("sess-old").state, page.historyOf("sess-old").more], ["ready", true]);
  // The same for the older ones: what is there stays, and the button tries it again.
  await page.loadOlder("sess-old");
  assert.deepEqual([state.histories.get("sess-old").older, page.historyOf("sess-old").tasks.size], ["failed", 1]);
  await page.loadOlder("sess-old");
  assert.deepEqual([state.histories.get("sess-old").older, page.historyOf("sess-old").tasks.size], ["", 2]);
});

test("an older JeoBts that knows no single conversation adds nothing foreign to it", async () => {
  // It lists the newest tasks of all conversations, and no runs.
  const old = { ok: true, status: 200, data: { tasks: [oldTask(9, { session_id: "sess-other" })], counts: {} } };
  const { page, state } = historyPage([old, answer([oldTask(7)], [], `${clock(7)}~t7`), old]);
  await page.loadConversation("sess-old");
  assert.deepEqual([page.historyOf("sess-old").state, page.historyOf("sess-old").tasks.size], ["failed", 0]);
  await page.loadConversation("sess-old");
  await page.loadOlder("sess-old");
  assert.deepEqual([state.histories.get("sess-old").older, page.historyOf("sess-old").tasks.size], ["failed", 1]);
});

test("a long answer of the team is whole, also when the live list has it cut", async () => {
  const run = (more) => ({ id: "run-1", host_slug: "jeo", session_id: "sess-old", state: "done", items: [], request: "r", created_at: clock(3), updated_at: clock(5), ...more });
  const whole = run({ result: "x".repeat(5000), cut: true });
  const { page, runs } = historyPage([answer([], [whole])]);
  runs.push(run({ result: "x".repeat(2000), cut: true }));
  await page.loadConversation("sess-old");
  const shown = () => page.historyOf("sess-old").runs.get("run-1");
  assert.equal(shown().result.length, 5000);
  assert.equal(page.runById("run-1").result.length, 5000);
  runs[0] = run({ state: "running", updated_at: clock(6), cut: false });
  assert.equal(shown().state, "running", "a newer step wins");
  runs.length = 0;
  assert.equal(page.runById("run-1").state, "running", "and stays when the live list forgets it");
});

test("a task that the server does not have leaves the page", async () => {
  for (const [lang, sentence] of [["en", /does not exist any more/], ["ko", /더 이상 없습니다/]]) {
    let answer;
    const toasts = [];
    const store = { tasks: new Map() };
    const state = { histories: new Map([["bot:tok", store]]), tasksById: new Map(), taskEventsById: new Map(), pendingConfirm: new Set(), pendingCancel: new Set(), selectedTaskId: null, replyParentId: null, taskDetailFetchSeq: 0 };
    const { page } = pageParts([...BASICS, ...GONE, "dropGoneTask", "dropStoredTask", "confirmTask", "cancelTask", "selectTask", "extractErrMsg"], {
      state, apiFetch: async () => answer, showToast: (text) => toasts.push(text)
    }, lang);
    for (const run of [() => page.confirmTask(44, 0), () => page.cancelTask(44), () => page.selectTask(44)]) {
      for (const [status, error, stays] of [[404, "task not found: 44", false], [404, "task_not_found", false], [404, "Tunnel not found", true], [409, "task #44 is not waiting", true], [500, "task not found: 44", true]]) {
        state.tasksById.set(44, { id: 44 });
        store.tasks.set(44, { id: 44 });
        answer = { ok: false, status, data: { error } };
        await run();
        assert.deepEqual([state.tasksById.has(44), store.tasks.has(44)], [stays, stays], `${status} ${error}`);
        if (!stays) assert.match(toasts.at(-1), sentence);
      }
    }
  }
});

test("an answer or a stop asks for no new count, and the reason is the same in both languages", async () => {
  for (const lang of ["en", "ko"]) {
    const sent = [];
    const state = { pendingConfirm: new Set(), pendingCancel: new Set(), selectedTaskId: null, tasksById: new Map(), page: "" };
    const { page } = pageParts([...BASICS, "confirmTask", "cancelTask"], {
      state, apiFetch: async (path, opts) => { sent.push(opts.body); return { ok: true, status: 200, data: { task: { id: 4 } } }; },
      // The list holds the newest 150 tasks. A count of those is not the count of the server.
      applyCounts: () => { throw new Error("the server sends the numbers"); }
    }, lang);
    await page.confirmTask(4, 0);
    await page.cancelTask(4);
    assert.deepEqual(sent.map((body) => ({ ...body })), [{ choice_index: 0 }, { reason: "cancelled from Web UI" }]);
  }
});

test("a question that somebody answered elsewhere is told in plain words that go away again", async () => {
  for (const lang of ["en", "ko"]) {
    const toasts = [];
    let error = "";
    const { page, texts } = pageParts([...BASICS, ...GONE, "confirmTask"], {
      state: { pendingConfirm: new Set(), selectedTaskId: null, tasksById: new Map() }, showToast: (...toast) => toasts.push(toast),
      apiFetch: async () => ({ ok: false, status: 409, data: { error } }), extractErrMsg: (data) => data.error
    }, lang);
    for (error of ["task 18 is in state 'cancelled', expected 'needs_confirm'", "task 18 was already confirmed or transitioned"]) await page.confirmTask(18, 0);
    assert.deepEqual(toasts.splice(0), [[texts.confirmLate, "warn"], [texts.confirmLate, "warn"]]);
    error = "task queue depth limit reached (64/64)";
    await page.confirmTask(18, 0);
    assert.deepEqual(toasts, [[error, "error"]], "that one can be answered again");
  }
});

test("what was stopped shows a reason only when it says more than that", () => {
  const { texts: ko } = pageParts([], {}, "ko");
  const { reasonCancelledUi, teamCancelReason } = ko;
  const { page, texts } = pageParts([...BASICS, "stopReason"], { I18N: { ko } });
  // The last ones are what the page and the team wrote in earlier versions.
  for (const text of ["", undefined, null, "cancelled", "cancelled from Web UI", "cancelled by the owner", "team run cancelled", "every part was cancelled", reasonCancelledUi, teamCancelReason]) {
    assert.equal(page.stopReason(text), "", text);
  }
  assert.equal(page.stopReason("no time"), "no time");
  // Changed files are said in every case, and the word in front of them only when it says something.
  const [en, kr] = ["; a coding task was running, so files may have changed", ". 코딩 작업이 진행 중이었으므로 파일이 바뀌었을 수 있습니다"];
  for (const text of ["cancelled by the owner" + en, "team run cancelled" + en, "every part was cancelled" + en, "취소되었습니다" + kr, "팀 작업이 취소되었습니다" + kr, "모든 작업이 취소되었습니다" + kr]) {
    assert.equal(page.stopReason(text), texts.stopFiles, text);
  }
  assert.equal(page.stopReason("no time" + en), "no time. " + texts.stopFiles);
  assert.equal(page.stopReason("cancelled because JeoBts was stopped" + en), texts.stopWithJeobts + " " + texts.stopFiles);
});

test("a short word of the server about a stop becomes a sentence in the language of the page", () => {
  for (const lang of ["en", "ko"]) {
    const { page, texts } = pageParts([...BASICS, "stopReason"], {}, lang);
    for (const [text, name] of [["host bot removed", "stopLeadGone"], ["team run ended", "stopTeamOver"], ["the team run has ended", "stopTeamOver"], ["팀 작업이 이미 끝났습니다", "stopTeamOver"], ["JeoBts가 종료되어 취소되었습니다", "stopWithJeobts"]]) {
      assert.equal(page.stopReason(text), texts[name], text);
    }
  }
});

test("a cut text is asked for whole: what waits for an OK, and an answer", () => {
  const asked = [];
  const { page, texts } = pageParts([...BASICS, "askCutTexts", "hasWholeTexts", "isRunOpen", "runWaits", "hostQuestion", "buildTeamAnswer", "wholeButton", "isTestLine", "stateWord"], {
    askWholeRun: (id) => asked.push(id), wholeRuns: new WeakSet(), teamUi: { lost: new Map() }, state: { lang: "en" }, OPEN_RUN_STATES: pageConst("OPEN_RUN_STATES")
  });
  const run = (id, now, more) => ({ id, state: now, cut: true, items: [], request: "r", ...more });
  page.askCutTexts(run("plan", "awaiting_approval"));
  page.askCutTexts(run("busy", "running"));
  page.askCutTexts(run("short", "done", { result: "done" }));
  const long = run("long", "done", { result: "x".repeat(2000) });
  page.askCutTexts(long);
  assert.deepEqual(asked, ["plan", "long"]);
  assert.equal(page.buildTeamAnswer(long).action("run-all:long"), undefined, "it is on its way");
  page.teamUi.lost.set("long", "no answer");
  const answer = page.buildTeamAnswer(long);
  assert.match(answer.textContent, /no answer/);
  assert.equal(answer.action("run-all:long").textContent, texts.teamRetry);
});

test("a bare word of the server is told in words, in a group as well", () => {
  for (const lang of ["en", "ko"]) {
    const { page, texts } = pageParts([...BASICS, "extractErrMsg", "isTaskGone", "buildRoomMessage"], {
      buildSaid: (_slug, _at, nodes) => nodes.at(-1), botName: (slug) => slug,
      buildReason: (text) => Object.assign(new FakeNode("div"), { textContent: `AI: ${text}` })
    }, lang);
    for (const [error, status, key] of [
      ["rate_limited", 429, "rate_limited"], [undefined, 429, "rate_limited"], ["body_too_large", 413, "body_too_large"], ["session not found: 12", 404, "session_not_found"],
      ["bot 'nubi' is paused", 409, "bot_is_paused"], ["bot not found: nubi", 404, "bot_not_found"]
    ]) assert.equal(page.extractErrMsg({ error }, status), texts[`serverErr_${key}`], error);
    assert.equal(page.extractErrMsg({ error: "The disk is full" }, 500), "The disk is full");
    const said = (error) => page.buildRoomMessage({ handoff: "h1", slug: "ops", error }).textContent;
    assert.equal(said("room_run_interrupted"), texts.stFailed + texts.serverErr_room_run_interrupted);
    assert.equal(said("no AI is connected"), `${texts.stFailed}AI: no AI is connected`);
    assert.equal(said(""), texts.stFailed);
  }
});

test("a conversation that did not come says so, with a way to try again", () => {
  for (const lang of ["en", "ko"]) {
    const again = [];
    const { page, texts } = pageParts([...BASICS, "buildNoHistory"], { tryHistoryAgain: (key) => again.push(key) }, lang);
    const box = page.buildNoHistory("s1", true);
    assert.equal(box.textContent, texts.chatFailed + texts.tryAgain);
    box.action("history-again").click();
    assert.deepEqual(again, ["s1"]);
    assert.equal(page.buildNoHistory("s1", false).textContent, texts.loading);
  }
});

test("one button leads the keyboard past the menus of all messages", () => {
  const made = {};
  let menus = 0;
  const dom = { promptInput: new FakeNode("textarea"), threadScroll: { before: (node) => { made[node.id] = node; } }, threadList: { querySelectorAll: () => ({ length: menus }) } };
  const { page, texts } = pageParts([...BASICS, "renderSkip"], { dom, byId: (id) => made[id] ?? null });
  page.renderSkip();
  const skip = made["skip-messages"];
  assert.equal(skip.hidden, true, "there is nothing to skip");
  menus = 2;
  page.renderSkip();
  assert.equal(made["skip-messages"], skip, "the same button, so the focus stays in it");
  assert.deepEqual([skip.hidden, skip.textContent], [false, texts.skipMessages]);
  skip.click();
  assert.equal(FakeNode.focused, dom.promptInput);
  assert.match(cssRule(".skip-link:not(:focus)"), /clip-path/, "seen only with the keyboard on it");
});

test("a tap on a name of a group writes it into the message", () => {
  const dom = { roomMentionChips: new FakeNode("div"), promptInput: new FakeNode("textarea") };
  const { page } = pageParts([...BASICS, "renderMentionChips", "atBot"], {
    dom, state: { lang: "en" }, findBot: () => null, setPromptText: (text) => { dom.promptInput.value = text; },
    reconcileChildren: (box, items, keyOf, sigOf, build) => { box.children = []; items.forEach((item) => box.appendChild(build(item))); }
  });
  page.renderMentionChips({ members: ["ops", "tok"] });
  for (const [before, after] of [["", "@ops "], ["dinner @", "dinner @ops "], ["dinner @ ", "dinner @ops "], ["@tok ", "@tok @ops "], ["me@", "me@ @ops "]]) {
    dom.promptInput.value = before;
    dom.roomMentionChips.action("room-mention:ops").click();
    assert.equal(dom.promptInput.value, after);
  }
});
