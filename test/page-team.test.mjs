// The team, its runs and the bot editor.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { asset, BASICS, FakeNode, pageConst, pageParts } from "./page-parts.mjs";

test("a member that may change files but cannot leads to the missing setting", () => {
  const { page } = pageParts(["safeStr", "missingForCode"], {});
  assert.equal(page.missingForCode(true, "none"), "both");
  assert.equal(page.missingForCode(true, undefined), "access");
  assert.equal(page.missingForCode(true, "gone"), "access", "the folder comes after the access");
  assert.equal(page.missingForCode(false, "none"), "folder");
  assert.equal(page.missingForCode(false, "gone"), "gone");
  assert.equal(page.missingForCode(false, undefined), "");
  assert.equal(page.missingForCode(false, null), "");

  const opened = [];
  const world = (access, gap, isOwner = true) => ({
    state: { lang: "en", isOwner },
    teamUi: { page: { workers: [], templates: [], no_coding_folder: gap ? { dalkak: gap } : {} } },
    openBotEditor: (...args) => opened.push(args),
    editMember: (_slug, edit) => edit(worker),
    findBot: () => ({ access_mode: access }),
    makeSwitch: (action, _label, _hint, _on, change) => {
      const node = new FakeNode("switch");
      node.setAttribute("data-action", action);
      node.change = change;
      return node;
    },
    TEAM_MAX: {}
  });
  const worker = { slug: "dalkak", skills: [], enabled: true, allow_coding: false, title: "", use_when: "", avoid_when: "" };
  const member = (...args) => pageParts([...BASICS, "missingForCode", "buildMember"], world(...args));
  for (const [access, gap, field] of [
    ["readonly", "none", "access_mode"],
    ["readonly", null, "access_mode"],
    ["workspace", "none", "coding_workspace"],
    ["workspace", "gone", "coding_workspace"],
    ["workspace", null, null]
  ]) {
    worker.allow_coding = false;
    member(access, gap).page.buildMember(worker).action("member:dalkak:code").change(true);
    assert.equal(worker.allow_coding, true);
    assert.deepEqual(opened.splice(0), field ? [["dalkak", field, true]] : []);
  }

  // A paired device may not change a bot: it is told so at the switch, and no editor opens.
  worker.allow_coding = true;
  const { page: phone, texts } = member("readonly", "none", false);
  const card = phone.buildMember(worker);
  card.action("member:dalkak:code").change(true);
  assert.deepEqual(opened, []);
  assert.equal(card.action("member:dalkak:access"), undefined);
  assert.ok(card.textContent.includes(texts.teamSetUpThere));
  assert.ok(member("readonly", "none").page.buildMember(worker).action("member:dalkak:access"));
});

test("the editor names a stored project folder that is gone", () => {
  const editor = (folders, coding) => {
    const saved = { workspace: "~/notes", coding_workspace: coding, access_mode: "worktree-write" };
    const body = new FakeNode("div");
    const { page, texts } = pageParts([...BASICS, "buildFolderFields", "makeField", "addName", "describeControl", "explain", "infoDot", "staysVisible", "markField"], {
      bubbleCount: 0, hasPopover: () => true, STAYS: pageConst("STAYS"), STAYS_LIKE: pageConst("STAYS_LIKE"),
      botEditor: { slug: "dalkak", saved, draft: { ...saved }, detail: { folders }, refused: null },
      makeText: (action, value) => {
        const input = new FakeNode("input");
        Object.assign(input, { name: action, value });
        input.setAttribute("data-action", action);
        return input;
      }
    });
    page.buildFolderFields(body);
    return { body, texts, field: body.action("bot-edit:coding_workspace") };
  };
  const fine = { workspace: null, coding_workspace: null };
  const gone = editor({ gap: "gone", problems: { ...fine, coding_workspace: "missing" } }, "~/projects/app");
  assert.equal(gone.field.getAttribute("aria-invalid"), "true");
  assert.ok(gone.body.textContent.includes(gone.texts.botEditFolder_gone));
  const file = editor({ gap: "gone", problems: { ...fine, coding_workspace: "not_a_folder" } }, "~/projects/app");
  assert.ok(file.body.textContent.includes(file.texts.botEditFolder_not_a_folder));

  const starter = editor({ gap: "none", problems: fine }, "");
  assert.equal(starter.field.getAttribute("aria-invalid"), null, "nothing is wrong, it is only empty");
  assert.ok(starter.body.textContent.includes(starter.texts.botEditCodeFolderNeeded));
});

test("a slow save of one bot leaves the edits of another bot alone", async () => {
  const answers = [];
  const toasts = [];
  const nodes = {};
  const botEditor = { slug: "", saved: null, draft: null, detail: null, refused: null, saving: false, seq: 0, kept: new Map() };
  const state = { authenticated: true, bots: [], isOwner: true, page: "botedit" };
  let back = 0;
  const { page, texts } = pageParts([
    ...BASICS, "saveBotEditor", "showSaveError", "keepBotEdits", "isBotEditorDirty", "hasBotEdits", "renderEditorBar",
    "showEditorError", "cloneJson", "stableJson", "isRecord"
  ], {
    botEditor, state, popup: { asked: null }, byId: (id) => Object.assign(nodes[id] ??= new FakeNode("div"), { scrollIntoView() {} }), TEAM_I18N: { en: {} },
    apiFetch: (path, options) => new Promise((done) => answers.push({ path, body: options.body, done })),
    isPage: (name) => state.page === name, backPopup: () => { back += 1; }, showToast: (text, kind) => toasts.push([kind, text]),
    botName: (slug) => slug, extractErrMsg: (data) => data.error
  });
  const edit = (slug, name) => {
    const waits = page.keepBotEdits(slug);
    if (!waits) Object.assign(botEditor, { saved: { name: slug }, detail: {} });
    botEditor.draft = { name };
    return waits;
  };

  edit("nubi", "Nubi 2");
  const first = page.saveBotEditor();
  edit("pixel", "Pixel 2");
  answers.shift().done({ ok: true, status: 200, data: {} });
  await first;
  assert.deepEqual([botEditor.slug, botEditor.draft.name, back], ["pixel", "Pixel 2", 0], "the editor of the other bot stays");
  assert.equal(page.hasBotEdits("nubi"), false, "what was saved does not wait any more");
  assert.deepEqual(toasts.splice(0), [["success", texts.botEditSaved]]);

  // Refused: the edits wait at their own bot, and the message says whose they are.
  const second = page.saveBotEditor();
  assert.equal(edit("nubi", "Nubi 3"), false);
  answers.shift().done({ ok: false, status: 400, data: { error: "too long", field: "name", reason: "long" } });
  await second;
  assert.deepEqual(toasts.splice(0), [["error", "pixel: too long"]]);
  assert.equal(nodes["bot-editor-error"].textContent, "", "not in the editor of the other bot");
  assert.equal(page.keepBotEdits("pixel"), true);
  assert.deepEqual([botEditor.draft.name, botEditor.saving, botEditor.refused.text], ["Pixel 2", false, "too long"]);

  // Back at the same bot while it is saved: it can not be sent twice, and later edits stay unsaved.
  const third = page.saveBotEditor();
  page.keepBotEdits("nubi");
  page.keepBotEdits("pixel");
  assert.equal(botEditor.saving, true);
  botEditor.draft.name = "Pixel 3";
  answers.shift().done({ ok: true, status: 200, data: {} });
  await third;
  assert.deepEqual([botEditor.saved.name, botEditor.draft.name, botEditor.saving, back], ["Pixel 2", "Pixel 3", false, 0]);

  const fourth = page.saveBotEditor();
  answers.shift().done({ ok: true, status: 200, data: {} });
  await fourth;
  assert.deepEqual([botEditor.slug, back], ["", 1], "saved and still open: one step back");
  assert.equal(page.hasBotEdits("nubi"), true);
});

