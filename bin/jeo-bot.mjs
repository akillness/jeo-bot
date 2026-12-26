#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const pkgRoot = path.resolve(__dirname, "..");
const ext = process.platform === "win32" ? ".exe" : "";
const platArch = `${process.platform}-${process.arch}`;

function resolveBinary() {
  const candidates = [];
  if (process.env.JEO_BOT_BIN) {
    candidates.push(process.env.JEO_BOT_BIN);
  }
  candidates.push(
    path.join(pkgRoot, "dist", `jeo-bot-${platArch}${ext}`),
    path.join(pkgRoot, "dist", `jeo-bot${ext}`),
    path.join(os.homedir(), ".jeo-bot", "bin", `jeo-bot-${platArch}${ext}`),
    path.join(os.homedir(), ".jeo-bot", "bin", `jeo-bot${ext}`),
    path.join(pkgRoot, "target", "release", `jeo-bot${ext}`),
    path.join(pkgRoot, "target", "debug", `jeo-bot${ext}`),
  );
  for (const candidate of candidates) {
    try {
      const stat = fs.statSync(candidate);
      if (stat.isFile()) {
        return candidate;
      }
    } catch {
      // continue searching
    }
  }
  return null;
}

const binary = resolveBinary();
if (!binary) {
  console.error("jeo-bot native binary not found.");
  console.error("");
  console.error("Build from source with Rust >= 1.87:");
  console.error("  cargo build --release --bin jeo-bot");
  console.error("");
  console.error("Or download a prebuilt release binary for " + platArch + " from:");
  console.error("  https://github.com/akillness/jeo-bot/releases");
  console.error("and set JEO_BOT_BIN=/path/to/jeo-bot or place it in ~/.jeo-bot/bin/jeo-bot" + ext);
  process.exit(1);
}

const result = spawnSync(binary, process.argv.slice(2), {
  stdio: "inherit",
  env: process.env,
});

if (result.error) {
  console.error(`failed to execute ${binary}: ${result.error.message}`);
  process.exit(1);
}
if (typeof result.status === "number") {
  process.exit(result.status);
}
process.exit(1);
