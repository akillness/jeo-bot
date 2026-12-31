// The other pages: activity, details, settings, AI accounts, skills and memory.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { BASICS, FakeNode, HANGUL, asset, pageConst, pageParts } from "./page-parts.mjs";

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
  // The program once wrote "code: " in front of work that changes files.
  const old = (title, prompt, role = "coding") => en.page.taskTitle({ title, prompt, execution_options: { role } });
  assert.equal(old("code: Make the photo smaller", "Make the photo smaller"), "Make the photo smaller");
  assert.equal(old("[channel] code: Make it smaller", "Make it smaller"), "[channel] Make it smaller");
  assert.equal(old("code: a haiku", "code: a haiku"), "code: a haiku", "what the owner wrote");
  assert.equal(old("code: a haiku", "a haiku", "chat"), "code: a haiku");
});

/* A node that can also be asked for its parts, by the few selectors that these pages use. */
class PageNode extends FakeNode {
  constructor(tag) { super(tag); this.checked = false; }
  get options() { return this.children; }
  get dataset() { return this.attributes; }
  matches(rule) {
    return rule.split(/(?=[.[])/).every((part) => {
      if (part.startsWith(".")) return this.classList.contains(part.slice(1));
      const [, name, value] = part.match(/^\[([\w-]+)(?:='(.*)')?\]$/) ?? [];
      if (name) return value === undefined ? name in this.attributes || this[name] === true : (this.attributes[name] ?? this[name]) === value;
      return this.tag === part;
    });
  }
  querySelectorAll(rule) { return this.children.flatMap((child) => child.all((node) => node.matches(rule))); }
  querySelector(rule) { return this.querySelectorAll(rule)[0] ?? null; }
}
const pageDocument = () => ({ createElement: (tag) => new PageNode(tag), createDocumentFragment: () => new PageNode("#fragment"), activeElement: null });
const LISTS = ["reconcileChildren", "makeSelect", "nameControl"];
const lists = () => ({ document: pageDocument(), renderedSigs: new WeakMap(), captureActionFocus: () => () => {} });
/* The entry of a page in PAGES, as it stands in the script. */
function pageEntry(name, world) {
  const source = asset("app.js");
  const from = source.indexOf(`  PAGES.${name} = {`);
  return vm.runInNewContext(`(${source.slice(source.indexOf("{", from), source.indexOf("\n  };", from) + 4)})`, world);
}

const ROWS = [
  ...BASICS, ...LISTS, "renderTaskRowsOnly", "taskRowTexts", "taskRowSig", "buildActivityRow", "buildTaskRow", "makeStopButton", "makeRowNote", "renderTasksKpiBar",
  "activityChoices", "runsOfBot", "isOfBot", "runRowTexts", "runRowSig", "buildRunRow", "matchesRunSearch", "matchesFilter", "matchesSearch", "taskTitle", "isTeamTask", "isTerminalState", "activityTasks", "shownTasks", "countAllTasks", "isShownCut",
  "loadOlderTasks"
];
function activity(tasks, more) {
  const state = {
    lang: "en", tasksById: new Map(tasks.map((task) => [task.id, task])), searchQuery: "", filter: "all", pendingCancel: new Set(), selectedBot: "nubi",
    counts: { queued: 0, running: tasks.length, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 }, goneBots: new Set()
  };
  const dom = { taskList: new PageNode("div"), tasksKpiBar: new PageNode("div") };
  return { state, dom, ...pageParts(ROWS, {
    ...lists(), state, dom, TASK_WORDS: pageConst("TASK_WORDS"), getSortedTasks: () => tasks, findBot: () => ({ name: "Nubi" }), botName: () => "Nubi",
    truncate: (text) => text, rowTime: () => "now", teamRunList: () => [], olderTasks: { ...pageConst("olderTasks") }, OLDER_TASKS: 200, isPage: () => true, ...more
  }) };
}
const running = (id) => ({ id, bot_slug: "nubi", state: "running", title: `Task ${id}`, prompt: "", created_at: "2026-01-01T00:00:00Z" });

test("live data changes only the row of the task it is about", () => {
  const tasks = [3, 2, 1].map(running);
  const { state, dom, page, texts } = activity(tasks);
  page.renderTaskRowsOnly();
  const before = [...dom.taskList.children];
  assert.equal(before.length, 3);
  assert.equal(dom.taskList.children[1].action("task-cancel:2").textContent, texts.actStop, "one tap stops it");
  tasks[1].state = "done";
  page.renderTaskRowsOnly();
  assert.deepEqual(dom.taskList.children.map((row, at) => row === before[at]), [true, false, true]);
  assert.equal(dom.taskList.children[1].action("task-cancel:2"), undefined, "nothing to stop any more");
  state.searchQuery = "nothing like that";
  page.renderTaskRowsOnly();
  assert.equal(dom.taskList.textContent, texts.actNothing);
});

test("the list that says what is shown stays open while its numbers change", () => {
  const { state, dom, page, texts } = activity([3, 2, 1].map(running));
  page.renderTasksKpiBar();
  const list = dom.tasksKpiBar.querySelector("select");
  const options = [...list.options];
  assert.equal(options[1].textContent, `${texts.actWorking} (3)`);
  state.counts.failed = 1;
  page.renderTasksKpiBar();
  assert.equal(dom.tasksKpiBar.querySelector("select"), list, "the same list");
  assert.deepEqual(list.options.map((option) => option.textContent.match(/\d+/)[0]), ["4", "3", "0", "0", "1", "0", "3", "0"]);
  assert.ok(options.every((option, at) => option === list.options[at]));
  list.value = "failed";
  state.counts.failed = 0;
  list.listeners.change();
  assert.equal(state.filter, "failed");
  assert.equal(dom.taskList.textContent, texts.actEmpty);
});

test("older tasks than the page holds are asked for when they are to be shown", async () => {
  const old = [7, 5].map((id) => ({ ...running(id), state: "failed" }));
  const asked = [];
  let answer = { ok: true, status: 200, data: { tasks: old } };
  const { state, dom, page, texts } = activity([running(90), { ...running(80), state: "failed" }], {
    apiFetch: async (path) => { asked.push(path); return answer; }, renderTaskList: () => page.renderTaskRowsOnly()
  });
  const rows = () => dom.taskList.children.map((row) => row.getAttribute("data-action") ?? row.textContent);
  const show = async (filter) => {
    state.filter = filter;
    const done = page.loadOlderTasks();
    page.renderTaskRowsOnly();
    const first = rows();
    await done;
    return [first, rows()];
  };
  Object.assign(state.counts, { running: 100, failed: 3, cancelled: 2 });
  page.renderTaskRowsOnly();
  assert.deepEqual(rows(), ["task:90", "task:80", texts.actNewest]);
  assert.deepEqual(await show("failed"), [["task:80", texts.detLoading], ["task:80", "task:7", "task:5"]]);
  assert.deepEqual(asked, ["/api/ui/tasks?state=failed&limit=200"]);
  assert.equal(state.tasksById.size, 2, "they do not turn up in the chats");
  state.tasksById.set(5, { ...old[1], state: "queued" });
  state.counts.failed = 2;
  page.renderTaskRowsOnly();
  assert.deepEqual(rows(), ["task:80", "task:7"], "what the live data says counts");
  state.tasksById.delete(5);
  answer = { ok: false, status: 0, data: null };
  assert.deepEqual((await show("cancelled"))[1], [texts.actMissing], "nothing is hidden behind an empty list");
  answer = { ok: true, status: 200, data: { tasks: [running(90), running(3)] } };
  assert.equal(page.activityChoices()[6][3], true, "nobody knows yet how many there are of one bot");
  await show("bot");
  assert.equal(asked.at(-1), "/api/ui/tasks?bot=nubi&limit=200");
  assert.deepEqual([...page.activityChoices()[6]].slice(2), [3, false]);
  state.filter = "all";
  state.searchQuery = "nothing like that";
  page.renderTaskRowsOnly();
  assert.equal(dom.taskList.textContent, `${texts.actNothing} ${texts.actSearched}`, "the older ones were not searched");
});

test("work of the team counts for the bot that leads it", () => {
  const at = (id, day, more) => ({ id, created_at: `2026-01-0${day}T00:00:00Z`, ...more });
  const run = (id, day, slug) => at(id, day, { host_slug: slug, request: `Run ${id}`, state: "done", items: [] });
  const part = (id, of) => at(id, 4, { bot_slug: "nubi", state: "done", prompt: "z", execution_options: { delegation: { run_id: of } } });
  const { state, dom, page } = activity([part(8, "c"), part(7, "a"), at(3, 3, { bot_slug: "nubi", state: "done", prompt: "x" }), at(1, 1, { bot_slug: "nubi", state: "done", prompt: "y" })], {
    teamRunList: () => [run("c", 4, "nubi"), run("b", 2, "nubi"), run("a", 2, "tok")], runWaits: () => false, isRunOpen: () => false, knownText: () => ""
  });
  state.filter = "bot";
  page.renderTaskRowsOnly();
  assert.deepEqual(dom.taskList.children.map((row) => row.getAttribute("data-action")), ["task:7", "run-row:c", "task:3", "run-row:b", "task:1"],
    "the newest first, the plan of its own request only once, and its part of the work for another bot");
  assert.equal(page.activityChoices()[6][2], 5);
});

test("a search knows how a task stands, in the words of the page", () => {
  const { state, page, texts } = activity([{ ...running(1), state: "failed" }]);
  state.searchQuery = texts.actFailed;
  assert.equal(page.matchesSearch(state.tasksById.get(1)), true);
  state.searchQuery = texts.actStopped;
  assert.equal(page.matchesSearch(state.tasksById.get(1)), false);
});

test("a task that waits stands above the list with its question, and only a search finds it below", () => {
  const { state, dom, page } = activity([{ ...running(1), state: "needs_confirm" }, running(2)]);
  page.renderTaskRowsOnly();
  assert.deepEqual(dom.taskList.children.map((row) => row.getAttribute("data-action")), ["task:2"]);
  state.searchQuery = "#1";
  page.renderTaskRowsOnly();
  assert.deepEqual(dom.taskList.children.map((row) => row.getAttribute("data-action")), ["task:1"]);
});

test("everything that waits stands in Activity once, and a paired phone is told what only the computer can do", () => {
  const run = { id: "r1", items: [] };
  const waits = [{ kind: "team", id: "r1" }, { kind: "task", id: 4, run: "r1" }, { kind: "task", id: 5 }, { kind: "skill", id: "short-replies", face: "jeo" }];
  const parts = { "waits-team": new PageNode("div"), "waits-skills": new PageNode("div") };
  const dom = { tasksConfirmSection: new PageNode("section"), confirmSectionCount: new PageNode("span") };
  const state = { lang: "en", isOwner: true, dirty: {}, tasksById: new Map([[4, { id: 4 }], [5, { id: 5 }]]), evolve: { skills: { waiting: [{}, {}] } } };
  const asked = [];
  const { page, texts } = pageParts([...BASICS, ...LISTS, "renderWaits", "waitingSkills"], {
    askWholeRun: (id, of) => asked.push([id, of]), ...lists(), state, dom, byId: (id) => parts[id], waitingItems: () => waits, teamRunList: () => [run], isTeamHeld: () => false, runSig: () => "",
    makeLinkRow: (action) => { const row = new PageNode("button"); row.setAttribute("data-action", action); return row; }
  });
  assert.deepEqual(page.renderWaits().map((task) => task.id), [5], "the question of a part stands in the card of its run");
  assert.deepEqual(asked, [["r1", run]], "nothing of a plan is cut");
  assert.deepEqual([parts["waits-team"].children.length, parts["waits-skills"].children.length, dom.confirmSectionCount.textContent], [1, 1, "4"]);
  assert.ok(parts["waits-skills"].action("skill-waits:jeo:short-replies"));
  state.isOwner = false;
  waits.length = 0;
  page.renderWaits();
  assert.equal(parts["waits-skills"].textContent, texts.actOnComputer.replace("{n}", "2"));
  assert.deepEqual([dom.tasksConfirmSection.hidden, dom.confirmSectionCount.hidden], [false, true], "it is said, but not counted");
});

test("Back leads to the task of the page before, also to an old one", () => {
  const asked = [];
  const state = { selectedTaskId: 7 };
  const popup = { target: null };
  let drawn = 0;
  const page = pageEntry("details", { state, popup, loadDetail: (id) => { asked.push(id); state.selectedTaskId = id; }, renderDetail: () => { drawn += 1; } });
  page.open(3);
  page.draw(3);
  assert.deepEqual([asked, drawn], [[3], 1]);
  page.draw(7);
  assert.deepEqual([asked, drawn], [[3, 7], 1], "the task is asked for first");
  popup.target = 0;
  page.draw(3);
  assert.deepEqual([asked, drawn], [[3, 7], 2], "a page that closes asks for nothing any more");
});

test("a task that the owner stopped is not told as a mistake", () => {
  const { page } = pageParts([...BASICS, "detailParts", "stopReason", "isTeamTask", "isChannelTask", "isTerminalState", "chosenText"], {
    state: { lang: "en", taskEventsById: new Map() }, findBot: () => null, ownTitle: () => ""
  });
  const why = (state, error_text) => page.detailParts({ id: 1, state, error_text }).filter((part) => part.key === "why").map((part) => [...part.sig].slice(0, 2));
  const [en, ko] = ["en", "ko"].map((lang) => pageParts([], {}, lang).texts.reasonCancelledUi);
  for (const text of [en, ko, "cancelled from TUI", "cancelled via confirmation choice", "cancelled by the submitter", undefined]) assert.equal(why("cancelled", text).length, 0, text);
  for (const text of ["The time of the team is over.", "cancelled by you while it was at work. Files may have changed; check the workspace."]) {
    assert.deepEqual([...why("cancelled", text)], [[text, true]]);
  }
  assert.deepEqual([...why("failed", "disk full")], [["disk full", false]]);
});

test("a task that could not be loaded says so and can be asked for again", async () => {
  const state = { lang: "en", selectedTaskId: null };
  const dom = { detailEmpty: new PageNode("div") };
  const tasks = new Map();
  let asked = 0;
  const names = ["loadDetail", "renderNoDetail"];
  const world = {
    ...lists(), state, dom, taskById: (id) => tasks.get(id), isPage: () => true, selectTask: async (id) => { asked += 1; state.selectedTaskId = id; }, detailFailed: null
  };
  const { page, texts } = pageParts([...BASICS, ...LISTS, ...names], { ...world, renderDetail: () => page.renderNoDetail(state.selectedTaskId) });
  page.renderNoDetail(7);
  assert.equal(dom.detailEmpty.textContent, texts.detLoading);
  await page.loadDetail(7);
  assert.ok(dom.detailEmpty.textContent.startsWith(texts.detFailed));
  tasks.set(7, { id: 7 });
  dom.detailEmpty.action("detail-again:7").listeners.click();
  assert.equal(asked, 2);
  assert.equal(dom.detailEmpty.textContent, texts.detLoading);
});

test("a key that is being typed for an AI stays while live data arrives", () => {
  const provider = { provider: "openai", display_name: "OpenAI API", kind: "remote", supports_api_key: true, models: ["gpt-a"], default_model: "gpt-a", available: false, configured: false };
  const state = { lang: "en", isOwner: true, agents: { agents: [] }, apiProviders: [provider], providerDrafts: {}, dirty: {}, providersBusy: false, selectedBot: "jeo" };
  const box = new PageNode("div");
  let held = true;
  const { page, texts } = pageParts([
    ...BASICS, ...LISTS, "patchApiProvidersGrid", "keptAiRows", "aiRows", "inAiOrder", "aiName", "agentList", "findAiRow", "paintAiState", "buildAiRow", "buildApiProviderCard", "makeTextInput", "keySource",
    "saveProviderDraft", "makeField", "buildProviderActions", "isAiRowHeld", "holdFocus", "apiWorks", "providerButtonText"
  ], {
    ...lists(), state, aiUi: { ...pageConst("aiUi"), failed: {} }, dom: { agentsRouterSection: box }, isCardHeld: () => held, holdsBubble: () => false,
    getSelectedBotObj: () => null, addName: () => null, isTerminalState: () => true
  });
  page.patchApiProvidersGrid(box, page.aiRows(), "");
  const row = box.children[0];
  const key = () => box.action("ai-key:openai");
  key().value = "made-up-key";
  state.apiProviders = [{ ...provider, available: true, configured: true }];
  page.patchApiProvidersGrid(box, page.aiRows(), "");
  assert.equal(box.children[0], row, "a row that is in use is not built again");
  assert.equal(box.querySelector(".ai-state").textContent, texts.aiOn, "but it says how the AI stands now");
  assert.equal(state.dirty.page, true, "the rest comes later");
  assert.equal(row.getAttribute("tabindex"), null, "Tab would go past the whole row");
  held = false;
  page.patchApiProvidersGrid(box, page.aiRows(), "");
  assert.notEqual(box.children[0], row);
  assert.equal(key().value, "made-up-key", "and what was typed moves to the new form");

  // The file with the keys is found broken meanwhile: the server names no AI any more.
  const typedIn = box.children[0];
  Object.assign(state, { apiProviders: [], providersVaultError: "line 3" });
  page.patchApiProvidersGrid(box, page.aiRows(), "");
  assert.deepEqual([box.children[0], key().value], [typedIn, "made-up-key"], "what was typed is not lost");
  assert.equal(box.querySelector(".ai-state").textContent, texts.aiNotReady, "and it is not called connected");
  Object.assign(state, { apiProviders: [provider], providersVaultError: null });
  page.patchApiProvidersGrid(box, page.aiRows(), "");
  assert.equal(key().value, "made-up-key", "the file was repaired");
  key().value = "";
  Object.assign(state, { apiProviders: [], providersVaultError: "line 3" });
  page.patchApiProvidersGrid(box, page.aiRows(), "");
  assert.equal(box.children.length, 0, "nothing was typed, so nothing is kept");
});

test("the AIs that can answer come first, and no row walks away while the page is open", () => {
  const agent = (name, more) => ({ agent: name, display_name: name, ...more });
  const state = {
    agents: { agents: [agent("missing", {}), agent("signed-out", { installed: true }), agent("ready", { installed: true, logged_in: true })] },
    apiProviders: [{ provider: "key", kind: "remote" }, { provider: "local", kind: "local" }]
  };
  const aiUi = { ...pageConst("aiUi"), failed: {} };
  const { page } = pageParts(["aiRows", "inAiOrder", "aiName", "agentList", "safeStr", "apiWorks", "usedRoutes", "firstRoute", "isChosen"], { state, aiUi });
  const names = () => page.aiRows().map((row) => row.id);
  assert.deepEqual(names(), ["ready", "signed-out", "key", "local", "missing"]);
  state.agents.agents[0] = agent("missing", { installed: true, logged_in: true });
  assert.deepEqual(names(), ["ready", "signed-out", "key", "local", "missing"]);
  aiUi.order = [];
  assert.deepEqual(names(), ["missing", "ready", "signed-out", "key", "local"], "opened again they are sorted again");
});

const AI_CALLS = [
  "configureApiProvider", "removeApiProvider", "testApiProvider", "askApiProvider", "takeTest", "showProviders", "aiTrouble", "apiName", "aiName", "apiWorks", "connectedAis", "agentList",
  "clearProviderDraft", "usedRoutes", "firstRoute", "isChosen", "readyModels", "isRouted", "keepUsedAis", "tryApiProvider"
];

test("a new key does not take the messages of the AIs that have answered until now", async () => {
  // What the page asks the server for, one after the other, when the key works and when it does not.
  const save = async (works, { routes = [], local = null, signedIn = true, refuse = false } = {}) => {
    const providers = [{ provider: "openai", kind: "remote", available: false, configured: false }, { provider: "gemini", kind: "remote", available: routes.some((r) => r.provider === "gemini") }];
    if (local) providers.unshift({ provider: "ollama", kind: "local", available: true, configured: true, ...local });
    const agent = (name, more) => ({ agent: name, provider: `${name}-cli`, logged_in: signedIn, models: [{ id: "m", available: true }], ...more });
    const agents = [agent("opencode", { supports_chat: false }), agent("jeo", { models: [] }), agent("codex")];
    const state = { apiProviders: providers, agents: { agents }, providersBusy: false, providerDrafts: {}, router: { routes, strategy: "task_auto" } };
    const asked = [];
    const { page } = pageParts([...BASICS, ...AI_CALLS], {
      state, aiUi: { ...pageConst("aiUi"), failed: {} }, findAiRow: () => null, showToast: () => {}, applyProvidersPayload: () => {},
      apiFetch: async (path, { body }) => {
        const name = path.split("/").pop();
        asked.push([name, body.provider, body.model, body.sync_router].filter((part) => part !== undefined).join(" "));
        if (name === "sync-router") state.router = { routes: [{ provider: "codex-cli", enabled: true, priority: 12 }] };
        if (name === "select" && refuse) return { ok: false, status: 400, data: { error: "not ready" } };
        return { ok: true, status: 200, data: { ok: name !== "test" || body.provider !== "openai" || works, providers: {} } };
      }
    });
    await page.configureApiProvider({ provider: "openai", api_key: "made-up-key" });
    return asked;
  };
  const added = ["configure openai false", "test openai", "configure openai true"];
  assert.deepEqual(await save(true), ["sync-router", "select codex-cli true", ...added], "Codex answered until now, so it is the default before the new one is there");
  assert.deepEqual(await save(false), ["sync-router", "select codex-cli true", "configure openai false", "test openai"], "a wrong key gets no messages");
  assert.deepEqual(await save(true, { local: { updated_at: "2026-12-31T00:00:00Z" } }), ["sync-router", "test ollama", "select ollama true", ...added], "a model here was asked before Codex");
  assert.deepEqual(await save(true, { local: {} }), ["sync-router", "select codex-cli true", ...added], "one that was only found has answered nobody");
  assert.deepEqual(await save(true, { refuse: true }), ["sync-router", "select codex-cli true", ...added], "a refusal for another AI does not lose this key");
  assert.deepEqual(await save(false, { signedIn: false }), ["configure openai false", "test openai"]);

  const route = (provider, priority) => ({ provider, priority, model: `${provider}-model`, enabled: true });
  assert.deepEqual(await save(true, { routes: [route("gemini", 40)] }), ["select gemini gemini-model true", ...added], "OpenAI has a smaller number, but Gemini was first");
  assert.deepEqual(await save(true, { routes: [route("gemini", 1)] }), added, "the owner chose Gemini already");
  assert.deepEqual(await save(true, { routes: [route("anthropic", 20)] }), added, "one that does not work is no default");
  assert.deepEqual(await save(true, { routes: [route("codex-cli", 12), route("gemini", 40)] }), added, "JeoBts chooses among them");
  assert.deepEqual(await save(true, { routes: [route("codex-cli", 1), route("openai", 30)] }), ["configure openai true", "test openai"], "only the key is a new one");
});

test("an AI is removed with a second tap, and the page says first what stops", () => {
  for (const lang of ["en", "ko"]) {
    const state = {
      lang, pendingConfirmKey: null, providersBusy: false, isOwner: true,
      apiProviders: [{ provider: "openai", kind: "remote", available: true, configured: true, has_stored_key: true }], agents: { agents: [{ agent: "codex", display_name: "Codex CLI", logged_in: true }] },
      bots: [{ slug: "nubi", name: "Nubi", provider: "openai" }, { slug: "jeo", name: "Jeo" }], channels: [{ kind: "slack", name: "picnic", bot_slug: "nubi" }, { kind: "slack", name: "work", bot_slug: "jeo" }]
    };
    const removed = [];
    const names = ["buildProviderActions", "providerButtonText", "isRemoving", "aiLossText", "apiWorks", "connectedAis", "agentList", "aiName"];
    const { page, texts } = pageParts([...BASICS, ...names], {
      state, aiUi: { ...pageConst("aiUi"), failed: {} }, getRoomById: () => null, channelTitle: (kind, name) => `Slack #${name}`,
      renderAgentsSection: () => {}, removeApiProvider: (id) => removed.push(id), getSelectedBotObj: () => null
    }, lang);
    const button = () => page.buildProviderActions(state.apiProviders[0], "openai", false, { value: "" }).action("ai-remove:openai");
    assert.equal(button().textContent, texts.providersRemoveBtn);
    button().click();
    assert.deepEqual([removed, button().textContent, button().getAttribute("aria-describedby")], [[], texts.channelConfirmRemove, "ai-remove-loss"]);
    assert.equal(page.aiLossText(state.apiProviders[0]), `${texts.aiRemoveUsed.replace("{names}", "Nubi, Slack #picnic")} ${texts.aiRemoveKey}`);
    button().click();
    assert.deepEqual(removed, ["openai"]);
    state.agents.agents[0].logged_in = false;
    assert.equal(page.aiLossText(state.apiProviders[0]), `${texts.aiRemoveLast} ${texts.aiRemoveKey}`);
  }
});

test("the AI that is asked first is marked as the default", () => {
  const state = {
    agents: { agents: [{ agent: "codex", provider: "codex-cli", logged_in: true, installed: true }] }, apiProviders: [{ provider: "openai", kind: "remote", available: true, configured: true }],
    router: { routes: [{ provider: "openai", priority: 30, enabled: true }, { provider: "codex-cli", priority: 12, enabled: true }, { provider: "gemini", priority: 1, enabled: false }] }
  };
  const { page, texts } = pageParts([...BASICS, "aiRows", "inAiOrder", "aiName", "agentList", "apiWorks", "usedRoutes", "firstRoute", "isChosen", "paintAiState"], { state, aiUi: { ...pageConst("aiUi"), failed: {}, order: [] } });
  const said = () => page.aiRows().map((item) => {
    const word = new PageNode("span");
    page.paintAiState({ querySelector: () => word }, item);
    return word.textContent;
  });
  assert.deepEqual(said(), [texts.aiOn, texts.aiOn], "JeoBts takes the one that suits the message");
  state.router.strategy = "priority";
  assert.deepEqual(said(), [`${texts.aiOn} · ${texts.aiFirst}`, texts.aiOn], "in this order, as set in the terminal");
  state.router.strategy = "task_auto";
  state.router.routes[0].priority = 1;
  assert.deepEqual(said(), [texts.aiOn, `${texts.aiOn} · ${texts.aiFirst}`], "the owner chose it");
  Object.assign(state.router.routes[0], { priority: 30 });
  Object.assign(state.router.routes[1], { priority: 1 });
  state.agents.agents[0].logged_in = false;
  assert.deepEqual(said(), [texts.aiSignIn, texts.aiOn], "signed out, it is asked for nothing");
  state.agents.agents[0].logged_in = true;
  state.agents.agents.push({ agent: "opencode", provider: "opencode-cli", logged_in: true, installed: true, supports_chat: false });
  state.router.routes = [{ provider: "opencode-cli", priority: 0, enabled: true }, { provider: "openai", priority: 1, enabled: true }];
  assert.deepEqual(said().filter((word) => word.includes(texts.aiFirst)).length, 1);
  assert.equal(page.firstRoute().provider, "openai", "OpenCode only changes files");
  state.agents.agents.pop();
  state.router.routes = [{ provider: "openai", priority: 30, enabled: true }];
  assert.deepEqual(said(), [texts.aiOn, `${texts.aiOn} · ${texts.aiFirst}`], "there is no other");
  state.router.routes = [];
  assert.deepEqual(said(), [texts.aiOn, texts.aiOn], "nobody chose one yet");
});

test("an AI with a wrong key is not called connected, and the key does not stay in the page", async () => {
  const provider = { provider: "openai", display_name: "OpenAI", kind: "remote", available: true, configured: true };
  const state = {
    apiProviders: [provider], agents: { agents: [] }, providersBusy: false, providerDrafts: { openai: {} },
    router: { routes: [{ provider: "openai", enabled: true, priority: 30 }] }
  };
  const aiUi = { ...pageConst("aiUi"), failed: {} };
  const row = new PageNode("details");
  const field = Object.assign(row.appendChild(new PageNode("input")), { type: "password", value: " made-up-key " });
  row.querySelector = () => field;
  const toasts = [];
  const asked = [];
  const providers = { api_providers: [provider] };
  let test = { ok: true, status: 200, data: { ok: false, result: { message: "HTTP 401 from provider 'openai'" }, providers } };
  const { page, texts } = pageParts([
    ...BASICS, ...AI_CALLS
  ], {
    state, aiUi, setProvidersBusy: (doing) => { aiUi.doing = doing; }, findAiRow: () => row, showToast: (text, kind) => toasts.push([text, kind]),
    applyProvidersPayload: () => { assert.equal(field.value === " made-up-key ", false, "the new form must not take the saved key along"); },
    apiFetch: async (path, options) => { asked.push([path.split("/").pop(), aiUi.doing, options.body.api_key]); return path.endsWith("/test") ? test : { ok: true, status: 200, data: { providers } }; }
  });
  await page.configureApiProvider({ provider: "openai", api_key: "made-up-key" });
  assert.deepEqual(asked, [["configure", "save:openai", "made-up-key"], ["test", "save:openai", undefined]]);
  assert.deepEqual(page.connectedAis(), []);
  assert.deepEqual(toasts, [[texts.aiSavedOnly + texts.aiKeyRefused, "error"]]);
  test = { ok: true, status: 200, data: { ok: true, providers } };
  await page.testApiProvider("openai");
  assert.deepEqual([page.connectedAis(), toasts.at(-1)], [["OpenAI"], [`${texts.providersToastTestOk}OpenAI`, "success"]]);
  aiUi.failed.openai = "HTTP 401";
  await page.removeApiProvider("openai");
  assert.deepEqual({ ...aiUi.failed }, {}, "a new key starts anew");
  const noVariable = texts.aiNoVariable.replace("{name}", "MY_KEY");
  for (const [said, shown] of [["missing API key env MY_KEY", noVariable], ["missing stored key or env MY_KEY", noVariable], ["ollama configured but unreachable", texts.aiNoAnswer], ["disabled", "disabled"]]) assert.equal(page.aiTrouble(said), shown);
});

test("only the button that was pressed says that it works", () => {
  const state = {};
  const box = new PageNode("div");
  const words = {};
  const aiUi = { ...pageConst("aiUi") };
  const { page, texts } = pageParts([...BASICS, "setProvidersBusy", "providerButtonText", "isRemoving"], { state, aiUi, dom: { agentsRouterSection: box } });
  for (const id of ["openai", "gemini"]) {
    for (const name of ["save", "remove", "primary"]) {
      const button = words[`${name}:${id}`] = box.appendChild(new PageNode("button"));
      button.setAttribute("data-provider-action", name);
      button.closest = () => ({ getAttribute: () => id });
      button.textContent = name;
    }
  }
  const said = () => Object.values(words).map((button) => button.textContent);
  page.setProvidersBusy("save:openai");
  assert.deepEqual(said(), [texts.providersSaving, texts.providersRemoveBtn, "primary", texts.providersSaveBtn, texts.providersRemoveBtn, "primary"]);
  assert.ok(Object.values(words).every((button) => button.disabled) && state.providersBusy);
  page.setProvidersBusy("");
  assert.ok(Object.values(words).every((button) => !button.disabled) && !state.providersBusy);
  assert.equal(words["save:openai"].textContent, texts.providersSaveBtn);
});

test("a key file that cannot be read is told on top of the page, also after Look again", async () => {
  const state = { agentsBusy: false, agents: { agents: [] } };
  const applied = [];
  const toasts = [];
  let open = true;
  const { page } = pageParts([...BASICS, "refreshAgents", "takeProvidersError"], {
    state, aiUi: { lost: false }, applyProvidersPayload: (data) => applied.push(data), isPage: (name) => open && name === "ai", showToast: (text) => toasts.push(text), extractErrMsg: (data) => (data ? data.error : "no network"),
    apiFetch: async () => ({ ok: false, status: 500, data: { error: "broken", vault_error: "line 1", oauth_agents: [] } })
  });
  await page.refreshAgents();
  assert.deepEqual([applied.length, applied[0].vault_error, applied[0].api_providers.length], [1, "line 1", 0]);
  state.agents = null;
  page.takeProvidersError({ ok: false, status: 0, data: null });
  assert.equal(applied.length, 1, "no answer says nothing about the key file");
  assert.deepEqual(toasts, ["broken", "no network"]);
  open = false;
  page.takeProvidersError({ ok: false, status: 0, data: null });
  assert.equal(toasts.length, 2, "the line at the top says already that the connection is lost");
});

test("Look again names the AI that can answer now, or says that there is none", async () => {
  const state = { isOwner: true, agentsBusy: false, agents: { agents: [] }, apiProviders: [] };
  const toasts = [];
  let found = [];
  const { page, texts } = pageParts([...BASICS, "refreshAgents", "connectedAis", "agentList", "apiWorks", "aiName"], {
    state, aiUi: { failed: {}, doing: "" }, showToast: (text, kind) => toasts.push([text, kind]),
    applyProvidersPayload: (data) => { state.agents = { agents: data.oauth_agents }; },
    apiFetch: async () => ({ ok: true, status: 200, data: { oauth_agents: found } })
  });
  await page.refreshAgents();
  assert.deepEqual(toasts.pop(), [texts.aiStart, "warn"]);
  state.isOwner = false;
  await page.refreshAgents();
  assert.deepEqual(toasts.pop(), [texts.noAiPhone, "warn"], "a paired phone has no steps to follow");
  found = [{ agent: "codex", display_name: "OpenAI Codex CLI", logged_in: true }, { agent: "claude", display_name: "Claude Code CLI", logged_in: false }];
  await page.refreshAgents();
  assert.deepEqual(toasts.pop(), ["Connected: OpenAI Codex", "success"]);
});

test("using all connected AIs is told as done only if there is one", async () => {
  const state = { agentsBusy: false, agents: { agents: [{ agent: "codex", logged_in: false }] }, apiProviders: [], router: null };
  const toasts = [];
  let routes = [];
  const { page, texts } = pageParts([...BASICS, "syncAgentsRouter", "usedRoutes", "apiWorks", "isRouted", "connectedAis", "agentList", "aiName"], {
    state, aiUi: { failed: {} }, showToast: (text, kind) => toasts.push([text, kind]),
    apiFetch: async () => ({ ok: true, status: 200, data: { router: { routes } } })
  });
  await page.syncAgentsRouter();
  assert.deepEqual(toasts.pop(), [texts.aiStart, "warn"]);
  routes = [{ provider: "codex-cli", enabled: true, priority: 10 }];
  await page.syncAgentsRouter();
  assert.deepEqual(toasts.pop(), [texts.aiStart, "warn"], "the list is from before, but Codex is signed out now");
  state.agents.agents[0].logged_in = true;
  await page.syncAgentsRouter();
  assert.deepEqual(toasts.pop(), [texts.agentsToastSynced, "success"]);
});

test("Settings says nothing about what the server has not told yet, and nothing false", () => {
  const state = { agents: null, apiProviders: [], providersVaultError: null, executor: null };
  const teamUi = { live: null, base: null };
  let dirtyBot = false;
  const { page, texts } = pageParts([...BASICS, "aiState", "teamState", "runState", "jevState", "jevModeName", "jevExceptions", "connectedAis", "agentList", "apiWorks", "aiName"], {
    state, teamUi, aiUi: { failed: {} }, isTeamDirty: () => false, isAnyBotDirty: () => dirtyBot, ON_ITS_WAY: pageConst("ON_ITS_WAY")
  });
  assert.deepEqual([page.aiState(), page.teamState(), page.runState(), page.jevState({})], ["", "\u2026", "", ""]);
  // While it is on its way the place is held, so the arrow and the names do not jump.
  state.providersInFlight = Promise.resolve();
  assert.equal(page.aiState(), "\u2026");
  state.providersInFlight = null;
  teamUi.live = { enabled: true, host_slug: "jeo" };
  assert.equal(page.teamState(), "\u2026", "on, but how many bots is not known yet");
  teamUi.loadError = "The disk is full";
  assert.equal(page.teamState(), texts.setOn);
  teamUi.loadError = null;
  Object.assign(state, { agents: { agents: [] }, executor: { enabled: false } });
  teamUi.live = { enabled: false };
  assert.deepEqual([page.aiState(), page.teamState(), page.runState(), page.jevState({ jev: { mode: "off" } })], [texts.setAiNone, texts.setOff, texts.setWatching, texts.setOff]);
  dirtyBot = true;
  assert.equal(page.teamState(), texts.notSaved, "what was changed in the editor of a bot waits behind this row");
  state.providersVaultError = "broken";
  assert.equal(page.aiState(), texts.setLookAt);
  assert.equal(page.jevState({ jev: { mode: "off", config_error: "broken" } }), texts.setLookAt);
  assert.equal(page.jevState({ jev: { mode: "off", op_modes: { review: "off" } } }), texts.setOff);
  assert.equal(page.jevState({ jev: { mode: "off", op_modes: { review: "enforce" } } }), texts.setJevExcept.replace("{mode}", texts.setOff));
});

test("a page for experts can be about another bot than the chat, until another chat is opened", async () => {
  const state = { selectedBot: "jeo", evolve: { bot: "jeo" }, evolveInFlight: null };
  const asked = [];
  const { page } = pageParts(["isPicked", "evolveBot", "evolveShown", "evolveTrouble", "isEvolveLoading", "showEvolveOf", "openEvolve", "openSkills", "waitingSkills", "loadPick", "safeStr"], {
    state, evolvePick: { bot: "", base: "", data: null, error: "", loading: false, at: 0, seq: 0 }, evolveError: "",
    apiFetch: async (path) => { asked.push(path); return { ok: true, status: 200, data: { bot: "nubi" } }; }
  });
  assert.deepEqual([page.evolveBot(), page.evolveShown()], ["jeo", state.evolve]);
  page.showEvolveOf("nubi");
  assert.deepEqual([page.evolveBot(), page.evolveShown(), page.isEvolveLoading()], ["nubi", null, true], "nothing of the other bot is shown meanwhile");
  await new Promise(setImmediate);
  assert.deepEqual([asked, page.evolveShown().bot, state.selectedBot], [["/api/ui/evolve/overview?bot=nubi"], "nubi", "jeo"]);
  state.selectedBot = "tok";
  assert.equal(page.evolveBot(), "tok");
  state.selectedBot = "jeo";
  page.openEvolve();
  assert.equal(page.evolveBot(), "jeo", "opened again it is about the bot of the chat");
  const opened = (waiting, bot) => { state.evolve.skills = { waiting: waiting.map((slug) => ({ bot_slug: slug, name: "short" })) }; page.openSkills(bot); return page.evolveBot(); };
  assert.deepEqual([opened([]), opened(["nubi", "jeo"]), opened(["nubi"]), opened(["tok", "nubi"], "nubi"), opened([], "jeo")], ["jeo", "jeo", "nubi", "nubi", "jeo"], "the page of skills begins where one waits");
});

test("no JEV mode is shown as chosen as long as nobody knows it", () => {
  const state = { jevModeBusy: false };
  const { page, texts } = pageParts([...BASICS, "buildJevMode", "jevModeName", "jevAskName", "holdFocus", "makeFacts"], { state, I18N: { en: pageParts([], {}).texts }, document: pageDocument(), JEV_MODES: pageConst("JEV_MODES"), explain: () => new PageNode("p") });
  const pressed = (mode) => page.buildJevMode(mode, [], "").querySelectorAll("[data-jev-mode]").filter((b) => b.getAttribute("aria-pressed") === "true").map((b) => b.textContent);
  assert.deepEqual([pressed(""), pressed("shadow")], [[], [texts.setShadow]]);
  assert.ok(page.buildJevMode("shadow", [], "").textContent.includes(texts.jevIsShadow));
  const own = page.buildJevMode("off", [["route-skills", "enforce"], ["new-question", "shadow"]], "").textContent;
  assert.ok(own.includes(texts.jevExcept) && own.includes(`${texts.jevAsk_route_skills}${texts.setEnforce}`), "what has a mode of its own is named");
  assert.ok(own.includes(`new-question${texts.setShadow}`), "one that nobody named yet stays as it is");
  assert.ok(page.buildJevMode("", [], "line 3").textContent.endsWith(`${texts.jevUnread}line 3`));
});

/* The pages for experts, drawn with made-up answers of the server. */
const EXPERT = [
  ...BASICS, "makeDetails", "tipWord", "makeDetailBlock", "hashOrNothing", "makeFacts", "makeFold", "knownText", "toneLine", "unique", "formatBytes", "holdFocus",
  "buildSkillList", "buildSkillDetails", "signedPercent", "stateName", "stateNamed", "wentBackTo", "buildSnapshotRow", "buildViolations", "buildMemoryState", "buildMemoryDetails",
  "buildEventRow", "buildEventList", "buildJevAnswer", "jevSaid", "buildBreakers", "buildDecisions", "buildReceipts", "jevAskName", "stopWhy", "buildStops", "buildScreenDetails"
];
function expertPage(lang) {
  const parts = pageParts(EXPERT, {
    ...lists(), I18N: { en: pageParts([], {}).texts }, state: { lang, expandedHashes: new Set(), evolveBusy: new Set(), pendingRollbackConfirmKey: null },
    withTip: (node, _name, tip) => { node.setAttribute("tip", tip); return node; }, makeHashPill: (hash) => Object.assign(new PageNode("button"), { text: hash.slice(0, 8) }),
    teamUi: { open: new Set() }, JEV_TONES: pageConst("JEV_TONES"), JEV_GATES: pageConst("JEV_GATES"), chatTime: (at) => (at ? "17:10" : "")
  }, lang);
  return parts;
}
/* What is read without opening a fold. */
const openText = (node) => (node.tag === "details" ? node.children[0].textContent : node.children.length === 0 ? node.textContent : node.children.map(openText).join(" "));

test("the pages for experts speak plainly, and what only the program knows is in a closed fold", () => {
  const SKILL = { name: "Kurz", description: "Tok", state: "active", origin: "auto_learned", revision: 2, decayed_score_milli: 910, content_sha256: "ab".repeat(32) };
  const SAVED = [{ version: 4, label: "rollback-to-v2-0a1b2c3d" }, { version: 2, label: "" }, { version: 1, label: "v1-bootstrap" }];
  const RAW = /_|\b(P[0-2]|SHA|D3|CUA|opt|tier|drift|blocked|[0-9a-f]{8})\b/i;
  for (const lang of ["en", "ko"]) {
    const { page, texts } = expertPage(lang);
    const said = [
      page.buildSkillList([SKILL]), page.buildSkillDetails([SKILL], {}),
      page.buildMemoryState({ entities: 18, relations: 13 }, false, 0), page.buildMemoryState({ entities: 0 }, true, 91),
      page.buildViolations([{ kind: "required_provenance", detail: "rel-1" }, { kind: "required_provenance", detail: "rel-2" }]),
      page.buildMemoryDetails({ active_types: 8, violations: [] }, {}, [{ kind: "domain_range", detail: "rel-3" }], [{ version: 1, label: "v1-bootstrap", conservative_verdict: "unchecked" }]),
      ...SAVED.map((snap) => page.buildSnapshotRow(snap, SAVED, "jeo")),
      page.buildJevAnswer("evaluate-run", { verdict: "needswork", backend: "local_qev_gateway", lane: "P2", latency_ms: 38 }, "x"),
      page.buildBreakers([{ backend: "local_direct_llama", state: "half_open", consecutive_failures: 3 }]),
      page.buildStops([{ action: "double_click", stage: "opt_in", tier: "blocked", reason: "browser/CUA execution is disabled by default (opt-in required)", created_at: "x" }], true),
      page.buildScreenDetails({}, [{ action: "click", stage: "opt_in", tier: "blocked", reason: "opt-in required", receipt_sha256: "cd".repeat(32) }])
    ].map(openText);
    for (const text of said) {
      assert.doesNotMatch(text, RAW, `${lang}: ${text}`);
      if (lang === "ko") assert.doesNotMatch(text.replace(/JEV|Kurz|Tok|Llama|ms/g, ""), /[A-Za-z]/, text);
    }
    assert.ok(said[4].includes(texts.evOddMany.replace("{text}", texts.evOdd_required_provenance).replace("{n}", 2)), "the same problem is said once");
    const second = texts.evStateNumber.replace("{n}", 2);
    assert.ok(said[6].includes(texts.evStateBack.replace("{name}", second)) && said[7].includes(second) && said[8].includes(texts.evStateStart));
    assert.equal(page.stateNamed(4, SAVED), second, "one that went back is the other one");
    // The words of the program are not gone, and each one is explained.
    const fold = page.buildScreenDetails({}, [{ action: "click", stage: "opt_in", tier: "blocked", reason: "opt-in required", receipt_sha256: "cd".repeat(32) }]);
    assert.ok(!fold.open);
    for (const word of ["opt_in", "blocked", "opt-in required", "cdcdcdcd"]) assert.ok(fold.textContent.includes(word), word);
    const tips = fold.all((n) => n.getAttribute?.("tip")).map((n) => n.getAttribute("tip"));
    assert.ok(tips.includes("evTipStage") && tips.includes("evTipTier"), tips.join());
  }
});

test("a skill can be read whole before the yes, and the yes is only for that text", async () => {
  const rec = { bot_slug: "memo", name: "mail list", content_sha256: "aa", confirm_intent: "promote_to_active", quarantine_batch_id: "q1" };
  const card = { record: rec, inspection: { on_disk_sha256: "aa" }, can_approve_promote: true };
  const file = (name, text, more) => ({ name, text, is_text: true, hidden: false, masked: false, ...more });
  const whole = { on_disk_sha256: "aa", too_long: false, files: [file("SKILL.md", "# Mail\n<b>Be</b> kind\n[line left out]\n", { masked: true }), file("more/a.md", "Be brief", { hidden: true }), file("x.png", "", { is_text: false })] };
  for (const lang of ["en", "ko"]) {
    const state = { lang, isOwner: true, evolveBusy: new Set(), evolveOwnerChecks: new Map() };
    const skillTexts = new Map();
    const asked = [];
    let again = 0;
    let answer = null;
    const { page, texts } = pageParts([
      ...BASICS, "holdFocus", "makeOwnerCheck", "nameControl", "dropOldChecks", "decisionPrefix", "restorePrefix", "loadSkillText", "isSkillChanged", "buildSkillFile", "buildSkillText", "makeFold",
      "buildPendingSkill", "buildSetAsideSkill"
    ], {
      document: pageDocument(), state, skillTexts, teamUi: { open: new Set() }, loadEvolveAgain: () => { again += 1; }, extractErrMsg: (data) => data.error,
      apiFetch: async (path) => { asked.push(path); return answer; }
    }, lang);
    const waits = () => page.buildPendingSkill(card);
    const aside = () => page.buildSetAsideSkill(card);
    const foldOf = (node) => node.querySelector("details");
    const open = async (build, res) => {
      answer = { ok: true, status: 200, data: res, ...(res.error ? { ok: false, status: 500 } : {}) };
      const fold = foldOf(build());
      fold.open = true;
      fold.dispatchEvent({ type: "toggle" });
      assert.ok(foldOf(build()).textContent.endsWith(texts.detLoading));
      await new Promise(setImmediate);
      return build();
    };
    const shut = (node) => { foldOf(node).open = false; foldOf(node).dispatchEvent({ type: "toggle" }); };

    let node = waits();
    const parts = node.children.map((child) => child.tag);
    assert.ok(parts.indexOf("details") >= 0 && parts.indexOf("details") < parts.indexOf("label"), "the text stands before the tick");
    assert.equal(asked.length, 0, "nothing is loaded before it is opened");

    node = await open(waits, whole);
    assert.deepEqual(asked, ["/api/ui/evolve/skills/text?bot=memo&skill=mail%20list"]);
    const box = node.querySelector(".ev-text");
    assert.deepEqual(node.querySelectorAll(".ev-file-text").map((n) => n.textContent), [whole.files[0].text, "Be brief"], "as text, with its lines");
    assert.deepEqual([box.tabIndex, box.getAttribute("role")], [0, "region"], "the keys can scroll it");
    for (const said of ["skillReadHidden", "skillReadMasked", "skillReadNoText"]) assert.equal(box.textContent.split(texts[said]).length, 2, said);
    assert.deepEqual([node.action("skill-approve:mail list").disabled, again], [false, 0]);
    shut(node);
    assert.equal(skillTexts.size, 0, "opened again it is asked for anew");

    // The file is another one now: its text is shown, and there is no yes for it.
    node = await open(waits, { ...whole, on_disk_sha256: "bb" });
    assert.ok(node.textContent.includes(texts.evolveHashMismatch) && node.textContent.includes("Be brief"));
    assert.deepEqual([node.action("skill-approve:mail list").disabled, node.action("skill-reject:mail list").disabled, again], [true, false, 1]);
    shut(node);
    node = await open(aside, { ...whole, on_disk_sha256: "bb" });
    assert.ok(node.action("skill-restore:q1:mail list").disabled && node.textContent.includes(texts.evolveHashMismatch));
    shut(node);
    // One that shall go for good: the note is there, and the yes stays.
    Object.assign(card, { can_approve_retire: true, record: { ...rec, confirm_intent: "permanent_retire" } });
    node = await open(waits, { ...whole, on_disk_sha256: "bb" });
    assert.ok(node.textContent.includes(texts.evolveHashMismatch) && !node.action("skill-approve:mail list").disabled);
    card.can_approve_retire = false;
    assert.ok(waits().action("skill-approve:mail list").disabled, "too early");
    card.record = rec;
    shut(node);
    assert.ok(!aside().action("skill-restore:q1:mail list").disabled);

    node = await open(waits, { on_disk_sha256: "aa", too_long: true, files: [] });
    assert.ok(foldOf(node).textContent.endsWith(texts.skillReadLong));
    shut(node);
    node = await open(waits, { on_disk_sha256: null, too_long: false, files: [] });
    assert.ok(foldOf(node).textContent.endsWith(texts.skillReadGone) && !node.textContent.includes(texts.evolveHashMismatch));
    shut(node);
    node = await open(waits, { error: "The disk is full" });
    assert.ok(foldOf(node).textContent.includes("The disk is full"));
    answer = { ok: true, status: 200, data: whole };
    node.action("skill-text-again:decision:memo:mail list:aa").click();
    await new Promise(setImmediate);
    assert.ok(waits().textContent.includes("Be brief"));

    state.isOwner = false;
    assert.deepEqual([foldOf(waits()), foldOf(aside())], [null, null], "a paired phone does not get the text");
  }
});

test("an answer of JEV says what it said about the work, and never that somebody is asked when nobody is", () => {
  const { page, texts } = expertPage("en");
  const words = (op, more, receipts = []) => page.buildDecisions([{ op, backend: "api", ...more }], receipts).all((n) => /^badge /.test(n.className ?? "")).map((n) => n.textContent);
  assert.deepEqual(words("gate-tool", { verdict: "needs_confirm" }), [texts.evSaid_needs_confirm]);
  assert.deepEqual(words("evaluate-run", { verdict: "needs_confirm" }), [], "the program notes this word for every question");
  assert.deepEqual(words("route-skills", { verdict: "unavailable" }), [texts.evSaid_unavailable]);
  const receipt = { action: "evaluate-run", detail: { verdict: "pass", receipt_sha256: "f5" } };
  assert.deepEqual(words("evaluate-run", { verdict: "needs_confirm", receipt_sha256: "f5" }, [receipt]), [texts.evSaid_pass], "the receipt knows more");
});

test("a step on the screen that was stopped says why, and not once more what stands above it", () => {
  const { page, texts } = expertPage("en");
  const why = (entry, enabled = true) => page.buildStops([{ action: "click", ...entry }], enabled).all((n) => n.className === "ev-about").map((n) => n.textContent);
  assert.deepEqual(why({ stage: "opt_in" }, false), []);
  assert.deepEqual(why({ stage: "opt_in" }), [texts.evWhy_opt_in]);
  assert.deepEqual(why({ stage: "risk_policy", needs_confirm: true }), [texts.evWhyAsk]);
  assert.deepEqual(why({ stage: "tool_gate", reason: "action 'drag' is not in allowed_actions" }), [texts.evWhyNotListed]);
  assert.deepEqual(why({ stage: "tool_gate", reason: "action rate budget exceeded" }), [texts.evWhyTooFast]);
  assert.deepEqual(why({ stage: "tool_gate", reason: "agent may not" }), [texts.evWhy_tool_gate]);
  assert.deepEqual(why({ stage: "new_gate", reason: "The new gate said no" }), ["The new gate said no"], "a reason nobody named yet stays as it is");
});

test("one part of the page alone brings the live connection back", () => {
  const app = asset("app.js");
  assert.deepEqual([...app.matchAll(/addEventListener\("online", (.*?)\);?\n/g)].map((found) => found[1]), ["connectNow"]);
  assert.doesNotMatch(app, /sseForbidden|sseAttempt/);
});

test("a page is not drawn again under a finger that presses a button of it", () => {
  let drawn = 0;
  const node = new FakeNode("section");
  const button = node.appendChild(new FakeNode("button"));
  const state = { page: "activity", dirty: { tasks: true }, pressedTarget: button };
  const { page } = pageParts(["renderPage"], {
    state, PAGES: { activity: { node: "view-tasks", marks: ["tasks"], draw: () => { drawn += 1; } } }, byId: () => node, topLayer: () => ({}),
    isComposingInside: () => false, holdsBubble: () => false
  });
  page.renderPage({ tasks: true });
  assert.deepEqual([drawn, state.dirty.page], [0, true], "it waits");
  state.pressedTarget = null;
  page.renderPage({});
  assert.deepEqual([drawn, state.dirty.page, state.dirty.tasks], [1, false, false]);
});

test("a model that was chosen for an account and not saved stays when the page is drawn again", () => {
  const state = { agentPicks: {} };
  const { page } = pageParts(["keepPick", "clearPicks"], { state });
  const list = (...values) => Object.assign(new FakeNode("select"), { options: values.map((value) => ({ value })), value: values[0] });
  const first = list("gpt-a", "gpt-b");
  page.keepPick(first, "codex:model");
  first.value = "gpt-b";
  first.listeners.change();
  const drawnAgain = list("gpt-a", "gpt-b");
  page.keepPick(drawnAgain, "codex:model");
  assert.equal(drawnAgain.value, "gpt-b");
  const without = list("gpt-a");
  page.keepPick(without, "codex:model");
  assert.equal(without.value, "gpt-a", "a model that is gone is not chosen");
  page.clearPicks("codex");
  assert.deepEqual(Object.keys(state.agentPicks), []);
});

test("signing out leaves nothing that was typed", () => {
  const field = (value) => Object.assign(new FakeNode("input"), { value, checked: true });
  let resets = 0;
  const dom = { popupBody: { querySelectorAll: (rule) => (rule === "form" ? [{ reset: () => { resets += 1; } }] : []) }, agentsRouterSection: new FakeNode("div") };
  for (const name of ["promptInput", "listSearch", "taskSearchInput", "codingWorkspaceInput", "customPinnedInput", "requireConfirmCheckbox"]) dom[name] = field("secret");
  dom.agentsRouterSection.appendChild(field("a key"));
  const { page } = pageParts(["clearFields", "clearNode"], { dom });
  page.clearFields();
  assert.deepEqual([resets, dom.agentsRouterSection.children.length, dom.requireConfirmCheckbox.checked], [1, 0, false]);
  assert.deepEqual(["promptInput", "listSearch", "taskSearchInput", "codingWorkspaceInput", "customPinnedInput"].filter((name) => dom[name].value), []);
});