test("a bot that may change files now is saved with the next step", async () => {
  const toasts = [];
  const botEditor = { saving: false, kept: new Map() };
  const state = { authenticated: true, bots: [{ slug: "nubi", access_mode: "readonly" }, { slug: "memo", access_mode: "worktree-write" }] };
  const { page, texts } = pageParts([...BASICS, "saveBotEditor", "findBot", "cloneJson", "stableJson", "isRecord"], {
    botEditor, state, isBotEditorDirty: () => true, isPage: () => false, showToast: (text) => toasts.push(text),
    apiFetch: async (path, { body }) => ({ ok: true, status: 200, data: { bot: { ...state.bots.find((b) => path.includes(b.slug)), ...body } } })
  });
  const save = async (slug, saved, draft) => {
    Object.assign(botEditor, { slug, saved, draft, detail: {} });
    await page.saveBotEditor();
    return toasts.pop();
  };
  const next = texts.botEditSavedFiles.replace("{name}", texts.plusFiles);
  assert.equal(await save("nubi", { access_mode: "readonly" }, { access_mode: "worktree-write" }), next);
  assert.match(next, /Change files in a project/);
  assert.equal(await save("nubi", { name: "Nubi" }, { name: "Nubi 2" }), texts.botEditSaved);
  assert.equal(await save("memo", { access_mode: "worktree-write" }, { access_mode: "readonly" }), texts.botEditSaved);
});

test("why the bots of a run were picked is in one closed fold, and only what went another way stands at the part", () => {
  const route = (more) => ({ source: "skills", detail: "nubi matches 'compare'", candidates: [], flags: [], jev: null, ...more });
  const names = [
    "buildRunCard", "buildRunItem", "buildWhyFold", "runFacts", "checkOf", "isJevSetUp", "makeFacts", "makeFold", "teamWhy", "pickNotes", "askedAwayText", "askedAway",
    "movedText", "gateText", "gatePartsText", "bestAway", "reasonText", "reasonInText", "atBot", "matchedWords", "quoteWords", "pickText", "asPercent"
  ];
  const { page, texts: words } = runWorld(names, { TEAM_FIT_MIN: 0.3, PICK_NOTES: pageConst("PICK_NOTES"), botName: (slug) => slug });
  const card = (run) => page.buildRunCard(run, "page");
  const fold = (node) => node.all((n) => n.tag === "details" && /team-why-fold/.test(n.className))[0];
  const picked = card(work("a", "done", [part(1, "done", { route: route({}) })]));
  assert.ok(!fold(picked).open);
  assert.ok(fold(picked).textContent.startsWith(words.teamWhyFold));
  assert.ok(fold(picked).textContent.includes("compare"));
  const outside = (node) => node.textContent.replace(fold(node).textContent, "");
  assert.ok(!outside(picked).includes("compare"), outside(picked));

  // Another bot had it first: that stands at the part, and once.
  const moved = card(work("b", "done", [part(1, "done", { route: route({ candidates: [{ slug: "tok", eligible: false, reason: "already tried", score: 0 }], flags: ["rerouted"] }) })]));
  const said = words.teamWhyMoved.replace("{bots}", "@tok");
  assert.ok(outside(moved).includes(said), outside(moved));
  assert.ok(!fold(moved).textContent.includes(said));

  const agreed = card(work("e", "done", [part(1, "done", { route: route({ jev: { note: "agreed", p: 0.86 } }) })]));
  assert.ok(fold(agreed).textContent.includes("86%") && !outside(agreed).includes("86%"), agreed.textContent);

  // JEV that nobody set up is not talked about.
  assert.ok(!fold(picked).textContent.includes(words.teamStepNoAnswer));
  const silent = work("c", "done", [part(1, "done", { route: route({ jev: { note: "unavailable" } }) })]);
  assert.ok(!card(silent).textContent.includes(words.teamStepNoAnswer), card(silent).textContent);
  page.teamUi.page = { jev_elsewhere_off: false };
  assert.ok(fold(card(silent)).textContent.includes(words.teamStepNoAnswer));
  // A run without a plan has no reasons yet.
  assert.equal(fold(card(work("d", "planning"))), undefined);
});

test("a check of a part is named only where one was wanted", () => {
  const { page } = pageParts(["safeStr", "checkOf"], { state: {} });
  const ask = (acceptance, more = {}) => page.checkOf({ dry_run: false, ...more }, { acceptance });
  assert.equal(ask(undefined), "", "the server sends nothing then");
  for (const found of ["holds", "does_not_hold", "unverified"]) assert.equal(ask(found), found);
  assert.equal(ask("holds", { dry_run: true }), "", "a test run has nothing to check");
});

test("without JEV the team page says so calmly, and only while JEV is switched on there", () => {
  const { page, texts } = pageParts(["jevStatus", "isJevSetUp", "isJevInTeam", "tf"], { state: {}, teamUi: { page: {} } });
  const status = (jev, more = {}, cfg = {}) => {
    page.teamUi.page = { jev, jev_elsewhere_off: true, route_report: { decisions: 0, unavailable: 0 }, ...more };
    return page.jevStatus({ use_jev: true, jev_mode: "advisory", ...cfg });
  };
  assert.deepEqual([...status({ reachable: false }, {}, { use_jev: false })], ["off", ""]);
  assert.deepEqual([...status({ reachable: false })], ["off", texts.teamJevMissing]);
  assert.deepEqual([...status({ reachable: false }, { jev_elsewhere_off: false })], ["warn", texts.teamJevDown]);
  assert.deepEqual([...status({ reachable: false }, { route_report: { decisions: 5, unavailable: 3 } })], ["warn", texts.teamJevDown], "it has answered before");
});

test("trying a request says which bot would fit but is resting", () => {
  const { page } = pageParts([
    ...BASICS, "buildTryResult", "teamWhy", "askedAwayText", "askedAway", "movedText", "gateText", "gatePartsText", "bestAway", "reasonInText", "atBot",
    "matchedWords", "pickText"
  ], { teamConfig: () => ({ host_slug: "jeo" }), botName: (slug) => slug, teamUi: { page: {} }, state: { lang: "en" }, TEAM_FIT_MIN: 0.3 });
  const away = { slug: "nubi", eligible: false, score: 0.67, reason: "resting after bad results" };
  const why = (gate) => {
    const out = new FakeNode("div");
    page.buildTryResult(out, { gate });
    return out.all((n) => n.className === "team-why")[0].textContent;
  };
  const resting = { source: "one_job", shape: "direct", route: { source: "fallback_host", detail: "", candidates: [away] } };
  assert.match(why(resting), /@nubi/, "it names the bot that would fit");
  assert.ok(!/one job/i.test(why(resting)), why(resting));
  assert.match(why({ source: "one_job", shape: "direct", route: { source: "skills", detail: "", candidates: [] } }), /one job/i);
});

