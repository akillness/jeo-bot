// The message field.
import assert from "node:assert/strict";
import test from "node:test";
import { BASICS, FakeNode, HANGUL, pageConst, pageParts } from "./page-parts.mjs";

/* Lets everything run that does not wait for the server. */
const settle = () => new Promise((done) => setTimeout(done, 5));

const PARTS = [
  ...BASICS, "truncate",
  "isAutoMode", "isFixedMode", "usedRoutes", "hasRouter", "connectedAgents", "modeName", "levelName", "modeGroups", "chosenOptions", "botThinking", "addOptions", "fillSelect", "syncSelectors",
  "choicesOf", "setChoices", "choose", "afterOption", "openChoices", "syncChoices", "setFresh", "canStartFresh", "isWithHost", "canGiveTeam", "channelName", "shortFolder",
  "composerChips", "renderChips", "isTestLine", "buildSendNote", "buildPlusSwitch", "buildFilesMissing", "buildPlusRow", "buildAlways", "buildPostRow", "renderPlus", "replyTo", "copyMessage", "messageRows", "callSomebody",
  "syncComposerRoleUi", "setSendButton", "defaultCodingWorkspace", "syncCodingWorkspaceDefault", "folderErrorText", "showFolderError", "renderCodingPlanCard",
  "updateBotConfig", "updateComposerConfig", "keepForBot", "queueConfigUpdate", "beginChat", "startNewChat", "titleFromText", "saveNewChat", "setSendNote", "waitForHistory", "notLoaded", "lastAnswer", "followedTask",
  "loadForSending", "sayNotSent", "typedFolderProblem", "submitPrompt", "sendErrorText", "keepAnswer", "keepFolder", "takeSentText", "takeWaitingText", "clearSent", "openCustomPinned", "closeCustomPinned", "applyCustomPinned", "onTouch", "bindComposer",
  "missingForCode"
];

/* The message field with everything that belongs to it. The chats, the drafts and the server are made up:
   `chat` is the key of the open one, `answer` says what the server answers. */
