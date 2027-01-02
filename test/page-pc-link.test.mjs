// Phase S4-C Web UI invariants: i18n parity, no innerHTML/.style mutations,
// and page_files.rs ordering for 988-pc-link.js & 151-pc-link.css.
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { asset } from "./page-parts.mjs";

const root = path.resolve(import.meta.dirname, "..");

test("S4-C PC-link UI files are registered in order and free of innerHTML or style mutations", () => {
  const pageFiles = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/src/ui/page_files.rs"), "utf8");
  const jsIdx = pageFiles.indexOf("988-pc-link.js");
  const prevJsIdx = pageFiles.indexOf("985-phone.js");
  const nextJsIdx = pageFiles.indexOf("990-start.js");
  assert.ok(prevJsIdx > 0 && jsIdx > prevJsIdx && nextJsIdx > jsIdx, "988-pc-link.js order");

  const cssIdx = pageFiles.indexOf("151-pc-link.css");
  const prevCssIdx = pageFiles.indexOf("150-s4b-skills.css");
  assert.ok(prevCssIdx > 0 && cssIdx > prevCssIdx, "151-pc-link.css order");

  const jsSrc = fs.readFileSync(path.join(root, "crates/jeo-bot-orch/assets/app/988-pc-link.js"), "utf8");
  assert.doesNotMatch(jsSrc, /\.innerHTML\b/);
  assert.doesNotMatch(jsSrc, /\.style\./);
  assert.ok(jsSrc.includes("/api/ui/pc-link/pair-code"));
  assert.ok(jsSrc.includes("/api/ui/pc-link/devices"));
  assert.ok(jsSrc.includes("both_here_and_server"));
  assert.ok(jsSrc.includes("ask_before_act"));
});

test("S4-C PC-link EN and KO i18n keys match exactly with no unused keys", () => {
  const appJs = asset("app.js");
  const start = appJs.indexOf("  const PC_LINK_I18N = {");
  assert.ok(start >= 0, "PC_LINK_I18N missing");
  const end = appJs.indexOf("\n  };", start) + 5;
  const dict = vm.runInNewContext(`${appJs.slice(start, end)}\nPC_LINK_I18N`);
  const enKeys = Object.keys(dict.en).sort();
  const koKeys = Object.keys(dict.ko).sort();
  assert.deepEqual(enKeys, koKeys, "EN and KO keys must match");
  assert.ok(enKeys.length >= 20);
  for (const key of enKeys) {
    assert.ok(
      appJs.includes(`t("${key}")`) || appJs.includes(`"${key}"`),
      `key ${key} should be referenced`,
    );
  }
});