test("every bot that was asked for and is out keeps its own reason", () => {
  const keys = { "bot is paused": "teamStPaused", "not on the team": "teamReasonNotMember", "its login had trouble, waiting a little": "teamReasonLogin" };
  for (const lang of ["en", "ko"]) {
    const { page } = pageParts([
      ...BASICS, "buildTryResult", "teamWhy", "askedAwayText", "askedAway", "movedText", "gateText", "gatePartsText", "bestAway", "reasonText", "reasonInText",
      "atBot", "matchedWords", "pickText"
    ], { teamConfig: () => ({ host_slug: "jeo" }), botName: (slug) => slug, teamUi: { page: {} }, state: { lang }, TEAM_FIT_MIN: 0.3, TEAM_REASON_KEYS: keys }, lang);
    const why = (detail) => {
      const out = new FakeNode("div");
      page.buildTryResult(out, { gate: { source: "mention", shape: "direct", route: { source: "fallback_host", detail, candidates: [], flags: ["rerouted"] } } });
      return out.all((n) => n.className === "team-why")[0].textContent;
    };
    const [paused, away, login] = Object.keys(keys).map((reason) => page.reasonInText(reason));
    assert.notEqual(paused, "bot is paused", "the reason is in the words of the page");
    const expect = lang === "en" ? [
      `You asked for @nubi, but it cannot take work now (${login}), so the host @jeo does it.`,
      `You asked for @nubi (${login}) and @tok (${paused}), but they cannot take work now, so the host @jeo does it.`,
      `You asked for @nubi (${login}), @tok (${paused}) and @memo (${away}), but they cannot take work now, so the host @jeo does it.`
    ] : [
      `@nubi 봇을 지정했지만 지금은 맡을 수 없어(${login}) 대표 봇(@jeo)이 합니다.`,
      `@nubi(${login}), @tok(${paused}) 봇을 지정했지만 지금은 모두 맡을 수 없어 대표 봇(@jeo)이 합니다.`,
      `@nubi(${login}), @tok(${paused}), @memo(${away}) 봇을 지정했지만 지금은 모두 맡을 수 없어 대표 봇(@jeo)이 합니다.`
    ];
    const one = "@nubi: its login had trouble, waiting a little";
    const two = `${one}, @tok: bot is paused`;
    assert.deepEqual([one, two, `${two}, @memo: not on the team`].map((log) => why(`${log}, so @jeo answers`)), expect);
  }
});

test("the editor of a bot shows a starter text in the language of the page", async () => {
  const starter = { name: "Nubi", description: "Researches things. 자료를 찾습니다.", is_starter_text: true };
  const own = { name: "Mina", description: "Slack 채널 요약 봇", is_starter_text: false };
  for (const [lang, bot, half] of [
    ["en", starter, "Researches things."], ["ko", starter, "자료를 찾습니다."],
    // What the owner wrote stays whole, or saving a small change would drop the rest.
    ["en", own, own.description], ["ko", own, own.description]
  ]) {
    const botEditor = { seq: 0, kept: new Map() };
    const { page } = pageParts([...BASICS, "localHalf", "botDescription", "loadBotEditor", "botFields", "cloneJson"], {
      state: { lang }, botEditor, isPage: () => true, byId: () => new FakeNode("div"),
      apiFetch: async () => ({ ok: true, data: { bot } })
    }, lang);
    botEditor.slug = "nubi";
    await page.loadBotEditor("nubi");
    assert.equal(botEditor.draft.description, half);
    assert.equal(botEditor.saved.description, half, "nothing counts as changed");
  }
});

/* Runs as the list has them, and what the page needs to keep and to show them. */
const TIME = "2026-08-02T10:00:00Z";
const part = (id, state, more = {}) => ({ id, ordinal: id, title: `Part ${id}`, prompt: `Do part ${id}`, state, attempt: 1, worker_slug: "nubi", depends_on: [], done_when: [], updated_at: TIME, ...more });
const work = (id, state, items = [], more = {}) => ({ id, state, items, request: `Request ${id}`, host_slug: "jeo", created_at: TIME, updated_at: TIME, ...more });
const RUN_PARTS = [
  ...BASICS, "keepRun", "refreshOldRun", "forgetRun", "keepListedRun", "runStamp", "runStep", "isSameStep", "wholeRun", "teamRunList", "findRun", "runById", "newerRun",
  "askWholeRun", "loadWholeRun", "keepRunFocus", "isRunOpen", "runWaits", "hostQuestion", "runWord", "runParts", "runBots", "unique", "wholeState", "runPath"
];
function runWorld(names, { lang = "en", ...more } = {}) {
  const old = new Map();
  // The conversation that is open, and one that was opened before.
  const histories = new Map([["sess-7", { runs: new Map() }], ["bot:jeo", { runs: old }]]);
  const asked = [];
  const nodes = {};
  const teamUi = {
    runs: new Map(), fullRuns: new Map(), asked: new Map(), lost: new Map(), open: new Set(), busy: new Set(), cancelAsk: null, live: null
  };
  const parts = pageParts([...RUN_PARTS, ...names], {
    teamUi, state: { lang, tasksById: new Map(), dirty: {}, pressedTarget: null, histories }, TEAM_RUNS_KEPT: 2, TEAM_RUNS_SHOWN: 1,
    OPEN_RUN_STATES: ["planning", "awaiting_approval", "running", "synthesizing"], TEAM_OPEN_ITEMS: ["waiting", "queued", "running", "needs_owner"],
    TEAM_PILL: {}, renderedSigs: new WeakMap(),
    apiFetch: (path) => new Promise((done) => asked.push({ id: path.split("/").pop(), done })),
    byId: (id) => (nodes[id] ??= new FakeNode("div")), isTeamHeld: () => false, truncate: (text) => text, rowTime: () => "10:00", dayAndTime: () => "2 Aug",
    extractErrMsg: (data) => data.error, showToast: () => {}, captureActionFocus: () => () => {}, buildWhyFold: () => null, checkOf: () => "", pickNotes: () => [], runSig: (run, where) => JSON.stringify([where, run, teamUi.asked.size, teamUi.lost.size]),
    ...more
  }, lang);
  parts.page.document.createTextNode = (text) => Object.assign(new FakeNode("#text"), { text });
  return { ...parts, teamUi, old, histories, asked, nodes };
}
const buttons = (node) => node.all((n) => n.tag === "button").map((n) => n.getAttribute("data-action"));

