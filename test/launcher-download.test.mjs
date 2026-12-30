// The launcher's pinned download, tested with a local HTTP server and a fake native binary.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const VERSION = "9.8.7";
const platArch = `${process.platform}-${process.arch}`;
const asset = `jbs-${platArch}`;
const assetPath = `/v${VERSION}/${asset}`;
// The fake binary is a shell script, which Windows cannot run as an .exe.
const skip = process.platform === "win32" ? "needs a POSIX shell" : false;

const FAKE_BINARY = `#!/bin/sh
case "$1" in
  --version) echo "JeoBts v${VERSION}" ;;
  args) shift; echo "launcher=$JEO_BOT_LAUNCHER args=$*" ;;
  exit) exit "$2" ;;
  trap)
    trap 'echo TERM > "$2"; exit 41' TERM
    trap 'echo INT > "$2"; exit 42' INT
    trap 'echo HUP > "$2"; exit 43' HUP
    echo "ready $$"
    while :; do sleep 0.05; done ;;
  wait) echo "ready $$"; exec sleep 30 ;;
esac
`;

const runtimes = [["node", process.execPath]];
const bun = spawnSync("bun", ["-e", "console.log(process.execPath)"], { encoding: "utf8" });
if (!bun.error && bun.status === 0) runtimes.push(["bun", bun.stdout.trim()]);

const sha256 = (data) => createHash("sha256").update(data).digest("hex");

async function startServer(t, handler) {
  const requests = [];
  const server = http.createServer((req, res) => {
    requests.push(req.url);
    handler(req, res);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const stop = () => {
    server.closeAllConnections();
    server.close();
  };
  t.after(stop);
  return { base: `http://127.0.0.1:${server.address().port}`, requests, stop };
}

function serveBinary(body = FAKE_BINARY) {
  return (req, res) => {
    res.statusCode = req.url === assetPath ? 200 : 404;
    res.end(req.url === assetPath ? body : "not found");
  };
}

// A copy of the installed package plus an empty HOME.
function makeInstall(t, { manifest = true, pinned = FAKE_BINARY } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "jeobts-launcher-"));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const pkgDir = path.join(dir, "pkg");
  const home = path.join(dir, "home");
  fs.mkdirSync(path.join(pkgDir, "bin"), { recursive: true });
  fs.mkdirSync(home);
  fs.copyFileSync(path.join(root, "bin/jeobts.mjs"), path.join(pkgDir, "bin/jeobts.mjs"));
  fs.writeFileSync(
    path.join(pkgDir, "package.json"),
    JSON.stringify({ name: "jeobts", version: VERSION, type: "module" }),
  );
  if (manifest) {
    const entry = { name: asset, sha256: sha256(pinned), size: Buffer.byteLength(pinned) };
    fs.writeFileSync(
      path.join(pkgDir, "bin/native-manifest.json"),
      JSON.stringify({ version: VERSION, assets: { [platArch]: entry } }),
    );
  }
  const versionDir = path.join(home, ".jeo-bot", "bin", VERSION);
  return {
    dir,
    home,
    launcher: path.join(pkgDir, "bin/jeobts.mjs"),
    versionDir,
    pinnedBin: path.join(versionDir, asset),
  };
}

function start(install, args, env = {}, runtime = process.execPath) {
  const cleanEnv = Object.fromEntries(
    Object.entries(process.env).filter(([key]) => !/^(JEO_|HTTPS?_PROXY$)/i.test(key)),
  );
  const proc = spawn(runtime, [install.launcher, ...args], {
    env: { ...cleanEnv, HOME: install.home, ...env },
    stdio: ["ignore", "pipe", "pipe"],
  });
  const out = { stdout: "", stderr: "" };
  proc.stdout.on("data", (chunk) => (out.stdout += chunk));
  proc.stderr.on("data", (chunk) => (out.stderr += chunk));
  const done = new Promise((resolve) => {
    proc.on("close", (status, signal) => resolve({ status, signal, ...out }));
  });
  return { proc, out, done };
}

const run = (...args) => start(...args).done;

async function waitFor(condition, what) {
  for (let i = 0; i < 400; i += 1) {
    const value = condition();
    if (value) return value;
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
  throw new Error(`timed out waiting for ${what}`);
}

function writeExecutable(file, content) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content, { mode: 0o755 });
}