function composer({ lang = "en", chat = "bot:nubi", owner = true, team = {}, narrow = false, ...more } = {}) {
  const calls = [];
  const drafts = {};
  const dom = new Proxy({}, { get: (all, name) => (all[name] ??= new FakeNode("div")) });
  dom.codingWorkspaceInput.dataset = {};
  dom.threadList.after = () => {};
  [dom.modeSelect, dom.thinkingSelect].forEach((select) => Object.defineProperty(select, "options", { get: () => select.all((n) => n.tag === "option") }));
  const bots = [
    { slug: "jeo", execution_mode: "auto", effective_thinking: "auto", access_mode: "readonly", coding_workspace: null },
    { slug: "nubi", execution_mode: "auto", effective_thinking: "auto", access_mode: "worktree-write", workspace: ".../team" },
    { slug: "pixel", execution_mode: "agent:codex/gpt-x", effective_thinking: "high", access_mode: "readonly", coding_workspace: "~/site" },
    { slug: "memo", execution_mode: "router:fast", effective_thinking: "auto", access_mode: "full", coding_workspace: "~/notes" }
  ];
  const state = {
    authenticated: true, isOwner: owner, lang, bots, page: "plus", composerBusy: false, newChat: null, activeRoomDetail: null, selectedSessionId: null,
    sessions: [
      { id: "s1", kind: "direct", bot_slug: "nubi", mode: null, thinking: null, status: "active", last_task_id: 7 },
      { id: "c1", kind: "slack", bot_slug: "nubi", channel_name: "ops", mode: null, thinking: null, status: "active" }
    ],
    profiles: ["default", "fast", "cheap", "night"], thinkingLevels: ["auto", "off", "low", "high", "xhigh"], executor: { dry_run: false }, router: null,
    agents: { agents: [
      { agent: "codex", display_name: "Codex", logged_in: true, supports_chat: true, models: [{ id: "gpt-x", display_name: "GPT X", available: true }, { id: "old", available: false }] },
      { agent: "opencode", display_name: "OpenCode", logged_in: true, supports_chat: false, models: [{ id: "zen", available: true }] },
      { agent: "claude", display_name: "Claude Code", logged_in: false, supports_chat: true, models: [{ id: "opus", available: true }] }
    ] },
    apiProviders: [{ provider: "openai", display_name: "OpenAI", available: true, models: ["gpt-4.1"] }, { provider: "gemini", available: false, models: ["pro"] }],
    tasksById: new Map(), pendingConfigCount: 0, pendingConfigPromise: Promise.resolve(), customPinnedOpen: false, notices: new Map(), lastCodingPlan: null
  };
  const set = (key) => {
    state.newChat = key.startsWith("new:") ? { bot: key.slice(4), channel: "" } : key.startsWith("channel:") ? { bot: "nubi", channel: key.slice(8) } : null;
    state.selectedSessionId = key.includes(":") ? null : key;
    state.activeRoomDetail = key.startsWith("room:") ? { room: { id: key.slice(5) } } : null;
    state.selectedBot = key.startsWith("bot:") || key.startsWith("new:") ? key.slice(4) : "nubi";
    dom.promptInput.value = drafts[key]?.text ?? "";
    state.draftKey = key;
  };
  const session = (id) => state.sessions.find((s) => s.id === id) ?? null;
  const active = () => session(state.selectedSessionId);
  const currentChatKey = () => state.newChat ? (state.newChat.channel ? `channel:${state.newChat.channel}` : `new:${state.newChat.bot}`)
    : active() ? active().id : state.activeRoomDetail ? `room:${state.activeRoomDetail.room.id}` : `bot:${state.selectedBot}`;
  const chatInfo = (key) => {
    const sess = session(key);
    if (key.startsWith("room:")) return { key, kind: "room", name: "launch", bot: "", session: null, channel: null };
    if (key.startsWith("channel:") || sess?.channel_name) return { key, kind: "channel", name: "Slack #ops", bot: "nubi", session: sess, channel: { name: "ops", kind: "slack" } };
    const slug = sess ? sess.bot_slug : key.slice(4);
    return { key, kind: "bot", name: slug, bot: slug, session: sess, channel: null };
  };
  const history = { state: "ready", tasks: new Map(), runs: new Map() };
  const world = {
    state, dom, currentChatKey, chatInfo, calls, history, bots,
    ...Object.fromEntries(["PROFILE_NAMES", "NOTHING_CHOSEN", "TAKES_OFF", "CUSTOM_PINNED_VALUE", "DEFAULT_PROFILES", "DEFAULT_THINKING"].map((name) => [name, pageConst(name)])),
    STORAGE_PLACE_KEY: "place", safeStorageSet: (name, value) => { calls.push([name, value]); },
    waitingText: null, isComposingInside: () => Boolean(state.isComposing), isTerminalState: (now) => ["done", "failed", "cancelled"].includes(now), teamRunList: () => [],
    HISTORY_WAIT_MS: 20, chosenIn: new Map(), sendNotes: new Map(), renderedSigs: new WeakMap(),
    teamUi: { live: { enabled: true, auto_delegate: true, host_slug: "jeo", ...team } },
    window: { setTimeout, clearTimeout },
    getActiveSession: active, getSessionById: session, getSelectedBotObj: () => bots.find((b) => b.slug === state.selectedBot) ?? null,
    getComposerSession: active, findBot: (slug) => bots.find((b) => b.slug === slug), botName: (slug) => slug[0].toUpperCase() + slug.slice(1),
    teamHostSlug: () => (world.teamUi.live.enabled ? "jeo" : ""),
    draftOf: (key) => drafts[key] ?? { text: "" }, keepDraft: (key, change) => { drafts[key] = { text: "", ...drafts[key], ...change }; },
    setPromptText: (text) => { dom.promptInput.value = text; world.keepDraft(state.draftKey, { text }); },
    historyOf: () => history, loadConversation: async () => history,
    taskById: (id) => state.tasksById.get(id) ?? null, runById: (id) => history.runs.get(id) ?? null, isTeamTask: () => false, isChannelTask: (task) => Boolean(task.channel),
    resolveComposerParentId: () => (state.replyParentId ?? (state.parentCleared ? null : [...state.tasksById.keys()].at(-1) ?? null)),
    chatKey: (kind, id) => `${kind}:${id}`, chatOf: (task) => task.session_id ?? `bot:${task.bot_slug}`, openChat: (key) => set(key),
    isPage: (name) => state.page === name, isNarrow: () => narrow, makeSvgIcon: () => new FakeNode("svg"), byId: (id) => dom[id],
    explain: (control, name, key, vars) => { const line = new FakeNode("p"); line.textContent = page.tf(key, vars ?? {}); return line; },
    reconcileChildren: (box, items, keyOf, sigOf, build) => { box.children = []; items.forEach((item) => box.appendChild(build(item))); },
    captureActionFocus: () => () => {}, closePopup: (then) => then?.(), showChat: (then) => then?.(), openPopup: (name) => { state.page = name; },
    openBotEditor: (...args) => { calls.push(["editor", ...args]); }, showToast: (text) => { calls.push(["toast", text]); },
    markField: (field, control, text) => { calls.push(["at the field", text]); }, clearMark: () => {},
    extractErrMsg: (data) => data.error, ensureChannelSession: async () => "c1", loadOrch: () => {}, keepRun: (run) => { calls.push(["run", run.id]); },
    upsertTask: (task) => { state.tasksById.set(task.id, task); },
    withAvatar: (slug, row) => row, makeFold: (key, summary) => { const fold = new FakeNode("details"); fold.appendChild(summary); return fold; },
    updateSession: async (id, patch) => { calls.push(["session", id, { ...patch }]); return true; },
    postRoomMessage: async (id, text, test) => { calls.push(["room", id, text, test]); return true; },
    answer: () => ({ task: { id: 9, state: "queued" } }),
    apiFetch: async (path, opts) => {
      if (opts) calls.push([path.replace("/api/ui/", ""), JSON.parse(JSON.stringify(opts.body))]);
      const data = world.answer(path, opts?.body);
      return data.status ? { ok: false, ...data } : { ok: true, status: 200, data };
    },
    ...more
  };
  const { page, texts } = pageParts(PARTS, world, lang);
  Object.assign(world, { page, texts, set, drafts });
  set(chat);
  page.bindComposer();
  page.syncComposerRoleUi();
  page.syncSelectors();
  world.chips = () => dom.composerChips.children.map((chip) => chip.textContent);
  world.sent = () => calls.splice(0);
  world.type = (text) => { dom.promptInput.value = text; world.keepDraft(state.draftKey, { text }); };
  world.click = () => page.submitPrompt(true);
  world.options = (select) => select.all((n) => n.tag === "option" || n.tag === "optgroup").map((n) => (n.tag === "option" ? [n.value, n.textContent] : n.getAttribute("label")));
  world.row = (name) => { page.renderPlus(); return ["plusFilesSlot", "plusNextSlot", "plus-model-slot", "plus-think-slot"].map((slot) => dom[slot].action(name)).find(Boolean); };
  return world;
}

