#!/usr/bin/env node
// Pins the SHA-256 of the built native binaries for the npm launcher.
//
//   node scripts/write-native-manifest.mjs <assets-dir> [--allow-missing]
//     Writes bin/native-manifest.json, a copy in <assets-dir>, and <assets-dir>/SHA256SUMS.
//   node scripts/write-native-manifest.mjs <assets-dir> --sums-only
//     Only refreshes SHA256SUMS, after more files were added to <assets-dir>.
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { NATIVE_TARGETS, assetName, manifestProblems } from "./native-targets.mjs";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const flags = new Set(args.filter((arg) => arg.startsWith("--")));
const dirs = args.filter((arg) => !arg.startsWith("--"));

function fail(message) {
  console.error(`write-native-manifest: ${message}`);
  process.exit(1);
}

for (const flag of flags) {
  if (flag !== "--allow-missing" && flag !== "--sums-only") fail(`unknown option ${flag}`);
}
if (dirs.length !== 1) {
  fail("usage: write-native-manifest.mjs <assets-dir> [--allow-missing | --sums-only]");
}
const assetsDir = path.resolve(dirs[0]);
if (!fs.existsSync(assetsDir)) fail(`${assetsDir} does not exist`);

const sha256 = (file) => createHash("sha256").update(fs.readFileSync(file)).digest("hex");

if (!flags.has("--sums-only")) {
  const { version } = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
  const assets = {};
  for (const target of NATIVE_TARGETS) {
    const name = assetName(target);
    const file = path.join(assetsDir, name);
    if (!fs.existsSync(file)) {
      if (flags.has("--allow-missing")) continue;
      fail(`${file} is missing`);
    }
    assets[target] = { name, sha256: sha256(file), size: fs.statSync(file).size };
  }
  const manifest = { version, assets };
  const problems = manifestProblems(manifest, version, Object.keys(assets));
  if (Object.keys(assets).length === 0) problems.push("no native binaries found");
  if (problems.length > 0) fail(problems.join("; "));
  const json = `${JSON.stringify(manifest, null, 2)}\n`;
  fs.writeFileSync(path.join(root, "bin", "native-manifest.json"), json);
  fs.writeFileSync(path.join(assetsDir, "native-manifest.json"), json);
}

const sums = fs
  .readdirSync(assetsDir, { withFileTypes: true })
  .filter((entry) => entry.isFile() && entry.name !== "SHA256SUMS")
  .map((entry) => entry.name)
  .sort()
  .map((name) => `${sha256(path.join(assetsDir, name))}  ${name}\n`)
  .join("");
fs.writeFileSync(path.join(assetsDir, "SHA256SUMS"), sums);
process.stdout.write(sums);
