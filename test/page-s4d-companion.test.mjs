// Phase S4-D Web UI invariants: i18n parity, no innerHTML/.style mutations,
// and page_files.rs ordering for 615-delta-confirm.js & 152-s4d-companion.css.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { FakeNode, asset, pageParts } from "./page-parts.mjs";

const root = path.resolve(import.meta.dirname, "..");

test("S4-D companion & delta-confirm UI files are registered in order and free of innerHTML or style mutations", () => {
  const pageFiles = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/src/ui/page_files.rs"), "utf8");
  const jsIdx = pageFiles.indexOf("615-delta-confirm.js");
  const prevJsIdx = pageFiles.indexOf("610-mascot.js");
  const nextJsIdx = pageFiles.indexOf("650-activity.js");
  assert.ok(prevJsIdx > 0 && jsIdx > prevJsIdx && nextJsIdx > jsIdx, "615-delta-confirm.js order");

  const cssIdx = pageFiles.indexOf("152-s4d-companion.css");
  const prevCssIdx = pageFiles.indexOf("151-pc-link.css");
  assert.ok(prevCssIdx > 0 && cssIdx > prevCssIdx, "152-s4d-companion.css order");

  const jsSrc = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/assets/app/615-delta-confirm.js"), "utf8");
  assert.doesNotMatch(jsSrc, /\.innerHTML\b/);
  assert.doesNotMatch(jsSrc, /\.style\./);
  assert.ok(jsSrc.includes("/api/ui/trust/profiles"));
  assert.ok(jsSrc.includes("/api/ui/trust/undo/"));
  assert.ok(jsSrc.includes("/api/ui/companion/preferences"));
  assert.ok(jsSrc.includes("/api/ui/companion/mascot-brief"));
  assert.ok(jsSrc.includes("warm_ko_haeyo"));

  const mascotSrc = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/assets/app/610-mascot.js"), "utf8");
  assert.doesNotMatch(mascotSrc, /\.innerHTML\b/);
  assert.doesNotMatch(mascotSrc, /\.style\./);
  assert.ok(mascotSrc.includes('"listening"') && mascotSrc.includes('"celebrating"') && mascotSrc.includes('"tip"'));
});

test("S4-D EN and KO i18n keys match exactly with no unused keys", () => {
  const appJs = asset("app.js");
  const start = appJs.indexOf("  const S4D_I18N = {");
  assert.ok(start >= 0, "S4D_I18N missing");
  const end = appJs.indexOf("\n  };", start) + 5;
  const dict = vm.runInNewContext(`${appJs.slice(start, end)}\nS4D_I18N`);
  const enKeys = Object.keys(dict.en).sort();
  const koKeys = Object.keys(dict.ko).sort();
  assert.deepEqual(enKeys, koKeys, "EN and KO keys must match");
  assert.ok(enKeys.length >= 35);
  for (const key of enKeys) {
    assert.ok(
      appJs.includes(`t("${key}")`) || appJs.includes(`"${key}"`),
      `key ${key} should be referenced`,
    );
  }
});

