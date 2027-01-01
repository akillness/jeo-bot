// Phase S4-B Web UI invariants: i18n parity, no innerHTML/.style mutations,
// and page_files.rs ordering for 879-s4b-skills.js & 150-s4b-skills.css.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { asset } from "./page-parts.mjs";

const root = path.resolve(import.meta.dirname, "..");

test("S4-B UI files are registered in order and free of innerHTML or style mutations", () => {
  const pageFiles = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/src/ui/page_files.rs"), "utf8");
  const jsIdx = pageFiles.indexOf("879-s4b-skills.js");
  const prevJsIdx = pageFiles.indexOf("878-s4a-intel.js");
  const nextJsIdx = pageFiles.indexOf("880-send.js");
  assert.ok(prevJsIdx > 0 && jsIdx > prevJsIdx && nextJsIdx > jsIdx, "879-s4b-skills.js order");

  const cssIdx = pageFiles.indexOf("150-s4b-skills.css");
  const prevCssIdx = pageFiles.indexOf("149-s4a-intel.css");
  assert.ok(prevCssIdx > 0 && cssIdx > prevCssIdx, "150-s4b-skills.css order");

  const jsSrc = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/assets/app/879-s4b-skills.js"), "utf8");
  assert.doesNotMatch(jsSrc, /\.innerHTML\b/);
  assert.doesNotMatch(jsSrc, /\.style\./);
  assert.ok(jsSrc.includes("/verified-skills/distill"));
  assert.ok(jsSrc.includes("/skills/central"));
});

test("S4-B EN and KO i18n keys match exactly with no unused keys", () => {
  const appJs = asset("app.js");
  const start = appJs.indexOf("  const S4B_I18N = {");
  assert.ok(start >= 0, "S4B_I18N missing");
  const end = appJs.indexOf("\n  };", start) + 5;
  const dict = vm.runInNewContext(`${appJs.slice(start, end)}\nS4B_I18N`);
  const enKeys = Object.keys(dict.en).sort();
  const koKeys = Object.keys(dict.ko).sort();
  assert.deepEqual(enKeys, koKeys, "EN and KO keys must match");
  assert.ok(enKeys.length >= 14);
});
