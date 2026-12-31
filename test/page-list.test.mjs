// The list of chats, page "about", the pages that add something, and the actions on them.
import assert from "node:assert/strict";
import test from "node:test";
import { BASICS, FakeNode, HANGUL, asset, cssRule, pageConst, pageParts } from "./page-parts.mjs";

/* How the page calls an AI that the server names by its id. */
const AI_NAMES = ["aiNames", "aiName", "apiName", "agentList", "hasChannelAi", "apiWorks", "isFixedInBot", "shortAiName"];
/* What draws the soft lists of page "about". */
const CARDS = [...BASICS, "makeActRow", "makeLossRow", "makeLinkRow", "makeLinkList", "aboutSection"];
/* What draws page "earlier" in place. */
const IN_PLACE = ["renderSessionsView", "reconcileChildren", "storedArchive", "lastUsedFirst"];
const HANGUL_PARTS = Object.fromEntries(["HANGUL_FIRST", "HANGUL_LAST", "HANGUL_VOWELS"].map((name) => [name, pageConst(name)]));
const grids = () => Object.fromEntries(["sessionsFilterBar", "sessionsGrid"].map((n) => [n, new FakeNode("div")]));
const cardOf = (s) => Object.assign(new FakeNode("div"), { sid: String(s.id) });
const SAME_NAMES = ["sharedNames", "sharedNameText", "nameAmong", "botName", "atBot"];
const named = (slug) => ({ slug, name: { nubi: "Nubi", mina: "Mina", "bot-1": "Mina K", "bot-2": "Mina K", "bot-3": "mina" }[slug] });
const buttons = (node) => node.all((n) => n.tag === "button").map((n) => n.getAttribute("data-action").split(":")[0]);

test("the toast after a look for new messages says what really happened, and a sent message needs none", async () => {
  const toasts = [];
  let answer = {};
  const { page, texts } = pageParts([...BASICS, "pollChannelOnce", "warnIfNobodyCalled", "getRoomById", "roomCallExample", ...SAME_NAMES], {
    state: { executor: {}, rooms: [{ id: "r1", members: ["nubi", "mina", "bot-1", "bot-2"] }] }, findBot: named,
    apiFetch: async () => ({ ok: true, status: 202, data: answer }),
    showToast: (text, kind) => toasts.push([text, kind])
  });
  const after = async (report) => {
    answer = { report };
    await page.pollChannelOnce(7);
    return toasts.splice(0)[0];
  };
  // The first poll only marks the position: the 25 old messages get no answer.
  const first = { first_poll: true, messages_seen: 25, messages_processed: 0, messages_skipped: 25, replies_sent: 0 };
  assert.deepEqual(await after(first), [texts.sessionToastFirstPoll, "success"]);
  // One long answer is posted in three pieces and is still one answer.
  const later = { messages_seen: 4, messages_processed: 1, messages_skipped: 3, replies_sent: 3 };
  assert.match((await after(later))[0], /handled: 1, skipped: 3/);
  assert.equal((await after({ ...first, dry_run: true }))[0], texts.channelToastDry);

  page.warnIfNobodyCalled("r1", { called: ["nubi"] });
  assert.deepEqual(toasts, [], "the message stands in the conversation");
  page.warnIfNobodyCalled("r1", { called: [] });
  assert.equal(toasts[0][1], "warn");
  assert.match(toasts.splice(0)[0][0], /nobody answers.*@nubi/);
  // Two members have the name that was written. That is said also when somebody else answers.
  for (const called of [[], ["nubi"]]) {
    page.warnIfNobodyCalled("r1", { called, shared: ["MINA K"] });
    assert.deepEqual(toasts.splice(0), [[texts.sameName.replaceAll("{name}", "Mina K").replace("{bots}", "@bot-1, @bot-2"), "warn"]]);
  }
});

test("bots with the same name are told apart where a group is made and looked at", () => {
  for (const lang of ["en", "ko"]) {
    const dom = { rcMembersNote: new FakeNode("p"), rcMembersChecks: { querySelectorAll: () => chosen.map((value) => ({ value })) } };
    let chosen = [];
    const { page, texts } = pageParts([...CARDS, "renderSameNames", ...SAME_NAMES, "buildFleetRoomCard", "buildMemberChip"], { dom, state: {}, groupWork: () => null, findBot: named }, lang);
    const note = (...slugs) => {
      chosen = slugs;
      page.renderSameNames();
      return [dom.rcMembersNote.hidden, dom.rcMembersNote.textContent];
    };
    const same = texts.sameName.replaceAll("{name}", "Mina K").replace("{bots}", "@bot-1, @bot-2");
    assert.deepEqual(note("nubi", "bot-1"), [true, ""]);
    assert.deepEqual(note("nubi", "bot-1", "bot-2"), [false, same]);
    assert.deepEqual(note("bot-1"), [true, ""]);
    // "mina" is a short name too, and that one is heard.
    assert.deepEqual(note("mina", "bot-3"), [true, ""]);
    assert.deepEqual(["mina", "bot-3", "nubi"].map((slug) => page.nameAmong(slug, ["mina", "bot-3", "nubi"])), ["Mina @mina", "mina @bot-3", "Nubi"]);

    const card = page.buildFleetRoomCard({ id: "r1", members: ["nubi", "bot-1", "bot-2"] });
    assert.ok(card.textContent.includes(same));
    assert.deepEqual(card.all((n) => n.className === "member-chip").map((n) => n.children.at(-1).textContent), ["Nubi", "Mina K @bot-1", "Mina K @bot-2"]);
    assert.ok(!page.buildFleetRoomCard({ id: "r2", members: ["nubi", "bot-1"] }).textContent.includes("@bot-1"));
  }
});

test("a change that the chat shows itself is not said again, a failure is", async () => {
  const toasts = [];
  let answer = { ok: true, status: 200, data: {} };
  const { page, texts } = pageParts([...BASICS, "updateSession"], {
    state: { sessionDrafts: {} }, SESSION_TOASTS: { paused: "aboutPaused" }, getSessionById: () => null, loadOrch: async () => {}, loadArchivedSessions: async () => {},
    apiFetch: async () => answer, extractErrMsg: () => "no", showToast: (text, kind) => toasts.push([text, kind])
  });
  assert.equal(await page.updateSession("s1", { thinking: "low" }, true), true);
  assert.deepEqual(toasts, []);
  await page.updateSession("s1", { title: "Trip" });
  assert.deepEqual(toasts.splice(0), [[texts.sessionToastUpdated, "success"]]);
  answer = { ok: false, status: 409, data: {} };
  assert.equal(await page.updateSession("s1", { thinking: "low" }, true), false);
  assert.deepEqual(toasts, [["no", "error"]]);
});

test("conversations keep their cards and their places while one of them is used", () => {
  const dom = grids();
  const session = (id, title = "") => ({ id, title, kind: "direct", status: "active", updated_at: `2026-01-0${id}` });
  const state = { channels: [], bots: [], rooms: [], sessions: [session(2), session(1)], sessionFilter: "all", archivedSessions: [], dirty: {} };
  let held = "";
  let used = false;
  let built = [];
  const { page } = pageParts([...BASICS, ...IN_PLACE], {
    state, dom, renderedSigs: new WeakMap(), openEarlier: new Set(), captureActionFocus: () => () => {}, isInUse: () => used, isCardHeld: (card) => card.sid === held,
    earlierRow: (s) => ({ name: s.title, faces: [] }), buildEarlierRow: (s) => { built.push(s.id); return cardOf(s); }
  });
  const draw = () => { built = []; page.renderSessionsView(); return dom.sessionsGrid.children.map((c) => c.sid).join(); };
  assert.equal(draw(), "2,1");
  const first = dom.sessionsGrid.children[1];
  state.sessions = [session(2), session(1), session(3)];
  held = "1";
  assert.equal(draw(), "2,1,3", "nothing jumps while the owner writes in a card");
  assert.equal(state.dirty.sessions, true, "it is drawn later");
  held = "";
  used = true;
  assert.equal(draw(), "2,1,3", "nor under the mouse or while the focus is there");
  assert.deepEqual(built, []);
  used = false;
  assert.equal(draw(), "3,2,1", "the newest one first");
  assert.deepEqual(built, [], "a card that says the same is not built again");
  assert.equal(dom.sessionsGrid.children[2], first);
  state.sessions = [session(1, "New name"), session(3)];
  assert.equal(draw(), "3,1");
  assert.deepEqual(built, [1]);
  state.sessions = [];
  assert.equal(draw(), "");
  assert.equal(dom.sessionsGrid.children.length, 1, "one line says that there is none");
});