test("a post goes out only by a click on the button Post", async () => {
  const field = composer({ chat: "c1", answer: () => ({ result: { dry_run: false } }) });
  const { page, dom, texts } = field;
  const enter = (more) => { let kept = true; dom.promptInput.listeners.keydown({ key: "Enter", preventDefault() { kept = false; }, ...more }); return kept; };
  field.type("Release at 5");
  assert.equal(enter({ isComposing: true }), true, "a Korean syllable is still being typed");
  assert.deepEqual(field.sent(), []);

  field.row("plus:post").click();
  assert.equal(FakeNode.focused, dom.promptInput);
  assert.deepEqual(field.chips(), ["Everybody in #ops can read this"]);
  assert.equal(dom.sendLabel.textContent, "Post");
  assert.equal(dom.promptInput.getAttribute("placeholder"), "Text for everybody in #ops");
  assert.equal(enter(), true, "Enter makes a new line");
  await page.submitPrompt(false);
  assert.deepEqual(field.sent(), [], "and publishes nothing");

  field.answer = () => ({ status: 502, data: { error: "Slack is not there" } });
  await field.click();
  assert.deepEqual(field.sent(), [["sessions/c1/dispatch", { prompt: "Release at 5", action: "send", dry_run: false }], ["toast", "Slack is not there"]]);
  assert.equal(dom.promptInput.value, "Release at 5", "the text stays, and so does the chip");
  assert.equal(field.chips().length, 1);

  field.answer = () => ({ result: { dry_run: true } });
  page.choose({ test: true });
  await field.click();
  assert.deepEqual(field.sent(), [["sessions/c1/dispatch", { prompt: "Release at 5", action: "send", dry_run: true }], ["toast", texts.channelToastDry]]);
  assert.deepEqual([field.chips(), dom.promptInput.value, dom.sendLabel.textContent], [[], "", ""], "one click, one post");

  // What is written next is for the bot, also with the Enter key.
  field.answer = () => ({ task: { id: 9 } });
  field.type("what is our revenue?");
  assert.equal(enter(), false);
  await settle();
  assert.deepEqual(field.sent().map((call) => call[0]), ["tasks"]);

  // What only a bot can do, such as asking first, never stands beside a post that asks nobody.
  for (const own of [{ ask: true }, { files: true }, { fresh: true }]) {
    page.choose({ post: true });
    page.choose(own);
    assert.equal(page.openChoices().post, false, "the message is for the bot again");
    assert.equal(dom.sendBtn.classList.contains("is-post"), false);
    page.choose({ ask: true });
    page.choose({ post: true });
    assert.deepEqual([page.openChoices().ask, dom.requireConfirmCheckbox.checked], [false, false]);
    page.choose({ post: false, files: false });
  }
  field.sent();

  const phone = composer({ chat: "c1", owner: false });
  assert.equal(phone.row("plus:post"), undefined, "a paired device never speaks in a channel");
  phone.page.choose({ post: true });
  assert.deepEqual(phone.chips(), []);
  assert.equal(composer({ chat: "bot:nubi" }).row("plus:post"), undefined);
});

test("Enter sends once, and on a phone it makes a new line", async () => {
  const pressed = (field, more) => {
    let kept = true;
    field.dom.promptInput.listeners.keydown({ key: "Enter", preventDefault() { kept = false; }, ...more });
    return kept;
  };
  const desk = composer({ answer: () => ({ task: { id: 9 } }) });
  desk.type("A draft that is not ready yet");
  // The press that opened this chat goes on: it is no new line, and it does not send the draft.
  assert.equal(pressed(desk, { repeat: true }), false);
  await settle();
  assert.deepEqual([desk.sent(), desk.dom.promptInput.value], [[], "A draft that is not ready yet"]);
  assert.equal(pressed(desk, { shiftKey: true, repeat: true }), true, "held Shift+Enter goes on making lines");
  assert.equal(pressed(desk), false);
  await settle();
  assert.deepEqual(desk.sent().map((call) => call[0]), ["tasks"]);

  const phone = composer({
    answer: () => ({ task: { id: 9 } }), window: { setTimeout, clearTimeout, matchMedia: (query) => ({ matches: query === "(pointer: coarse)" }) }
  });
  phone.type("First line");
  assert.equal(pressed(phone), true);
  await settle();
  assert.deepEqual(phone.sent(), []);
  await phone.click();
  assert.deepEqual(phone.sent().map((call) => call[0]), ["tasks"], "the arrow sends");
});

test("what was written before there was a bot goes to the first one", () => {
  const drafts = { "bot:memo": { text: "from before" } };
  const state = { draftKey: "" };
  const dom = { promptInput: new FakeNode("textarea") };
  let key = "";
  const { page } = pageParts(["safeStr", "syncDraft"], {
    state, dom, currentChatKey: () => key, draftOf: (name) => drafts[name] ?? { text: "" },
    keepDraft: (name, change) => { if (name) drafts[name] = { ...drafts[name], ...change }; }
  });
  const go = (to) => { key = to; page.syncDraft(); return dom.promptInput.value; };
  dom.promptInput.value = "Hello";
  assert.equal(go(""), "Hello");
  assert.deepEqual([go("bot:jeo"), drafts["bot:jeo"].text], ["Hello", "Hello"]);
  assert.equal(go("bot:nubi"), "", "it belongs to the first chat only");
  assert.equal(drafts["bot:nubi"], undefined);
  assert.equal(go("bot:jeo"), "Hello");
  // A text that waits there already is not written over.
  Object.assign(state, { draftKey: "" });
  assert.deepEqual([go("bot:memo"), drafts["bot:memo"].text], ["from before", "from before"]);
});

test("a post into a channel that nobody has written to makes its conversation once and goes there", async () => {
  const asked = [];
  const field = composer({ chat: "channel:ops", ensureChannelSession: async (name) => { asked.push(name); return "c1"; }, answer: () => ({ result: { dry_run: false } }) });
  field.row("plus:post").click();
  field.type("Release at 5");
  await field.click();
  assert.deepEqual(asked, ["ops"]);
  assert.deepEqual(field.sent().filter((call) => call[0] !== "place"), [["sessions/c1/dispatch", { prompt: "Release at 5", action: "send", dry_run: false }], ["toast", field.texts.sessionToastDispatched]]);
  assert.equal(field.state.selectedSessionId, "c1", "the next one goes to the same conversation");
  field.page.choose({ post: true });
  field.type("Moved to 6");
  await field.click();
  assert.deepEqual([asked.length, field.sent()[0][0]], [1, "sessions/c1/dispatch"]);
});