test("work that goes well is a row, and work that waits for the owner shows all its buttons", () => {
  const { page, teamUi, nodes, texts, asked } = runWorld(["renderTeamRuns", "buildWorkRow", "workSig", "reconcileChildren", "buildRunCard", "buildRunItem", "buildOwnerQuestion", "appendItemBrief", "makeFold", "makeTeamPill"]);
  const list = nodes["team-runs"] = new FakeNode("div");
  const later = (run, at) => ({ ...run, created_at: TIME.replace("10:", `${at}:`) });
  const plan = work("a", "awaiting_approval", [part(1, "waiting"), part(2, "waiting")], { cut: true });
  const asks = work("b", "running", [part(1, "done"), part(2, "needs_owner", { ask_owner: "outcome_unknown" }), part(3, "needs_owner", { ask_owner: "no_bot", worker_slug: null })]);
  const done = work("c", "done", [part(1, "done"), part(2, "done")]);
  const older = work("d", "failed");
  teamUi.runs = new Map([later(done, 13), later(plan, 12), later(asks, 11), older].map((run) => [run.id, run]));
  page.renderTeamRuns(true);

  assert.deepEqual(list.children.map((n) => n.className), ["link-row work-row", "team-run is-waiting", "team-run is-waiting"]);
  assert.equal(list.children[0].getAttribute("data-action"), "run-open:c");
  assert.ok(list.children[0].textContent.includes(texts.teamRunParts.replace("{done}", 2).replace("{all}", 2)));
  assert.equal(nodes["team-runs-more"].hidden, false, "the older one is in Activity");
  assert.deepEqual(buttons(list.children[1]), ["run-approve:a", "run-cancel:a"], "a plan can be started or stopped");
  assert.deepEqual(buttons(list.children[2]), [
    "answer:b:2:done", "answer:b:2:retry", "answer:b:2:stop", "answer:b:3:retry", "answer:b:3:stop", "run-cancel:b"
  ]);
  // The owner sees what each bot would be told, without opening anything, and all of it.
  const folds = list.children[1].all((n) => n.tag === "details");
  assert.deepEqual(folds.map((n) => n.open), [true, true]);
  assert.deepEqual(asked.map((one) => one.id), ["a"], "only a card that waits needs the whole texts");
  assert.ok(list.children[1].textContent.includes(texts.teamRunLoading));

  // A fold of the plan that was closed stays closed.
  folds[0].open = false;
  folds[0].listeners.toggle();
  teamUi.busy.add("a");
  page.renderTeamRuns(true);
  assert.deepEqual(list.children[1].all((n) => n.tag === "details").map((n) => n.open), [false, true]);
});

test("a tap that was on its way when a plan or a question came up does not answer it", () => {
  let now = 1000;
  const sent = [];
  const { page } = runWorld(["buildRunCard", "buildRunItem", "buildOwnerQuestion", "noteQuestion", "mayAnswer"], {
    QUESTION_WAIT_MS: pageConst("QUESTION_WAIT_MS"), questionsDrawn: new Map(), Date: { now: () => now }, postRun: (path) => sent.push(path.split("/").slice(-2).join("/"))
  });
  const cards = () => [
    page.buildRunCard(work("a", "awaiting_approval", [part(1, "waiting")]), "chat").action("run-approve:a"),
    page.buildRunCard(work("b", "running", [part(1, "needs_owner", { ask_owner: "no_bot" })]), "chat").action("answer:b:1:retry")
  ];
  const tap = (detail) => cards().forEach((button) => button.listeners.click({ detail }));
  tap(1);
  assert.deepEqual(sent, []);
  tap(0);
  assert.deepEqual(sent.splice(0), ["a/approve", "1/resolve"], "a key cannot miss like that");
  now += 400;
  tap(1);
  assert.deepEqual(sent, ["a/approve", "1/resolve"], "and drawing it again does not start the wait again");
});

test("a row that turns into a card keeps the focus at its work", () => {
  const moved = [];
  const { page } = runWorld([], { focusAction: (action) => moved.push(action) });
  const box = new FakeNode("div");
  const row = box.appendChild(new FakeNode("button"));
  row.setAttribute("data-node-key", "run:a");
  row.closest = () => row;
  page.document.activeElement = row;
  page.keepRunFocus(box, () => {});
  assert.deepEqual(moved, [], "nothing was drawn again");
  page.keepRunFocus(box, () => { box.removeChild(row); page.document.activeElement = null; });
  assert.deepEqual(moved, ["run-open:a", "run:a"]);
});

test("the page of a run shows the whole texts and asks for them once", async () => {
  const { page, teamUi, nodes, asked, texts, old } = runWorld(["renderRunPage", "buildRunPage", "buildRunCard", "wholeButton", "reconcileChildren", "makeErrorNote", "noAiKeys"]);
  const shown = () => nodes["pg-run"].textContent;
  const long = "x".repeat(3000);
  page.keepListedRun(work("a", "done", [], { result: "xx…", cut: true }));
  page.renderRunPage("a");
  page.renderRunPage("a");
  assert.equal(asked.length, 1, "drawing the page again does not ask again");
  assert.ok(shown().includes(texts.teamRunLoading));
  asked.shift().done({ ok: true, status: 200, data: { run: work("a", "done", [], { result: long, request: "All of the request" }) } });
  await new Promise(setImmediate);
  page.renderRunPage("a");
  assert.ok(shown().includes(long) && shown().includes("All of the request"), "nothing is cut");
  assert.ok(!shown().includes(texts.teamRunLoading));
  assert.equal(asked.length, 0);

  // The work goes on: the list brings the next step, cut again.
  page.keepListedRun(work("a", "done", [], { result: "yy…", cut: true, updated_at: TIME.replace("10:", "11:") }));
  page.renderRunPage("a");
  assert.equal(asked.length, 1, "asked once more, for the new step");
  asked.shift().done({ ok: false, status: 500, data: { error: "The disk is full" } });
  await new Promise(setImmediate);
  page.renderRunPage("a");
  page.renderRunPage("a");
  assert.equal(asked.length, 0, "a failure is not asked again and again");
  assert.ok(shown().includes("The disk is full"));
  const again = nodes["pg-run"].action("run-all:a");
  assert.equal(again.textContent, texts.teamRetry);
  again.click();
  assert.equal(asked.length, 1);

  // One that is only among the older messages of the chat, and one that is nowhere.
  old.set("m", work("m", "done", [], { request: "From the older messages" }));
  page.renderRunPage("m");
  assert.ok(shown().includes("From the older messages"));
  page.renderRunPage("gone");
  asked.pop().done({ ok: false, status: 404, data: { error: "no such run" } });
  await new Promise(setImmediate);
  page.renderRunPage("gone");
  assert.ok(shown().includes(texts.teamRunGone), shown());
  assert.equal(teamUi.runs.has("m") || teamUi.runs.has("gone"), false);
});