test("a channel that will not answer says why and leads to the setting", () => {
  const opened = [];
  const state = { channelPollDrafts: {}, executor: {}, lang: "en", isOwner: true, agents: null, apiProviders: [] };
  const { page, texts } = pageParts([...CARDS, "buildChannelCard", "buildChannelProblem", "buildChannelTimes", "buildChannelMore", "channelWord", "isChannelConnected", "channelProblemText", "textWithDot", ...AI_NAMES], {
    state, botName: (slug) => slug, formatTimestamp: (at) => at,
    openBotEditor: (...args) => opened.push(args), openAiSetup: () => opened.push(["ai"])
  });
  const problem = (code, agents = [], ready = [], bot = "jeo") => ({ code, bot, agents, ready });
  const card = (...problems) => page.buildChannelCard({ name: "news", kind: "slack", bot_slug: "jeo", problems, token_env: "NEWS_TOKEN", listener: { last_poll_at: "today" } });
  const fix = (node) => {
    node.action("channel-fix:news").click();
    return opened.splice(0)[0];
  };
  const pinned = card(problem("agent_not_allowed", ["codex"]));
  assert.match(pinned.textContent, /set to Codex/);
  assert.deepEqual(fix(pinned), ["jeo", "mode"]);
  // When it is known that nothing else is connected, the bot has nothing to be set to.
  state.agents = { agents: [{ agent: "codex", display_name: "Codex CLI", logged_in: true }, { agent: "claude", display_name: "Claude", logged_in: false }] };
  const only = card(problem("agent_not_allowed", ["codex"]));
  assert.match(only.textContent, /set to Codex\./);
  assert.deepEqual(fix(only), ["ai"]);
  state.agents.agents[1].logged_in = true;
  assert.deepEqual(fix(card(problem("agent_not_allowed", ["codex"]))), ["jeo", "mode"]);
  const none = card(problem("no_provider"));
  assert.equal(none.action("channel-fix:news").textContent, texts.channelFixAi);
  assert.deepEqual(fix(none), ["ai"]);
  // With an AI that may answer already connected, connecting one is a dead end.
  const refused = card(problem("routes_not_allowed", ["codex"]));
  assert.ok(refused.textContent.startsWith(`To answer here, jeo needs another AI than Codex: ${texts.channelAllowedAis}.`), "one sentence, and the button");
  assert.deepEqual(fix(refused), ["ai"]);
  const chosen = card(problem("routes_not_allowed", ["codex"], ["claude"]));
  assert.match(chosen.textContent, /than Codex: Claude\./);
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
  // What the server refuses there is not drawn. How the channel is stays.
  assert.deepEqual(buttons(card()), []);
  assert.equal(card().all((n) => n.tag === "input").length, 0);
  assert.ok(card().textContent.includes("NEWS_TOKEN") && card().textContent.includes("today"));
  state.isOwner = true;
  for (const action of ["channel-poll", "channel-edit", "channel-test", "channel-cursor", "channel-remove", "about-thread"]) assert.ok(buttons(card()).includes(action), action);
});

test("what is chosen for a channel runs one after the other, and a double tap counts once", async () => {
  const running = { interval_secs: 15, dry_run: false, running: true };
  const ch = { name: "news", kind: "slack", bot_slug: "jeo", problems: [], token_env: "NEWS_TOKEN", channel_id: "C0123456789", env_status: { token_env_set: true }, listener: running };
  const state = { channelPollDrafts: {}, executor: {}, isOwner: true, channels: [ch] };
  const calls = [];
  let open = 0;
  const { page, texts } = pageParts([...CARDS, "buildChannelCard", "buildListening", "buildChannelMore", "channelPoll", "listenToChannel", "isChannelConnected", "findChannel", "whyNotRead", "whyNotPost"], {
    state, renderedSigs: new WeakMap(), buildChannelProblem: () => new FakeNode("div"),
    document: { createElement: (tag) => Object.assign(new FakeNode(tag), { closest: () => null }) },
    makeField: (_label, control) => { const field = new FakeNode("div"); field.appendChild(control); return field; },
    makeSwitch: (action, _label, _tip, checked, onChange) => page.makeButton(action, "", "", () => onChange(!checked)),
    makeNumber: (action, value) => Object.assign(page.makeButton(action, "", "", () => {}), { value }),
    channelAction: async (_name, path, body) => {
      open += 1;
      assert.equal(open, 1, "never two at the same time");
      calls.push(path + (body.interval_secs ? ` ${body.interval_secs} ${body.dry_run}` : ""));
      await new Promise((done) => setTimeout(done, 2));
      open -= 1;
      ch.listener = { ...running, ...body, running: path === "/listen/start" };
      return true;
    },
    ensureChannelSession: async () => "s1", pollChannelOnce: async () => { calls.push("look"); await new Promise((done) => setTimeout(done, 2)); return true; }, showToast: (text) => calls.push(text)
  });
  const draw = () => { const box = new FakeNode("div"); box.appendChild(page.buildChannelCard(ch)); return box; };
  const settle = async () => { for (let i = 0; i < 12; i += 1) await new Promise((done) => setTimeout(done, 2)); return calls.splice(0); };
  let card = draw();
  assert.equal(card.action("channel-poll:news"), undefined, "while it listens the server refuses another look");
  // The number is left with a click on the switch below it.
  const secs = card.action("channel-secs:news");
  secs.value = "7";
  secs.listeners.change();
  card.action("channel-dry:news").click();
  assert.deepEqual(await settle(), ["/listen/stop", "/listen/start 7 true"], "one start has both");
  assert.deepEqual({ ...state.channelPollDrafts }, {});
  card = draw();
  card.action("channel-listen:news").click();
  assert.deepEqual(await settle(), ["/listen/stop"]);
  card = draw();
  card.action("channel-poll:news").click();
  card.action("channel-poll:news").click();
  assert.deepEqual(await settle(), ["look"]);
  // Without a token nothing is asked of the server, and the reason stands there.
  ch.env_status = {};
  card = draw();
  card.action("channel-poll:news").click();
  card.action("channel-listen:news").click();
  assert.deepEqual(await settle(), [1, 2].map(() => texts.channelMissing.replace("{names}", "NEWS_TOKEN")));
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
  const { page } = pageParts([...BASICS, "checkChannelsOf", "getRoomById", "warnAboutChannel", "channelProblemText", ...AI_NAMES], {
    state: Object.assign(state, { agents: null, apiProviders: [] }), botName: (slug) => slug, loadOrch: async () => {}, showToast: (text) => toasts.push(text)
  });
  await page.checkChannelsOf("helper");
  assert.equal(toasts.length, 1);
  assert.match(toasts[0], /^news: helper is set to Codex\..*Also not ready here: ops/);
  // Now ops is repaired, but helper still cannot answer.
  toasts.length = 0;
  state.channels[0].problems.shift();
  await page.checkChannelsOf("ops");
  assert.match(toasts[0], /^news: helper is set to Codex/);
  toasts.length = 0;
  await page.checkChannelsOf("nubi");
  assert.deepEqual(toasts, []);
});

/* Page "newbot" with two starter bots that the team does not have yet. */
function starterPage(more = {}) {
  const dom = { starterBots: new FakeNode("div"), botCreateForm: new FakeNode("form"), popupTitle: new FakeNode("h2") };
  const templates = ["nubi", "tok"].map((id) => ({ id, name_en: id, name_ko: id, title_en: "", title_ko: "", description: "", avatar: "" }));
  const team = { enabled: false, host_slug: "", workers: [] };
  const teamUi = { page: null, loadError: "", base: team, draft: null, starters: null, busy: new Set(), live: null };
  const steps = [];
  const popup = { layers: [{ name: "newbot" }] };
  const top = () => popup.layers.at(-1)?.name;
  const { page, texts } = pageParts([
    ...BASICS, "renderNewBot", "makeWaitLine", "teamConfig", "openStarters", "chosenStarters", "buildStarter", "buildStarterPart", "renderStarterBots",
    "nameControl", "reconcileChildren", "addStarters", "openStarterBots"
  ], {
    dom, teamUi, popup, state: { lang: "en" }, renderedSigs: new WeakMap(), captureActionFocus: () => () => {}, isPage: (name) => top() === name,
    cardHead: (title) => Object.assign(new FakeNode("div"), { text: title }), localHalf: (text) => text, isTeamDirty: () => false,
    takeTeamConfig: (config) => { teamUi.base = config; }, loadTeam: async () => { teamUi.page ??= { templates }; }, showToast() {}, renderTeamView() {}, flushRender() {},
    apiFetch: async (path, { body }) => { steps.push(["add", ...body.ids]); return { ok: true, status: 200, data: { config: { ...team, host_slug: "nubi", workers: [{ slug: "tok" }] }, workers: [] } }; },
    openPopup: (name, _arg, opts) => { steps.push([opts?.swap ? "swap" : "open", name]); if (opts?.swap) popup.layers.pop(); popup.layers.push({ name }); },
    backPopup: () => { steps.push(["back"]); popup.layers.pop(); }, focusAction: (action) => { steps.push(["focus", action]); }, ...more
  });
  return { page, texts, dom, teamUi, templates, popup, steps, team, ticks: () => dom.starterBots.all((n) => n.type === "checkbox"), add: () => dom.starterBots.action("starters-add") };
}

