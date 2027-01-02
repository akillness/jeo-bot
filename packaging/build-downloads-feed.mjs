#!/usr/bin/env node
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const DEFAULT_REPO = "akillness/jeoBts";
const FETCH_TIMEOUT_MS = 10_000;
const SEMVER_TAG_RE = /^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const APP_TAG_RE = /^app-v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)-b(\d+)$/;
const PUBSPEC_NAME_RE = /\(([0-9]+\.[0-9]+\.[0-9]+\+[0-9]+)\)/;
const SHA256_RE = /^[0-9a-f]{64}$/i;
const PERSONAL_INVITE_RE = /testflight\.apple\.com\/v1\/invite\//i;
// Pre-rename tags published under the legacy `jeo-bot` package name (matches scripts/check-version.mjs).
const LEGACY_TAGS = new Set(["v0.1.0", "v0.2.0", "v0.3.0", "v0.4.0", "v0.5.0"]);

const HOST_ASSETS = [
  ["windowsExe", "jeobts-windows-setup.exe"],
  ["macosPkg", "jeobts-macos.pkg"],
  ["linuxDebX64", "jeobts-linux-x64.deb"],
  ["linuxDebArm64", "jeobts-linux-arm64.deb"],
  ["linuxTarX64", "jeobts-linux-x64.tar.gz"],
  ["linuxTarArm64", "jeobts-linux-arm64.tar.gz"],
  ["installSh", "install.sh"],
  ["installPs1", "install.ps1"],
];

const APP_ASSETS = [
  ["windowsExe", "JeoBts-App-Setup-x64.exe", "windows"],
  ["macosDmg", "JeoBts-App-macOS.dmg", "macos"],
  ["androidApk", "JeoBts-Android.apk", "androidApk"],
  ["androidAab", "JeoBts-Android.aab", "androidAab"],
];

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function usage() {
  return [
    "Usage: node packaging/build-downloads-feed.mjs --out <path> [--manifest <file>] [--repo <owner/repo>]",
    "",
    "Options:",
    "  --out <path>        Output JSON path (required)",
    "  --manifest <file>   Local app-manifest.json override",
    "  --repo <owner/repo> GitHub repository (default: akillness/jeoBts)",
  ].join("\n");
}

function parseArgs(argv) {
  let outPath = null;
  let manifestPath = null;
  let repo = DEFAULT_REPO;

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--out") {
      outPath = argv[++i] ?? null;
    } else if (arg.startsWith("--out=")) {
      outPath = arg.slice("--out=".length);
    } else if (arg === "--manifest") {
      manifestPath = argv[++i] ?? null;
    } else if (arg.startsWith("--manifest=")) {
      manifestPath = arg.slice("--manifest=".length);
    } else if (arg === "--repo") {
      repo = argv[++i] ?? null;
    } else if (arg.startsWith("--repo=")) {
      repo = arg.slice("--repo=".length);
    } else if (arg === "--help" || arg === "-h") {
      console.log(usage());
      process.exit(0);
    } else {
      throw new Error(`Unknown argument: ${arg}\n${usage()}`);
    }
  }

  if (!outPath) {
    throw new Error(`Missing required flag: --out <path>\n${usage()}`);
  }
  if (!repo || !/^[^/\s]+\/[^/\s]+$/.test(repo)) {
    throw new Error(`Invalid --repo value "${repo}" (expected owner/repo)`);
  }

  return {
    outPath: path.resolve(outPath),
    manifestPath: manifestPath ? path.resolve(manifestPath) : null,
    repo,
  };
}

function cmpSemver(a, b) {
  for (let i = 0; i < 3; i += 1) {
    if (a[i] !== b[i]) return a[i] - b[i];
  }
  return 0;
}

function comparePublishedDesc(a, b) {
  const ta = Date.parse(a.published_at || "") || 0;
  const tb = Date.parse(b.published_at || "") || 0;
  return tb - ta;
}