test("old work that is opened does not take the place of newer work, and the chat gets what is new", async () => {
  const { page, teamUi, asked, old, histories } = runWorld([]);
  const at = (hour) => TIME.replace("10:", `${hour}:`);
  for (const [id, hour] of [["b", 11], ["c", 12]]) page.keepRun(work(id, "done", [], { created_at: at(hour), cut: true }));
  old.set("a", work("a", "running", [part(1, "running")]));
  page.askWholeRun("a", null);
  asked.shift().done({ ok: true, status: 200, data: { run: work("a", "done", [part(1, "done")], { updated_at: at(13) }) } });
  await new Promise(setImmediate);
  assert.deepEqual([...teamUi.runs.keys()].join(), "b,c");
  assert.equal(page.findRun("a").state, "done");
  assert.equal(old.get("a").state, "done", "the older messages show the end too");
  // Whole texts of the chat stay until there is a newer step.
  page.keepListedRun(work("a", "done", [part(1, "done")], { updated_at: at(13), cut: true }));
  assert.equal(old.get("a").cut, undefined);

  // Work of a conversation that is not open any more is found at once, and stays when it goes on.
  const before = histories.get("sess-7").runs;
  before.set("z", work("z", "running", [part(1, "running")], { cut: true }));
  assert.equal(page.findRun("z").state, "running");
  page.askWholeRun("z", page.findRun("z"));
  asked.pop().done({ ok: true, status: 200, data: { run: work("z", "done", [part(1, "done")], { updated_at: at(14) }) } });
  await new Promise(setImmediate);
  assert.deepEqual([page.findRun("z").state, before.get("z").state, teamUi.runs.has("z")], ["done", "done", false]);
});

test("a part that was stopped has not failed, and a stop is told in the same words in every language", () => {
  const cards = ["buildRunCard", "buildRunItem", "appendItemBrief", "makeFold", "makeTeamPill", "appendEndReason", "cancelRun", "makeErrorNote", "noAiKeys", "aiFailure", "stopReason"];
  const words = (lang) => pageParts([], {}, lang).texts;
  const sent = [];
  for (const lang of ["en", "ko"]) {
    const { page, teamUi } = runWorld(cards, { lang, postRun: (path, body) => sent.push([path, body.reason]), I18N: { en: words("en"), ko: words("ko") }, gateText: () => "", teamWhy: () => "", AI_ERROR: pageConst("AI_ERROR") });
    const errors = (run) => page.buildRunCard(run, "page").all((n) => ["msg-error", "team-why"].includes(n.className)).map((n) => [n.className, n.textContent]);
    const stopped = (error) => errors(work("a", "done", [part(1, "cancelled", { error })]));
    assert.deepEqual(stopped("cancelled via confirmation choice"), [], "the owner knows");
    assert.deepEqual(stopped("cancelled by the owner"), []);
    assert.deepEqual(stopped("not done, because you chose a dry run"), [["team-why", "not done, because you chose a dry run"]]);
    assert.equal(errors(work("a", "done", [part(1, "failed", { error: "disk full" })]))[0][0], "msg-error");
    for (const error of ["cancelled by the owner", "사용자가 취소함"]) assert.deepEqual(errors(work("a", "cancelled", [], { error })), [], error);
    assert.deepEqual(errors(work("a", "cancelled", [], { error: "changed my mind" })), [["team-why", "changed my mind"]]);

    teamUi.cancelAsk = "a";
    page.buildRunCard(work("a", "running", [part(1, "running")]), "page").action("run-cancel:a").click();
    assert.equal(teamUi.cancelAsk, null);
  }
  assert.deepEqual(sent, Array(2).fill(["/api/ui/team/runs/a/cancel", "cancelled by the owner"]));
});

/* The errors and the words come from the files of the server, so a new text there is noticed here. */
test("an error of an AI is told in one plain sentence, and only what is sure", () => {
  const rust = (file) => readFileSync(new URL(`../crates/jeo-bot-ai/src/${file}`, import.meta.url), "utf8").replaceAll("\r\n", "\n");
  const [, block] = rust("lib.rs").match(/pub enum AiError \{([\s\S]*?)\n\}/);
  const errors = new Map([...block.matchAll(/#\[error\("(.*)"\)\]\n\s+(\w+)/g)].map((found) => [found[2], found[1]]));
  const real = (name, message = "", more = {}) => `ai error: ${errors.get(name).replace(/\{(\w+)\}/g, (_all, key) => ({ provider: "codex-cli", message, 0: "OPENAI_API_KEY", 1: "openai", ...more })[key])}`;
  const state = { lang: "en", isOwner: true, apiProviders: [{ provider: "openai", display_name: "OpenAI API" }], agents: { agents: [{ agent: "codex", display_name: "OpenAI Codex CLI" }] } };
  const names = [...BASICS, "makeErrorNote", "noAiKeys", "connectAiButton", "aiFailure", "shortAiName", "aiName", "apiName", "agentList", "makeFold", "truncate"];
  const world = { state, teamUi: { open: new Set() }, openAiSetup: () => {}, AI_ERROR: pageConst("AI_ERROR"), AI_ERROR_KINDS: pageConst("AI_ERROR_KINDS") };
  const { page, texts } = pageParts(names, world);
  const kind = (text) => page.aiFailure(text)?.key;
  const codex = (key) => texts[key].replace("{ai}", "OpenAI Codex");

  for (const [text, key] of [
    [real("NotInstalled", "codex was not found"), "errAiMissing"], [real("NotAuthenticated", "run codex login"), "errAiSignIn"], [real("MissingApiKey"), "errAiNoKey"],
    [real("Timeout", "", { timeout_secs: 180 }), "errAiSlow"], [real("Http", "Connection refused"), "errAiNoNetwork"], [real("BadResponse", "empty reply"), "errAi"],
    [real("HttpStatus", "no", { status: 401 }), "errAiKey"], [real("HttpStatus", "slow down", { status: 429 }), "errAiLimit"], [real("HttpStatus", "Your country is not supported", { status: 403 }), "errAi"],
    [real("HttpStatus", "API key not valid. Please pass a valid API key.", { status: 400 }), "errAiKey"], [real("HttpStatus", "Your credit balance is too low", { status: 400 }), "errAiLimit"],
    [real("Cli", "Not logged in \u00b7 Please run /login"), "errAiSignIn"], [real("Cli", "Invalid API key"), "errAiKey"], [real("Cli", "You\u2019ve hit your limit \u00b7 resets 3pm"), "errAiLimit"],
    [real("Cli", "403: usage limit reached for your plan"), "errAiLimit"], [real("Cli", "Rate limit reached, try again in 2s"), "errAiLimit"], [real("Cli", "fetch failed"), "errAiNoNetwork"],
    [real("Cli", "503 overloaded"), "errAi"], [real("Cli", "it crashed in line 401"), "errAi"], [real("Router", "no route is left"), "errAiNone"],
    [real("Cancelled"), undefined], ["disk full", undefined]
  ]) assert.equal(kind(text), key, text);

  // The words by which the server itself sorts what a program says.
  const words = (code) => [...code.matchAll(/^\s+"([^"]+)",$/gm)].map((found) => found[1]).filter((word) => !/^\d+$/.test(word));
  const sorts = rust("router.rs").match(/pub fn cli_failure_code[\s\S]*?\n\}/)[0].split("is_cli_auth_error_raw");
  const [loginSort, timeoutSort = ""] = sorts[1].split('return "timeout"');
  const signIn = rust("lib.rs").match(/fn is_cli_auth_error_raw[\s\S]*?\n\}/)[0];
  assert.ok(words(sorts[0]).length > 8 && words(signIn).length > 8);
  for (const word of words(sorts[0])) assert.equal(kind(real("Cli", `Error: ${word}.`)), "errAiLimit", word);
  const [loginWords, timeoutWords] = loginSort.split("if says(&[");
  for (const word of words(loginWords).concat(words(signIn))) assert.match(kind(real("Cli", `Error: ${word}.`)), /^errAi(SignIn|Key)$/, word);
  assert.ok(words(timeoutWords).length >= 4 && timeoutSort.length >= 0);
  for (const word of words(timeoutWords)) assert.equal(kind(real("Cli", `Error: ${word}.`)), "errAiSlow", word);

  const raw = real("Cli", "it crashed");
  const note = page.makeErrorNote(raw);
  const said = (one) => one.children.map((n) => n.textContent);
  assert.deepEqual([note.className, note.text, said(note)], ["msg-error", codex("errAi"), [texts.errAiSaid + raw]]);
  assert.equal(note.children[0].open, false, "what the program said can be opened");
  assert.deepEqual(said(page.makeErrorNote(real("NotAuthenticated", "x")))[0], texts.pageAi, "the next step is one tap away");
  assert.equal(page.makeErrorNote(`cannot go on yet, trying again: ${raw}`).text, `cannot go on yet, trying again: ${codex("errAi")}`);
  assert.ok(page.makeErrorNote(real("MissingApiKey")).text.includes(" OpenAI."), "and not OpenAI API");
  const [, stale] = readFileSync(new URL("../crates/jeo-bot-store/src/lib.rs", import.meta.url), "utf8").match(/"(recovered stale task: dead[^"]*)"/);
  assert.equal(page.makeErrorNote(stale).textContent, texts.errClosed);
  assert.deepEqual([page.makeErrorNote("disk full").textContent, page.makeErrorNote("no AI is connected").text.trim()], ["disk full", texts.teamNoAi]);
  Object.assign(state, { isOwner: false, agents: null });
  assert.deepEqual(said(page.makeErrorNote(real("NotAuthenticated", "x"))).length, 1, "nobody signs in from a phone");
  assert.equal(page.makeErrorNote(raw).text, texts.errAi.replace("{ai}", "Codex"));
  const ko = pageParts(names, world, "ko");
  assert.equal(ko.page.makeErrorNote(raw).text, ko.texts.errAi.replace("{ai}", "Codex"));
});

