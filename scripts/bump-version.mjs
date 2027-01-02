#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SEMVER_RE = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const noLock = process.argv.includes("--no-lock");

const pkgPath = path.join(root, "package.json");
const cargoPath = path.join(root, "Cargo.toml");
const pubspecPath = path.join(root, "app", "pubspec.yaml");
const downloadsPath = path.join(root, "docs", "downloads.json");

const pkgRaw = fs.readFileSync(pkgPath, "utf8");
const pkg = JSON.parse(pkgRaw);
const cargoRaw = fs.readFileSync(cargoPath, "utf8");

function readCargoVersion(text) {
  const lines = text.split(/\r?\n/);
  let inWorkspacePkg = false;
  for (const raw of lines) {
    const line = raw.trim();
    if (line.startsWith("[") && line.endsWith("]")) {
      inWorkspacePkg = line === "[workspace.package]";
      continue;
    }
    if (inWorkspacePkg) {
      const m = /^version\s*=\s*"([^"]+)"/.exec(line);
      if (m) return m[1];
    }
  }
  return null;
}

const cargoVersion = readCargoVersion(cargoRaw);
if (!SEMVER_RE.test(pkg.version || "")) {
  console.error(`package.json version "${pkg.version}" is not strict X.Y.Z semver`);
  process.exit(1);
}
if (cargoVersion !== pkg.version) {
  console.error(
    `Cannot bump: package.json="${pkg.version}" does not match Cargo.toml="${cargoVersion}"`,
  );
  process.exit(1);
}

const [maj, min, pat] = pkg.version.split(".").map(Number);
const next = `${maj}.${min}.${pat + 1}`;

// Update package.json preserving formatting
const updatedPkgRaw = pkgRaw.replace(
  /("version"\s*:\s*")[^"]+(")/,
  `$1${next}$2`,
);
if (updatedPkgRaw === pkgRaw) {
  console.error("Failed to update version field in package.json");
  process.exit(1);
}

// Update Cargo.toml [workspace.package] version line only
const cargoLines = cargoRaw.split(/\r?\n/);
let inWorkspacePkg = false;
let replacedCargo = false;
const updatedCargoLines = cargoLines.map((raw) => {
  const trimmed = raw.trim();
  if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
    inWorkspacePkg = trimmed === "[workspace.package]";
    return raw;
  }
  if (inWorkspacePkg && !replacedCargo && /^version\s*=\s*"[^"]+"/.test(trimmed)) {
    replacedCargo = true;
    return raw.replace(/(version\s*=\s*")[^"]+(")/, `$1${next}$2`);
  }
  return raw;
});
if (!replacedCargo) {
  console.error("Failed to update [workspace.package] version in Cargo.toml");
  process.exit(1);
}

let nextBuild = null;
let appPubspecVersion = null;
let updatedPubspecRaw = null;
if (fs.existsSync(pubspecPath)) {
  const pubspecRaw = fs.readFileSync(pubspecPath, "utf8");
  const match = /^version:\s*([0-9]+\.[0-9]+\.[0-9]+)(?:\+([0-9]+))?\s*$/m.exec(pubspecRaw);
  if (!match) {
    console.error("Failed to parse version line in app/pubspec.yaml");
    process.exit(1);
  }
  const currentBuild = match[2] ? Number(match[2]) : 0;
  nextBuild = currentBuild + 1;
  appPubspecVersion = `${next}+${nextBuild}`;
  updatedPubspecRaw = pubspecRaw.replace(
    /^version:\s*[0-9]+\.[0-9]+\.[0-9]+(?:\+[0-9]+)?\s*$/m,
    `version: ${appPubspecVersion}`,
  );
  if (updatedPubspecRaw === pubspecRaw) {
    console.error("Failed to update version line in app/pubspec.yaml");
    process.exit(1);
  }
}

let updatedDownloadsRaw = null;
if (fs.existsSync(downloadsPath)) {
  const downloadsRaw = fs.readFileSync(downloadsPath, "utf8");
  const downloads = JSON.parse(downloadsRaw);
  if (!downloads.host || !downloads.app) {
    console.error("docs/downloads.json must contain host and app objects");
    process.exit(1);
  }
  if (nextBuild === null) {
    const existingBuild = Number.isInteger(downloads.app.build) ? downloads.app.build : 0;
    nextBuild = existingBuild + 1;
    appPubspecVersion = `${next}+${nextBuild}`;
  }
  downloads.host.version = next;
  downloads.host.tag = `v${next}`;
  downloads.host.releaseUrl = `https://github.com/akillness/jeoBts/releases/tag/v${next}`;
  downloads.app.version = next;
  downloads.app.build = nextBuild;
  downloads.app.pubspecVersion = appPubspecVersion;
  downloads.app.versionedTag = `app-v${next}-b${nextBuild}`;
  downloads.updatedAt = new Date().toISOString().replace(/\.\d{3}Z$/, "Z");
  const trailingNewline = downloadsRaw.endsWith("\n") ? "\n" : "";
  updatedDownloadsRaw = `${JSON.stringify(downloads, null, 2)}${trailingNewline}`;
}

fs.writeFileSync(pkgPath, updatedPkgRaw);
fs.writeFileSync(cargoPath, updatedCargoLines.join("\n"));
if (updatedPubspecRaw !== null) {
  fs.writeFileSync(pubspecPath, updatedPubspecRaw);
}
if (updatedDownloadsRaw !== null) {
  fs.writeFileSync(downloadsPath, updatedDownloadsRaw);
}

if (!noLock) {
  execFileSync("cargo", ["check", "--workspace", "--quiet"], {
    cwd: root,
    stdio: "inherit",
  });
}

console.log(
  JSON.stringify(
    {
      ok: true,
      previous: pkg.version,
      next,
      tag: `v${next}`,
      nextBuild,
      appPubspecVersion,
    },
    null,
    2,
  ),
);
