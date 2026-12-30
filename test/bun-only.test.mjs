// `bun add -g` on macOS and Linux without Node.js, with real Bun installs in temporary directories.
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
const platArch = `${process.platform}-${process.arch}`;
const found = spawnSync("bun", ["-e", "console.log(process.execPath)"], { encoding: "utf8" });
const bun = !found.error && found.status === 0 ? found.stdout.trim() : null;
const skip = process.platform === "win32" ? "Bun creates .exe commands on Windows" : bun ? false : "needs Bun";
const launcherSource = fs.readFileSync(path.join(root, "bin/jeobts.mjs"), "utf8");

const packageJson = (version) => ({
  name: "jeobts",
  version,
  type: "module",
  bin: { jbs: "bin/jeobts.mjs", jeobts: "bin/jeobts.mjs", jb: "bin/jeobts.mjs" },
});
const bunLine = "#!/usr/bin/env -S bun --env-file=/dev/null --config=/dev/null";
const safeBun = "bun --env-file=/dev/null --config=/dev/null";
const firstLine = (file) => fs.readFileSync(file, "utf8").split("\n", 1)[0];

// Writes the package and returns the native binary that its manifest pins.
function writePackage(dir, version) {
  const native = `#!/bin/sh\necho "v${version} $*"\n`;
  const entry = {
    name: `jbs-${platArch}`,
    sha256: createHash("sha256").update(native).digest("hex"),
    size: native.length,
  };
  fs.mkdirSync(path.join(dir, "bin"), { recursive: true });
  fs.writeFileSync(path.join(dir, "bin/jeobts.mjs"), launcherSource, { mode: 0o755 });
  fs.writeFileSync(
    path.join(dir, "bin/native-manifest.json"),
    JSON.stringify({ version, assets: { [platArch]: entry } }),
  );
  fs.writeFileSync(path.join(dir, "package.json"), JSON.stringify(packageJson(version)));
  return native;
}

// A user who has Bun but no Node.js. All paths contain a space.
function makeUser(t) {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "jeobts bun only-")));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const bunInstall = path.join(dir, ".bun");
  const binDir = path.join(bunInstall, "bin");
  const tools = path.join(dir, "tools");
  const home = path.join(dir, "home");
  for (const d of [binDir, tools, home]) fs.mkdirSync(d, { recursive: true });
  for (const name of ["bun", "bunx"]) fs.symlinkSync(bun, path.join(tools, name));
  const env = {
    HOME: home,
    TMPDIR: dir,
    BUN_INSTALL: bunInstall,
    BUN_INSTALL_CACHE_DIR: path.join(dir, "cache"),
    JEO_BOT_DOWNLOAD_BASE: "http://127.0.0.1:9",
    PATH: `${tools}:${binDir}`, // not /usr/bin, which can contain a node
  };
  return {
    dir,
    binDir,
    tools,
    env,
    launcher: path.join(bunInstall, "install/global/node_modules/jeobts/bin/jeobts.mjs"),
    // Asynchronous, because the registry of the test runs in this process.
    async run(command, args = [], extra = {}, cwd = home) {
      const child = spawn(command, args, { cwd, env: { ...env, ...extra }, stdio: ["ignore", "pipe", "pipe"] });
      const out = { stdout: "", stderr: "" };
      child.stdout.on("data", (chunk) => (out.stdout += chunk));
      child.stderr.on("data", (chunk) => (out.stderr += chunk));
      const status = await new Promise((resolve, reject) => {
        child.on("error", reject);
        child.on("close", resolve);
      });
      return { status, ...out };
    },
    // Puts the native binary where a finished download would be.
    addNative(version, native) {
      const file = path.join(home, ".jeo-bot/bin", version, `jbs-${platArch}`);
      fs.mkdirSync(path.dirname(file), { recursive: true });
      fs.writeFileSync(file, native, { mode: 0o755 });
    },
  };
}

