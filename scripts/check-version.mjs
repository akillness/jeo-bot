#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SEMVER_RE = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const EXPECTED_PKG_NAME = "jeobts";
const INITIAL_VERSION = "0.0.1";
// Pre-rename tags published under the legacy `jeo-bot` package name.
const LEGACY_TAGS = new Set(["v0.1.0", "v0.2.0", "v0.3.0", "v0.4.0", "v0.5.0"]);

function parseSemver(v) {
  const m = SEMVER_RE.exec(v);
  if (!m) return null;
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

function cmpSemver(a, b) {
  for (let i = 0; i < 3; i += 1) {
    if (a[i] !== b[i]) return a[i] - b[i];
  }
  return 0;
}

function isNextMonotonicPatch(prevStr, nextStr) {
  const p = parseSemver(prevStr);
  const n = parseSemver(nextStr);
  if (!p || !n) return false;
  return n[0] === p[0] && n[1] === p[1] && n[2] === p[2] + 1;
}

function readCargoWorkspaceVersion(cargoPath) {
  const text = fs.readFileSync(cargoPath, "utf8");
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

function readJeobtsTags(excludeTags) {
  let out = "";
  try {
    out = execFileSync("git", ["tag", "-l", "v*"], {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    });
  } catch {
    return [];
  }
  const tags = [];
  for (const raw of out.split(/\r?\n/)) {
    const tag = raw.trim();
    if (!tag || LEGACY_TAGS.has(tag) || excludeTags.has(tag)) continue;
    const ver = tag.slice(1);
    const parsed = parseSemver(ver);
    if (!parsed) continue;
    tags.push({ tag, version: ver, parsed });
  }
  tags.sort((a, b) => cmpSemver(a.parsed, b.parsed));
  return tags;
}

function isShallowClone() {
  try {
    const out = execFileSync("git", ["rev-parse", "--is-shallow-repository"], {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    });
    return out.trim() === "true";
  } catch {
    return false;
  }
}

const args = process.argv.slice(2);

// CLI helper mode for testing monotonic rules directly:
//   node scripts/check-version.mjs --check-bump <prev> <next>
if (args[0] === "--check-bump") {
  const prev = args[1] || "";
  const next = args[2] || "";
  if (!parseSemver(prev) || !parseSemver(next)) {
    console.error(`Invalid semver argument: prev="${prev}", next="${next}"`);
    process.exit(1);
  }
  if (!isNextMonotonicPatch(prev, next)) {
    console.error(
      `Non-monotonic version bump rejected: ${prev} -> ${next} (expected ${prev.split(".").slice(0, 2).join(".")}.${Number(prev.split(".")[2]) + 1})`,
    );
    process.exit(1);
  }
  console.log(JSON.stringify({ ok: true, prev, next }));
  process.exit(0);
}

let releaseTag = null;
for (let i = 0; i < args.length; i += 1) {
  if (args[i] === "--release-tag") {
    releaseTag = args[i + 1] ?? "";
    i += 1;
  } else {
    console.error(`Unknown option: ${args[i]}`);
    process.exit(1);
  }
}

const errors = [];
const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
const cargoVersion = readCargoWorkspaceVersion(path.join(root, "Cargo.toml"));

if (pkg.name !== EXPECTED_PKG_NAME) {
  errors.push(`package.json name must be "${EXPECTED_PKG_NAME}" (found "${pkg.name}")`);
}
if (!parseSemver(pkg.version || "")) {
  errors.push(`package.json version "${pkg.version}" is not strict X.Y.Z semver`);
}
if (!cargoVersion) {
  errors.push("Cargo.toml [workspace.package] version not found");
} else if (cargoVersion !== pkg.version) {
  errors.push(
    `Version mismatch: package.json="${pkg.version}" vs Cargo.toml="${cargoVersion}"`,
  );
}

if (releaseTag !== null) {
  if (!releaseTag || releaseTag !== `v${pkg.version}`) {
    errors.push(`Release tag "${releaseTag}" must equal "v${pkg.version}"`);
  }
}

const excludeTags = new Set();
if (releaseTag !== null) {
  excludeTags.add(releaseTag);
  excludeTags.add(`v${pkg.version}`);
}
const tags = readJeobtsTags(excludeTags);
const highest = tags.length > 0 ? tags[tags.length - 1] : null;
let expectedNext = INITIAL_VERSION;

if (parseSemver(pkg.version || "")) {
  if (!highest) {
    expectedNext = INITIAL_VERSION;
    if (pkg.version !== INITIAL_VERSION && isShallowClone()) {
      errors.push(
        "This is a shallow clone without tags, so the version cannot be checked. Run `git fetch --tags --unshallow` (actions/checkout: fetch-depth: 0)",
      );
    } else if (pkg.version !== INITIAL_VERSION) {
      errors.push(
        `Initial ${EXPECTED_PKG_NAME} version before any jeobts tag must be "${INITIAL_VERSION}" (found "${pkg.version}")`,
      );
    }
  } else {
    const [maj, min, pat] = highest.parsed;
    expectedNext = `${maj}.${min}.${pat + 1}`;
    const [pkgMaj, pkgMin, pkgPat] = parseSemver(pkg.version);
    const hint =
      pkgMaj === maj && pkgMin === min && pkgPat > pat + 1
        ? `. The tag v${expectedNext} is missing; docs/NPM_RELEASE.md explains how to add it without starting a release`
        : "";
    if (releaseTag !== null) {
      if (pkg.version !== expectedNext) {
        errors.push(
          `Release version must strictly increment +0.0.1 from highest tag ${highest.tag}: expected "${expectedNext}", found "${pkg.version}"${hint}`,
        );
      }
    } else if (pkg.version !== highest.version && pkg.version !== expectedNext) {
      errors.push(
        `Version must equal highest tag ${highest.tag} ("${highest.version}") or strictly +0.0.1 ("${expectedNext}"), found "${pkg.version}"${hint}`,
      );
    }
  }
}

if (errors.length > 0) {
  console.error("Version check FAILED:");
  for (const err of errors) console.error(`  - ${err}`);
  process.exit(1);
}

console.log(
  JSON.stringify(
    {
      ok: true,
      name: pkg.name,
      version: pkg.version,
      cargoVersion,
      previousTag: highest ? highest.tag : null,
      expectedNext,
      mode: releaseTag !== null ? "release" : "ci",
    },
    null,
    2,
  ),
);
