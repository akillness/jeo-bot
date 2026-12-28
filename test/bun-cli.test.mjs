import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const binScript = path.join(root, "bin/jeobts.mjs");
const ext = process.platform === "win32" ? ".exe" : "";
const platArch = `${process.platform}-${process.arch}`;

function findBunBinary() {
  const res = spawnSync("bun", ["--version"], { encoding: "utf8" });
  if (!res.error && res.status === 0) {
    return "bun";
  }
  return null;
}

function resolveNativeBinary() {
  const candidates = [];
  if (process.env.JEO_BOT_BIN && process.env.JEO_BOT_BIN.trim()) {
    candidates.push(path.resolve(process.env.JEO_BOT_BIN.trim()));
  }
  candidates.push(
    path.join(root, "target", "release", `jbs${ext}`),
    path.join(root, "target", "debug", `jbs${ext}`),
  );
  for (const candidate of candidates) {
    try {
      if (fs.statSync(candidate).isFile()) {
        return candidate;
      }
    } catch {
      // continue checking
    }
  }
  return null;
}

function makeIsolatedEnv(tmpBase, extra = {}) {
  const fakeHome = path.join(tmpBase, "home");
  const botHome = path.join(tmpBase, "jeo-bot-home");
  fs.mkdirSync(fakeHome, { recursive: true });
  fs.mkdirSync(botHome, { recursive: true });

  const env = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (k.toUpperCase().startsWith("HARNESS_")) continue;
    if (k === "JEO_BOTS_HOME" || k === "JEO_CONFIG_DIR" || k === "JEO_BOT_BIN") continue;
    env[k] = v;
  }
  env.HOME = fakeHome;
  env.USERPROFILE = fakeHome;
  env.JEO_BOT_HOME = botHome;
  Object.assign(env, extra);
  return { env, fakeHome, botHome };
}

function findInstalledBin(binDir, name) {
  const candidates =
    process.platform === "win32"
      ? [`${name}.exe`, `${name}.cmd`, `${name}.bunx`, name]
      : [name];
  for (const c of candidates) {
    const full = path.join(binDir, c);
    if (fs.existsSync(full)) {
      return full;
    }
  }
  return null;
}

