// Phase S4-D Web UI invariants: i18n parity, no innerHTML/.style mutations,
// and page_files.rs ordering for 615-delta-confirm.js & 152-s4d-companion.css.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { asset } from "./page-parts.mjs";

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
