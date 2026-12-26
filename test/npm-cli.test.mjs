import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const binScript = path.join(root, "bin/jeo-bot.mjs");

function makeZeroOrcaEnv(tmpBase) {
  const fakeHome = path.join(tmpBase, "home");
  const botHome = path.join(tmpBase, "jeo-bot-home");
  const workspace = path.join(tmpBase, "workspace");
  fs.mkdirSync(fakeHome, { recursive: true });
  fs.mkdirSync(workspace, { recursive: true });

  const env = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (k.toUpperCase().startsWith("ORCA_")) continue;
    if (k === "JEO_BOTS_HOME" || k === "JEO_CONFIG_DIR") continue;
    env[k] = v;
  }
  env.HOME = fakeHome;
  env.USERPROFILE = fakeHome;
  env.JEO_BOT_HOME = botHome;
  env.PATH = (process.env.PATH || "")
    .split(path.delimiter)
    .filter((seg) => !seg.toLowerCase().includes("orca"))
    .join(path.delimiter);
  return { env, fakeHome, botHome, workspace };
}

function runCli(args, env) {
  const res = spawnSync(process.execPath, [binScript, ...args], {
    env,
    encoding: "utf8",
  });
  return res;
}

test("jeo-bot npm CLI E2E in zero-Orca temp HOME", () => {
  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-e2e-"));
  try {
    const { env, workspace } = makeZeroOrcaEnv(tmpBase);

    // 1. version & help
    const ver = runCli(["--version"], env);
    assert.equal(ver.status, 0, ver.stderr);
    assert.match(ver.stdout.trim(), /^jeo-bot v\d+\.\d+\.\d+$/);

    const help = runCli(["--help"], env);
    assert.equal(help.status, 0, help.stderr);
    assert.match(help.stdout, /COMMANDS:/);

    // 2. doctor
    const doc = runCli(["doctor", "--json"], env);
    assert.equal(doc.status, 0, doc.stderr);
    const docJson = JSON.parse(doc.stdout);
    assert.equal(docJson.orca_required, false);
    assert.equal(docJson.policy_all_passed, true);
    assert.equal(docJson.rattle_compiler_executed, false);

    // 3. create / list / show / edit
    for (const slug of ["alpha", "beta"]) {
      const created = runCli(
        ["create", slug, "--slug", slug, "--workspace", workspace, "--access", "readonly", "--json"],
        env,
      );
      assert.equal(created.status, 0, created.stderr);
    }
    const list = runCli(["list", "--json"], env);
    assert.equal(list.status, 0, list.stderr);
    assert.equal(JSON.parse(list.stdout).bots.length, 2);

    const show = runCli(["show", "alpha"], env);
    assert.equal(show.status, 0, show.stderr);
    assert.equal(JSON.parse(show.stdout).slug, "alpha");

    const edit = runCli(["edit", "alpha", "--description", "Primary secretary", "--json"], env);
    assert.equal(edit.status, 0, edit.stderr);
    assert.equal(JSON.parse(edit.stdout).description, "Primary secretary");

    // 4. ask --dry-run
    const ask = runCli(["ask", "alpha", "Summarize morning agenda", "--dry-run", "--json"], env);
    assert.equal(ask.status, 0, ask.stderr);
    const askJson = JSON.parse(ask.stdout);
    assert.equal(askJson.dry_run, true);
    assert.match(askJson.text, /dry-run:alpha/);

    // 5. room: @mention handoff, ignore fenced/backtick/blockquote, NO_REPLY, cap, stop
    const roomRes = runCli(
      ["room", "create", "ops", "--members", "alpha,beta", "--max-hops", "2", "--max-turns", "12", "--json"],
      env,
    );
    assert.equal(roomRes.status, 0, roomRes.stderr);
    const roomId = JSON.parse(roomRes.stdout).id;

    const ignored = runCli(
      [
        "room",
        "post",
        roomId,
        "Check `@alpha` and ```@alpha```\n> @beta\nonly @alpha",
        "--dry-run",
        "--mock-reply",
        "alpha=passing to @beta",
        "--mock-reply",
        "beta=bouncing back to @alpha",
        "--json",
      ],
      env,
    );
    assert.equal(ignored.status, 0, ignored.stderr);
    const postJson = JSON.parse(ignored.stdout);
    assert.equal(postJson.bot_messages.length, 2);
    assert.ok(postJson.handoffs.some((h) => h.status === "capped"));

    const quiet = runCli(
      [
        "room",
        "post",
        roomId,
        "ping @alpha",
        "--dry-run",
        "--mock-reply",
        "alpha=NO_REPLY",
        "--json",
      ],
      env,
    );
    assert.equal(quiet.status, 0, quiet.stderr);
    const quietJson = JSON.parse(quiet.stdout);
    assert.equal(quietJson.bot_messages.length, 0);
    assert.ok(quietJson.handoffs.some((h) => h.status === "quiet"));

    const stop = runCli(["room", "stop", roomId, "--json"], env);
    assert.equal(stop.status, 0, stop.stderr);
    assert.ok(JSON.parse(stop.stdout).stopped_through_seq >= quietJson.human_message.sequence);

    // 6. schedule add / list / tick / remove
    const sch = runCli(
      [
        "schedule",
        "add",
        "--bot",
        "alpha",
        "--name",
        "morning-check",
        "--every-ms",
        "1000",
        "--prompt",
        "Check inbox",
        "--json",
      ],
      env,
    );
    assert.equal(sch.status, 0, sch.stderr);
    const ruleId = JSON.parse(sch.stdout).id;

    const tick = runCli(["schedule", "tick", "--dry-run", "--json"], env);
    assert.equal(tick.status, 0, tick.stderr);
    assert.equal(JSON.parse(tick.stdout).ran, 1);

    const rmSch = runCli(["schedule", "remove", ruleId, "--json"], env);
    assert.equal(rmSch.status, 0, rmSch.stderr);
    assert.equal(JSON.parse(rmSch.stdout).ok, true);

    // 7. memory add / list / search / forget
    const memAdd = runCli(["memory", "add", "alpha", "Prefers concise daily briefs", "--json"], env);
    assert.equal(memAdd.status, 0, memAdd.stderr);
    const memId = JSON.parse(memAdd.stdout).id;

    const memSearch = runCli(["memory", "search", "daily", "--bot", "alpha", "--json"], env);
    assert.equal(memSearch.status, 0, memSearch.stderr);
    assert.equal(JSON.parse(memSearch.stdout).memories.length, 1);

    const memForget = runCli(["memory", "forget", memId, "--json"], env);
    assert.equal(memForget.status, 0, memForget.stderr);
    assert.equal(JSON.parse(memForget.stdout).ok, true);

    // 8. mcp list
    const mcp = runCli(["mcp", "list", "alpha", "--json"], env);
    assert.equal(mcp.status, 0, mcp.stderr);
    assert.deepEqual(JSON.parse(mcp.stdout).servers, []);

    // 9. policy verify
    const pol = runCli(["policy", "verify", "--json"], env);
    assert.equal(pol.status, 0, pol.stderr);
    const polJson = JSON.parse(pol.stdout);
    assert.equal(polJson.all_passed, true);
    assert.equal(polJson.rattle_compiler_executed, false);

    // 10. orch backends & status
    const backends = runCli(["orch", "backends", "--json"], env);
    assert.equal(backends.status, 0, backends.stderr);
    const bList = JSON.parse(backends.stdout).backends;
    const orca = bList.find((b) => b.kind === "orca");
    assert.equal(orca.opt_in_only, true);

    const orchStatus = runCli(["orch", "status", "--json"], env);
    assert.equal(orchStatus.status, 0, orchStatus.stderr);
    assert.notEqual(JSON.parse(orchStatus.stdout).resolved, "orca");

    // 11. import --dry-run with zero ~/.jeo/bots or ~/.orca/bots
    const imp = runCli(["import", "--dry-run", "--json"], env);
    assert.equal(imp.status, 0, imp.stderr);
    const impJson = JSON.parse(imp.stdout);
    assert.deepEqual(impJson.sources, []);
    assert.deepEqual(impJson.imported, []);
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});
