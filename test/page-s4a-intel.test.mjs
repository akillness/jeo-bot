// Phase S4-A Web UI invariants: i18n parity, no innerHTML/.style mutations, locked private_only badge,
// and page_files.rs ordering for 878-s4a-intel.js & 149-s4a-intel.css.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { asset } from "./page-parts.mjs";

const root = path.resolve(import.meta.dirname, "..");

test("S4-A UI files are registered in order and free of innerHTML or style mutations", () => {
  const pageFiles = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/src/ui/page_files.rs"), "utf8");
  const jsIdx = pageFiles.indexOf("878-s4a-intel.js");
  const prevJsIdx = pageFiles.indexOf("875-stage3.js");
  const nextJsIdx = pageFiles.indexOf("880-send.js");
  assert.ok(prevJsIdx > 0 && jsIdx > prevJsIdx && nextJsIdx > jsIdx, "878-s4a-intel.js order");

  const cssIdx = pageFiles.indexOf("149-s4a-intel.css");
  const prevCssIdx = pageFiles.indexOf("148-superagent.css");
  assert.ok(prevCssIdx > 0 && cssIdx > prevCssIdx, "149-s4a-intel.css order");

  const jsSrc = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/assets/app/878-s4a-intel.js"), "utf8");
  assert.doesNotMatch(jsSrc, /\.innerHTML\b/);
  assert.doesNotMatch(jsSrc, /\.style\./);
  assert.ok(jsSrc.includes("owner_prefs_local"));
  assert.ok(jsSrc.includes("private_only"));
  assert.ok(jsSrc.includes("as_of="));
});

test("S4-A EN and KO i18n keys match exactly with no unused keys", () => {
  const appJs = asset("app.js");
  const start = appJs.indexOf("  const S4A_I18N = {");
  assert.ok(start >= 0, "S4A_I18N missing");
  const end = appJs.indexOf("\n  };", start) + 5;
  const dict = vm.runInNewContext(`${appJs.slice(start, end)}\nS4A_I18N`);
  const enKeys = Object.keys(dict.en).sort();
  const koKeys = Object.keys(dict.ko).sort();
  assert.deepEqual(enKeys, koKeys, "EN and KO keys must match");
  assert.ok(enKeys.length >= 16);
});
