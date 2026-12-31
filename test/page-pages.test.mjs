// The other pages: activity, details, settings, AI accounts, skills and memory.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { BASICS, FakeNode, HANGUL, asset, pageParts } from "./page-parts.mjs";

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

test("live data changes only the row of the task it is about", () => {
  const tasks = [3, 2, 1].map((id) => ({ id, bot_slug: "nubi", state: "running", title: `Task ${id}`, prompt: "", created_at: "2026-01-01T00:00:00Z" }));
  const state = { lang: "en", tasksById: new Map(tasks.map((task) => [task.id, task])), searchQuery: "", filter: "all", pendingCancel: new Set(), counts: {} };
  const dom = { taskList: new FakeNode("div"), tasksKpiBar: new FakeNode("div"), taskTotalPill: new FakeNode("span") };
  const { page, texts } = pageParts([
    ...BASICS, "renderTaskRowsOnly", "taskRowTexts", "taskRowSig", "buildTaskRow", "renderTasksKpiBar", "matchesFilter", "matchesSearch", "reconcileChildren",
    "taskTitle", "isTeamTask", "isTerminalState"
  ], {
    state, dom, renderedSigs: new WeakMap(), captureActionFocus: () => () => {}, getSortedTasks: () => tasks, findBot: () => ({ name: "Nubi" }),
    truncate: (text) => text, routeBadgeText: () => "", thinkingBadgeText: () => "", formatLatency: () => "", formatTimestamp: () => "now"
  });
  page.renderTaskRowsOnly();
  const before = [...dom.taskList.children];
  assert.equal(before.length, 3);
  tasks[1].state = "done";
  page.renderTaskRowsOnly();
  assert.deepEqual(dom.taskList.children.map((row, at) => row === before[at]), [true, false, true]);
  assert.equal(dom.taskList.children[1].action("task-cancel:2"), undefined, "nothing to cancel any more");
  state.searchQuery = "nothing like that";
  page.renderTaskRowsOnly();
  assert.equal(dom.taskList.textContent, texts.emptyTasks);

  Object.assign(state.counts, { queued: 0, running: 3, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 });
  page.renderTasksKpiBar();
  const filters = [...dom.tasksKpiBar.children];
  state.counts.failed = 1;
  page.renderTasksKpiBar();
  assert.deepEqual(filters.flatMap((node, at) => (node === dom.tasksKpiBar.children[at] ? [] : [at])), [0, 5], "only the numbers that changed");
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
