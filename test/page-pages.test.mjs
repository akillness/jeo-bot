// The other pages: activity, details, settings, AI accounts, skills and memory.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { BASICS, HANGUL, asset, pageParts } from "./page-parts.mjs";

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
