#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rawScriptPath = fileURLToPath(import.meta.url);
const scriptPath = (() => {
  try {
    return fs.realpathSync(rawScriptPath);
  } catch {
    return rawScriptPath;
  }
})();
const __dirname = path.dirname(scriptPath);
const pkgRoot = path.resolve(__dirname, "..");
const ext = process.platform === "win32" ? ".exe" : "";
const platArch = `${process.platform}-${process.arch}`;

function resolveBinary() {
  const candidates = [];
  if (process.env.JEO_BOT_BIN && process.env.JEO_BOT_BIN.trim()) {
    const explicit = path.resolve(process.env.JEO_BOT_BIN.trim());
    try {
      const stat = fs.statSync(explicit);
      if (stat.isFile()) {
        if (process.platform !== "win32") {
          fs.accessSync(explicit, fs.constants.X_OK);
        }
        return explicit;
      }
    } catch {
      // Fall through only after reporting explicitly set invalid path
    }
    console.error(`JEO_BOT_BIN is set to '${explicit}', which is not an executable file.`);
    process.exit(1);
  }
  const botHome = process.env.JEO_BOT_HOME?.trim();
  // Prefer JeoBts binaries everywhere, then fall back to pre-rename `jeo-bot` ones.
  for (const name of ["jbs", "jeobts", "jeo-bot"]) {
    if (botHome) {
      candidates.push(
        path.join(botHome, "bin", `${name}-${platArch}${ext}`),
        path.join(botHome, "bin", `${name}${ext}`),
      );
    }
    candidates.push(
      path.join(pkgRoot, "dist", `${name}-${platArch}${ext}`),
      path.join(pkgRoot, "dist", `${name}${ext}`),
      path.join(os.homedir(), ".jeo-bot", "bin", `${name}-${platArch}${ext}`),
      path.join(os.homedir(), ".jeo-bot", "bin", `${name}${ext}`),
      path.join(pkgRoot, "target", "release", `${name}${ext}`),
      path.join(pkgRoot, "target", "debug", `${name}${ext}`),
    );
  }
  for (const candidate of candidates) {
    try {
      const stat = fs.statSync(candidate);
      if (stat.isFile()) {
        if (process.platform !== "win32") {
          fs.accessSync(candidate, fs.constants.X_OK);
        }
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
  const SUPPORTED_TARGETS = new Set([
    "darwin-arm64",
    "darwin-x64",
    "linux-x64",
    "win32-x64",
  ]);
  const assetName = `jbs-${platArch}${ext}`;
  const targetDir = process.env.JEO_BOT_HOME?.trim()
    ? path.join(process.env.JEO_BOT_HOME.trim(), "bin")
    : path.join(os.homedir(), ".jeo-bot", "bin");
  const targetBin = path.join(targetDir, `jbs${ext}`);
  console.error(`JeoBts native binary not found for ${platArch}.`);
  console.error("");
  if (SUPPORTED_TARGETS.has(platArch)) {
    console.error("Option 1 — Download prebuilt release binary and verify SHA-256:");
    console.error("  Release page: https://github.com/akillness/jeo-bot/releases/latest");
    console.error(`  Asset:        ${assetName}`);
    if (process.platform === "win32") {
      const psDir = targetDir.replace(/'/g, "''");
      const psBin = targetBin.replace(/'/g, "''");
      console.error("  PowerShell:");
      console.error(`    New-Item -ItemType Directory -Force '${psDir}' | Out-Null`);
      console.error(`    Invoke-WebRequest 'https://github.com/akillness/jeo-bot/releases/latest/download/${assetName}' -OutFile '${psBin}'`);
      console.error(`    Get-FileHash '${psBin}' -Algorithm SHA256  # compare with the GitHub Release asset digest`);
    } else {
      const shaCmd = process.platform === "darwin" ? "shasum -a 256" : "sha256sum";
      console.error(`    mkdir -p "${targetDir}"`);
      console.error(`    curl -fL "https://github.com/akillness/jeo-bot/releases/latest/download/${assetName}" -o "${targetBin}"`);
      console.error(`    ${shaCmd} "${targetBin}"  # compare with the GitHub Release asset digest`);
      console.error(`    chmod +x "${targetBin}"`);
    }
    console.error("");
  }
  console.error("Build from source (Rust >= 1.87):");
  console.error("  cargo build --release --bin jbs");
  console.error("");
  if (process.platform === "win32") {
    console.error('Or point directly to an existing binary with $env:JEO_BOT_BIN = "C:\\path\\to\\jbs.exe"');
  } else {
    console.error("Or point directly to an existing binary with JEO_BOT_BIN=/path/to/jbs");
  }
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
if (result.signal) {
  const sigNum = os.constants.signals?.[result.signal];
  process.exit(typeof sigNum === "number" ? 128 + sigNum : 1);
}
process.exit(1);