test("the editor names the AI of a bot also when it is not offered, and knows one Automatic", () => {
  const menu = (saved, current = saved) => {
    const { page, texts } = pageParts([...BASICS, "makeModeSelect", "makeSelect", "nameControl", "addOptions", "isAutoMode", "modeName"], {
      botEditor: { saved: { mode: saved } }, connectedAgents: () => [], PROFILE_NAMES: new Map([["fast", "modelFast"]]),
      modeGroups: () => [{ label: "Codex", options: [["agent:codex/gpt-x", "GPT X"]] }], editBot: () => {}
    });
    const select = page.makeModeSelect(current);
    return { texts, value: select.value, names: select.all((n) => n.tag === "option").map((n) => [n.value, n.textContent]) };
  };
  const { texts, ...first } = menu("auto");
  assert.deepEqual(first, { value: "auto", names: [["auto", texts.botEditModeAuto], ["agent:codex/gpt-x", "GPT X"]] });
  assert.deepEqual(menu("router:default").names.map((option) => option[1]), [texts.botEditModeAuto, "GPT X"], "not a second one with the same name");
  assert.equal(menu("router:default").value, "router:default", "looking at it changes nothing");
  assert.deepEqual(menu("router:fast").names[1], ["router:fast", texts.modelFast]);
  assert.deepEqual(menu("pinned:gemini/pro").names[1], ["pinned:gemini/pro", "pro"], "an AI that is not connected any more");
  assert.equal(menu("router:default", "agent:codex/gpt-x").names.length, 2);
});

test("the models in the editor follow an AI that is found later, but not under the finger", () => {
  class Node extends FakeNode {
    get options() { return this.all((n) => n.tag === "option"); }
    querySelector() { return this.action("bot-edit:mode"); }
  }
  const body = new Node("div");
  const document = { createElement: (tag) => new Node(tag), activeElement: null };
  const state = { dirty: {}, pressedTarget: null };
  let groups = [];
  const { page } = pageParts([
    ...BASICS, "makeModeSelect", "followModes", "makeSelect", "nameControl", "addOptions", "isAutoMode", "modeName", "stableJson", "isRecord", "clearNode"
  ], {
    document, state, botEditor: { saved: { mode: "auto" }, draft: { mode: "auto" } }, byId: () => body, modeGroups: () => groups, connectedAgents: () => [], editBot: () => {}
  });
  const select = body.appendChild(page.makeModeSelect("auto"));
  const values = () => select.options.map((option) => option.value).join();
  const drawn = select.firstChild;
  page.followModes();
  assert.equal(select.firstChild, drawn, "nothing new, nothing drawn");
  groups = [{ label: "Codex", options: [["agent:codex/gpt-x", "GPT X"]] }];
  document.activeElement = select;
  page.followModes();
  assert.deepEqual([values(), state.dirty.page], ["auto", true], "it waits until the list is left");
  document.activeElement = null;
  page.followModes();
  assert.deepEqual([values(), select.value, body.children.length], ["auto,agent:codex/gpt-x", "auto", 1]);
});

test("the editor always shows the way to full access and what the list of tools does not cover", () => {
  for (const [was, now] of [["readonly", "readonly"], ["readonly", "worktree-write"], ["full", "full"]]) {
    const { page, texts } = pageParts([
      ...BASICS, "buildBotEditor", "buildAllowList", "keepCommand", "makeField", "makeSwitch", "addName", "describeControl", "explain", "infoDot", "staysVisible", "makeSelect", "makeText", "nameControl", "safeStr"
    ], {
      bubbleCount: 0, hasPopover: () => true, STAYS: pageConst("STAYS"), STAYS_LIKE: pageConst("STAYS_LIKE"), AVATAR_IDS: [], byId: () => body, dom: { popupBody: {} }, makeModeSelect: () => page.makeSelect("bot-edit:mode", [], "", () => {}),
      state: { lang: "en", isOwner: true }, teamUi: { open: new Set() }, captureActionFocus: () => () => {},
      botEditor: { slug: "nubi", saved: { access_mode: was }, detail: { soul_editable: true }, draft: { name: "Nubi", access_mode: now, avatar: null, tools_allow: null, skills_allow: null } }
    });
    const body = new FakeNode("div");
    page.document.createTextNode = (text) => Object.assign(new FakeNode("#text"), { text });
    FakeNode.prototype.querySelectorAll = function (rule) { return this.all((n) => n !== this && n.classList.contains(rule.slice(1))); };
    page.buildBotEditor();
    delete FakeNode.prototype.querySelectorAll;
    const lines = body.all((n) => n.classList.contains("form-hint")).map((n) => n.textContent);
    assert.ok(lines.includes(texts.botEditToolsHint), "tools");
    assert.ok(lines.includes(texts.botEditAccessFull.replace("{slug}", "nubi")), `${was} to ${now}`);
    const code = body.all((n) => n.tag === "code")[0];
    assert.equal(code.textContent, "jbs edit nubi --access full", "it can be copied as it is");
    assert.equal(lines.includes(texts.botEditAccessUp), was !== now);
    const read = body.action("bot-edit:access_mode").getAttribute("aria-describedby").split(" ");
    assert.equal(read.length, was !== now ? 2 : 1, "a screen reader says every line that is there");
    assert.ok(read.every((id) => body.all((n) => n.id === id).length === 1), read.join());
  }
});