function isAlive(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

for (const [name, runtime] of runtimes) {
  test(`${name}: first run downloads, verifies and installs; later runs stay offline`, { skip }, async (t) => {
    const server = await startServer(t, serveBinary());
    const install = makeInstall(t);
    const env = { JEO_BOT_DOWNLOAD_BASE: `${server.base}/` };

    const first = await run(install, ["args", "a b", "--json"], env, runtime);
    assert.equal(first.status, 0, first.stderr);
    assert.equal(first.stdout, "launcher=npm args=a b --json\n", "stdout belongs to the native binary");
    assert.match(first.stderr, /downloading jbs-/);
    assert.match(first.stderr, /SHA-256 verified/);
    assert.deepEqual(server.requests, [assetPath]);
    assert.equal(fs.readFileSync(install.pinnedBin, "utf8"), FAKE_BINARY);
    assert.equal(fs.statSync(install.pinnedBin).mode & 0o777, 0o755);
    assert.deepEqual(fs.readdirSync(install.versionDir), [asset], "no temporary file may stay behind");

    server.stop();
    const second = await run(install, ["exit", "7"], env, runtime);
    assert.equal(second.status, 7);
    assert.equal(second.stderr, "");
    assert.equal(server.requests.length, 1);
  });

  test(`${name}: signals reach the native process and its exit is reported`, { skip }, async (t) => {
    const install = makeInstall(t);
    writeExecutable(install.pinnedBin, FAKE_BINARY);
    for (const [signal, code, trapped] of [
      ["SIGTERM", 41, "TERM"],
      ["SIGINT", 42, "INT"],
      ["SIGHUP", 43, "HUP"],
    ]) {
      const marker = path.join(install.dir, `got-${signal}`);
      const { proc, out, done } = start(install, ["trap", marker], {}, runtime);
      await waitFor(() => out.stdout.includes("ready"), "the native process");
      proc.kill(signal);
      const result = await done;
      assert.equal(result.status, code, `${signal}: ${result.stderr}`);
      assert.equal(fs.readFileSync(marker, "utf8").trim(), trapped);
    }

    const { proc, out, done } = start(install, ["wait"], {}, runtime);
    await waitFor(() => out.stdout.includes("ready"), "the native process");
    const nativePid = Number(out.stdout.split(" ")[1]);
    proc.kill("SIGTERM");
    assert.equal((await done).status, 143, "killed by SIGTERM maps to 128 + 15");
    await waitFor(() => !isAlive(nativePid), "the native process to end");
  });

  test(`${name}: a file that does not match the manifest is never installed`, { skip }, async (t) => {
    const evil = FAKE_BINARY.replace("launcher=", "LAUNCHER=");
    assert.equal(evil.length, FAKE_BINARY.length);
    let endless = 0;
    const cases = [
      ["wrong hash", serveBinary(evil), /SHA-256 mismatch/],
      ["truncated", serveBinary(FAKE_BINARY.slice(0, -1)), /the download stopped at/],
      ["missing", (_req, res) => res.writeHead(404).end(), /HTTP 404/],
      [
        "too large",
        (_req, res) => {
          const timer = setInterval(() => res.write(Buffer.alloc(4096, 120)) && (endless += 1), 1);
          res.on("close", () => clearInterval(timer));
        },
        /larger than the expected/,
      ],
    ];
    for (const [label, handler, reason] of cases) {
      const server = await startServer(t, handler);
      const install = makeInstall(t);
      const res = await run(install, ["--version"], { JEO_BOT_DOWNLOAD_BASE: server.base }, runtime);
      assert.equal(res.status, 1, label);
      assert.equal(res.stdout, "", label);
      assert.match(res.stderr, reason, label);
      assert.match(res.stderr, /Nothing was installed/, label);
      assert.deepEqual(fs.readdirSync(install.versionDir), [], label);
    }
    assert.ok(endless < 1000, "the size cap must stop an endless response early");
  });
}

test("a stale unversioned binary never wins over the pinned one", { skip }, async (t) => {
  const server = await startServer(t, serveBinary());
  const install = makeInstall(t);
  const stale = "#!/bin/sh\necho 'JeoBts v0.0.1'\n";
  writeExecutable(path.join(install.home, ".jeo-bot/bin/jbs"), stale);
  writeExecutable(path.join(install.home, `.jeo-bot/bin/${asset}`), stale);
  const res = await run(install, ["--version"], { JEO_BOT_DOWNLOAD_BASE: server.base });
  assert.equal(res.stdout, `JeoBts v${VERSION}\n`, res.stderr);

  // A damaged cache entry is replaced rather than started.
  fs.writeFileSync(install.pinnedBin, "#!/bin/sh\n", { mode: 0o755 });
  const repaired = await run(install, ["--version"], { JEO_BOT_DOWNLOAD_BASE: server.base });
  assert.equal(repaired.stdout, `JeoBts v${VERSION}\n`, repaired.stderr);
  assert.equal(server.requests.length, 2);

  // JEO_BOT_HOME moves the cache, JEO_BOT_BIN bypasses it.
  const other = path.join(install.dir, "other-home");
  const moved = await run(install, ["--version"], { JEO_BOT_DOWNLOAD_BASE: server.base, JEO_BOT_HOME: other });
  assert.equal(moved.stdout, `JeoBts v${VERSION}\n`, moved.stderr);
  assert.ok(fs.existsSync(path.join(other, "bin", VERSION, asset)));
  const explicit = await run(install, ["--version"], {
    JEO_BOT_BIN: path.join(install.home, ".jeo-bot/bin/jbs"),
  });
  assert.equal(explicit.stdout, "JeoBts v0.0.1\n");
});

test("JEO_BOT_NO_DOWNLOAD=1 stays offline and points at the versioned release", { skip }, async (t) => {
  const server = await startServer(t, serveBinary());
  const install = makeInstall(t);
  const env = { JEO_BOT_DOWNLOAD_BASE: server.base, JEO_BOT_NO_DOWNLOAD: "1" };

  const missing = await run(install, ["--version"], env);
  assert.equal(missing.status, 1);
  assert.match(missing.stderr, /native binary not found/);
  assert.match(missing.stderr, /JEO_BOT_NO_DOWNLOAD is set/);
  assert.ok(missing.stderr.includes(`/releases/download/v${VERSION}/${asset}`));
  assert.ok(missing.stderr.includes(sha256(FAKE_BINARY)));
  assert.ok(!missing.stderr.includes("releases/latest"));

  // A binary the user installed by hand is used, with a warning when it is another version.
  writeExecutable(path.join(install.home, ".jeo-bot/bin/jbs"), "#!/bin/sh\necho 'JeoBts v0.0.1'\n");
  const manual = await run(install, ["--version"], env);
  assert.equal(manual.status, 0);
  assert.equal(manual.stdout, "JeoBts v0.0.1\n");
  assert.match(manual.stderr, /warning: .* is JeoBts v0\.0\.1, but this package is v9\.8\.7/);
  assert.deepEqual(server.requests, []);
});

test("without a manifest the launcher never uses the network", { skip }, async (t) => {
  const server = await startServer(t, serveBinary());
  const install = makeInstall(t, { manifest: false });
  const env = { JEO_BOT_DOWNLOAD_BASE: server.base };
  const missing = await run(install, ["--version"], env);
  assert.equal(missing.status, 1);
  assert.match(missing.stderr, /releases\/latest\/download/);
  writeExecutable(path.join(install.home, ".jeo-bot/bin/jbs"), FAKE_BINARY);
  const found = await run(install, ["--version"], env);
  assert.equal(found.stdout, `JeoBts v${VERSION}\n`);
  assert.equal(found.stderr, "");
  assert.deepEqual(server.requests, []);
});

test("unsafe mirrors and damaged manifests are refused", { skip }, async (t) => {
  const install = makeInstall(t);
  for (const base of ["http://mirror.example", "https://user:hunter2@mirror.example", "file:///tmp", "nonsense"]) {
    const res = await run(install, ["--version"], { JEO_BOT_DOWNLOAD_BASE: base });
    assert.equal(res.status, 1, base);
    assert.match(res.stderr, /JEO_BOT_DOWNLOAD_BASE must be an https:\/\/ URL/, base);
    assert.ok(!res.stderr.includes("hunter2"));
  }
  // An IPv4-mapped address still reaches the test server but is not on the loopback list.
  const real = await startServer(t, serveBinary());
  const mapped = `${real.base.replace("127.0.0.1", "[::ffff:127.0.0.1]")}${assetPath}`;
  const redirect = await startServer(t, (_req, res) => res.writeHead(302, { location: mapped }).end());
  const redirected = await run(install, ["--version"], { JEO_BOT_DOWNLOAD_BASE: redirect.base });
  assert.equal(redirected.status, 1);
  assert.match(redirected.stderr, /redirected to an address that is not https/);

  const manifestFile = path.join(path.dirname(install.launcher), "native-manifest.json");
  const manifest = JSON.parse(fs.readFileSync(manifestFile, "utf8"));
  for (const bad of ["{", JSON.stringify({ ...manifest, version: "9.8.6" }), JSON.stringify({ version: VERSION })]) {
    fs.writeFileSync(manifestFile, bad);
    const res = await run(install, ["--version"]);
    assert.equal(res.status, 1);
    assert.match(res.stderr, /package is damaged/);
  }
});

test("several first runs at the same time all succeed", { skip }, async (t) => {
  const server = await startServer(t, (req, res) => setTimeout(() => serveBinary()(req, res), 50));
  const install = makeInstall(t);
  const env = { JEO_BOT_DOWNLOAD_BASE: server.base };
  const results = await Promise.all(Array.from({ length: 6 }, () => run(install, ["--version"], env)));
  for (const res of results) {
    assert.equal(res.status, 0, res.stderr);
    assert.equal(res.stdout, `JeoBts v${VERSION}\n`);
  }
  assert.deepEqual(fs.readdirSync(install.versionDir), [asset]);
});

test("interrupting the download leaves nothing behind", { skip }, async (t) => {
  const server = await startServer(t, (_req, res) => {
    res.write(FAKE_BINARY.slice(0, 10)); // and never finish
  });
  const install = makeInstall(t);
  const { proc, done } = start(install, ["--version"], { JEO_BOT_DOWNLOAD_BASE: server.base });
  await waitFor(
    () => fs.existsSync(install.versionDir) && fs.readdirSync(install.versionDir).length === 1,
    "the temporary file",
  );
  proc.kill("SIGINT");
  assert.equal((await done).status, 130);
  assert.deepEqual(fs.readdirSync(install.versionDir), []);
});
