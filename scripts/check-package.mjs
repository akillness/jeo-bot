#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { manifestProblems } from "./native-targets.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const binPath = path.join(root, "bin/jeobts.mjs");
const manifestPath = path.join(root, "bin/native-manifest.json");

for (const arg of process.argv.slice(2)) {
  if (arg !== "--release") {
    console.error(`Unknown option: ${arg}`);
    process.exit(1);
  }
}
// --release: the package must pin a native binary for every platform. `npm publish --dry-run`
// reaches this through prepublishOnly from a plain checkout, which has no built binaries to pin.
const release = process.argv.includes("--release") && process.env.npm_config_dry_run !== "true";

// 1. Syntax-check bin/jeobts.mjs (Bun ignores --check and executes scripts)
if (typeof process.versions?.bun === "string") {
  new Bun.Transpiler({ loader: "js" }).transformSync(fs.readFileSync(binPath, "utf8"));
} else {
  execFileSync(process.execPath, ["--check", binPath], {
    stdio: "inherit",
  });
}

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
  "bin/jeobts.mjs",
  "Cargo.toml",
  "Cargo.lock",
  "LICENSE",
  "NOTICE",
  "CHANGELOG.md",
  "README.md",
  "README.ko.md",
  "crates/jeo-bot-kg/src/lib.rs",
  "crates/jeo-bot-plugins/src/lib.rs",
  "crates/jeo-bot-policy/src/lib.rs",
  "crates/jeo-bot-cli/src/main.rs",
  "rattle/MODULE.bazel",
  "rattle/BUILD.bazel",
  "scripts/check-rattle-parity.mjs",
  "scripts/check-version.mjs",
  "scripts/bump-version.mjs",
  "scripts/native-targets.mjs",
  "scripts/write-native-manifest.mjs",
  "docs/ARCHITECTURE.md",
  "docs/CHANNELS.md",
  "docs/CHANNELS.ko.md",
  "docs/CLI.md",
  "docs/CLI.ko.md",
  "docs/EVALUATION.md",
  "docs/EVALUATION.ko.md",
  "docs/HOSTING.md",
  "docs/HOSTING.ko.md",
  "docs/NPM_RELEASE.md",
  "docs/RATTLE_VERIFICATION.md",
  "docs/ROUTER.md",
  "docs/ROUTER.ko.md",
  "docs/TUI.md",
  "docs/TUI.ko.md",
  "docs/SELF_EVOLVING.md",
  "docs/SELF_EVOLVING.ko.md",
  "docs/TEAM.md",
  "docs/TEAM.ko.md",
  "docs/WEB_UI.md",
  "docs/WEB_UI.ko.md",
];

const disallowed = [
  /^target\//,
  /^dist\//,
  /^docs\/assets\//,
  /^\.git\//,
  /^\.github\//,
  /^node_modules\//,
  /^test\//,
  /^packaging\//,
  /(^|\/)\.env(\.|$)/,
  /\.(db|db-wal|db-shm|sqlite3?(-wal|-shm)?|pem|key|p12|pfx|tgz)$/,
  /(^|\/)(id_rsa|id_dsa|id_ecdsa|id_ed25519)/,
  /(^|\/)(bot|tools|router|jev)\.json$/,
  /daemon\.token$/,
];

const errors = [];
const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
if (pkg.name !== "jeobts") {
  errors.push(`package.json name must be "jeobts" (found "${pkg.name}")`);
}
if (pkg.bin?.jbs !== "bin/jeobts.mjs") {
  errors.push(`package.json bin.jbs must be "bin/jeobts.mjs"`);
}
if (pkg.bin?.jeobts !== "bin/jeobts.mjs") {
  errors.push(`package.json bin.jeobts must be "bin/jeobts.mjs"`);
}
if (pkg.bin?.jb !== "bin/jeobts.mjs") {
  errors.push(`package.json bin.jb must be "bin/jeobts.mjs"`);
}
for (const hook of ["preinstall", "install", "postinstall"]) {
  if (pkg.scripts && Object.prototype.hasOwnProperty.call(pkg.scripts, hook)) {
    errors.push(`package.json scripts.${hook} is disallowed (keep Bun/npm installs script-free)`);
  }
}
if (process.platform !== "win32") {
  const mode = fs.statSync(binPath).mode;
  if ((mode & 0o111) === 0) {
    errors.push("bin/jeobts.mjs must remain executable (chmod +x)");
  }
}
if (fs.existsSync(manifestPath)) {
  // A leftover manifest from another version would ship too, so it is checked in every mode.
  if (!packed.has("bin/native-manifest.json")) {
    errors.push("bin/native-manifest.json exists but would not ship in the tarball");
  }
  try {
    const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
    errors.push(...manifestProblems(manifest, pkg.version));
  } catch (err) {
    errors.push(`bin/native-manifest.json is not valid JSON: ${err.message}`);
  }
} else if (release) {
  errors.push(
    "bin/native-manifest.json is missing, so `jbs` could not download its native binary. " +
      "Publish the jeobts-<version>.tgz from the GitHub release instead of this checkout (docs/NPM_RELEASE.md).",
  );
}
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