test("the list of models begins with how the bot is set, and lists only what is connected", () => {
  const { page, dom, options, set, state } = composer();
  assert.deepEqual(options(dom.modeSelect), [
    ["", "Automatic"], "By purpose", ["router:fast", "Fast"], ["router:cheap", "Cheap"], ["router:night", "night"],
    "Codex", ["agent:codex/gpt-x", "GPT X"], "OpenAI", ["pinned:openai/gpt-4.1", "gpt-4.1"], ["__custom_pinned__", "Other model…"]
  ]);
  assert.deepEqual(options(dom.thinkingSelect), [["", "Automatic"], ["off", "Off"], ["low", "Short"], ["high", "Long"], ["xhigh", "Very long"]]);
  page.choose({ files: true });
  assert.ok(options(dom.modeSelect).some((o) => o[0] === "agent:opencode/zen"), "an agent that only changes files");
  set("bot:pixel");
  page.afterOption();
  assert.deepEqual(options(dom.modeSelect).slice(0, 2), [["", "As set for Pixel: GPT X"], ["router:default", "Automatic"]]);
  assert.deepEqual(options(dom.thinkingSelect).slice(0, 2), [["", "As set for Pixel: Long"], ["auto", "Automatic"]]);
  set("s1");
  Object.assign(state.sessions[0], { mode: "pinned:gemini/pro", thinking: "high" });
  page.afterOption();
  assert.deepEqual([dom.modeSelect.value, dom.thinkingSelect.value], ["pinned:gemini/pro", "high"], "what the conversation has is shown, also when its AI is gone");
  assert.deepEqual(options(dom.modeSelect).slice(-3), ["Chosen now", ["pinned:gemini/pro", "pro"], ["__custom_pinned__", "Other model…"]]);
});

test("a purpose has a name in both languages wherever it is shown", () => {
  for (const [lang, names] of [["en", ["Automatic", "Fast", "Coding", "Thinks longer", "Cheap"]], ["ko", null]]) {
    const { page } = composer({ lang });
    const shown = ["default", "fast", "coding", "reasoning", "cheap"].map((name) => page.modeName(`router:${name}`));
    if (names) assert.deepEqual(shown, names);
    else for (const name of shown) assert.match(name, HANGUL);
  }
});

test("without a router the list offers nothing that needs one", () => {
  const { page, state, dom, options, set, texts, drafts } = composer({ chat: "bot:pixel" });
  const offered = () => options(dom.modeSelect).filter((option) => String(option[0]).startsWith("router:")).map((option) => option[0]);
  const show = (router) => { state.router = router; page.syncSelectors(); return offered(); };
  assert.deepEqual(show({ configured: false, routes: [] }), []);
  assert.equal(options(dom.modeSelect).includes(texts.groupProfiles), false, "and no empty heading");
  const route = (enabled) => ({ configured: true, routes: [{ provider: "codex-cli", model: "gpt-x", enabled }] });
  assert.deepEqual([show({ configured: true, routes: [] }), show(route(false))], [[], []], "after the last AI was removed");
  assert.deepEqual(show(route(true)), ["router:default", "router:fast", "router:cheap", "router:night"]);
  const bubble = () => { page.renderPlus(); return dom["plus-model-info"].textContent; };
  assert.equal(bubble(), texts.tipModel);
  show({ configured: false });
  assert.equal(bubble(), texts.tipModelNoDefault, "why they are missing is said only then");
  set("bot:memo");
  drafts["bot:memo"] = { text: "", mode: "router:cheap" };
  assert.deepEqual(show({ configured: false }), ["router:cheap"], "what is chosen stays in sight");
});

test("a list that is in use is not drawn again, unless the chosen model is missing in it", () => {
  const document = { activeElement: null, createElement: (tag) => new FakeNode(tag), createDocumentFragment: () => new FakeNode("#fragment") };
  const { page, dom, state, options } = composer({ document });
  const names = () => options(dom.modeSelect).map((o) => (Array.isArray(o) ? o[0] : o));
  document.activeElement = dom.modeSelect;
  state.apiProviders = [];
  page.syncSelectors();
  assert.ok(names().includes("pinned:openai/gpt-4.1"), "the open list would close");
  page.openCustomPinned();
  dom.customPinnedInput.value = "pinned:openai/gpt-5";
  page.applyCustomPinned();
  assert.equal(dom.modeSelect.value, "pinned:openai/gpt-5");
  assert.ok(names().includes("pinned:openai/gpt-5"), "else the field would be empty");
});

test("a model belongs to the conversation; only one button changes the bot", async () => {
  const field = composer({ chat: "bot:pixel" });
  const { page, dom, state } = field;
  const choose = (select, value) => { select.value = value; select.listeners.change(); };
  const payload = async () => { field.type("hello"); await field.click(); return field.sent()[0][1]; };
  assert.deepEqual(await payload(), { bot: "pixel", prompt: "hello", dry_run: false, auto_parent: true }, "without a choice nothing is said about the model");

  choose(dom.modeSelect, "router:default");
  choose(dom.thinkingSelect, "auto");
  assert.deepEqual(field.sent(), [], "the first conversation keeps it in the browser");
  assert.deepEqual(field.chips(), ["Model: Automatic", "Thinking: Automatic"]);
  assert.deepEqual([(await payload()).mode, (await payload()).thinking], ["router:default", "auto"], "Automatic is a choice for a bot with a fixed model");

  field.answer = (path, body) => ({ bot: { ...field.bots.find((b) => b.slug === "pixel"), execution_mode: body.mode, effective_thinking: "high" } });
  field.row("plus:always-mode").click();
  await settle();
  assert.deepEqual(field.sent()[0], ["bots/pixel/config", { mode: "auto" }], "for the bot it is called auto");
  assert.deepEqual(field.chips(), ["Thinking: Automatic"], "it is normal now");
  assert.equal(field.row("plus:always-mode"), undefined);

  field.set("s1");
  page.afterOption();
  choose(dom.modeSelect, "agent:codex/gpt-x");
  await state.pendingConfigPromise;
  assert.deepEqual(field.sent(), [["session", "s1", { mode: "agent:codex/gpt-x" }]], "a stored conversation keeps it on the server");
  assert.deepEqual(field.chips(), ["Model: GPT X"]);

  const phone = composer({ chat: "bot:nubi", owner: false });
  choose(phone.dom.modeSelect, "router:fast");
  assert.deepEqual([phone.chips(), phone.row("plus:always-mode")], [["Model: Fast"], undefined], "a paired phone cannot change the bot");
});