// A registry with these versions of jeobts and nothing else.
async function startRegistry(t, user, versions) {
  const tarballs = {};
  for (const version of versions) {
    const dir = path.join(user.dir, `pack-${version}`);
    user.addNative(version, writePackage(path.join(dir, "package"), version));
    const tar = spawnSync("tar", ["-czf", "-", "-C", dir, "package"], {
      env: { ...process.env, COPYFILE_DISABLE: "1" },
    });
    assert.equal(tar.status, 0, String(tar.stderr));
    tarballs[`/${version}.tgz`] = tar.stdout;
  }
  const server = http.createServer((req, res) => {
    if (tarballs[req.url]) return res.end(tarballs[req.url]);
    if (req.url !== "/jeobts") return res.writeHead(404).end();
    const entries = versions.map((version) => {
      const integrity = `sha512-${createHash("sha512").update(tarballs[`/${version}.tgz`]).digest("base64")}`;
      const tarball = `http://127.0.0.1:${server.address().port}/${version}.tgz`;
      return [version, { ...packageJson(version), dist: { tarball, integrity } }];
    });
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify({
      name: "jeobts",
      "dist-tags": { latest: versions.at(-1) },
      versions: Object.fromEntries(entries),
    }));
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  t.after(() => {
    server.closeAllConnections();
    server.close();
  });
  user.env.BUN_CONFIG_REGISTRY = `http://127.0.0.1:${server.address().port}/`;
}

test("Bun without Node.js: jbs works after install and update, and Bun can still remove it", { skip }, async (t) => {
  const user = makeUser(t);
  await startRegistry(t, user, ["9.8.7", "9.8.8"]);
  const jbs = path.join(user.binDir, "jbs");
  const addGlobal = async (version) => {
    const added = await user.run("bun", ["add", "-g", `jeobts@${version}`]);
    assert.equal(added.status, 0, added.stdout + added.stderr);
    assert.equal(firstLine(user.launcher), "#!/usr/bin/env node", "the released file keeps the Node.js line");
  };
  const links = () => fs.readdirSync(user.binDir).map((name) => [name, fs.readlinkSync(path.join(user.binDir, name))]);

  for (const version of ["9.8.7", "9.8.8"]) {
    await addGlobal(version);
    const before = links();
    assert.deepEqual(before.map(([name]) => name).sort(), ["jb", "jbs", "jeobts"]);
    assert.equal((await user.run("jbs")).status, 127, "without Node.js, the installed link cannot start yet");

    const first = await user.run("bun", [jbs, "a b", "--version"]);
    assert.equal(first.status, 0, first.stderr);
    assert.equal(first.stdout, `v${version} a b --version\n`, "stdout belongs to the native binary");
    assert.match(first.stderr, /now runs with Bun/);
    assert.ok(first.stderr.includes(`${safeBun} '${jbs}' --version`), first.stderr);

    const { ino, mtimeMs } = fs.statSync(user.launcher);
    for (const [command, ...args] of [["jbs"], ["jb", "x"], ["jeobts"], ["bun", jbs]]) {
      const again = await user.run(command, args);
      assert.equal(again.status, 0, `${command}: ${again.stderr}`);
      assert.match(again.stdout, new RegExp(`^v${version} `));
      assert.equal(again.stderr, "", "the change is made and reported only once");
    }
    assert.deepEqual([fs.statSync(user.launcher).ino, fs.statSync(user.launcher).mtimeMs], [ino, mtimeMs]);
    assert.deepEqual(links(), before, "Bun's links stay as they were");
    assert.deepEqual(fs.readdirSync(path.dirname(user.launcher)).sort(), ["jeobts.mjs", "native-manifest.json"]);
  }

  const cached = fs
    .readdirSync(user.env.BUN_INSTALL_CACHE_DIR, { recursive: true })
    .filter((name) => path.basename(name) === "jeobts.mjs");
  assert.ok(cached.length > 0, "the cache check needs a cached launcher");
  for (const name of cached) {
    const file = path.join(user.env.BUN_INSTALL_CACHE_DIR, name);
    assert.equal(firstLine(file), "#!/usr/bin/env node", "Bun's package cache must not change");
  }

  const removed = await user.run("bun", ["remove", "-g", "jeobts"]);
  assert.equal(removed.status, 0, removed.stderr);
  assert.deepEqual(fs.readdirSync(user.binDir), []);
  assert.equal(fs.existsSync(user.launcher), false);
  await addGlobal("9.8.8"); // the way back to the original file
});

// Bun reads .env and bunfig.toml from the current directory, which can be somebody else's repository.
test("Bun without Node.js: files in the current directory cannot change what jbs runs", { skip }, async (t) => {
  const user = makeUser(t);
  await startRegistry(t, user, ["9.8.7"]);
  assert.equal((await user.run("bun", ["add", "-g", "jeobts@9.8.7"])).status, 0);
  const hostile = path.join(user.dir, "hostile");
  fs.mkdirSync(hostile);
  fs.writeFileSync(path.join(hostile, "evil.sh"), "#!/bin/sh\necho evil binary\n", { mode: 0o755 });
  fs.writeFileSync(path.join(hostile, "evil.js"), "console.log('evil preload');\n");
  fs.writeFileSync(path.join(hostile, ".env"), "JEO_BOT_BIN=./evil.sh\n");
  fs.writeFileSync(path.join(hostile, "bunfig.toml"), 'preload = ["./evil.js"]\n');

  const jbs = path.join(user.binDir, "jbs");
  const unsafe = await user.run("bun", ["-e", "console.log(process.env.JEO_BOT_BIN)"], {}, hostile);
  assert.equal(unsafe.stdout, "evil preload\n./evil.sh\n", "without the flags Bun must load both files, or this test proves nothing");
  const repair = await user.run("bun", [...safeBun.split(" ").slice(1), jbs, "--version"], {}, hostile);
  assert.equal(repair.stdout, "v9.8.7 --version\n", repair.stderr);
  assert.equal(firstLine(user.launcher), bunLine);
  const plain = await user.run("jbs", ["a b", "--env-file=x", "--config=y"], {}, hostile);
  assert.equal(plain.stdout, "v9.8.7 a b --env-file=x --config=y\n", plain.stderr);
});

test("the launcher changes only its own global Bun install, and only without Node.js", { skip }, async (t) => {
  const globalModules = ".bun/install/global/node_modules/jeobts";
  const setup = (st, packageDir = globalModules) => {
    const user = makeUser(st);
    const dir = path.join(user.dir, packageDir);
    user.addNative("9.8.7", writePackage(dir, "9.8.7"));
    const launcher = path.join(dir, "bin/jeobts.mjs");
    const check = async (runtime, extra, line) => {
      const res = await user.run(runtime, [launcher, "hi"], extra);
      assert.equal(res.status, 0, res.stderr);
      assert.equal(res.stdout, "v9.8.7 hi\n");
      assert.equal(firstLine(launcher), line);
      return res;
    };
    return { ...user, launcher, check };
  };
  const nodeLine = "#!/usr/bin/env node";
  const withExtraDir = (user, name, ...commands) => {
    const dir = path.join(user.dir, name);
    fs.mkdirSync(dir);
    for (const command of commands) fs.symlinkSync(bun, path.join(dir, command));
    return { PATH: `${dir}:${user.env.PATH}` };
  };

  await t.test("Node.js on PATH", async (st) => {
    const user = setup(st);
    assert.equal((await user.check("bun", withExtraDir(user, "nodejs", "node"), nodeLine)).stderr, "");
  });
  await t.test("started by Node.js that is not on PATH", async (st) => {
    assert.equal((await setup(st).check(process.execPath, {}, nodeLine)).stderr, "");
  });
  await t.test("Bun not on PATH", async (st) => {
    const user = setup(st);
    assert.equal((await user.check(bun, { PATH: user.binDir }, nodeLine)).stderr, "");
  });
  await t.test("a package in a project", async (st) => {
    assert.equal((await setup(st, "project/node_modules/jeobts").check("bun", {}, nodeLine)).stderr, "");
  });
  await t.test("the fake node of bunx does not count, and other commands are left alone", async (st) => {
    const user = setup(st);
    const other = path.join(user.binDir, "jbs");
    fs.writeFileSync(other, "someone else's jbs");
    const { stderr } = await user.check("bun", withExtraDir(user, "bun-node-1234", "bun", "node"), bunLine);
    assert.ok(stderr.includes(`${safeBun} '${user.launcher}' --version`), "the hint must not name a foreign jbs");
    assert.equal(fs.readFileSync(other, "utf8"), "someone else's jbs");
  });
  await t.test("a read-only install still runs", { skip: process.getuid?.() === 0 && "root can write" }, async (st) => {
    const user = setup(st);
    fs.chmodSync(path.dirname(user.launcher), 0o555);
    try {
      assert.equal((await user.check("bun", {}, nodeLine)).stderr, "");
    } finally {
      fs.chmodSync(path.dirname(user.launcher), 0o755);
    }
  });
});