test("direct bun execution of bin/jeobts.mjs and maintenance scripts", (t) => {
  const bunBin = findBunBinary();
  if (!bunBin) {
    t.skip("bun binary not found on PATH");
    return;
  }
  const nativeBin = resolveNativeBinary();
  assert.ok(nativeBin, "native JeoBts binary must exist or JEO_BOT_BIN must be set");

  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-bun-direct-"));
  try {
    const { env } = makeIsolatedEnv(tmpBase, { JEO_BOT_BIN: nativeBin });

    const ver = spawnSync(bunBin, [binScript, "--version"], { env, encoding: "utf8" });
    assert.equal(ver.status, 0, ver.stderr);
    assert.match(ver.stdout.trim(), /^JeoBts v\d+\.\d+\.\d+$/);

    const doc = spawnSync(bunBin, [binScript, "doctor", "--json"], { env, encoding: "utf8" });
    assert.equal(doc.status, 0, doc.stderr);
    const docJson = JSON.parse(doc.stdout);
    assert.equal(docJson.standalone, true);
    assert.equal(docJson.policy_all_passed, true);
    assert.equal(docJson.rattle_compiler_executed, false);
    assert.ok(!doc.stdout.includes("@"), "doctor --json must not emit emails");
    assert.ok(!/sk-ant-|ghp_|xoxb-/i.test(doc.stdout), "doctor --json must not emit tokens");

    const badTypo = spawnSync(bunBin, [binScript, "ask", "alpha", "hi", "--dryrun"], {
      env,
      encoding: "utf8",
    });
    assert.notEqual(badTypo.status, 0);
    assert.match(badTypo.stderr, /unknown option '--dryrun'/);

    const parity = spawnSync(bunBin, [path.join(root, "scripts/check-rattle-parity.mjs")], {
      cwd: root,
      encoding: "utf8",
    });
    assert.equal(parity.status, 0, parity.stderr);
    assert.equal(JSON.parse(parity.stdout).ok, true);

    const verCheck = spawnSync(bunBin, [path.join(root, "scripts/check-version.mjs")], {
      cwd: root,
      encoding: "utf8",
    });
    assert.equal(verCheck.status, 0, verCheck.stderr);
    assert.equal(JSON.parse(verCheck.stdout).ok, true);
    assert.equal(JSON.parse(verCheck.stdout).name, "jeobts");

    const okBump = spawnSync(
      bunBin,
      [path.join(root, "scripts/check-version.mjs"), "--check-bump", "0.0.1", "0.0.2"],
      { cwd: root, encoding: "utf8" },
    );
    assert.equal(okBump.status, 0, okBump.stderr);

    for (const [prev, next] of [
      ["0.0.1", "0.1.0"],
      ["0.0.1", "0.0.3"],
      ["0.0.2", "0.0.1"],
    ]) {
      const badBump = spawnSync(
        bunBin,
        [path.join(root, "scripts/check-version.mjs"), "--check-bump", prev, next],
        { cwd: root, encoding: "utf8" },
      );
      assert.notEqual(badBump.status, 0, `expected ${prev} -> ${next} to be rejected`);
    }

    const pkgCheck = spawnSync(bunBin, [path.join(root, "scripts/check-package.mjs")], {
      cwd: root,
      encoding: "utf8",
    });
    assert.equal(pkgCheck.status, 0, pkgCheck.stderr);
    assert.equal(JSON.parse(pkgCheck.stdout).ok, true);
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});

test("isolated bun add -g from packed tarball (no --trust, jbs + jeobts + jb, realpath, fallback)", (t) => {
  const bunBin = findBunBinary();
  if (!bunBin) {
    t.skip("bun binary not found on PATH");
    return;
  }
  const nativeBin = resolveNativeBinary();
  assert.ok(nativeBin, "native JeoBts binary must exist or JEO_BOT_BIN must be set");

  const pkg = JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8"));
  assert.equal(pkg.name, "jeobts");
  assert.equal(pkg.bin?.jbs, "bin/jeobts.mjs");
  assert.equal(pkg.bin?.jeobts, "bin/jeobts.mjs");
  assert.equal(pkg.bin?.jb, "bin/jeobts.mjs");
  for (const hook of ["preinstall", "install", "postinstall"]) {
    assert.equal(
      Object.prototype.hasOwnProperty.call(pkg.scripts || {}, hook),
      false,
      `package.json must not define scripts.${hook}`,
    );
  }

  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-bun-e2e-"));
  try {
    const packDir = path.join(tmpBase, "pack");
    const bunInstallDir = path.join(tmpBase, "bun");
    const bunCacheDir = path.join(tmpBase, "bun-cache");
    fs.mkdirSync(packDir, { recursive: true });
    fs.mkdirSync(bunInstallDir, { recursive: true });
    fs.mkdirSync(bunCacheDir, { recursive: true });

    // 1. Pack tarball
    const npmBin = process.platform === "win32" ? "npm.cmd" : "npm";
    const packRes = spawnSync(npmBin, ["pack", "--pack-destination", packDir, "--silent"], {
      cwd: root,
      encoding: "utf8",
      shell: process.platform === "win32",
    });
    assert.equal(packRes.status, 0, packRes.stderr);
    const tarballName = packRes.stdout.trim().split(/\r?\n/).pop();
    assert.ok(tarballName && tarballName.endsWith(".tgz"), `unexpected tarball name: ${tarballName}`);
    const tarballPath = path.join(packDir, tarballName);
    assert.equal(fs.existsSync(tarballPath), true);

    // 2. Install globally into isolated BUN_INSTALL without --trust
    const bunGlobalEnv = {
      ...process.env,
      BUN_INSTALL: bunInstallDir,
      BUN_INSTALL_CACHE_DIR: bunCacheDir,
    };
    const installRes = spawnSync(bunBin, ["add", "-g", tarballPath], {
      env: bunGlobalEnv,
      encoding: "utf8",
    });
    assert.equal(installRes.status, 0, `${installRes.stdout}\n${installRes.stderr}`);

    // 3. Verify jbs plus the jeobts and jb aliases exist in <BUN_INSTALL>/bin
    const bunBinDir = path.join(bunInstallDir, "bin");
    const jbsCmd = findInstalledBin(bunBinDir, "jbs");
    const jeobtsCmd = findInstalledBin(bunBinDir, "jeobts");
    const jbCmd = findInstalledBin(bunBinDir, "jb");
    assert.ok(jbsCmd, `jbs binary missing in ${bunBinDir}`);
    assert.ok(jeobtsCmd, `jeobts binary missing in ${bunBinDir}`);
    assert.ok(jbCmd, `jb binary missing in ${bunBinDir}`);

    // 4. Resolution via $JEO_BOT_HOME/bin (no JEO_BOT_BIN set)
    const { env: homeBinEnv, botHome } = makeIsolatedEnv(path.join(tmpBase, "case-homebin"));
    const cachedBinDir = path.join(botHome, "bin");
    fs.mkdirSync(cachedBinDir, { recursive: true });
    const cachedBin = path.join(cachedBinDir, `jbs${ext}`);
    fs.copyFileSync(nativeBin, cachedBin);
    if (process.platform !== "win32") {
      fs.chmodSync(cachedBin, 0o755);
    }

    for (const [label, cmd, args] of [
      ["jbs --version", jbsCmd, ["--version"]],
      ["jeobts --version", jeobtsCmd, ["--version"]],
      ["jb --version", jbCmd, ["--version"]],
      ["bun jbs doctor --json", bunBin, [jbsCmd, "doctor", "--json"]],
      ["bun jeobts doctor --json", bunBin, [jeobtsCmd, "doctor", "--json"]],
      ["bun jb doctor --json", bunBin, [jbCmd, "doctor", "--json"]],
    ]) {
      const res = spawnSync(cmd, args, { env: homeBinEnv, encoding: "utf8" });
      assert.equal(res.status, 0, `${label} failed: ${res.stderr}`);
      if (label.includes("doctor")) {
        const docJson = JSON.parse(res.stdout);
        assert.equal(docJson.standalone, true);
        assert.equal(docJson.policy_all_passed, true);
      } else {
        assert.match(res.stdout.trim(), /^JeoBts v\d+\.\d+\.\d+$/);
      }
    }

    // 5. Resolution via JEO_BOT_BIN override
    const { env: overrideEnv } = makeIsolatedEnv(path.join(tmpBase, "case-override"), {
      JEO_BOT_BIN: nativeBin,
    });
    for (const [label, cmd] of [
      ["jbs override", jbsCmd],
      ["jb override", jbCmd],
    ]) {
      const res = spawnSync(cmd, ["--version"], { env: overrideEnv, encoding: "utf8" });
      assert.equal(res.status, 0, `${label} failed: ${res.stderr}`);
      assert.match(res.stdout.trim(), /^JeoBts v\d+\.\d+\.\d+$/);
    }

    // 6. Symlink realpathSync resolution of pkgRoot/dist/
    const installedPkgDir = path.join(
      bunInstallDir,
      "install",
      "global",
      "node_modules",
      "jeobts",
    );
    assert.equal(fs.existsSync(installedPkgDir), true, `missing ${installedPkgDir}`);
    const distDir = path.join(installedPkgDir, "dist");
    fs.mkdirSync(distDir, { recursive: true });
    const distBin = path.join(distDir, `jbs-${platArch}${ext}`);
    fs.copyFileSync(nativeBin, distBin);
    if (process.platform !== "win32") {
      fs.chmodSync(distBin, 0o755);
    }

    const { env: emptyEnv } = makeIsolatedEnv(path.join(tmpBase, "case-realpath"));
    for (const [label, cmd, args] of [
      ["jbs symlink dist", jbsCmd, ["--version"]],
      ["bun jb symlink dist", bunBin, [jbCmd, "--version"]],
    ]) {
      const res = spawnSync(cmd, args, { env: emptyEnv, encoding: "utf8" });
      assert.equal(res.status, 0, `${label} failed: ${res.stderr}`);
      assert.match(res.stdout.trim(), /^JeoBts v\d+\.\d+\.\d+$/);
    }

    // 7. Missing-binary fallback guidance
    fs.rmSync(distDir, { recursive: true, force: true });
    const missingRes = spawnSync(bunBin, [jbsCmd, "--version"], {
      env: emptyEnv,
      encoding: "utf8",
    });
    assert.equal(missingRes.status, 1, `expected exit 1, got ${missingRes.status}`);
    assert.match(missingRes.stderr, /JeoBts native binary not found/);
    assert.match(missingRes.stderr, /https:\/\/github\.com\/akillness\/jeo-bot\/releases\/latest/);

    // 8. Bun-only PATH check (POSIX)
    if (process.platform !== "win32") {
      const whichRes = spawnSync("which", [bunBin], { encoding: "utf8" });
      assert.equal(whichRes.status, 0, whichRes.stderr);
      const bunDir = path.dirname(whichRes.stdout.trim());
      const { env: bunOnlyEnv } = makeIsolatedEnv(path.join(tmpBase, "case-bunonly"), {
        PATH: `${bunDir}:/usr/bin:/bin`,
        JEO_BOT_BIN: nativeBin,
      });
      const bunOnlyRes = spawnSync(bunBin, [jbsCmd, "--version"], {
        env: bunOnlyEnv,
        encoding: "utf8",
      });
      assert.equal(bunOnlyRes.status, 0, bunOnlyRes.stderr);
      assert.match(bunOnlyRes.stdout.trim(), /^JeoBts v\d+\.\d+\.\d+$/);
    }
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});
