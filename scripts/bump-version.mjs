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

fs.writeFileSync(pkgPath, updatedPkgRaw);
fs.writeFileSync(cargoPath, updatedCargoLines.join("\n"));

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
    },
    null,
    2,
  ),
);
