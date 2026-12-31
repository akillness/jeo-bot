// The team, its runs and the bot editor.
import assert from "node:assert/strict";
import test from "node:test";
import { BASICS, FakeNode, pageConst, pageParts } from "./page-parts.mjs";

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

test("the steps of a run count its parts and do not call that a check", () => {
  const run = {
    state: "done", request: "x", gate: null,
    items: [1, 2, 3].map((id) => ({ id, state: "done", worker_slug: "nubi", route: null }))
  };
  for (const [lang, name] of [["en", "Parts"], ["ko", "부분"]]) {
    const { page, texts } = pageParts(["tf", "safeStr", "runSteps", "unique", "asPercent"], {
      isRunOpen: () => false, runWaits: () => false, botName: (slug) => slug
    }, lang);
    const steps = page.runSteps(run).map((step) => [texts[step[0]], step[1]]);
    assert.equal(steps.filter((step) => /3.*3/.test(step[1])).join(), `${name},${texts.teamStepOf.replace("{done}", 3).replace("{all}", 3)}`);
    assert.ok(!steps.some((step) => /^(Check|확인|검사)$/.test(step[0])));
  }
});

test("trying a request says which bot would fit but is resting", () => {
  const { page } = pageParts([
    ...BASICS, "buildTryResult", "teamWhy", "gateText", "gatePartsText", "bestAway", "reasonInText", "atBot",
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
      ...BASICS, "buildTryResult", "teamWhy", "askedAway", "gateText", "gatePartsText", "bestAway", "reasonText", "reasonInText",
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
    const { page } = pageParts([...BASICS, "localHalf", "botDescription", "loadBotEditor", "cloneJson"], {
      state: { lang }, botEditor, isPage: () => true, byId: () => new FakeNode("div"),
      apiFetch: async () => ({ ok: true, data: { bot } })
    }, lang);
    botEditor.slug = "nubi";
    await page.loadBotEditor("nubi");
    assert.equal(botEditor.draft.description, half);
    assert.equal(botEditor.saved.description, half, "nothing counts as changed");
  }
});
