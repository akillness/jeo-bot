#!/usr/bin/env node
// node packaging/smoke-test.mjs <assets-dir>
//
// Installs the assets of a release the way a user would, into a temporary HOME, with a local
// mirror instead of GitHub: the install script for this system, then `bun add -g` of the npm
// tarball, with and without Node.js. Fails unless every `jbs --version` prints the expected version
// and every file matches SHA256SUMS. SUMS_SHA256, when set, is the hash that SHA256SUMS must have.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";

const assetsDir = path.resolve(process.argv[2] ?? "dist");
const windows = process.platform === "win32";
const exe = windows ? ".exe" : "";
const { version } = JSON.parse(fs.readFileSync(path.join(assetsDir, "native-manifest.json"), "utf8"));
const expected = `JeoBts v${version}`;
const tarball = path.join(assetsDir, `jeobts-${version}.tgz`);

const sha256 = (file) => createHash("sha256").update(fs.readFileSync(file)).digest("hex");
const sumsFile = path.join(assetsDir, "SHA256SUMS");
if (process.env.SUMS_SHA256) assert.equal(sha256(sumsFile), process.env.SUMS_SHA256, "SHA256SUMS is from another build");
for (const line of fs.readFileSync(sumsFile, "utf8").trim().split("\n")) {
  const [sum, name] = line.split("  ");
  assert.equal(sha256(path.join(assetsDir, name)), sum, `${name} does not match SHA256SUMS`);
}

const server = http.createServer((req, res) => {
  const file = path.join(assetsDir, path.basename(req.url));
  if (path.posix.dirname(req.url) !== `/v${version}` || !fs.existsSync(file)) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader("content-length", fs.statSync(file).size);
  fs.createReadStream(file).pipe(res);
});
await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));

const work = fs.mkdtempSync(path.join(os.tmpdir(), "jeobts-smoke-"));

function envFor(name) {
  const home = path.join(work, name);
  fs.mkdirSync(home, { recursive: true });
  const { PSModulePath: _, ...env } = process.env; // from PowerShell 7 in CI; breaks PowerShell 5
  return {
    ...env,
    HOME: home,
    USERPROFILE: home,
    JEO_BOT_HOME: path.join(home, ".jeo-bot"),
    JEO_BOT_DOWNLOAD_BASE: `http://127.0.0.1:${server.address().port}`,
    BUN_INSTALL: path.join(home, ".bun"),
    BUN_INSTALL_CACHE_DIR: path.join(home, "bun-cache"),
  };
}

// The mirror runs in this process, so commands must not block it.
async function run(command, args, env) {
  console.log(`$ ${[path.basename(command), ...args].join(" ")}`);
  const child = spawn(command, args, { env, stdio: ["ignore", "pipe", "inherit"] });
  let stdout = "";
  child.stdout.on("data", (chunk) => (stdout += chunk));
  const status = await new Promise((resolve, reject) => {
    child.on("error", reject);
    child.on("close", resolve);
  });
  console.log(stdout.trimEnd());
  assert.equal(status, 0, `${command} exited with ${status}`);
  return stdout.trim();
}

try {
  const scriptEnv = envFor("script");
  if (windows) {
    const script = path.join(assetsDir, "install.ps1");
    await run("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", script], scriptEnv);
  } else {
    await run("sh", [path.join(assetsDir, "install.sh")], scriptEnv);
  }
  const installed = path.join(scriptEnv.JEO_BOT_HOME, "bin", `jbs${exe}`);
  assert.equal(await run(installed, ["--version"], scriptEnv), expected);

  if (fs.existsSync(tarball)) {
    const bunEnv = envFor("bun");
    await run("bun", ["add", "-g", tarball], bunEnv);
    const bin = (name) => path.join(bunEnv.BUN_INSTALL, "bin", `${name}${exe}`);
    assert.equal(await run(bin("jbs"), ["--version"], bunEnv), expected);
    const offline = { ...bunEnv, JEO_BOT_NO_DOWNLOAD: "1" };
    for (const name of ["jbs", "jb", "jeobts"]) {
      assert.equal(await run(bin(name), ["--version"], offline), expected);
    }
    if (!windows) {
      // Without Node.js on PATH, the documented command makes plain `jbs` work.
      const tools = path.join(work, "bun-only");
      fs.mkdirSync(tools);
      fs.symlinkSync(await run("bun", ["-e", "console.log(process.execPath)"], bunEnv), path.join(tools, "bun"));
      const bunOnly = { ...offline, PATH: `${tools}:${path.join(bunEnv.BUN_INSTALL, "bin")}` };
      const safe = ["--env-file=/dev/null", "--config=/dev/null"];
      assert.equal(await run("bun", [...safe, bin("jbs"), "--version"], bunOnly), expected);
      assert.equal(await run("jbs", ["--version"], bunOnly), expected);
    }
  } else {
    console.log(`no ${path.basename(tarball)} here, skipping the bun install`);
  }
  console.log(`smoke test passed for ${expected} on ${process.platform}-${process.arch}`);
} finally {
  server.closeAllConnections();
  server.close();
  fs.rmSync(work, { recursive: true, force: true });
}