test("a chip says when the team stays out", () => {
  for (const [lang, alone] of [["en", " · only jeo answers"], ["ko", " · jeo 봇만 답합니다"]]) {
    const field = composer({ chat: "bot:jeo", lang });
    const { page, state, bots } = field;
    bots[0].access_mode = "worktree-write";
    const chip = (change, mode) => {
      field.drafts["bot:jeo"] = { text: "", mode };
      field.chosenIn.clear();
      page.choose(change);
      assert.equal(field.chips().length, 1);
      return field.chips()[0].endsWith(alone);
    };
    state.tasksById.set(3, { id: 3, bot_slug: "jeo", result_text: "Laptop A" });
    assert.deepEqual([chip({ ask: true }), chip({ reply: 3 }), chip({ files: true })], [true, true, true]);
    assert.deepEqual([chip({}, "pinned:openai/gpt-4.1"), chip({}, "agent:codex/gpt-x")], [true, true], "one fixed model");
    assert.deepEqual([chip({}, "router:fast"), chip({ test: true })], [false, false]);
    page.choose({ ask: true });
    field.teamUi.live.auto_delegate = false;
    page.renderChips();
    assert.ok(field.chips().every((text) => !text.endsWith(alone)), "the host does not bring in the team by itself");
    assert.equal(HANGUL.test(field.chips()[0]), lang === "ko");
  }
});

test("starting without the earlier messages is offered only where it is true", () => {
  const offered = (chat, more = {}, change = () => {}) => {
    const field = composer({ chat, ...more });
    field.state.tasksById.set(5, { id: 5, bot_slug: "nubi", state: "done" });
    change(field);
    return Boolean(field.row("plus:fresh"));
  };
  assert.equal(offered("bot:nubi"), true);
  assert.equal(offered("s1"), true);
  assert.equal(offered("bot:nubi", {}, (f) => f.state.tasksById.clear()), false, "nothing was said yet");
  assert.equal(offered("bot:nubi", {}, (f) => f.history.runs.set("r", {})), false, "a run of the team is in it");
  assert.equal(offered("bot:jeo"), false, "the host while the team is on");
  assert.equal(offered("bot:jeo", { team: { enabled: false } }), true);
  assert.equal(offered("bot:pixel"), false, "the bot answers with an agent on this computer");
  assert.equal(offered("bot:nubi", {}, (f) => { f.drafts["bot:nubi"] = { text: "", mode: "agent:codex/gpt-x" }; }), false);
  assert.equal(offered("bot:pixel", {}, (f) => { f.drafts["bot:pixel"] = { text: "", mode: "router:default" }; }), true);
  assert.equal(offered("new:nubi"), false);
});

test("what counts only for the next message switches itself off", async () => {
  const field = composer();
  const { page, state } = field;
  const send = async (text) => { field.type(text); await field.click(); return field.sent()[0][1]; };
  state.tasksById.set(5, { id: 5, bot_slug: "nubi", state: "done", result_text: "five" });
  page.setFresh(true);
  assert.deepEqual(field.chips(), ["Without the earlier messages"]);
  const fresh = await send("plum");
  assert.deepEqual([fresh.parent_task_id, fresh.auto_parent], [undefined, true]);
  assert.equal(state.parentClearedAfterId, 5, "later messages do not go back before it");
  page.choose({ ask: true, test: true });
  page.replyTo(5);
  assert.deepEqual(field.chips(), ["Asks me first", "Reply to: five", "Test only"]);
  assert.deepEqual(await send("yes"), { bot: "nubi", prompt: "yes", dry_run: true, parent_task_id: 5, auto_parent: false, require_confirm: true });
  assert.deepEqual(field.chips(), []);
  assert.equal(state.parentClearedAfterId, 0);

  // Each chat has its own choices. The ones that could do harm later are not kept for a reload.
  page.choose({ files: true, ask: true, test: true });
  field.set("bot:memo");
  page.afterOption();
  assert.deepEqual(field.chips(), []);
  assert.deepEqual(Object.keys(field.drafts["bot:nubi"]).filter((name) => field.drafts["bot:nubi"][name]), ["ask", "test"]);
  field.set("bot:nubi");
  page.afterOption();
  assert.deepEqual(field.chips(), ["Changes files in …/team", "Test only"]);
});

test("the host gives a request to the team only when it does not do so by itself", async () => {
  const field = composer({ chat: "bot:jeo", answer: () => ({ run: { id: "run-1" } }) });
  assert.equal(field.row("plus:team"), undefined);
  field.teamUi.live.auto_delegate = false;
  field.page.choose({ ask: true });
  assert.ok(field.row("plus:team"));
  field.page.choose({ team: true, test: true });
  assert.deepEqual(field.chips(), ["For the team", "Test only"], "asking first is for a message to the bot");
  field.type("Compare two chairs");
  await field.click();
  assert.deepEqual(field.sent(), [["team/run", { request: "Compare two chairs", dry_run: true }], ["run", "run-1"]]);
  assert.deepEqual(field.chips(), []);
});

