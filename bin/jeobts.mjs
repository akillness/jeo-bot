#!/usr/bin/env node
import { spawn, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import tty from "node:tty";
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
const assetName = `jbs-${platArch}${ext}`;
const releasesUrl = "https://github.com/akillness/jeo-bot/releases";
const binHome = path.join(
  process.env.JEO_BOT_HOME?.trim() || path.join(os.homedir(), ".jeo-bot"),
  "bin",
);
const downloadIdleMs = 30_000;

let child = null;
let partialFile = null;

function isExecutableFile(file) {
  try {
    if (!fs.statSync(file).isFile()) return false;
    if (process.platform !== "win32") fs.accessSync(file, fs.constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

function explicitBinary() {
  const value = process.env.JEO_BOT_BIN?.trim();
  if (!value) return null;
  const explicit = path.resolve(value);
  if (isExecutableFile(explicit)) return explicit;
  console.error(`JEO_BOT_BIN is set to '${explicit}', which is not an executable file.`);
  process.exit(1);
}

function localBinary() {
  const botHome = process.env.JEO_BOT_HOME?.trim();
  const candidates = [];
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
  return candidates.find(isExecutableFile) ?? null;
}

// Released packages carry bin/native-manifest.json with the SHA-256 of every native binary.
// Source checkouts have no manifest and never use the network.
function readManifest() {
  const file = path.join(__dirname, "native-manifest.json");
  if (!fs.existsSync(file)) return null;
  try {
    const manifest = JSON.parse(fs.readFileSync(file, "utf8"));
    const pkg = JSON.parse(fs.readFileSync(path.join(pkgRoot, "package.json"), "utf8"));
    const asset = manifest.assets[platArch];
    if (
      manifest.version === pkg.version &&
      (!asset ||
        (asset.name === assetName &&
          /^[0-9a-f]{64}$/.test(asset.sha256) &&
          Number.isSafeInteger(asset.size) &&
          asset.size > 0))
    ) {
      return manifest;
    }
  } catch {
    // reported below
  }
  console.error("JeoBts: the installed jeobts package is damaged (bin/native-manifest.json is not valid).");
  console.error(`Install it again from ${releasesUrl}`);
  process.exit(1);
}

function isPinnedBinary(file, asset) {
  return isExecutableFile(file) && fs.statSync(file).size === asset.size;
}

function isAllowedDownloadUrl(url) {
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  return url.protocol === "https:" || (url.protocol === "http:" && loopback);
}

function downloadUrl(version) {
  const base = process.env.JEO_BOT_DOWNLOAD_BASE?.trim() || `${releasesUrl}/download`;
  const url = URL.canParse(base) ? new URL(base) : null;
  if (!url || !isAllowedDownloadUrl(url) || url.username || url.password) {
    throw new Error(
      "JEO_BOT_DOWNLOAD_BASE must be an https:// URL without a user name or password (http:// only for localhost)",
    );
  }
  return `${base.replace(/\/+$/, "")}/v${version}/${assetName}`;
}

function removePartialFile() {
  if (partialFile) fs.rmSync(partialFile, { force: true });
  partialFile = null;
}

// Streams `url` into a private temporary file and returns once size and SHA-256 match the manifest.
async function downloadVerified(url, asset) {
  const abort = new AbortController();
  let idleTimer;
  const keepAlive = () => {
    clearTimeout(idleTimer);
    idleTimer = setTimeout(
      () => abort.abort(new Error(`no data received for ${downloadIdleMs / 1000} seconds`)),
      downloadIdleMs,
    );
  };
  const showPercent = tty.isatty(2);
  const hash = createHash("sha256");
  const fd = fs.openSync(partialFile, "wx", 0o600);
  try {
    keepAlive();
    const response = await fetch(url, { signal: abort.signal });
    if (response.url && !isAllowedDownloadUrl(new URL(response.url))) {
      throw new Error("the server redirected to an address that is not https");
    }
    if (!response.ok) throw new Error(`the server answered HTTP ${response.status}`);
    let received = 0;
    for await (const chunk of response.body) {
      keepAlive();
      received += chunk.length;
      if (received > asset.size) {
        throw new Error(`the file is larger than the expected ${asset.size} bytes`);
      }
      hash.update(chunk);
      fs.writeFileSync(fd, chunk);
      if (showPercent) {
        process.stderr.write(`\r  ${Math.floor((received / asset.size) * 100)}%`);
      }
    }
    if (received !== asset.size) {
      throw new Error(`the download stopped at ${received} of ${asset.size} bytes`);
    }
    const actual = hash.digest("hex");
    if (actual !== asset.sha256) {
      throw new Error(`SHA-256 mismatch (expected ${asset.sha256}, got ${actual})`);
    }
    if (process.platform !== "win32") fs.fchmodSync(fd, 0o755);
    fs.fsyncSync(fd);
  } finally {
    clearTimeout(idleTimer);
    fs.closeSync(fd);
    if (showPercent) process.stderr.write("\r      \r");
  }
}

// Every process downloads to its own file, so when several start at once each rename
// puts the same verified bytes in place.
async function moveIntoPlace(file, asset) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      fs.renameSync(partialFile, file);
      return;
    } catch (err) {
      // Windows refuses to replace an .exe that another process has already installed and
      // started, and virus scanners can lock a new file for a moment.
      if (isPinnedBinary(file, asset)) return;
      if (attempt === 10) throw err;
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
  }
}

async function installPinnedBinary(file, asset, version) {
  let url;
  try {
    url = downloadUrl(version);
    const megabytes = (asset.size / 1_000_000).toFixed(1);
    console.error(`JeoBts: downloading ${assetName} v${version} (${megabytes} MB, first run only)`);
    fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
    partialFile = path.join(
      path.dirname(file),
      `.${assetName}.${process.pid}-${randomBytes(6).toString("hex")}.part`,
    );
    await downloadVerified(url, asset);
    await moveIntoPlace(file, asset);
    removePartialFile();
    console.error(`JeoBts: SHA-256 verified, installed to ${file}`);
  } catch (err) {
    removePartialFile();
    const cause = err.cause?.code ?? err.cause?.message;
    console.error(`JeoBts: could not install the native binary for ${platArch}.`);
    console.error(`  Reason: ${err.message}${cause ? ` (${cause})` : ""}`);
    if (url) console.error(`  URL:    ${url}`);
    if ((process.env.HTTPS_PROXY || process.env.https_proxy) && !process.versions.bun) {
      console.error("  Proxy:  Node.js uses HTTPS_PROXY only when NODE_USE_ENV_PROXY=1 is also set (Node 22.21 or newer).");
    }
    console.error("");
    console.error("Nothing was installed. Run the same command again to retry, or:");
    console.error(`  - get an installer from ${releasesUrl}/tag/v${version}`);
    console.error("  - set JEO_BOT_BIN to a jbs binary you already have");
    console.error(`  - set JEO_BOT_DOWNLOAD_BASE to a mirror that serves v${version}/${assetName}`);
    process.exit(1);
  }
}

function printMissingBinaryHelp(manifest) {
  const SUPPORTED_TARGETS = new Set([
    "darwin-arm64",
    "darwin-x64",
    "linux-x64",
    "linux-arm64",
    "win32-x64",
    "win32-arm64",
  ]);
  const asset = manifest?.assets[platArch];
  const releasePage = manifest ? `${releasesUrl}/tag/v${manifest.version}` : `${releasesUrl}/latest`;
  const assetUrl = manifest
    ? `${releasesUrl}/download/v${manifest.version}/${assetName}`
    : `${releasesUrl}/latest/download/${assetName}`;
  const targetBin = asset ? pinnedPath(manifest) : path.join(binHome, `jbs${ext}`);
  const targetDir = path.dirname(targetBin);
  const compareWith = asset ? `must be ${asset.sha256}` : "compare with the GitHub Release asset digest";
  console.error(`JeoBts native binary not found for ${platArch}.`);
  if (asset) console.error("It was not downloaded because JEO_BOT_NO_DOWNLOAD is set.");
  console.error("");
  if (manifest ? asset : SUPPORTED_TARGETS.has(platArch)) {
    console.error("Option 1 — Download prebuilt release binary and verify SHA-256:");
    console.error(`  Release page: ${releasePage}`);
    console.error(`  Asset:        ${assetName}`);
    if (process.platform === "win32") {
      const psDir = targetDir.replace(/'/g, "''");
      const psBin = targetBin.replace(/'/g, "''");
      console.error("  PowerShell:");
      console.error(`    New-Item -ItemType Directory -Force '${psDir}' | Out-Null`);
      console.error(`    Invoke-WebRequest '${assetUrl}' -OutFile '${psBin}'`);
      console.error(`    Get-FileHash '${psBin}' -Algorithm SHA256  # ${compareWith}`);
    } else {
      const shaCmd = process.platform === "darwin" ? "shasum -a 256" : "sha256sum";
      console.error(`    mkdir -p "${targetDir}"`);
      console.error(`    curl -fL "${assetUrl}" -o "${targetBin}"`);
      console.error(`    ${shaCmd} "${targetBin}"  # ${compareWith}`);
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
}

function pinnedPath(manifest) {
  return path.join(binHome, manifest.version, assetName);
}

// With a manifest the version-pinned binary always wins over unversioned files such as
// ~/.jeo-bot/bin/jbs, which stay behind from older installs.
async function resolveBinary() {
  const explicit = explicitBinary();
  if (explicit) return explicit;

  const manifest = readManifest();
  const asset = manifest?.assets[platArch];
  if (asset) {
    const pinned = pinnedPath(manifest);
    if (isPinnedBinary(pinned, asset)) return pinned;
    if (!/^(1|true|yes|on)$/i.test(process.env.JEO_BOT_NO_DOWNLOAD?.trim() ?? "")) {
      await installPinnedBinary(pinned, asset, manifest.version);
      return pinned;
    }
  }

  const local = localBinary();
  if (!local) {
    printMissingBinaryHelp(manifest);
    process.exit(1);
  }
  if (manifest) {
    const found = spawnSync(local, ["--version"], { encoding: "utf8", timeout: 10_000 }).stdout?.trim();
    if (found !== `JeoBts v${manifest.version}`) {
      console.error(
        `JeoBts: warning: ${local} is ${found || "an unknown version"}, but this package is v${manifest.version}.`,
      );
    }
  }
  return local;
}

function isOnPath(name) {
  return (process.env.PATH ?? "")
    .split(path.delimiter)
    // `bunx` and `bun run` add a temporary directory whose `node` is Bun itself.
    .some((dir) => dir && !path.basename(dir).startsWith("bun-node") && isExecutableFile(path.join(dir, name)));
}

// These options stop Bun from reading .env and bunfig.toml in the current directory. Those can belong
// to a cloned repository and would otherwise run its code or choose another binary. On Windows, Bun's
// own jbs.exe starts plain `bun` when Node.js is missing, so there the docs recommend the installer.
const safeBun = "bun --env-file=/dev/null --config=/dev/null";

// `bun add -g` links `jbs` to this file, and the first line of this file asks for Node.js. With
// Bun alone, plain `jbs` therefore fails until this copy asks for Bun instead. Bun's links stay as
// they are: when other files replace them, Bun 1.5 can no longer update or cleanly remove the package.
function useBunWithoutNode() {
  if (!process.versions.bun || process.platform === "win32") return;
  if (!pkgRoot.endsWith("/install/global/node_modules/jeobts")) return;
  if (isOnPath("node") || !isOnPath("bun")) return;

  const nodeLine = "#!/usr/bin/env node\n";
  const temporary = `${scriptPath}.${process.pid}-${randomBytes(6).toString("hex")}.tmp`;
  const link = path.resolve(pkgRoot, "../../../../bin/jbs");
  let command = scriptPath;
  try {
    if (fs.realpathSync(link) === scriptPath) command = link;
  } catch {
    // Bun's commands are in another directory
  }
  if (/[^\w/.@+-]/.test(command)) command = `'${command.replace(/'/g, "'\\''")}'`;

  try {
    const source = fs.readFileSync(scriptPath, "utf8");
    if (!source.startsWith(nodeLine)) return;
    // A new file, because this one can share its content with Bun's package cache (hard link).
    fs.writeFileSync(temporary, `#!/usr/bin/env -S ${safeBun}\n${source.slice(nodeLine.length)}`, { flag: "wx" });
    fs.chmodSync(temporary, fs.statSync(scriptPath).mode & 0o777);
    fs.renameSync(temporary, scriptPath);
    console.error("JeoBts: Node.js was not found, so the jbs command now runs with Bun.");
    console.error(`  After every update with Bun, run this once: ${safeBun} ${command} --version`);
  } catch (err) {
    fs.rmSync(temporary, { force: true });
    if (tty.isatty(2)) {
      console.error(`JeoBts: plain jbs needs Node.js here (${err.message}). Use: ${safeBun} ${command}`);
    }
  }
}

function signalExitCode(signal) {
  const number = os.constants.signals?.[signal];
  return typeof number === "number" ? 128 + number : 1;
}

// Without these handlers a signal ends only this launcher and leaves the native process running.
for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => {
    if (!child) {
      removePartialFile();
      process.exit(signalExitCode(signal));
    }
    // Ctrl+C in a terminal, and every console event on Windows, already reaches the child.
    // Sending it again would look like a second Ctrl+C.
    if (process.platform === "win32") return;
    if (signal === "SIGINT" && [0, 1, 2].some((fd) => tty.isatty(fd))) return;
    child.kill(signal);
  });
}

useBunWithoutNode();
const binary = await resolveBinary();
child = spawn(binary, process.argv.slice(2), {
  stdio: "inherit",
  env: { ...process.env, JEO_BOT_LAUNCHER: "npm" },
});
child.on("error", (err) => {
  if (child.pid !== undefined) return; // a signal could not be delivered; "exit" still follows
  console.error(`failed to execute ${binary}: ${err.message}`);
  if (process.platform === "linux" && err.code === "ENOENT") {
    console.error("The prebuilt Linux binary needs glibc 2.35 or newer (musl systems such as Alpine are not supported).");
  }
  process.exit(1);
});
child.on("exit", (code, signal) => {
  process.exit(code ?? signalExitCode(signal));
});