test("mascot bubble and brief popover refresh immediately on #lang-toggle EN -> KO -> EN", () => {
  const settingsSrc = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/assets/app/660-settings.js"), "utf8");
  const toggleStart = settingsSrc.indexOf('dom.langToggle.addEventListener("click"');
  assert.ok(toggleStart >= 0, "langToggle handler missing");
  const toggleBlock = settingsSrc.slice(toggleStart, settingsSrc.indexOf("\n    });", toggleStart) + 7);
  assert.ok(toggleBlock.includes("syncMascotBriefUi();"), "langToggle must call syncMascotBriefUi()");

  const appJs = asset("app.js");
  const loadDict = (name) => {
    const start = appJs.indexOf(`  const ${name} = {`);
    assert.ok(start >= 0, `${name} missing`);
    const end = appJs.indexOf("\n  };", start) + 5;
    return vm.runInNewContext(`${appJs.slice(start, end)}\n${name}`);
  };
  const mascotDict = loadDict("MASCOT_I18N");
  const s4dDict = loadDict("S4D_I18N");
  const enTexts = { ...mascotDict.en, ...s4dDict.en };
  const koTexts = { ...mascotDict.ko, ...s4dDict.ko };

  const state = { lang: "en", isOwner: false };
  const dom = {
    mascotDock: new FakeNode("div"),
    mascotImg: new FakeNode("img"),
    mascotBubble: new FakeNode("div"),
    mascotBriefPopover: new FakeNode("div"),
    mascotLine: new FakeNode("span"),
    mascotActions: new FakeNode("span"),
  };
  const mascotUi = { mode: "idle", fromBrief: false, frameTimer: null, frameToggle: false, line: "", target: null };
  const s4dUi = {
    briefOpen: true,
    brief: {
      mood: "tip",
      headline_en: "A routine task is close to autonomous mode with Undo.",
      headline_ko: "자주 하시는 작업을 더 편하게 도와드릴 수 있어요.",
      trust_hint_en: "4 more clean approvals for draft_write will unlock autonomous run with 1-click Undo.",
      trust_hint_ko: "draft_write 작업을 4번 더 승인하면 비슷한 일은 자동 진행 후 알려드릴 수 있어요.",
      subagents: [{ id: "sub_1" }],
      open_todos_count: 2,
      open_todos: [{ title: "Review release notes" }],
    },
  };
  const { page } = pageParts(
    ["el", "clearNode", "safeStr", "mascotFrameFor", "stopMascotFrames", "prefersReducedMotion", "renderMascot", "setMascot", "syncMascotBriefUi", "renderMascotBriefPopover"],
    {
      state,
      dom,
      mascotUi,
      s4dUi,
      MASCOT_FRAMES: { idle: "/idle.png", thinking: "/think.png", responding1: "/r1.png", responding2: "/r2.png" },
      window: { matchMedia: () => ({ matches: true }), setInterval: () => 1, clearInterval: () => {} },
      t: (key) => {
        const dict = state.lang === "ko" ? koTexts : enTexts;
        assert.ok(dict[key], `missing i18n key ${key} for ${state.lang}`);
        return dict[key];
      },
    },
    "en",
  );

  // Initial EN load from mascot brief.
  page.syncMascotBriefUi();
  assert.equal(mascotUi.fromBrief, true);
  assert.equal(dom.mascotLine.textContent, s4dUi.brief.headline_en);
  assert.ok(dom.mascotBriefPopover.textContent.includes(s4dUi.brief.headline_en));
  assert.ok(dom.mascotBriefPopover.textContent.includes(s4dUi.brief.trust_hint_en));
  assert.ok(dom.mascotBriefPopover.textContent.includes("Helper steps: 1"));
  assert.ok(dom.mascotBriefPopover.textContent.includes("Open todos: 2"));

  // Toggle EN -> KO: both bubble (via renderMascot) and popover (via syncMascotBriefUi) refresh immediately.
  state.lang = "ko";
  page.renderMascot();
  assert.equal(dom.mascotLine.textContent, s4dUi.brief.headline_ko);
  assert.ok(!dom.mascotLine.textContent.includes("routine task"));
  page.syncMascotBriefUi();
  assert.equal(dom.mascotLine.textContent, s4dUi.brief.headline_ko);
  assert.ok(dom.mascotBriefPopover.textContent.includes(s4dUi.brief.headline_ko));
  assert.ok(dom.mascotBriefPopover.textContent.includes(s4dUi.brief.trust_hint_ko));
  assert.ok(dom.mascotBriefPopover.textContent.includes("진행 중인 보조 작업: 1"));
  assert.ok(dom.mascotBriefPopover.textContent.includes("열린 할 일: 2"));
  assert.ok(!dom.mascotBriefPopover.textContent.includes("Helper steps"));

  // Toggle KO -> EN: both restore English immediately.
  state.lang = "en";
  page.renderMascot();
  page.syncMascotBriefUi();
  assert.equal(dom.mascotLine.textContent, s4dUi.brief.headline_en);
  assert.ok(dom.mascotBriefPopover.textContent.includes(s4dUi.brief.trust_hint_en));
  assert.ok(dom.mascotBriefPopover.textContent.includes("Helper steps: 1"));
  assert.ok(!dom.mascotBriefPopover.textContent.includes("진행 중인 보조 작업"));
});