test("what is wrong with the folder stands at the folder, and the text stays", async () => {
  for (const lang of ["en", "ko"]) {
    const field = composer({ lang });
    const { page, texts, state } = field;
    page.choose({ files: true });
    const tryFolder = async (folder, status, error) => {
      field.answer = () => ({ status, data: { error } });
      state.page = "";
      field.keepDraft("bot:nubi", { text: "x", folder });
      field.dom.promptInput.value = "make it blue";
      await field.click();
      assert.equal(field.dom.promptInput.value, "make it blue");
      assert.equal(state.page, "plus", "the menu opens at the field");
      return field.sent();
    };
    // The page shortens a folder to ".../site". Such a text never goes back as a path, and "~" alone is no project.
    for (const typed of ["site", "~", "~site", ".../site", "\\site"]) assert.deepEqual(await tryFolder(typed), [["at the field", texts.plusErrWhole]], "nothing is sent");
    const at = async (...args) => { const [[path, body], said] = await tryFolder(...args); assert.equal(path, "code"); return [body.workspace, said]; };
    assert.deepEqual((await at("~/site", 400, "invalid coding workspace: cannot canonicalize path"))[0], "~/site", "the server knows whose home it is");
    assert.deepEqual(await at("/nope", 400, "invalid coding workspace: cannot canonicalize path: No such file"), ["/nope", ["at the field", texts.botEditFolder_missing]]);
    assert.deepEqual(await at("/a.txt", 400, "invalid coding workspace: workspace path is not a directory"), ["/a.txt", ["at the field", texts.botEditFolder_not_a_folder]]);
    assert.deepEqual(await at("/etc", 400, "invalid coding workspace: workspace overlaps protected system root '/etc'"), ["/etc", ["at the field", texts.botEditFolder_protected]]);
    assert.deepEqual((await at("\\\\box\\work", 400, "invalid coding workspace: cannot canonicalize path"))[0], "\\\\box\\work", "a folder in the network, on Windows");
    assert.deepEqual(await at("/work", 403, "owner_session_required"), ["/work", ["at the field", texts.plusFolderPhone]]);
    assert.deepEqual(await at("", 400, "invalid coding workspace: cannot canonicalize path: gone"), [undefined, ["at the field", texts.botEditFolder_gone]], "a folder that was not typed is never sent");

    field.answer = () => ({ status: 409, data: { error: "The bot is paused" } });
    await field.click();
    assert.deepEqual(field.sent()[1], ["toast", "The bot is paused"], "another reason is not about the folder");
  }
});

test("changing files: a read-only bot says what is missing, and a test shows only the plan", async () => {
  const owner = composer({ chat: "bot:jeo" });
  assert.equal(owner.row("plus:files"), undefined);
  owner.row("plus:files-setup").click();
  assert.deepEqual(owner.sent(), [["editor", "jeo", "access_mode", true]]);
  assert.match(owner.dom.plusFilesSlot.textContent, /read-only and has no project folder/);
  const phone = composer({ chat: "bot:jeo", owner: false });
  assert.equal(phone.row("plus:files-setup"), undefined);
  assert.match(phone.dom.plusFilesSlot.textContent, /on the computer that runs JeoBts/);

  const plan = { agent: "codex", model: "gpt-x", workspace: ".../site", command_preview: ["codex", "exec"] };
  const field = composer({ chat: "s1" });
  const { page, dom, drafts } = field;
  field.answer = (path) => (path.endsWith("/code") ? { dry_run: true, result: { plan, receipt_sha256: "abc" } } : { session: { workspace: ".../site" } });
  page.choose({ files: true, test: true, ask: true });
  field.keepDraft("s1", { folder: "/work/site" });
  field.type("make it blue");
  await field.click();
  await settle();
  assert.deepEqual(field.sent(), [
    ["code", { bot: "nubi", prompt: "make it blue", dry_run: true, session_id: "s1", workspace: "/work/site" }],
    ["sessions/s1/update", { workspace: "/work/site" }]
  ]);
  assert.match(dom.codingPlanCard.textContent, /^make it blueTest only\. Nothing was done\.Folder…\/siteAIGPT X/);
  assert.equal(drafts.s1.folder, "", "the conversation keeps the folder");
  field.type("again");
  await field.click();
  assert.deepEqual(field.sent()[0][1], { bot: "nubi", prompt: "again", dry_run: false, session_id: "s1" }, "the shortened path is never sent back");

  // For files only an agent counts, so another choice is not mentioned as if it did.
  page.updateComposerConfig({ mode: "router:fast" });
  assert.deepEqual(field.chips(), ["Changes files in …/site"]);
  page.renderPlus();
  assert.match(dom["plus-model-slot"].textContent, /^This model answers messages\./);
  page.updateComposerConfig({ mode: "agent:codex/gpt-x" });
  assert.deepEqual(field.chips(), ["Changes files in …/site", "Model: GPT X"]);
  field.type("and now");
  await field.click();
  const body = field.sent().find((call) => call[0] === "code")[1];
  assert.deepEqual([body.agent, body.model], ["codex", "gpt-x"]);
});

test("a message waits until the messages before it are there", async () => {
  const field = composer({ chat: "s1" });
  const { page, history, state, texts, dom } = field;
  const send = async () => { field.type("and that one?"); await field.click(); return field.sent(); };
  history.state = "loading";
  page.loadConversation = async () => { history.state = "ready"; state.tasksById.set(4, { id: 4, state: "done" }); };
  assert.equal((await send())[0][1].parent_task_id, 4);

  history.state = "loading";
  page.loadConversation = () => new Promise(() => {});
  field.answer = (path) => (path.endsWith("tasks/7") ? { task: { id: 7, state: "done" } } : { task: { id: 10 } });
  assert.equal((await send())[0][1].parent_task_id, 7, "the newest answer that the server knows");

  field.answer = () => ({ task: { id: 7, state: "running" } });
  assert.deepEqual(await send(), [], "nobody can say what it follows, so it is not sent");
  assert.equal(dom.promptInput.value, "and that one?");
  assert.deepEqual(field.chips(), [texts.chatFailed + texts.tryAgain], "nothing of the conversation is here");
  const note = dom.composerChips.children[0];
  assert.deepEqual([note.getAttribute("role"), /is-bad/.test(note.className)], ["alert", true]);
  history.tasks.set(3, { id: 3 });
  await send();
  assert.deepEqual(field.chips(), [texts.olderFailed + texts.tryAgain], "something is here, that came in live");
  history.tasks.clear();
  page.loadConversation = async () => { history.state = "ready"; };
  await dom.composerChips.action("send-retry").click();
  assert.deepEqual(field.chips(), []);
  assert.equal(FakeNode.focused, dom.promptInput, "the button is gone, so the keyboard needs a new place");

  // Another conversation was opened while it waited.
  history.state = "loading";
  page.loadConversation = async () => { history.state = "ready"; field.set("bot:memo"); };
  field.type("for nubi");
  await field.click();
  assert.deepEqual(field.sent(), [["toast", texts.sendLeft.replace("{bot}", "Nubi")]]);
  assert.equal(field.drafts.s1.text, "for nubi");

  const phone = composer({ chat: "s1", narrow: true, loadConversation: async () => {} });
  await phone.page.loadForSending();
  assert.equal(FakeNode.focused, phone.dom.plusBtn, "on a phone without the keyboard on the glass");
});

