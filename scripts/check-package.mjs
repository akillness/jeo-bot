#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

// 1. Syntax-check bin/jeo-bot.mjs
execFileSync(process.execPath, ["--check", path.join(root, "bin/jeo-bot.mjs")], {
  stdio: "inherit",
});

// 2. Inspect npm pack dry-run JSON (supports npm <= 11 array and npm >= 12 object)
const npmBin = process.platform === "win32" ? "npm.cmd" : "npm";
const raw = execFileSync(npmBin, ["pack", "--dry-run", "--json"], {
  cwd: root,
  encoding: "utf8",
  shell: process.platform === "win32",
});
const parsed = JSON.parse(raw);
const manifests = Array.isArray(parsed) ? parsed : Object.values(parsed);
const files = manifests.flatMap((m) => (m.files || []).map((f) => f.path));
const packed = new Set(files);

const required = [
  "package.json",
  "bin/jeo-bot.mjs",
  "Cargo.toml",
  "Cargo.lock",
  "LICENSE",
  "NOTICE",
  "CHANGELOG.md",
  "README.md",
  "README.ko.md",
  "crates/jeo-bot-policy/src/lib.rs",
  "crates/jeo-bot-cli/src/main.rs",
  "rattle/MODULE.bazel",
  "rattle/BUILD.bazel",
  "scripts/check-rattle-parity.mjs",
  "docs/ARCHITECTURE.md",
  "docs/CHANNELS.md",
  "docs/CHANNELS.ko.md",
  "docs/EVALUATION.md",
  "docs/EVALUATION.ko.md",
  "docs/NPM_RELEASE.md",
  "docs/RATTLE_VERIFICATION.md",
  "docs/ROUTER.md",
  "docs/ROUTER.ko.md",
];

const disallowed = [
  /^target\//,
  /^dist\//,
  /^docs\/assets\//,
  /^\.git\//,
  /^\.github\//,
  /^node_modules\//,
  /^test\//,
  /(^|\/)\.env(\.|$)/,
  /\.(db|db-wal|db-shm|sqlite3?(-wal|-shm)?|pem|key|p12|pfx|tgz)$/,
  /(^|\/)(id_rsa|id_dsa|id_ecdsa|id_ed25519)/,
  /(^|\/)(bot|tools|router)\.json$/,
  /daemon\.token$/,
];

const errors = [];
for (const req of required) {
  if (!packed.has(req)) errors.push(`missing required file in tarball: ${req}`);
}
for (const f of files) {
  if (disallowed.some((re) => re.test(f))) {
    errors.push(`disallowed file would ship in tarball: ${f}`);
  }
}

if (errors.length > 0) {
  console.error("Package check FAILED:");
  for (const err of errors) console.error(`  - ${err}`);
  process.exit(1);
}

console.log(JSON.stringify({ ok: true, fileCount: files.length, sample: files.slice(0, 12) }, null, 2));