function formatSizeLabel(bytes) {
  if (!Number.isFinite(bytes) || bytes < 0) return "";
  if (bytes >= 1_000_000_000) return `${(bytes / 1_000_000_000).toFixed(1)} GB`;
  if (bytes >= 1_000_000) return `${(bytes / 1_000_000).toFixed(1)} MB`;
  if (bytes >= 1_000) return `${(bytes / 1_000).toFixed(1)} KB`;
  return `${bytes} B`;
}

function normalizeSha256(raw) {
  if (typeof raw !== "string") return null;
  const cleaned = raw.trim().replace(/^sha256:/i, "");
  return SHA256_RE.test(cleaned) ? cleaned.toLowerCase() : null;
}

function parseSha256Sums(text) {
  const map = new Map();
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    const match = /^([0-9a-f]{64})\s+\*?(.+)$/i.exec(line);
    if (!match) continue;
    const filename = match[2].trim().replace(/^\.\//, "");
    map.set(filename, match[1].toLowerCase());
  }
  return map;
}

function isZipPath(value) {
  if (typeof value !== "string") return false;
  const withoutQuery = value.split(/[?#]/, 1)[0];
  return /\.zip$/i.test(withoutQuery);
}

function assertNoPersonalInvite(text, label) {
  if (PERSONAL_INVITE_RE.test(text)) {
    throw new Error(`Personal TestFlight invite URL detected in ${label}; refusing to emit feed`);
  }
}

function stableStringify(value) {
  if (Array.isArray(value)) {
    return `[${value.map((item) => stableStringify(item)).join(",")}]`;
  }
  if (value !== null && typeof value === "object") {
    const keys = Object.keys(value).sort();
    return `{${keys.map((key) => `${JSON.stringify(key)}:${stableStringify(value[key])}`).join(",")}}`;
  }
  return JSON.stringify(value);
}

async function fetchText(url, { api = false } = {}) {
  const headers = {
    Accept: api ? "application/vnd.github+json" : "*/*",
    "User-Agent": "jeobts-release-feed",
  };
  if (api) {
    headers["X-GitHub-Api-Version"] = "2022-11-28";
    const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
    if (token) {
      headers.Authorization = `Bearer ${token}`;
    }
  }
  const res = await fetch(url, {
    headers,
    signal: AbortSignal.timeout(FETCH_TIMEOUT_MS),
  });
  if (!res.ok) {
    throw new Error(`HTTP ${res.status} fetching ${url}`);
  }
  return res.text();
}

const HOST_SENTINEL_ASSETS = [
  "jeobts-windows-setup.exe",
  "jeobts-macos.pkg",
  "jeobts-linux-x64.deb",
  "install.sh",
];

function pickHostRelease(releases) {
  const candidates = [];
  for (const rel of releases) {
    if (!rel || rel.draft || rel.prerelease) continue;
    const tag = rel.tag_name || "";
    if (LEGACY_TAGS.has(tag)) continue;
    const match = SEMVER_TAG_RE.exec(tag);
    if (!match) continue;
    const assetNames = new Set((rel.assets || []).map((a) => a && a.name).filter(Boolean));
    if (!HOST_SENTINEL_ASSETS.every((name) => assetNames.has(name))) continue;
    candidates.push({
      release: rel,
      semver: [Number(match[1]), Number(match[2]), Number(match[3])],
    });
  }
  if (candidates.length === 0) {
    throw new Error("No non-prerelease, non-draft vX.Y.Z host release with required installers found");
  }
  candidates.sort((a, b) => comparePublishedDesc(a.release, b.release) || cmpSemver(b.semver, a.semver));
  return candidates[0].release;
}

function pickAppRelease(releases) {
  const latest = releases.find((rel) => rel && !rel.draft && rel.tag_name === "app-latest");
  if (latest) return latest;

  const candidates = [];
  for (const rel of releases) {
    if (!rel || rel.draft || !rel.prerelease) continue;
    const match = APP_TAG_RE.exec(rel.tag_name || "");
    if (!match) continue;
    candidates.push({
      release: rel,
      semver: [Number(match[1]), Number(match[2]), Number(match[3])],
      build: Number(match[4]),
    });
  }
  if (candidates.length === 0) {
    throw new Error("No app-latest or app-v* prerelease found");
  }
  candidates.sort(
    (a, b) =>
      cmpSemver(b.semver, a.semver) ||
      b.build - a.build ||
      comparePublishedDesc(a.release, b.release),
  );
  return candidates[0].release;
}

function indexAssets(release) {
  const map = new Map();
  for (const asset of release.assets || []) {
    if (asset && typeof asset.name === "string") {
      map.set(asset.name, asset);
    }
  }
  return map;
}

async function loadAppManifest(manifestPath, appAssetsMap) {
  if (manifestPath) {
    const raw = fs.readFileSync(manifestPath, "utf8");
    assertNoPersonalInvite(raw, manifestPath);
    return JSON.parse(raw);
  }
  const manifestAsset = appAssetsMap.get("app-manifest.json");
  if (!manifestAsset || !manifestAsset.browser_download_url) {
    return null;
  }
  const raw = await fetchText(manifestAsset.browser_download_url);
  assertNoPersonalInvite(raw, manifestAsset.browser_download_url);
  return JSON.parse(raw);
}

async function loadHostSha256Sums(hostAssetsMap) {
  const sumsAsset = hostAssetsMap.get("SHA256SUMS");
  if (!sumsAsset || !sumsAsset.browser_download_url) {
    return new Map();
  }
  try {
    const raw = await fetchText(sumsAsset.browser_download_url);
    return parseSha256Sums(raw);
  } catch (err) {
    console.warn(`Warning: failed to fetch host SHA256SUMS (${err.message}); falling back to asset.digest`);
    return new Map();
  }
}

function resolveAppVersion(manifest, appRelease, baseApp) {
  if (manifest && manifest.version && Number.isInteger(manifest.build)) {
    const pubspecVersion = manifest.pubspecVersion || `${manifest.version}+${manifest.build}`;
    const versionedTag = manifest.versionedTag || `app-v${manifest.version}-b${manifest.build}`;
    return {
      version: manifest.version,
      build: manifest.build,
      pubspecVersion,
      versionedTag,
    };
  }
  const fromName = PUBSPEC_NAME_RE.exec(appRelease.name || "");
  if (fromName) {
    const [version, buildStr] = fromName[1].split("+");
    const build = Number(buildStr);
    return {
      version,
      build,
      pubspecVersion: fromName[1],
      versionedTag: `app-v${version}-b${build}`,
    };
  }
  const fromTag = APP_TAG_RE.exec(appRelease.tag_name || "");
  if (fromTag) {
    const version = `${fromTag[1]}.${fromTag[2]}.${fromTag[3]}`;
    const build = Number(fromTag[4]);
    return {
      version,
      build,
      pubspecVersion: `${version}+${build}`,
      versionedTag: appRelease.tag_name,
    };
  }
  if (baseApp && baseApp.version && Number.isInteger(baseApp.build)) {
    return {
      version: baseApp.version,
      build: baseApp.build,
      pubspecVersion: baseApp.pubspecVersion || `${baseApp.version}+${baseApp.build}`,
      versionedTag: baseApp.versionedTag || `app-v${baseApp.version}-b${baseApp.build}`,
    };
  }
  throw new Error("Could not determine app version/build from app-manifest.json, release name, or tag");
}

async function main() {
  const { outPath, manifestPath, repo } = parseArgs(process.argv.slice(2));

  const downloadsPath = path.join(root, "docs", "downloads.json");
  const downloadsRaw = fs.readFileSync(downloadsPath, "utf8");
  assertNoPersonalInvite(downloadsRaw, "docs/downloads.json");
  const base = JSON.parse(downloadsRaw);

  if (base.schemaVersion !== 1) {
    throw new Error(`Expected docs/downloads.json schemaVersion 1, got ${base.schemaVersion}`);
  }
  const npmPackage = base.host?.npmPackage || "jeobts";
  if (npmPackage !== "jeobts") {
    throw new Error(`Expected host.npmPackage "jeobts", got "${npmPackage}"`);
  }

  const releasesUrl = `https://api.github.com/repos/${repo}/releases?per_page=20`;
  const releasesRaw = await fetchText(releasesUrl, { api: true });
  const releases = JSON.parse(releasesRaw);
  if (!Array.isArray(releases)) {
    throw new Error(`Expected array from GitHub Releases API (${releasesUrl})`);
  }

  const hostRelease = pickHostRelease(releases);
  const hostTag = hostRelease.tag_name;
  const hostVersion = hostTag.slice(1);
  const hostAssetMap = indexAssets(hostRelease);

  const appRelease = pickAppRelease(releases);
  const appTag = appRelease.tag_name;
  const appAssetMap = indexAssets(appRelease);

  const [hostSums, appManifest] = await Promise.all([
    loadHostSha256Sums(hostAssetMap),
    loadAppManifest(manifestPath, appAssetMap),
  ]);

  const hostAssets = {};
  const assetShas = {};

  for (const [key, filename] of HOST_ASSETS) {
    const asset = hostAssetMap.get(filename);
    if (!asset) {
      throw new Error(`Host release ${hostTag} is missing required asset ${filename}`);
    }
    const sha256 = hostSums.get(filename) || normalizeSha256(asset.digest);
    if (!sha256) {
      throw new Error(`Missing valid 64-hex SHA-256 digest for host asset ${filename}`);
    }
    const sizeBytes = Number(asset.size);
    if (!Number.isFinite(sizeBytes) || sizeBytes < 0) {
      throw new Error(`Invalid size for host asset ${filename}: ${asset.size}`);
    }
    hostAssets[key] = {
      name: filename,
      url: `https://github.com/${repo}/releases/latest/download/${filename}`,
      sizeBytes,
      sizeLabel: formatSizeLabel(sizeBytes),
      sha256,
    };
    assetShas[`host.${key}`] = sha256;
  }

  const npmTarballName = `jeobts-${hostVersion}.tgz`;
  const npmTarballAsset = hostAssetMap.get(npmTarballName);
  const npmTarballUrl = npmTarballAsset ? npmTarballAsset.browser_download_url : null;

  const appVersionInfo = resolveAppVersion(appManifest, appRelease, base.app);
  const appAssets = {};
  const manifestAssets = appManifest?.assets || {};

  for (const [key, filename, manifestKey] of APP_ASSETS) {
    const manifestEntry = manifestAssets[manifestKey] || manifestAssets[key] || null;
    const releaseAsset = appAssetMap.get(filename) || null;
    if (!manifestEntry && !releaseAsset) {
      throw new Error(`App release ${appTag} is missing required asset ${filename}`);
    }
    if (
      isZipPath(manifestEntry?.url) ||
      isZipPath(manifestEntry?.name) ||
      isZipPath(releaseAsset?.browser_download_url) ||
      isZipPath(releaseAsset?.name)
    ) {
      throw new Error(
        `Forbidden .zip app installer detected in source metadata for ${key}: ${manifestEntry?.url || manifestEntry?.name || releaseAsset?.browser_download_url}`,
      );
    }
    const url =
      appTag === "app-latest"
        ? `https://github.com/${repo}/releases/download/app-latest/${filename}`
        : manifestEntry?.url || releaseAsset?.browser_download_url;
    if (!url || isZipPath(url) || isZipPath(filename)) {
      throw new Error(`Forbidden .zip app installer URL or filename detected for ${key}: ${url}`);
    }
    const sha256 =
      normalizeSha256(manifestEntry?.sha256) || normalizeSha256(releaseAsset?.digest);
    if (!sha256) {
      throw new Error(`Missing valid 64-hex SHA-256 digest for app asset ${filename}`);
    }
    const sizeBytes = Number(manifestEntry?.size ?? releaseAsset?.size);
    if (!Number.isFinite(sizeBytes) || sizeBytes < 0) {
      throw new Error(`Invalid size for app asset ${filename}`);
    }
    appAssets[key] = {
      name: filename,
      url,
      sizeBytes,
      sizeLabel: formatSizeLabel(sizeBytes),
      sha256,
    };
    assetShas[`app.${key}`] = sha256;
  }

  const appleSource = base.app?.apple || {};
  const apple = {
    channel: appleSource.channel || "testflight",
    bundleId: appleSource.bundleId || "com.akillness.jeobts",
    minIos: appleSource.minIos || "",
    minMacos: appleSource.minMacos || "",
    testFlightAppUrl: appleSource.testFlightAppUrl || "",
    publicBetaUrl: typeof appleSource.publicBetaUrl === "string" ? appleSource.publicBetaUrl : "",
    requestInviteUrl: appleSource.requestInviteUrl || "",
  };

  const hostPublishedAt = hostRelease.published_at || null;
  const appPublishedAt = appManifest?.publishedAt || appRelease.published_at || null;

  const fingerprintInput = {
    hostTag,
    hostPublishedAt,
    appPubspecVersion: appVersionInfo.pubspecVersion,
    appPublishedAt,
    assetShas,
    publicBetaUrl: apple.publicBetaUrl,
  };
  const fingerprint = crypto
    .createHash("sha256")
    .update(stableStringify(fingerprintInput))
    .digest("hex");

  const feed = {
    schemaVersion: 1,
    generatedAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
    fingerprint,
    sourceRepo: repo,
    productPage: base.productPage || "",
    source: "release-feed",
    host: {
      version: hostVersion,
      tag: hostTag,
      npmPackage: "jeobts",
      npmTarballUrl,
      releaseUrl: hostRelease.html_url || `https://github.com/${repo}/releases/tag/${hostTag}`,
      latestReleaseUrl: `https://github.com/${repo}/releases/latest`,
      sha256SumsUrl: `https://github.com/${repo}/releases/latest/download/SHA256SUMS`,
      publishedAt: hostPublishedAt,
      assets: hostAssets,
    },
    app: {
      version: appVersionInfo.version,
      build: appVersionInfo.build,
      pubspecVersion: appVersionInfo.pubspecVersion,
      tag: appTag,
      versionedTag: appVersionInfo.versionedTag,
      commit: appManifest?.commit || null,
      releaseUrl: appRelease.html_url || `https://github.com/${repo}/releases/tag/${appTag}`,
      manifestUrl: `https://github.com/${repo}/releases/download/${appTag}/app-manifest.json`,
      sha256SumsUrl: `https://github.com/${repo}/releases/download/${appTag}/SHA256SUMS`,
      publishedAt: appPublishedAt,
      assets: appAssets,
      apple,
    },
  };

  for (const [key, entry] of Object.entries(feed.app.assets)) {
    if (isZipPath(entry.url) || isZipPath(entry.name)) {
      throw new Error(`Forbidden .zip app installer detected for app.assets.${key}: ${entry.url}`);
    }
  }

  const serialized = `${JSON.stringify(feed, null, 2)}\n`;
  assertNoPersonalInvite(serialized, "generated release feed");

  fs.mkdirSync(path.dirname(outPath), { recursive: true });
  fs.writeFileSync(outPath, serialized);

  console.log(
    JSON.stringify({
      ok: true,
      out: outPath,
      hostTag: feed.host.tag,
      appPubspecVersion: feed.app.pubspecVersion,
      fingerprint: feed.fingerprint,
      hostAssetCount: Object.keys(feed.host.assets).length,
      appAssetCount: Object.keys(feed.app.assets).length,
    }),
  );
}

main().catch((err) => {
  console.error(`Error: ${err.message}`);
  process.exit(1);
});