test("a syllable that is typed while the message is on its way stays whole", async () => {
  const field = composer();
  const { page, dom, state } = field;
  const answers = [];
  page.apiFetch = (path, opts) => new Promise((done) => { answers.push([opts.body.prompt, () => done({ ok: true, status: 200, data: { task: { id: 20 + answers.length } } })]); });
  page.choose({ test: true });
  field.type("안녕");
  page.submitPrompt(false);
  await settle();
  state.isComposing = true;
  field.type("안녕하");
  answers[0][1]();
  await settle();
  assert.equal(dom.promptInput.value, "안녕하", "nobody writes into the field now");
  assert.deepEqual(field.chips(), [], "what was only for this message is off all the same");
  state.isComposing = false;
  dom.promptInput.listeners.compositionend();
  await settle();
  assert.equal(dom.promptInput.value, "하");

  // Some browsers send the Enter key right behind the end of the syllable.
  page.submitPrompt(false);
  await settle();
  state.isComposing = true;
  field.type("하다");
  answers[1][1]();
  await settle();
  state.isComposing = false;
  page.submitPrompt(false);
  await settle();
  assert.deepEqual(answers.map((answer) => answer[0]), ["안녕", "하", "다"], "nothing is sent twice");
});

test("a message whose answer was lost warns above the field of its own chat, and only as long as it is true", async () => {
  const lost = () => { field.page.setSendNote("bot:nubi", "phoneMaybeSent"); return { status: 599, unsure: true, data: { error: "lost" } }; };
  const field = composer({ chat: "bot:nubi", answer: lost });
  field.type("Remember the milk");
  await field.click();
  assert.deepEqual(field.chips(), [field.texts.phoneMaybeSent], "without a button: nobody knows yet whether it is there");
  assert.deepEqual(field.sent().map(([what]) => what), ["tasks"], "and nothing that follows into other chats and pages");
  assert.equal(field.dom.promptInput.value, "Remember the milk");
  field.set("bot:tok");
  field.page.syncComposerRoleUi();
  assert.deepEqual(field.chips(), []);
  field.set("bot:nubi");
  field.page.syncComposerRoleUi();
  assert.deepEqual(field.chips(), [field.texts.phoneMaybeSent]);
  field.answer = () => ({ task: { id: 9, state: "queued" } });
  await field.click();
  assert.deepEqual(field.chips(), [], "the second try went out");

  // Another text is another message.
  const notes = new Map([["bot:nubi", "phoneMaybeSent"], ["bot:tok", "chatFailed"]]);
  const promptInput = new FakeNode("textarea");
  const state = { draftKey: "bot:nubi" };
  const { page } = pageParts(["bindHistory"], {
    dom: { promptInput, olderBtn: new FakeNode("button") }, state, sendNotes: notes, keepDraft: () => {}, fitPromptInput: () => {},
    setSendNote: (key, note) => { assert.equal(note, ""); notes.delete(key); }
  });
  page.bindHistory();
  promptInput.listeners.input();
  state.draftKey = "bot:tok";
  promptInput.listeners.input();
  assert.deepEqual([...notes.keys()], ["bot:tok"], "why it is not sent yet stays");
});

test("what is paused says so, and how it goes on", async () => {
  for (const lang of ["en", "ko"]) for (const owner of [true, false]) {
    const field = composer({ chat: "s1", lang, owner });
    const said = async (error) => {
      field.answer = () => ({ status: 409, data: { error } });
      field.type("hello?");
      await field.click();
      assert.equal(field.dom.promptInput.value, "hello?");
      return field.sent().at(-1)[1];
    };
    assert.equal(await said("session is paused; restore to 'active' before dispatching"), field.texts.sendChatPaused);
    assert.equal(await said("bot 'nubi' is paused"), field.texts[owner ? "sendBotPaused" : "sendBotPausedPhone"].replace("{bot}", "Nubi"));
    assert.equal(await said("something else"), "something else");
  }
});

test("a folder is stored in the conversation only where the server allows it", async () => {
  for (const [slug, stores] of [["nubi", true], ["memo", false]]) {
    const field = composer({ chat: "s1", answer: () => ({ dry_run: true, result: { plan: { workspace: "~/new" } } }) });
    field.state.sessions[0].bot_slug = field.state.selectedBot = slug;
    field.page.choose({ files: true, test: true });
    field.keepDraft("s1", { folder: "/work/new" });
    field.type("go");
    await field.click();
    await settle();
    const sent = field.sent();
    assert.equal(sent[0][1].workspace, "/work/new");
    assert.equal(sent.some((call) => call[0] === "sessions/s1/update"), stores, "a bot with full access: it goes with each message");
  }
});