test("edits of a bot are told at its button, and only bots that are there keep the page open", () => {
  const botEditor = { slug: "nubi", saved: { name: "Nubi" }, draft: { name: "Nubi 2" }, kept: new Map([["gone", {}]]) };
  const state = { lang: "en", isOwner: true, bots: [{ slug: "nubi" }, { slug: "tok" }] };
  const { page, texts } = pageParts([...BASICS, "buildMember", "missingForCode", "hasBotEdits", "isAnyBotDirty", "isBotEditorDirty", "stableJson", "isRecord"], {
    state, botEditor, teamUi: { page: { workers: [], templates: [], no_coding_folder: {} } }, findBot: () => ({ access_mode: "readonly" }), TEAM_MAX: {}
  });
  const label = (slug) => page.buildMember({ slug, skills: [], enabled: true }).action(`member:${slug}:edit`).textContent;
  assert.equal(label("nubi"), `${texts.teamEditBot} · ${texts.notSaved}`);
  assert.equal(label("tok"), texts.teamEditBot);
  const head = (slug) => page.buildMember({ slug, skills: [], enabled: true }).children[0].textContent;
  assert.ok(head("nubi").includes(texts.notSaved), "also while its row is closed");
  assert.ok(!head("tok").includes(texts.notSaved));
  assert.equal(page.isAnyBotDirty(), true);
  botEditor.draft.name = "Nubi";
  assert.equal(page.isAnyBotDirty(), false, "a bot that was removed cannot be saved any more");
});

test("only the owner gets what adds to the team", () => {
  for (const isOwner of [true, false]) {
    const box = new FakeNode("div");
    const nodes = {};
    const { page } = pageParts([...BASICS, "buildTeamMembers", "freeBots", "openStarters", "makeChips", "makeSelect", "makeField", "addName", "describeControl", "nameControl", "makeLinkList", "makeLinkRow"], {
      state: { lang: "en", isOwner, bots: [{ slug: "jeo" }, { slug: "nubi" }, { slug: "mina" }] }, TEAM_MAX: { workers: 8, word: 40 }, byId: (id) => (nodes[id] ??= new FakeNode("div")),
      teamConfig: () => ({ host_slug: "jeo", workers: [{ slug: "nubi" }] }), teamUi: { page: { templates: [{ id: "nubi" }, { id: "tok" }] } }, botOptions: (list) => list.map((slug) => [slug, slug])
    });
    page.buildTeamMembers(box);
    assert.equal(Boolean(box.action("team-starters")), isOwner);
    const add = box.action("team-add-bot");
    assert.deepEqual(add?.children.map((n) => n.value), isOwner ? ["", "mina"] : undefined);
    assert.equal(Boolean(page.makeChips("words", "Words", ["mail"], 8, "Add", () => {}).action("words:add")), isOwner);
  }
});

test("a bot that cannot be loaded says why, with a button to try again", async () => {
  const body = new FakeNode("div");
  const again = [];
  const { page, texts } = pageParts([...BASICS, "loadBotEditor"], {
    botEditor: { seq: 0, kept: new Map() }, byId: () => body, openBotEditor: (...args) => again.push(args),
    apiFetch: async () => ({ ok: false, status: 500, data: { error: "The file cannot be read" } }), extractErrMsg: (data) => data.error
  });
  assert.equal(await page.loadBotEditor("tok"), false);
  assert.equal(body.textContent, "The file cannot be read" + texts.teamRetry);
  body.action("bot-edit-retry").click();
  assert.deepEqual(again, [["tok", "name"]]);
});

/* The editor of one bot, a server that has that bot, and the list of bots as live data brings it. */
function editorWorld() {
  const stored = { bot: { slug: "nubi", name: "Nubi", description: "Finds", access_mode: "readonly", execution_mode: "auto", updated_at: "1" }, soul: "Be kind." };
  const state = { lang: "en", isOwner: true, authenticated: true, bots: [{ ...stored.bot }], page: "botedit", dirty: {} };
  const botEditor = { slug: "", saved: null, draft: null, detail: null, refused: null, saving: false, seq: 0, seen: "", notice: "", kept: new Map() };
  const world = { stored, state, botEditor, asked: 0, held: false, told: [], errors: [], drawn: 0 };
  const parts = pageParts([
    ...BASICS, "loadBotEditor", "botFields", "botDescription", "localHalf", "listedBot", "followBot", "refreshBotEditor", "takeBotConfig", "mergeTeam",
    "keepBotEdits", "dropBotEdits", "isBotEditorDirty", "hasBotEdits", "cloneJson", "stableJson", "isRecord"
  ], {
    state, botEditor, BOT_LABELS: pageConst("BOT_LABELS"), byId: () => new FakeNode("div"), isPage: () => true, isTeamHeld: () => world.held,
    apiFetch: async () => { world.asked += 1; return { ok: true, status: 200, data: structuredClone(stored) }; },
    buildBotEditor: () => { world.drawn += 1; }, tellNotice: (text) => world.told.push(text), showEditorError: (text) => world.errors.push(text)
  });
  const change = (more) => { Object.assign(stored.bot, more, { updated_at: stored.bot.updated_at + "1" }); state.bots = [{ ...stored.bot }]; };
  const live = async () => { parts.page.followBot(); await new Promise(setImmediate); };
  return Object.assign(world, parts, { change, live });
}

test("the open editor follows a bot that is changed elsewhere, and keeps what the owner typed", async () => {
  const w = editorWorld();
  const { botEditor, texts } = w;
  await w.page.loadBotEditor("nubi");
  await w.live();
  assert.equal(w.asked, 1, "nothing new, nothing asked");

  // Rights that were raised at the command line are not shown as before.
  w.change({ access_mode: "worktree-write" });
  await w.live();
  assert.deepEqual([botEditor.draft.access_mode, w.page.isBotEditorDirty()], ["worktree-write", false]);
  assert.deepEqual(w.told.splice(0), [texts.botEditChanged]);
  await w.live();
  assert.equal(w.asked, 2, "asked once for each change");

  // While the owner is in a field nothing is drawn again. It comes when the field is left.
  botEditor.draft.description = "Finds and sums up";
  botEditor.draft.name = "Mine";
  const drawn = w.drawn;
  w.held = true;
  w.change({ access_mode: "readonly", name: "Theirs" });
  await w.live();
  assert.deepEqual([w.drawn, w.asked, w.state.dirty.page], [drawn, 2, true]);
  w.held = false;
  await w.live();
  assert.deepEqual(
    [botEditor.draft.access_mode, botEditor.draft.description, botEditor.draft.name, botEditor.saved.name],
    ["readonly", "Finds and sums up", "Mine", "Theirs"]
  );
  assert.deepEqual(w.told.splice(0), [`${texts.botEditMerged} ${texts.teamClash.replace("{list}", texts.botEditName)}`]);

  // The owner went into a field while the server answered: the answer waits too.
  w.change({ access_mode: "worktree-write" });
  w.page.followBot();
  w.held = true;
  await new Promise(setImmediate);
  assert.equal(botEditor.draft.access_mode, "readonly");
  w.held = false;
  await w.live();
  assert.equal(botEditor.draft.access_mode, "worktree-write");

  // Removed: nothing is unsaved any more, and what was typed is still there.
  w.state.bots = [];
  await w.live();
  assert.deepEqual([w.errors.at(-1), w.page.isBotEditorDirty(), botEditor.draft.name], [texts.botEditRemoved, false, "Mine"]);
  // And there again, as when it was taken back from the store.
  w.change({});
  await w.live();
  assert.deepEqual([w.errors.at(-1), w.page.isBotEditorDirty()], ["", true]);
});