test("the form for an own bot waits for the starter bots above it", () => {
  const { page, texts, dom, teamUi } = starterPage();
  const draw = () => { page.renderNewBot(); return [dom.starterBots.textContent, dom.botCreateForm.hidden]; };
  assert.deepEqual([draw(), draw()], [[texts.teamLoading, true], [texts.teamLoading, true]]);
  teamUi.loadError = "no answer";
  assert.deepEqual(draw(), ["", false], "without the starter bots it can be used all the same");
  Object.assign(teamUi, { page: { templates: [] }, loadError: "" });
  assert.deepEqual(draw(), ["", false]);
});

test("a starter bot keeps its row while others are ticked or something comes in live", () => {
  const { page, texts, teamUi, templates, team, ticks, add } = starterPage();
  teamUi.page = { templates };
  page.renderNewBot();
  const [nubi, tok, button] = [...ticks(), add()];
  const now = () => [...ticks().map((n) => n.checked), add().textContent, add().disabled];
  const word = (n) => texts.teamStarterAdd.replace("{n}", n);
  assert.deepEqual(now(), [true, true, word(2), false], "a new team gets all of them");
  for (const tick of [nubi, tok]) { tick.checked = false; tick.listeners.change(); }
  assert.deepEqual(now(), [false, false, word(0), true]);
  tok.checked = true;
  tok.listeners.change();
  assert.deepEqual(now(), [false, true, word(1), false]);
  // Somebody else brought the first one into the team.
  teamUi.base = { ...team, workers: [{ slug: "nubi" }] };
  page.renderNewBot();
  assert.deepEqual([ticks(), add()], [[tok], button], "the same elements, so a press and the focus stay");
  assert.deepEqual(now(), [true, word(1), false]);
});

test("after the starter bots the page leads on to the team and its switch", async () => {
  const first = starterPage();
  first.teamUi.page = { templates: first.templates };
  await first.page.addStarters(["nubi", "tok"]);
  assert.deepEqual(first.steps, [["add", "nubi", "tok"], ["swap", "team"], ["focus", "team-enabled"]]);
  const fromTeam = starterPage();
  fromTeam.teamUi.page = { templates: fromTeam.templates };
  fromTeam.popup.layers.unshift({ name: "team" });
  await fromTeam.page.addStarters(["tok"]);
  assert.deepEqual(fromTeam.steps, [["add", "tok"], ["back"]], "whoever came from the team goes back there");
});

