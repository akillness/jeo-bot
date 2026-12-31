// The lists of sessions, channels, bots and rooms, and the actions on them.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { BASICS, FakeNode, asset, cssRule, pageParts } from "./page-parts.mjs";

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
  // What the server refuses there is not drawn. What only shows something is.
  const actions = card().all((n) => n.tag === "button").map((n) => n.getAttribute("data-action")).sort();
  assert.deepEqual(actions, ["channel-audit:news", "channel-session:news"]);
  assert.equal(card().all((n) => n.tag === "input").length, 0);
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

test("removing a bot says what the team loses with it", () => {
  const box = new FakeNode("div");
  const state = { isOwner: true, bots: [{ slug: "jeo" }, { slug: "nubi", description: "Slack 채널 요약 봇" }], pendingConfirmKey: "", dirty: {} };
  const teamUi = { live: null };
  const { page, texts } = pageParts([...BASICS, "buildFleetBotCard", "teamLossText", "truncate", "localHalf", "botDescription"], {
    state, teamUi, hasBotEdits: () => false, redrawCards: () => draw()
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
  assert.ok(box.textContent.includes("Slack 채널 요약 봇"), "the owner's own words stay whole");
  teamUi.live = { enabled: true, host_slug: "jeo", led_runs: { jeo: 3 } };
  assert.equal(warning("nubi"), "", "any other bot goes alone");
  assert.equal(warning("jeo"), `${texts.botRemoveHost} ${runs(3)}`);
  teamUi.live = { enabled: true, host_slug: "nubi", led_runs: { jeo: 3 } };
  assert.equal(warning("jeo"), runs(3), "its runs go too when another bot leads now");
  assert.equal(warning("nubi"), texts.botRemoveHost);
  teamUi.live = { enabled: false, host_slug: "jeo", led_runs: { jeo: 1 } };
  assert.equal(warning("jeo"), texts.botRemoveRun, "a team that is off cannot be turned off");
  state.isOwner = false;
  draw();
  assert.deepEqual([box.action("bot-pause:nubi"), button("nubi")], [undefined, undefined], "a paired device may not");
});

test("the two fields for the AI of a new bot stay inside the form", () => {
  assert.match(cssRule(".sidebar-create-row"), /grid-template-columns: minmax\(0, 1fr\) minmax\(0, 1fr\);/);
  assert.match(cssRule(".sidebar-create-row", "  "), /grid-template-columns: minmax\(0, 1fr\);/);
});

test("the sessions page has no English words left in Korean, and no count that nobody knows", () => {
  const dom = Object.fromEntries(["sessionsKpiBar", "sessionsFilterBar", "sessionsGrid"].map((n) => [n, new FakeNode("div")]));
  const session = { id: 1, kind: "room", status: "active", title: "회의", bot_slug: "nubi", task_count: 7, room: { name: "회의실" } };
  const state = {
    channels: [{}], bots: [], rooms: [], sessions: [session], sessionFilter: "all", archivedSessions: [], dirty: {},
    thinkingLevels: [], sessionDrafts: {}
  };
  const { page } = pageParts([...BASICS, "renderSessionsView", "renderKpiTiles", "buildSessionCard", "knownText", "kindLabel", "makeStatCard"], {
    state, dom, SESSION_FILTERS: ["all", "archived"], DEFAULT_THINKING: [], captureActionFocus: () => () => {}, isCardHeld: () => false,
    formatTimestamp: () => "", roomCallExample: () => "@nubi"
  }, "ko");
  const archived = () => dom.sessionsFilterBar.action("session-filter:archived").all((n) => n.className === "filter-tab-count").map((n) => n.textContent);
  page.renderSessionsView();
  page.renderKpiTiles();
  const shown = dom.sessionsGrid.all((n) => n.children.length === 0).flatMap((n) => [n.textContent, n.placeholder ?? ""]).join("|");
  assert.match(shown, /활성.*룸: 회의실.*작업 7개.*모드.*기본값/s);
  assert.doesNotMatch(shown.replaceAll("@nubi", ""), /[A-Za-z]/);
  assert.ok(dom.sessionsKpiBar.textContent.includes("채널 1개"));
  assert.deepEqual(archived(), []);
  state.archivedSessionsLoaded = true;
  page.renderSessionsView();
  assert.deepEqual(archived(), ["0"]);
});

test("Show all in a chat shows the conversations of that chat only, also the archived ones", () => {
  const dom = Object.fromEntries(["sessionsFilterBar", "sessionsGrid"].map((n) => [n, new FakeNode("div")]));
  const session = (id, more) => ({ id, kind: "direct", status: "active", bot_slug: "jeo", ...more });
  const state = {
    sessions: [session(1), session(2, { bot_slug: "nubi" }), session(3, { kind: "room", room_id: "r1" }), session(4, { kind: "slack", channel_name: "news" })],
    archivedSessions: [session(5, { status: "archived" }), session(6, { kind: "room", room_id: "r1", status: "archived" }), session(7, { kind: "slack", channel_name: "gone", status: "archived" })],
    rooms: [{ id: "r1" }], channels: [{ name: "news" }],
    archivedSessionsLoaded: true, sessionFilter: "all", selectedBot: "jeo", dirty: {}
  };
  let row;
  const { page } = pageParts([...BASICS, "renderSessionsView", "rowOfSession", "chatKey", "countEarlier", "getRoomById", "findChannel"], {
    state, dom, SESSION_FILTERS: ["all", "direct", "archived"], captureActionFocus: () => () => {}, isCardHeld: () => false, isPage: () => true, topLayer: () => ({ arg: row }),
    buildSessionCard: (s) => { const card = new FakeNode("div"); card.setAttribute("data-session-card", s.id); return card; }
  });
  const shown = (filter) => {
    state.sessionFilter = filter;
    page.renderSessionsView();
    return dom.sessionsGrid.children.map((card) => card.getAttribute("data-session-card")).join();
  };
  const tabs = () => dom.sessionsFilterBar.children.map((tab) => tab.getAttribute("data-action").split(":")[1]).join();
  assert.deepEqual([shown("all"), shown("archived"), tabs()], ["1,2,3,4", "5,6,7", "all,direct,archived"]);
  row = "bot:jeo";
  assert.deepEqual([shown("all"), shown("archived"), tabs(), page.countEarlier(row)], ["1", "5,7", "all,archived", 3], "also the one of a channel that was removed");
  row = "room:r1";
  assert.deepEqual([shown("all"), shown("archived"), page.countEarlier(row)], ["3", "6", 2]);
  assert.equal(page.countEarlier("channel:news"), 1);
});

test("a group that was removed on another device is left, and said so once", () => {
  const state = { sessions: [], rooms: [{ id: "r1" }], channels: [], selectedSessionId: null, activeRoomDetail: { room: { id: "r1" } }, removingRoomId: "" };
  const done = [];
  const { page, texts } = pageParts(["applyOrchPayload", "leaveGoneRoom", "getRoomById"], {
    state, currentChatKey: () => (state.activeRoomDetail ? "room:r1" : "bot:jeo"), isPage: (name) => name === "about",
    leaveRoom: () => { state.activeRoomDetail = null; }, closePopup: () => done.push("closed"), showToast: (text) => done.push(text)
  });
  page.applyOrchPayload({ rooms: [{ id: "r1" }] });
  assert.deepEqual(done, []);
  page.applyOrchPayload({ rooms: [] });
  page.applyOrchPayload({ rooms: [] });
  assert.deepEqual(done.splice(0), ["closed", texts.roomGone]);
  Object.assign(state, { activeRoomDetail: { room: { id: "r1" } }, removingRoomId: "r1" });
  page.applyOrchPayload({ rooms: [] });
  assert.deepEqual(done, ["closed"], "not for the one who removed it here");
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
  const turn = { getAttribute: () => "turn:7", scrollIntoView() {}, querySelector: () => null };
  const asked = [];
  let inBanner = card;
  const { page } = pageParts(["showMessage"], {
    dom: { threadList: { children: [turn] }, promptInput, chatConfirmBanner: { querySelector: (rule) => { asked.push(rule); return inBanner; } } }, isNarrow: () => false
  });
  page.showMessage("turn:7");
  assert.equal(FakeNode.focused, card, "it stands above the messages");
  assert.deepEqual(asked, ["[data-action='confirm-card:7']"]);
  inBanner = null;
  page.showMessage("turn:9");
  assert.equal(FakeNode.focused, promptInput);
});