test("edits of a bot wait when the session ends, and signing out forgets them", async () => {
  const w = editorWorld();
  await w.page.loadBotEditor("nubi");
  w.botEditor.draft.description = "Half written";
  w.page.dropBotEdits();
  assert.deepEqual([w.botEditor.slug, w.botEditor.draft, w.page.hasBotEdits("nubi")], ["", null, true]);
  w.state.isOwner = false;
  assert.equal(w.page.hasBotEdits("nubi"), false, "a paired device that signs in here sees nothing of it");
  w.state.isOwner = true;
  assert.equal(w.page.keepBotEdits("nubi"), true);
  assert.equal(w.botEditor.draft.description, "Half written");
  w.page.dropBotEdits(true);
  assert.equal(w.page.hasBotEdits("nubi"), false);
  assert.ok(asset("app.js").split("function clearTeam(")[1].split("\n  }\n")[0].includes("dropBotEdits(true)"), "signing out");
});

test("without any bot the page Team shows the first step and says what is missing", () => {
  for (const [bots, isOwner, first, problem] of [
    [[], true, true, "teamBadNoBot"], [[], false, false, "teamBadNoBot"], [[{ slug: "jeo" }], true, false, "teamBadHost"]
  ]) {
    const opened = [];
    const { page, texts } = pageParts([...BASICS, "buildTeamSettings", "teamProblem"], {
      state: { lang: "en", isOwner, bots }, teamConfig: () => ({ enabled: true, host_slug: "" }), teamUi: { base: {}, page: {} }, openPopup: (name) => opened.push(name),
      findBot: () => null, teamNoAiKeys: () => null, runsThatEnd: () => 0
    });
    const box = new FakeNode("div");
    page.buildTeamSettings(box);
    assert.equal(box.textContent.includes(texts.teamNoBots), bots.length === 0);
    assert.equal(Boolean(box.action("team-first-bots")), first);
    box.action("team-first-bots")?.click();
    assert.deepEqual(opened, first ? ["newbot"] : []);
    assert.equal(page.teamProblem({ enabled: true, host_slug: "" }), texts[problem]);
  }
});

test("Try it with settings that are not finished says what is missing and asks nobody", async () => {
  const sent = [];
  const teamUi = { tryText: "Compare them", trySeq: 0, tryBusy: false, tryResult: {}, tryError: "", draft: { bad: true } };
  const { page } = pageParts([...BASICS, "tryTeam"], {
    teamUi, isTeamDirty: () => true, teamProblem: (cfg) => (cfg.bad ? "Group 1 is empty" : ""), teamConfig: () => ({}),
    apiFetch: async (path, options) => { sent.push(JSON.stringify(options.body)); return { ok: true, data: { shape: "direct" } }; }
  });
  await page.tryTeam();
  assert.deepEqual([sent.length, teamUi.tryError, teamUi.tryResult, teamUi.tryBusy], [0, "Group 1 is empty", null, false]);
  teamUi.draft = { fine: true };
  await page.tryTeam();
  assert.deepEqual([sent.join(), teamUi.tryError], ['{"text":"Compare them","config":{"fine":true}}', ""]);
});

test("a part that asks what became of it says the reported trouble once", () => {
  for (const [error, times] of [["The connection was lost", 0], ["another", 1], [null, 1]]) {
    const { page, texts } = pageParts([...BASICS, "buildOwnerQuestion", "runPath"], {
      teamUi: { busy: new Set() }, state: { tasksById: new Map([[7, { id: 7, error_text: "The connection was lost" }]]) }
    });
    const box = page.buildOwnerQuestion({ id: "a" }, { ordinal: 1, task_id: 7, ask_owner: "outcome_unknown", error });
    assert.equal(box.textContent.split("The connection was lost").length - 1, times);
    assert.ok(box.textContent.includes(texts.teamAskOutcome));
    assert.equal(buttons(box).length, 3);
  }
});

test("a moved rule keeps the focus, also when it arrives at the end of the list", () => {
  const rule = (name) => ({ name, enabled: true, when: { keywords: ["a"], skills: [], wants_coding: null, lang: null }, send_to: ["team"] });
  const cfg = { rules: [rule("One"), rule("Two"), rule("Three")], pools: [], workers: [] };
  const box = new FakeNode("div");
  const { page } = pageParts([...BASICS, "buildTeamRules", "buildRule", "moveEntry", "isCatchAll", "makeFold", "nameControl"], {
    state: { lang: "en", isOwner: true }, teamUi: { open: new Set() }, TEAM_MAX: { rules: 12 }, teamConfig: () => cfg, ruleText: () => "",
    editTeam: (change) => { change(cfg); draw(); }
  });
  page.document.querySelector = (selector) => box.action(selector.match(/'(.*)'/)[1]);
  const draw = () => { box.textContent = ""; page.buildTeamRules(box); };
  draw();
  const press = () => FakeNode.focused.click?.();
  box.action("rule:2:up").focus();
  press();
  assert.deepEqual([cfg.rules.map((r) => r.name).join(), FakeNode.focused.getAttribute("data-action")], ["One,Three,Two", "rule:1:up"]);
  press();
  assert.deepEqual([cfg.rules.map((r) => r.name).join(), FakeNode.focused.getAttribute("data-action")], ["Three,One,Two", "rule-fold:0"]);
});

test("a word that was typed when its field is left is drawn after the focus has gone on", async () => {
  const drawn = [];
  const teamUi = { base: { workers: [] }, draft: null, page: {} };
  const state = { isOwner: true, dirty: {}, pressedTarget: null };
  const { page } = pageParts([...BASICS, "makeChips", "isImeKey", "editTeam", "nameControl", "cloneJson"], {
    state, teamUi, TEAM_MAX: { word: 40 }, window: { setTimeout }, renderTeamView: (mine) => drawn.push(mine)
  });
  const chips = page.makeChips("words", "Words", [], 8, "Add", (list, left) => page.editTeam((c) => { c.words = list; }, left));
  const field = chips.action("words:add");
  field.value = "mail";
  field.listeners.change();
  assert.deepEqual([teamUi.draft.words.join(), drawn.length], ["mail", 0], "the word counts at once, as Save may be next");
  await new Promise((done) => setTimeout(done, 5));
  assert.deepEqual(drawn, [true]);
  field.value = "logo";
  field.listeners.keydown({ key: "Enter", preventDefault() {} });
  assert.deepEqual([teamUi.draft.words.join(), drawn.length], ["mail,logo", 2], "with Enter the focus stays, so it is drawn at once");
});