test("the first steps open their page at once, before the team is loaded", async () => {
  const start = async (live, base, more) => {
    const field = starterPage(more);
    field.popup.layers.length = 0;
    Object.assign(field.teamUi, { live, base: { ...field.team, ...base } });
    const done = field.page.openStarterBots();
    const atOnce = field.steps.splice(0);
    await done;
    return [atOnce, field.steps];
  };
  const members = { host_slug: "jeo", workers: [{ slug: "tok" }] };
  assert.deepEqual(await start(null, {}), [[["open", "newbot"]], []]);
  assert.deepEqual(await start({ host_slug: "jeo" }, members), [[["open", "team"]], [["focus", "team-enabled"]]]);
  assert.deepEqual(await start({ host_slug: "jeo" }, { host_slug: "jeo" }), [[["open", "team"]], [["swap", "newbot"]]], "a host without members");
  assert.deepEqual(await start(null, members), [[["open", "newbot"]], [["swap", "team"], ["focus", "team-enabled"]]]);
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
  const sent = [];
  const toasts = [];
  dom.botCreateForm.elements = [dom.botCreateSlug];
  const { page, texts } = pageParts([...BASICS, "createBot", "markField", "clearMark", "clearMarks", "refuseField"], {
    dom, state: { lang: "ko" }, showFormField: (field) => field.focus(), Event: class { constructor(type) { this.type = type; } },
    apiFetch: async (_path, opts) => { sent.push(opts.body); return answer; }, extractErrMsg: (data) => data.error, showToast: (text) => toasts.push(text)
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
  assert.equal(sent[0].lang, "ko", "the first character text is in the language of the page");

  answer = { ok: false, status: 400, data: { error: "no such agent" } };
  await submit();
  assert.deepEqual(toasts.splice(0), ["no such agent"], "any other error is told as before");

  answer = { ok: true, status: 200, data: { bots: [], bot: null } };
  await submit();
  assert.deepEqual(notes(), []);
  assert.equal(dom.botCreateSlug.getAttribute("aria-invalid"), null);
});

test("each bot, group and channel has its row, and the row leads to it", () => {
  const calls = [];
  const task = (id, at, more) => ({ id, bot_slug: "jeo", state: "done", prompt: "Hello", updated_at: at, ...more });
  const state = {
    bots: [{ slug: "jeo" }, { slug: "nubi", paused: true }], selectedSessionId: null, newChat: null,
    rooms: [{ id: "r1", name: "Trip", members: ["jeo", "nubi"], active_handoff_count: 0, last_message: { sender: "human", text: "@jeo hi", created_at: "2026-01-05" } }],
    channels: [{ name: "ops", kind: "slack", bot_slug: "jeo", problems: [], recent_events: [] }],
    sessions: [{ id: "s1", kind: "direct", status: "active", bot_slug: "jeo", title: "Release" }, { id: "s9", kind: "direct", status: "archived", bot_slug: "jeo" }],
    tasksById: new Map([task(1, "2026-01-01", { result_text: "**First** answer" }), task(2, "2026-01-03", { session_id: "s1", result_text: "# Newest\nanswer" }), task(3, "2026-01-09", { session_id: "s9" })].map((t) => [t.id, t]))
  };
  let waits = [];
  let open = null;
  const { page, texts } = pageParts([
    "safeStr", "chatKey", "chatRows", "loadedMessages", "newestFirst", "plainLine", "firstLine", "isTestLine", "chatOf", "chatInfo", "channelTitle", "kindLabel", "channelWord", "isChannelConnected", "sessionOfRoom", "rowOfSession",
    "getRoomById", "findChannel", "getSessionById", "openChat", "openRow", "currentChatKey"
  ], {
    state, waitingItems: () => waits, teamHostSlug: () => "jeo", teamRunList: () => [], sessionsOfBot: () => [], botDescription: (bot) => `about ${bot.slug}`,
    botName: (slug) => slug, findBot: (slug) => state.bots.find((b) => b.slug === slug), isTeamTask: () => false, getActiveSession: () => state.sessions.find((s) => s.id === open) ?? null,
    openSessionInChat: (id) => calls.push(`session ${id}`), openRoomInChat: (id) => calls.push(`room ${id}`), startChannelChat: (name) => calls.push(`channel ${name}`),
    switchBot: (slug) => calls.push(`bot ${slug}`), channelSession: () => null, isTeamQuestion: () => false, isRunOpen: () => false
  });
  const rows = (isSeen = () => true) => page.chatRows(page.loadedMessages(), isSeen);
  const line = (row) => [row.key, row.name, row.text, row.tag, row.isNew, row.waits].join("|");
  assert.deepEqual(rows().map(line), [
    "room:r1|Trip|@jeo hi||false|0",
    `bot:jeo|jeo|Newest answer|${texts.rowLeads}|false|0`,
    "bot:nubi|nubi|about nubi||false|0",
    `channel:ops|Slack #ops|${texts.rowOff}||false|0`
  ], "an archived conversation is not in it, and your own words stand without a name");
  const tap = (row) => { calls.length = 0; page.openRow(row); return calls.join(); };
  assert.deepEqual(rows().map(tap), ["room r1", "session s1", "bot nubi", "channel ops"], "the newest conversation of a bot");
  state.rooms[0].last_message = { sender: "nubi", text: "Hi", created_at: "2026-01-05" };
  assert.equal(line(rows(() => false)[0]), "room:r1|Trip|nubi: Hi||true|0");
  waits = [{ key: "bot:jeo", title: "May I?" }];
  assert.equal(line(rows()[0]), `bot:jeo|jeo|May I?|${texts.rowLeads}|false|1`, "a question comes first");
  assert.equal(tap(rows()[0]), "bot jeo", "and the row leads to it");
  const news = rows((key) => key !== "bot:jeo").find((row) => row.key === "bot:jeo");
  assert.deepEqual([news.isNew, news.waits], [true, 1]);
  // What is archived is not in the list, and neither is its question. Its bot shows the newest one that is.
  waits = [{ key: "s9", title: "Old question" }];
  state.sessions[1].title = "Archived";
  assert.equal(line(rows().find((row) => row.key === "bot:jeo")), `bot:jeo|jeo|Newest answer|${texts.rowLeads}|false|0`);
  open = "s9";
  assert.equal(tap(rows().find((row) => row.key === "bot:jeo")), "session s1", "an archived conversation is left with a tap on its bot");
  // The channel of a conversation was removed. Its question stands at the bot, where the conversation is now.
  state.sessions.push({ id: "s4", kind: "slack", status: "active", bot_slug: "nubi", channel_name: "gone", title: "gone" });
  waits = [{ key: "s4", title: "In the channel" }];
  assert.equal(line(rows()[0]), "bot:nubi|nubi|In the channel||false|1");
  assert.equal(tap(rows()[0]), "session s4");
  // A test run has no answer, only a line of the program. That one is not for the list.
  waits = [];
  state.tasksById.set(2, task(2, "2026-01-03", { session_id: "s1", result_text: "[dry-run:jeo] would run" }));
  state.rooms[0].last_message.text = "[dry-run:nubi] would run";
  const textOf = (key) => rows().find((row) => row.key === key).text;
  assert.deepEqual([textOf("bot:jeo"), textOf("room:r1")], [texts.testDone, `nubi: ${texts.testDone}`]);
  state.tasksById.set(2, task(2, "2026-01-03", { session_id: "s1", result_text: "[dry-run] Planned coding run: codex exec" }));
  assert.deepEqual([textOf("bot:jeo"), page.loadedMessages().find((item) => item.id === "turn:2").said], [texts.testDone, texts.testDone], "the search does not find the line of the program either");
  // Before any message the bot that leads the team stands first, and not where its name puts it.
  state.tasksById.clear();
  state.rooms.length = 0;
  state.bots.unshift({ slug: "ada" });
  assert.deepEqual(rows().map((row) => row.key), ["bot:jeo", "bot:ada", "bot:nubi", "channel:ops"]);
});

test("a chosen answer stays with its conversation, also when the next one is with the same bot", () => {
  const state = { bots: [{ slug: "jeo" }] };
  let key = "s1";
  const { page } = pageParts(["safeStr", "openChat"], { state, currentChatKey: () => key, isNarrow: () => true });
  const reply = () => { page.openChat("bot:jeo"); return state.replyParentId; };
  state.replyParentId = 14;
  assert.equal(reply(), null);
  key = "bot:jeo";
  state.replyParentId = 15;
  assert.equal(reply(), 15, "the open conversation is opened again");
});

test("what page about was about is gone: the page is left, once, and shows no other chat", () => {
  const state = { dirty: {}, page: "about" };
  const done = [];
  let chat = { row: "bot:mina" };
  const { page, texts } = pageParts(["leaveAbout", "renderAbout"], {
    state, aboutRow: "bot:mina", dom: {}, aboutKey: () => "", chatInfo: (key) => (key === "bot:mina" ? null : (key === "bot:tok" ? {} : chat)), goingRow: "", isAboutInUse: () => false, isPage: (name) => name === state.page, topLayer: () => ({}),
    reconcileChildren: () => done.push("drawn"), closePopup: () => done.push("left"), showToast: (text) => done.push(text), aboutParts: () => []
  });
  page.renderAbout();
  chat = { row: "bot:mina", key: "sess-2" };
  page.renderAbout();
  assert.deepEqual(done.splice(0), ["drawn", "drawn"]);
  chat = { row: "bot:jeo" };
  page.renderAbout();
  page.renderAbout();
  assert.deepEqual(done.splice(0), [texts.aboutGone, "left"]);
  // The live connection may tell it before the answer to this device is here.
  Object.assign(page, { aboutRow: "bot:mina", goingRow: "bot:mina" });
  page.renderAbout();
  assert.deepEqual(done.splice(0), ["left"]);
  // It is still there, and only another chat is opening.
  Object.assign(page, { aboutRow: "bot:tok", goingRow: "" });
  page.renderAbout();
  assert.deepEqual(done, ["left"]);
});

test("what the server would refuse is said at its field, and a token is not sent", async () => {
  const names = ["ccName", "ccBot", "ccRoom", "ccChannelId", "ccWebhookEnv", "ccTokenEnv", "ccSigningEnv", "ccPubkeyEnv", "ccAllowedChannels", "ccAllowedUsers", "ccRequireMention"];
  const dom = Object.fromEntries(names.map((id) => [id, Object.assign(new FakeNode("input"), { id })]));
  dom.channelCreateForm = Object.assign(new FakeNode("form"), { elements: names.map((id) => dom[id]), reset() {} });
  names.forEach((id) => dom.channelCreateForm.appendChild(dom[id]));
  dom.channelCreateSubmit = new FakeNode("button");
  dom.ccTokenEnv.placeholder = "SLACK_BOT_TOKEN";
  const state = { channelCreateKind: "slack", editingChannelName: null, bots: [] };
  const sent = [];
  const { page, texts } = pageParts([...BASICS, "saveChannel", "wrongChannelField", "noBotText", "clearMarks", "clearMark", "markField", "refuseField", "chatKey"], {
    state, dom, findChannel: (name) => (name === "news" ? {} : null), showFormField: (field) => field.focus(), Event: class { constructor(type) { this.type = type; } }, parseCsv: () => [],
    apiFetch: async (path, options) => { sent.push([path, options.body]); return { ok: true, status: 201, data: {} }; }
  });
  dom.ccBot.value = "jeo";
  const says = async (values) => {
    for (const [id, value] of Object.entries(values)) dom[id].value = value;
    sent.length = 0;
    await page.saveChannel({ preventDefault() {} });
    const notes = dom.channelCreateForm.all((n) => n.className === "msg-error");
    assert.ok(notes.length <= 1, "one message at a time");
    if (notes.length > 0) assert.equal(sent.length, 0);
    return notes.length > 0 ? [FakeNode.focused.id, notes[0].textContent] : sent[0];
  };
  for (const name of ["Team News", "뉴스", "news-", "a--b"]) assert.deepEqual(await says({ ccName: name }), ["ccName", texts.ccNameErr]);
  assert.deepEqual(await says({ ccName: "news" }), ["ccName", texts.ccNameTakenErr]);
  assert.deepEqual(await says({ ccName: "ops", ccChannelId: "#general" }), ["ccChannelId", texts.ccIdErr_slack]);
  for (const secret of ["xoxb-1234-abcd", "https://hooks.slack.com/x", "slack_token", "ABCDEF0123456789ABCDEF0123456789"]) {
    assert.deepEqual(await says({ ccChannelId: "C0123456789", ccTokenEnv: secret }), ["ccTokenEnv", texts.ccEnvErr.replace("{name}", "SLACK_BOT_TOKEN")]);
  }
  // The field of the other platform is not in sight, and does not count.
  const [path, body] = await says({ ccTokenEnv: "SLACK_BOT_TOKEN", ccPubkeyEnv: "typed for Discord" });
  assert.deepEqual([path, body.name, body.token_env, body.public_key_env], ["/api/ui/channels", "ops", "SLACK_BOT_TOKEN", undefined]);
  state.channelCreateKind = "discord";
  assert.deepEqual(await says({ ccName: "ops", ccPubkeyEnv: "" }), ["ccChannelId", texts.ccIdErr_discord]);
  // The name of a connection that is there cannot be changed.
  state.editingChannelName = "news";
  assert.equal((await says({ ccName: "news", ccChannelId: "123456789012345678" }))[0], "/api/ui/channels/news/update");
  state.editingChannelName = null;
  assert.deepEqual(await says({ ccName: "ops", ccBot: "" }), ["ccBot", texts.noBotErr]);
});

test("after a connection is saved there is one message: that it works, or what is missing", async () => {
  const names = ["ccName", "ccBot", "ccRoom", "ccChannelId", "ccWebhookEnv", "ccTokenEnv", "ccSigningEnv", "ccPubkeyEnv", "ccAllowedChannels", "ccAllowedUsers", "ccRequireMention"];
  const dom = Object.fromEntries(names.map((id) => [id, Object.assign(new FakeNode("input"), { id, value: "" })]));
  Object.assign(dom, { channelCreateForm: Object.assign(new FakeNode("form"), { elements: [], reset() {} }), channelCreateSubmit: new FakeNode("button") });
  const state = { channelCreateKind: "slack", editingChannelName: null };
  const done = [];
  let page_ = "newchannel";
  let env = {};
  const { page, texts } = pageParts([...BASICS, "saveChannel", "isChannelConnected", "whyNotRead", "chatKey"], {
    state, dom, wrongChannelField: () => null, parseCsv: () => [], apiFetch: async () => ({ ok: true, status: 201, data: {} }), isPage: (name) => name === page_, backPopup: () => { page_ = "about"; },
    loadOrch: async () => {}, findChannel: () => ({ name: "ops", channel_id: "C1", token_env: "SLACK_BOT_TOKEN", env_status: env, problems: [] }),
    showToast: (text) => done.push(text), openChat: (key) => { page_ = ""; done.push(`chat ${key}`); }, openPopup: (name, arg) => done.push(`page ${name} ${arg ?? ""}`)
  });
  const save = async (editing, value) => {
    Object.assign(state, { editingChannelName: editing });
    page_ = "newchannel";
    dom.ccName.value = "ops";
    env = value;
    await page.saveChannel({ preventDefault() {} });
    return done.splice(0);
  };
  const next = texts.channelToastNext.replace("{name}", "ops");
  assert.ok(next.includes(texts.aboutListen), "the switch by its name");
  assert.deepEqual(await save(null, { token_env_set: true }), [next, "chat channel:ops", "page about "], "the switch that lets the bot answer is still off");
  assert.deepEqual(await save(null, {}), ["chat channel:ops", "page about "], "its page says what is missing");
  assert.deepEqual(await save("ops", { token_env_set: true }), [`${texts.channelToastSaved}ops`]);
  assert.deepEqual(await save("ops", {}), [], "the page below says it already");
});

test("a bot that a channel still needs stays, and which channel it is stands there", async () => {
  const toasts = [];
  const state = { bots: [{ slug: "bot" }], channels: [{ name: "news", kind: "slack", bot_slug: "bot" }, { name: "ops", kind: "discord", bot_slug: "jeo" }], pendingConfirmKey: "del_bot:bot" };
  const { page, texts } = pageParts([...BASICS, "removeBot", "toastStillUsed", "channelTitle", "kindLabel", "chatKey"], {
    state, botName: () => "미나", extractErrMsg: (data) => data.error, showToast: (text) => toasts.push(text), apiFetch: async () => ({ ok: false, status: 409, data: { error: "still referenced" } })
  }, "ko");
  await page.removeBot("bot");
  assert.deepEqual(toasts.splice(0), [texts.botUsedErr.replace("{bot}", "미나").replace("{channels}", "Slack #news")]);
  assert.equal(state.pendingConfirmKey, null);
  // Nobody here knows of a channel: then the words of the server.
  state.channels = [];
  await page.removeBot("bot");
  assert.deepEqual(toasts, ["still referenced"]);
});

test("the rows keep their places while they are used, and nothing is replaced under a finger", () => {
  const dom = { chatRows: new FakeNode("ul"), listNote: new FakeNode("p"), listSearch: Object.assign(new FakeNode("input"), { value: "" }) };
  const state = { lang: "en", rooms: [], bots: [{}], dirty: {} };
  let shown = [];
  let names = ["a", "b"];
  let used = false;
  let held = false;
  const { page } = pageParts(["renderChatRows"], {
    state, dom, rowOrder: [], listFilter: "all", isCardHeld: () => held, isInUse: () => used, chatInfo: () => null, loadedMessages: () => [], chatRows: () => [],
    rowsToShow: () => names.map((key) => ({ key, faces: [] })), reconcileChildren: (_box, rows) => { shown = rows.map((row) => row.key); }
  });
  const draw = () => { page.renderChatRows(); return shown.join(); };
  assert.equal(draw(), "a,b");
  names = ["b", "c", "a"];
  used = true;
  assert.equal(draw(), "a,b,c", "a new row comes last");
  used = false;
  assert.equal(draw(), "b,c,a");
  held = true;
  names = ["a"];
  assert.equal(draw(), "b,c,a");
  assert.equal(state.dirty.sidebar, true, "it is drawn later");
});

test("an answer that was not seen gets a dot, and only once it was in sight it goes", () => {
  let store = null;
  const state = { hasTasksSnapshot: false };
  let open = "bot:jeo";
  const { page } = pageParts(["safeStr", "readSeen", "writeSeen", "trackSeen"], {
    state, teamUi: { live: {} }, STORAGE_SEEN_KEY: "seen", SEEN_MAX: 3, currentChatKey: () => open,
    safeStorageGet: () => store, safeStorageSet: (_key, value) => { store = value; }
  });
  const isNew = (news, isShown = true) => {
    const isSeen = page.trackSeen(news.map(([key, at]) => ({ key, at })), isShown);
    return news.filter(([key, at]) => !isSeen(key, at)).map(([key]) => key).join();
  };
  assert.equal(isNew([["bot:tok", "1"]]), "", "before the messages are loaded nothing is known");
  assert.equal(store, null);
  state.hasTasksSnapshot = true;
  assert.equal(isNew([["bot:tok", "1"], ["bot:jeo", "2"]]), "", "the first time everything counts as seen");
  assert.equal(isNew([["bot:tok", "3"], ["bot:jeo", "3"]], false), "bot:tok,bot:jeo", "the list covers the open one");
  assert.equal(isNew([["bot:tok", "3"], ["bot:jeo", "3"]]), "bot:tok");
  assert.equal(isNew([["bot:tok", "3"], ["bot:jeo", "3"]], false), "bot:tok", "it stays seen");
  open = "bot:tok";
  assert.equal(isNew([["bot:tok", "3"]]), "");
  for (const at of ["4", "5", "6"]) { open = `s${at}`; isNew([[open, at]]); }
  assert.ok(Object.keys(JSON.parse(store)).length <= 3, "the oldest ones make room");
  assert.equal(isNew([["bot:jeo", "3"], ["bot:tok", "3"]], false), "", "and stay seen");
  store = "broken";
  assert.equal(isNew([["bot:jeo", "9"]], false), "", "a broken note is like none");
});

test("the search finds names, titles and messages, and the kinds choose among them", () => {
  const session = (id, title, more) => ({ id, title, kind: "direct", status: "active", bot_slug: "jeo", updated_at: "1", ...more });
  const state = {
    bots: [{ slug: "jeo" }], rooms: [{ id: "r1", name: "Trip", members: ["jeo"] }], activeRoomDetail: null,
    sessions: [session("s1", "Release questions"), session("s2", "Other"), session("s3", "Trip", { kind: "room", room_id: "r1" })],
    archivedSessions: [session("s8", "Old release")]
  };
  const world = { state, ...HANGUL_PARTS, listFilter: "all", botName: (slug) => slug, getSessionById: () => null, getActiveSession: () => null };
  const names = ["safeStr", "chatKey", "rowsToShow", "foundRows", "foundInGroup", "foundPiece", "searchRule", "openEnd", "storedArchive", "newestFirst", "kindOfRow", "sessionRow", "plainLine", "getRoomById", "channelTitle", "kindLabel", "sessionOfRoom"];
  const { page } = pageParts(names, world);
  const all = [
    { key: "bot:jeo", kind: "bot", name: "Jeo", more: "jeo", text: "", open: "bot:jeo" }, { key: "room:r1", kind: "room", name: "Trip", more: "jeo", text: "Nubi: pack the tent", open: "room:r1" },
    { key: "channel:ops", kind: "slack", name: "Slack #ops", more: "jeo", text: "", open: "channel:ops" }
  ];
  const messages = [
    { at: "9", key: "s2", row: "bot:jeo", id: "turn:2", said: "The **release** is on Friday, right after lunch", asked: "" },
    { at: "8", key: "bot:jeo", row: "bot:jeo", id: "turn:1", said: "", asked: "Is the tent dry?" }, { at: "7", key: "s7", row: "", id: "turn:7", said: "release", asked: "" }
  ];
  const find = (query, filter = "all") => {
    page.listFilter = filter;
    return page.rowsToShow(all, messages, query).map((row) => [row.open, row.name, row.text, row.message ?? ""].join("|"));
  };
  assert.equal(find("").length, 3);
  assert.deepEqual(find("release"), ["s2|jeo|The release is on Friday, right after lunch|turn:2", "s1|jeo|Release questions|"]);
  assert.deepEqual(find("tent"), ["room:r1|Trip|Nubi: pack the tent|", "bot:jeo|jeo|Is the tent dry?|turn:1"], "whose conversation it is stands first");
  assert.deepEqual(find("zebra"), []);
  assert.deepEqual([find("", "bots").length, find("", "groups").length, find("", "channels").length], [1, 1, 1]);
  assert.deepEqual(find("release", "groups"), []);
  assert.deepEqual([find("", "archived").length, find("old", "archived").length, find("new", "archived").length], [1, 1, 0]);
});

test("a Korean word is found while it is being typed", () => {
  const { page } = pageParts(["searchRule", "openEnd"], HANGUL_PARTS);
  const finds = (query, name) => page.searchRule(query).test(name);
  // All that stands in the field on the way to each of them.
  const steps = {
    미나: ["ㅁ", "미", "민", "미나"], 민지: ["ㅁ", "미", "민", "민ㅈ", "민지"], 과제: ["ㄱ", "고", "과", "괒", "과제"], 닭집: ["ㄷ", "다", "달", "닭", "닭ㅈ", "닭지", "닭집"],
    달기: ["달", "닭", "달기"], 의사: ["ㅇ", "으", "의", "읫", "의사"], "회의 요약": ["호", "회", "횡", "회으", "회의", "회의 ", "회의 ㅇ", "회의 요", "회의 용", "회의 요야", "회의 요약"], 까치: ["ㄲ", "까", "깣", "까치"], 없음: ["어", "업", "없", "없으", "없음"]
  };
  for (const [name, typed] of Object.entries(steps)) for (const query of typed) assert.ok(finds(query, `새 ${name}`), `${query} finds ${name}`);
  for (const [query, name] of [["미나", "민지"], ["민", "미지"], ["닭", "달비"], ["ㄴ", "가"], ["고", "가"], ["회", "호"]]) assert.ok(!finds(query, name), `${query} does not find ${name}`);
  // Everything else is found as it is written, in small or capital letters, and no sign means anything.
  assert.ok(finds("JEO", "Jeo") && finds("a.b (c", "x A.B (C)") && finds("c++", "C++") && finds("🌸", "봇 🌸") && finds("\\", "a\\b"));
  assert.ok(!finds("a.b", "axb") && !finds(".", "abc"));
});

test("a channel gets one conversation, however often it is asked for", async () => {
  const state = { sessions: [], archivedSessions: [], selectedBot: "jeo" };
  const posts = [];
  let isDown = false;
  const { page } = pageParts(["safeStr", "ensureChannelSession", "makeChannelSession", "channelSession", "keepNewSession", "getSessionById"], {
    state, channelSessionsAsked: new Map(), findChannel: (name) => (name === "ops" ? { name, kind: "slack", bot_slug: "tok" } : null),
    apiFetch: async (_path, options) => { posts.push(options.body); return { ok: true, status: 201, data: { session: { id: "s1", kind: "slack", channel_name: "ops" } } }; },
    loadOrch: async () => { if (!isDown) state.sessions = [{ id: "s1", kind: "slack", channel_name: "ops" }]; }
  });
  // The first message, "Post" and "Look for new messages now" at the same time.
  assert.deepEqual(await Promise.all([1, 2, 3].map(() => page.ensureChannelSession("ops"))), ["s1", "s1", "s1"]);
  assert.equal(await page.ensureChannelSession("ops"), "s1");
  assert.deepEqual(posts.map((body) => ({ ...body })), [{ title: "ops", kind: "slack", channel_name: "ops", bot_slug: "tok" }]);
  assert.equal(await page.ensureChannelSession("gone"), null);
  // The conversation of one thread is not the one of the channel.
  state.sessions = [{ id: "s7", kind: "slack", channel_name: "ops", external_thread_id: "1.2" }];
  assert.equal(page.channelSession("ops"), null);
  // The new list does not come. The first message goes to the new conversation all the same, and so does the next one.
  isDown = true;
  posts.length = 0;
  assert.deepEqual([await page.ensureChannelSession("ops"), await page.ensureChannelSession("ops"), posts.length], ["s1", "s1", 1]);
});

test("the last place opens again, else the bot that leads the team", async () => {
  let stored = "";
  let known = [];
  const opened = [];
  const state = { authenticated: true, bots: [{ slug: "tok" }], page: "" };
  let key = "";
  let host = "";
  let isDown = false;
  const { page } = pageParts(["safeStr", "chatKey", "openLastPlace"], {
    state, STORAGE_PLACE_KEY: "place", safeStorageGet: () => stored, currentChatKey: () => key, teamHostSlug: () => host,
    chatInfo: (name) => known.includes(name), isPlaceKnown: false, listFilter: "archived", loadOrch: async () => { known = ["room:r1", "bot:jeo", "bot:tok"]; host = "jeo"; if (isDown) throw new Error("no answer"); },
    openChat: (name) => opened.push(name)
  });
  const comeBack = async (place) => { known = ["bot:jeo", "bot:tok"]; host = ""; stored = place; await page.openLastPlace(); return opened.splice(0).join(); };
  assert.equal(await comeBack('{"key":"room:r1"}'), "room:r1", "a group is only known after the lists are loaded");
  assert.equal(await comeBack('{"key":"bot:tok"}'), "bot:tok");
  assert.equal(await comeBack('{"key":"sess-gone"}'), "bot:jeo");
  assert.equal(await comeBack("broken"), "bot:jeo");
  isDown = true;
  assert.equal(await comeBack("{}"), "bot:jeo", "also when the lists cannot be loaded");
  const slow = comeBack("");
  key = "bot:tok";
  assert.equal(await slow, "", "not when the owner opened something meanwhile");
});

test("removing a bot says what the team loses with it", () => {
  const box = new FakeNode("div");
  const state = { isOwner: true, bots: [{ slug: "jeo" }, { slug: "nubi", access_mode: "worktree-write", execution_mode: "router:coding", effective_thinking: "high" }], pendingConfirmKey: "", dirty: {} };
  const teamUi = { live: null };
  const told = [];
  state.channels = [];
  const { page, texts } = pageParts([...CARDS, "buildFleetBotCard", "teamLossText", "isInTeam", "botAiName", "modeName", "isAutoMode", "thinkingWord"], {
    state, teamUi, toastStillUsed: (res, used, key, name) => told.push([res.status, used.length, key, name]), botName: (slug) => slug, knownText: (prefix, word) => texts[prefix + word], PROFILE_NAMES: pageConst("PROFILE_NAMES"), hasBotEdits: () => false, redrawCards: () => draw()
  });
  const draw = () => {
    box.textContent = "";
    state.bots.forEach((bot) => box.appendChild(page.buildFleetBotCard(bot)));
  };
  const button = (slug) => box.action(`bot-remove:${slug}`);
  const warning = (slug) => {
    state.pendingConfirmKey = "";
    draw();
    assert.ok(!button(slug).getAttribute("aria-describedby"));
    button(slug).click();
    const id = button(slug).getAttribute("aria-describedby");
    return id ? box.all((n) => n.id === id)[0].textContent : "";
  };
  const runs = (n) => texts.botRemoveRuns.replace("{n}", n);
  assert.equal(warning("jeo"), "", "without a team");
  assert.ok(box.textContent.includes(`@nubi · ${texts.aboutAccess_worktree_write} · AI: Coding · ${texts.aboutThink.replace("{level}", texts.thinkHigh)}`));
  teamUi.live = { enabled: true, host_slug: "jeo", led_runs: { jeo: 3 } };
  assert.equal(warning("nubi"), "", "any other bot goes alone");
  teamUi.page = { config: { workers: [{ slug: "nubi" }] } };
  assert.equal(warning("nubi"), texts.botRemoveMember);
  assert.equal(warning("jeo"), `${texts.botRemoveHost} ${runs(3)}`);
  teamUi.live = { enabled: true, host_slug: "nubi", led_runs: { jeo: 3 } };
  assert.equal(warning("jeo"), runs(3), "its runs go too when another bot leads now");
  assert.equal(warning("nubi"), texts.botRemoveHost);
  teamUi.live = { enabled: false, host_slug: "jeo", led_runs: { jeo: 1 } };
  assert.equal(warning("jeo"), texts.botRemoveRun, "a team that is off cannot be turned off");
  state.channels = [{ kind: "slack", name: "picnic", bot_slug: "nubi" }];
  assert.equal(warning("nubi"), "");
  assert.equal(state.pendingConfirmKey, "", "the server keeps a bot that answers in a channel, so nobody is asked");
  assert.deepEqual(told, [[409, 1, "botUsedErr", "nubi"]]);
  state.isOwner = false;
  draw();
  assert.deepEqual(buttons(box), [], "a paired device may change nothing");
  assert.ok(box.textContent.includes("@nubi"));
});

test("what can be done with a conversation, also on a paired phone", () => {
  const state = { isOwner: true, pendingConfirmKey: "", page: "about", sessionDrafts: {}, archivedSessions: [], sessions: [] };
  const patches = [];
  const { page, texts } = pageParts([...CARDS, "buildSessionCard", "buildSessionName", "makeText", "nameControl", "getSessionById"], {
    state, updateSession: async (_id, patch) => { patches.push({ ...patch }); }, isImeKey: () => false,
    explain: (_control, _name, key) => Object.assign(new FakeNode("p"), { text: texts[key] })
  });
  const card = (status) => page.buildSessionCard({ id: "s1", kind: "direct", status, title: "Trip" });
  assert.deepEqual(buttons(card("active")), ["session-save", "session-pause", "session-archive", "session-delete"]);
  assert.deepEqual(buttons(card("archived")), ["session-save", "session-restore", "session-delete"]);
  assert.ok(card("active").textContent.includes(texts.aboutDeleteNote), "what is lost stands there before the tap");
  state.isOwner = false;
  assert.deepEqual(buttons(card("paused")), ["session-save", "session-pause", "session-archive"]);
  card("paused").action("session-pause:s1").click();
  card("active").action("session-pause:s1").click();
  card("active").action("session-archive:s1").click();
  card("archived").action("session-restore:s1").click();
  assert.deepEqual(patches.splice(0), [{ status: "active" }, { status: "paused" }, { status: "archived" }, { status: "active" }]);
  // The name is saved only when it is another one, and stays while the card is drawn again.
  const name = (node) => node.all((n) => n.tag === "input")[0];
  const type = (node, text) => { name(node).value = text; name(node).listeners.input(); return node.action("session-save:s1").disabled; };
  const first = card("active");
  assert.deepEqual([first.action("session-save:s1").disabled, type(first, "  "), type(first, "Trip to Busan")], [true, true, false]);
  assert.equal(name(card("active")).value, "Trip to Busan");
  first.action("session-save:s1").click();
  assert.deepEqual(patches, [{ title: "Trip to Busan" }]);
});

test("a group shows how far its bots went since your last message", () => {
  const message = (sequence, root) => ({ sequence, root_human_seq: root });
  const pass = (root, hop, status) => ({ root_human_seq: root, hop, status, to_bot: "tok" });
  const room = { id: "r1", members: ["tok"], max_hops: 4, max_turns: 12 };
  const state = { isOwner: false, activeRoomDetail: { room, messages: [message(1, 1), message(2, 1), message(3, 3), message(4, 3)], handoffs: [pass(1, 3, "done"), pass(3, 1, "done"), pass(3, 2, "running"), pass(3, 3, "capped")] } };
  const { page, texts } = pageParts([...CARDS, "groupWork", "buildFleetRoomCard", "buildMemberChip", ...SAME_NAMES], { state, knownText: (prefix, word) => texts[prefix + word], findBot: () => ({}), botName: (slug) => slug });
  const card = page.buildFleetRoomCard(room);
  assert.ok(card.textContent.includes(texts.aboutHops.replace("{a}", 2).replace("{b}", 4)));
  assert.ok(card.textContent.includes(texts.aboutTurns.replace("{a}", 2).replace("{b}", 12)), "a pass over the limit is no answer");
  assert.ok(card.textContent.includes(`tok: ${texts.pass_capped}`));
  assert.deepEqual(buttons(card), ["group-member", "room-stop"], "a paired phone may stop it, not remove it");
  state.isOwner = true;
  assert.ok(buttons(page.buildFleetRoomCard(room)).includes("room-remove"));
  state.activeRoomDetail = null;
  assert.equal(page.groupWork(room), null);
});

test("the two fields for the AI of a new bot stay inside the form", () => {
  assert.match(cssRule(".form-pair"), /grid-template-columns: repeat\(2, minmax\(0, 1fr\)\);/);
});

test("the page of earlier conversations has no English words left in Korean, and no count that nobody knows", () => {
  const dom = grids();
  const session = { id: 1, kind: "room", room_id: "r1", status: "paused", title: "회의", bot_slug: "nubi", task_count: 7 };
  const state = {
    channels: [], bots: [], rooms: [{ id: "r1", name: "회의실", members: [] }], sessions: [session], sessionFilter: "all", archivedSessions: [], dirty: {}, sessionDrafts: {}, isOwner: true
  };
  const { page } = pageParts([...CARDS, ...IN_PLACE, "earlierRow", "buildEarlierRow", "sessionRow", "makeChatButton", "truncate", "buildSessionCard", "getRoomById"], {
    state, dom, openEarlier: new Set(["1"]), renderedSigs: new WeakMap(), topLayer: () => null, isInUse: () => false, captureActionFocus: () => () => {}, isCardHeld: () => false, isPage: () => false, rowTime: () => ""
  }, "ko");
  const archived = () => dom.sessionsFilterBar.action("session-filter:archived").all((n) => n.className === "filter-tab-count").map((n) => n.textContent);
  page.renderSessionsView();
  const shown = dom.sessionsGrid.all(() => true).flatMap((n) => [n.text, n.placeholder ?? "", n.getAttribute("aria-label") ?? ""]).join("|");
  assert.match(shown, /회의실.*잠시 멈춤.*회의 · 요청 7건.*더 보기: 회의.*재개.*보관.*삭제/s);
  assert.doesNotMatch(shown, /[A-Za-z]/);
  assert.deepEqual(archived(), []);
  state.archivedSessionsLoaded = true;
  page.renderSessionsView();
  assert.deepEqual(archived(), ["0"]);
});

test("Show all in a chat shows the conversations of that chat only, also the archived ones", () => {
  const dom = grids();
  const session = (id, more) => ({ id, kind: "direct", status: "active", bot_slug: "jeo", ...more });
  const state = {
    sessions: [session(1), session(2, { bot_slug: "nubi" }), session(3, { kind: "room", room_id: "r1" }), session(4, { kind: "slack", channel_name: "news" })],
    archivedSessions: [session(5, { status: "archived" }), session(6, { kind: "room", room_id: "r1", status: "archived" }), session(7, { kind: "slack", channel_name: "gone", status: "archived" })],
    rooms: [{ id: "r1" }], channels: [{ name: "news" }],
    archivedSessionsLoaded: true, sessionFilter: "all", selectedBot: "jeo", dirty: {}
  };
  let row;
  const { page } = pageParts([...BASICS, ...IN_PLACE, "rowOfSession", "chatKey", "countEarlier", "getRoomById", "findChannel"], {
    state, dom, renderedSigs: new WeakMap(), openEarlier: new Set(), captureActionFocus: () => () => {}, isCardHeld: () => false, isInUse: () => false, isPage: () => true, topLayer: () => ({ arg: row }),
    earlierRow: () => ({ faces: [] }), buildEarlierRow: cardOf
  });
  const shown = (filter) => {
    state.sessionFilter = filter;
    page.renderSessionsView();
    return dom.sessionsGrid.children.map((card) => card.sid).join();
  };
  const tabs = () => dom.sessionsFilterBar.children.map((tab) => tab.getAttribute("data-action").split(":")[1]).join();
  assert.deepEqual([shown("all"), shown("archived"), tabs()], ["1,2,3,4", "5,6,7", "all,archived"]);
  row = "bot:jeo";
  assert.deepEqual([shown("all"), shown("archived"), tabs(), page.countEarlier(row)], ["1", "5,7", "all,archived", 3], "also the one of a channel that was removed");
  row = "room:r1";
  assert.deepEqual([shown("all"), shown("archived"), page.countEarlier(row)], ["3", "6", 2]);
  assert.equal(page.countEarlier("channel:news"), 1);
  // Restored on another device: the archive that was loaded before still has it.
  state.sessions.push(session(5));
  row = "bot:jeo";
  assert.deepEqual([shown("all"), shown("archived"), page.countEarlier(row)], ["1,5", "7", 3], "each conversation counts once");
});

test("what is removed on another device takes the open chat with it, and that is said once", () => {
  const session = (id, more) => ({ id, status: "active", kind: "slack", bot_slug: "tok", ...more });
  const all = { rooms: [{ id: "r1", name: "Garden" }], channels: [{ name: "news", kind: "slack", bot_slug: "tok" }], sessions: [session("s1", { channel_name: "news" }), session("s2", { kind: "web" })] };
  const bots = [{ slug: "jeo", name: "Jeo" }, { slug: "tok", name: "Tok" }];
  const world = (open, more) => {
    const state = { ...structuredClone(all), bots: bots.slice(), archivedSessions: [], newChat: null, selectedSessionId: null, activeRoomDetail: null, selectedBot: "tok", dirty: {}, tasksById: new Map(), goneBots: new Set(), thinkingLevels: [], profiles: [], ...open };
    const done = [];
    const { page, texts } = pageParts([
      "applyOrchPayload", "applySnapshot", "leaveGoneChat", "leaveGoneBot", "sayGone", "setBots", "chatInfo", "currentChatKey", "chatKey", "channelSession", "channelTitle", "rowOfSession",
      "sessionOfRoom", "getRoomById", "getSessionById", "getActiveSession", "findChannel", "normalizeChannel", "botName", "safeStr", "tf", "markDirty"
    ], {
      state, teamUi: {}, aboutRow: "", goingRow: "", isPlaceKnown: true, findBot: (slug) => state.bots.find((b) => b.slug === slug) || null, kindLabel: () => "Slack",
      leaveRoom: () => { state.activeRoomDetail = null; }, leaveAbout: () => done.push("page left"), showToast: (text) => done.push(text), isPage: () => false,
      switchBot: (slug, keep) => { state.selectedBot = slug; if (!keep) Object.assign(state, { newChat: null, selectedSessionId: null, activeRoomDetail: null }); }, ...more
    });
    return { state, page, says: (name) => texts.chatGone.replace("{name}", name), done };
  };
  const without = (kind) => ({ ...structuredClone(all), [kind]: [] });

  // A group, and the page about it.
  let at = world({ activeRoomDetail: { room: { id: "r1" } } }, { aboutRow: "room:r1" });
  at.page.applyOrchPayload(all);
  assert.deepEqual([at.page.currentChatKey(), at.done], ["room:r1", []]);
  at.page.applyOrchPayload(without("rooms"));
  at.page.applyOrchPayload(without("rooms"));
  assert.deepEqual([at.page.currentChatKey(), at.done], ["bot:tok", ["page left", at.says("Garden")]]);

  // A channel, written to or not. The one removed long ago is only read again: nothing happens.
  for (const open of [{ selectedSessionId: "s1" }, { newChat: { bot: "tok", channel: "news" } }]) {
    at = world(open);
    at.page.applyOrchPayload(without("channels"));
    at.page.applyOrchPayload(without("channels"));
    assert.deepEqual([at.page.currentChatKey(), at.done], ["bot:tok", [at.says("Slack #news")]]);
    if (!open.selectedSessionId) continue;
    at.state.selectedSessionId = "s1";
    at.page.applyOrchPayload(without("channels"));
    assert.deepEqual([at.page.currentChatKey(), at.done.length], ["s1", 1]);
  }

  // A bot: its own chat, one of its earlier ones, a new one. A group stays open without it.
  for (const [open, place] of [[{}, "bot:jeo"], [{ selectedSessionId: "s2" }, "bot:jeo"], [{ newChat: { bot: "tok" } }, "bot:jeo"], [{ activeRoomDetail: { room: { id: "r1" } } }, "room:r1"]]) {
    at = world(open);
    at.page.applySnapshot({ bots });
    at.page.applySnapshot({ bots: [bots[0]] });
    at.page.applySnapshot({ bots: [bots[0]] });
    assert.deepEqual([at.page.currentChatKey(), at.state.selectedBot, at.done], [place, "jeo", place === "bot:jeo" ? [at.says("Tok")] : []]);
  }
  at = world({ selectedSessionId: "s2" });
  at.page.applySnapshot({ bots: [], sessions: [] });
  assert.deepEqual([at.page.currentChatKey(), at.done], ["", [at.says("Tok")]], "the last bot");

  // Not for the one who removed it here, and not for a chat that nobody has seen yet.
  for (const quiet of [{ goingRow: "bot:tok" }, { isPlaceKnown: false }]) {
    at = world({}, quiet);
    at.page.applySnapshot({ bots: [bots[0]] });
    assert.deepEqual([at.page.currentChatKey(), at.done], ["bot:jeo", []]);
  }
});

test("Settings counts a channel as connected only when its bot can hear and answer", () => {
  const state = { channels: [] };
  const { page, texts } = pageParts(["channelState", "isChannelConnected", "tf"], { state });
  const says = (...channels) => {
    state.channels = channels.map((ch) => ({ problems: [], ...ch }));
    return page.channelState();
  };
  const token = { channel_id: "C1", env_status: { token_env_set: true } };
  assert.equal(says(), texts.setNone);
  assert.equal(says({}), texts.setCannot.replace("{n}", 1), "its secrets are missing");
  assert.equal(says(token, { env_status: { webhook_env_set: true } }), texts.setCannot.replace("{n}", 1), "it could only talk");
  assert.equal(says(token, { env_status: { webhook_env_set: true, signing_secret_env_set: true } }, { listener: { running: true } }), texts.setConnected.replace("{n}", 3));
  assert.equal(says({ ...token, problems: [{}] }), texts.setCannot.replace("{n}", 1));
});

test("Look goes to the question, and never loses the focus", () => {
  const card = new FakeNode("div");
  const promptInput = new FakeNode("textarea");
  const seen = [];
  card.scrollIntoView = ({ block }) => seen.push(`card ${block}`);
  let inside = card;
  const turn = { getAttribute: () => "turn:7", scrollIntoView: ({ block }) => seen.push(`turn ${block}`), querySelector: () => inside, offsetHeight: 300 };
  const { page } = pageParts(["showMessage"], { dom: { threadList: { children: [turn] }, threadScroll: { clientHeight: 500 }, promptInput }, isNarrow: () => false });
  page.showMessage("turn:7");
  assert.equal(FakeNode.focused, card);
  // Of a question that is higher than the window the beginning is shown, not its middle.
  card.offsetHeight = 900;
  page.showMessage("turn:7");
  inside = null;
  page.showMessage("turn:7");
  assert.deepEqual(seen, ["card center", "card start", "turn center"]);
  for (const id of ["turn:7", "turn:9"]) {
    FakeNode.focused = null;
    page.showMessage(id);
    assert.equal(FakeNode.focused, promptInput, id);
  }
});

test("each text of this part of the page has a Korean one, and is used", () => {
  const words = pageConst("LIST_I18N");
  assert.deepEqual(Object.keys(words.ko), Object.keys(words.en));
  for (const [key, text] of Object.entries(words.ko)) {
    assert.doesNotMatch(text, /[이가은는을를과와]\([이가은는을를과와]\)/, key);
    if (/ [a-z]{3,}/.test(words.en[key]) && !/^(ingress|env)/.test(key)) assert.match(text, HANGUL, key);
  }
  const page = asset("app.js");
  const code = page.slice(0, page.indexOf("  const LIST_I18N = {")) + page.slice(page.indexOf("  Object.assign(I18N.en, LIST_I18N.en);"));
  const made = /^(aboutAccess_|pass_|think[A-Z]|ccChannelIdTip_|botSlugErr_|channelProblem_)/;
  const unused = Object.keys(words.en).filter((key) => !made.test(key) && !new RegExp(`"${key}"`).test(code));
  assert.deepEqual(unused, []);
});