test("the menu of a message copies right at the tap, and knows old work of the team", async () => {
  const field = composer({ chat: "bot:jeo" });
  const { page, state, history, texts } = field;
  const steps = [];
  page.closePopup = (then) => { steps.push("closed"); then?.(); };
  page.navigator = { clipboard: { writeText: async (text) => { steps.push(text); } } };
  history.runs.set("r1", { id: "r1", request: "Compare", result: "A is lighter" });
  const rows = page.messageRows("run:r1");
  assert.deepEqual([...rows].map((row) => row.action), ["msg-copy", "msg-run"], "the list of the newest runs does not have it any more");
  rows[0].open();
  await settle();
  assert.deepEqual(steps, ["A is lighter", "closed"], "an iPhone does not copy when the menu closed first");
  assert.deepEqual(field.sent(), [["toast", texts.msgCopied]]);
  page.navigator = {};
  rows[0].open();
  await settle();
  assert.deepEqual(field.sent(), [["toast", texts.msgCopyFailed]], "no copying at all on a plain http address");

  const actions = (task, status) => {
    state.sessions[0].status = status ?? "active";
    state.tasksById.set(5, { id: 5, bot_slug: "nubi", session_id: "s1", ...task });
    return [...page.messageRows("task:5")].map((row) => row.action);
  };
  page.taskById = (id) => state.tasksById.get(Number(id)) ?? null;
  assert.deepEqual(actions({ state: "done" }), ["msg-reply", "msg-copy", "msg-details"]);
  assert.deepEqual(actions({ state: "running" }), ["msg-copy", "msg-details"], "nothing follows what is not finished");
  assert.deepEqual(actions({ state: "done" }, "archived"), ["msg-copy", "msg-details"]);
  assert.deepEqual([...page.messageRows("task:77")], []);
});

test("a new conversation is stored with its first message, once", async () => {
  const field = composer({ chat: "new:nubi" });
  const { page, state } = field;
  page.updateComposerConfig({ mode: "router:fast", thinking: "low" });
  page.choose({ ask: true });
  field.type("Which of these two trains is faster on a Monday morning?\nand cheaper?");
  field.answer = (path) => (path.endsWith("/sessions") ? { session: { id: "s9", kind: "direct", bot_slug: "nubi", mode: "router:fast", thinking: "low", status: "active" } } : { status: 500, data: { error: "no" } });
  await field.click();
  const [stored, message] = field.sent();
  assert.deepEqual(stored, ["sessions", { title: "Which of these two trains is faster on", kind: "direct", bot_slug: "nubi", mode: "router:fast", thinking: "low" }]);
  assert.deepEqual([message[0], message[1].session_id, message[1].require_confirm], ["tasks", "s9", true]);
  assert.match(field.dom.promptInput.value, /^Which of/, "the message failed, its text is still there");
  assert.equal(state.newChat, null);
  assert.deepEqual(Object.values(field.drafts["new:nubi"]).filter(Boolean), [], "nothing is left for the next new conversation");
  field.answer = () => ({ task: { id: 11 } });
  await field.click();
  assert.deepEqual(field.sent().map((call) => call[0]), ["tasks"], "the next try goes there");

  // What is typed before the first message is in sight again after a reload.
  page.startNewChat("nubi");
  assert.deepEqual(field.sent(), [["place", '{"key":"new:nubi"}']]);

  // The conversation of a channel was made, but the page could not load it: nothing goes to another one.
  const lost = composer({ chat: "channel:ops", ensureChannelSession: async () => "c9" });
  lost.type("what is new?");
  await lost.click();
  assert.deepEqual(lost.sent(), [["toast", lost.texts.networkError]]);
  assert.equal(lost.dom.promptInput.value, "what is new?");
  field.set("s9");
  field.answer = () => ({ task: { id: 12 }, notice: "The team is busy." });
  field.type("and a bus?");
  await field.click();
  assert.equal(state.notices.get(12), "The team is busy.", "why the team did not take it stands under the message");
});

test("in a group the menu calls a bot, and only a test can be chosen", async () => {
  const field = composer({ chat: "room:r1" });
  field.type("dinner on friday");
  field.row("plus:mention").click();
  assert.equal(field.dom.promptInput.value, "dinner on friday @");
  field.page.choose({ files: true, test: true });
  assert.deepEqual(field.chips(), ["Test only"]);
  assert.equal(field.dom.dryRunCheckbox.checked, true, "the switch shows it");
  await field.click();
  assert.deepEqual(field.sent(), [["room", "r1", "dinner on friday @", true]]);
  assert.deepEqual([field.chips(), field.dom.dryRunCheckbox.checked], [[], false]);
  field.state.executor.dry_run = true;
  field.type("again");
  await field.click();
  assert.deepEqual(field.sent(), [["room", "r1", "again", true]], "a server that only makes tests");
});

test("the message field says to whom it goes, also to a screen reader", () => {
  for (const lang of ["en", "ko"]) {
    const dom = new Proxy({}, { get: (all, name) => (all[name] ??= new FakeNode("div")) });
    const state = { selectedBot: "", activeRoomDetail: null, roomDetailLoadingId: null };
    let chat = null;
    const { page, texts } = pageParts([...BASICS, "syncComposerRoleUi"], {
      dom, state, syncChoices: () => ({ files: false, post: false }), getActiveSession: () => null, chatInfo: () => chat, currentChatKey: () => "", findBot: (slug) => (slug ? { slug } : null), botName: () => "Nubi"
    }, lang);
    const said = () => {
      page.syncComposerRoleUi();
      assert.equal(dom.promptInputLabel.textContent, dom.promptInput.getAttribute("placeholder"));
      return dom.promptInputLabel.textContent;
    };
    assert.equal(said(), texts.fieldNobody, "no bot, no name with a hole in it");
    state.selectedBot = "nubi";
    assert.equal(said(), texts.fieldBot.replace("{bot}", "Nubi"));
    chat = { kind: "channel" };
    assert.equal(said(), texts.fieldChannel.replace("{bot}", "Nubi"));
  }
});
