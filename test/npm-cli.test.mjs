import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const binScript = path.join(root, "bin/jeobts.mjs");

function makeIsolatedEnv(tmpBase) {
  const fakeHome = path.join(tmpBase, "home");
  const botHome = path.join(tmpBase, "jeo-bot-home");
  const workspace = path.join(tmpBase, "workspace");
  fs.mkdirSync(fakeHome, { recursive: true });
  fs.mkdirSync(workspace, { recursive: true });

  const env = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (k.toUpperCase().startsWith("HARNESS_")) continue;
    if (k === "JEO_BOTS_HOME" || k === "JEO_CONFIG_DIR") continue;
    env[k] = v;
  }
  env.HOME = fakeHome;
  env.USERPROFILE = fakeHome;
  env.JEO_BOT_HOME = botHome;
  return { env, fakeHome, botHome, workspace };
}

function runCli(args, env) {
  const res = spawnSync(process.execPath, [binScript, ...args], {
    env,
    encoding: "utf8",
  });
  return res;
}

test("JeoBts npm CLI E2E in isolated standalone temp HOME", () => {
  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-e2e-"));
  try {
    const { env, workspace } = makeIsolatedEnv(tmpBase);

    // 1. version & help
    const ver = runCli(["--version"], env);
    assert.equal(ver.status, 0, ver.stderr);
    assert.match(ver.stdout.trim(), /^JeoBts v\d+\.\d+\.\d+$/);

    const help = runCli(["--help"], env);
    assert.equal(help.status, 0, help.stderr);
    assert.match(help.stdout, /COMMANDS:/);

    // 2. doctor
    const doc = runCli(["doctor", "--json"], env);
    assert.equal(doc.status, 0, doc.stderr);
    const docJson = JSON.parse(doc.stdout);
    assert.equal(docJson.standalone, true);
    assert.equal(docJson.policy_all_passed, true);
    assert.equal(docJson.rattle_compiler_executed, false);
    assert.equal(typeof docJson.claude_cli_available, "boolean");
    assert.equal(typeof docJson.claude_cli_logged_in, "boolean");
    assert.ok(!doc.stdout.includes("@"), "doctor --json must not emit emails");
    assert.ok(!/sk-ant-|ghp_|xoxb-/i.test(doc.stdout), "doctor --json must not emit tokens");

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

    // 10. orch backends & status (native standalone only: tmux + headless)
    const backends = runCli(["orch", "backends", "--json"], env);
    assert.equal(backends.status, 0, backends.stderr);
    const bList = JSON.parse(backends.stdout).backends;
    assert.deepEqual(
      bList.map((b) => b.kind).sort(),
      ["headless", "tmux"],
    );

    const orchStatus = runCli(["orch", "status", "--json"], env);
    assert.equal(orchStatus.status, 0, orchStatus.stderr);
    assert.ok(["tmux", "headless"].includes(JSON.parse(orchStatus.stdout).resolved));

    // 11. import --dry-run with no source dirs
    const imp = runCli(["import", "--dry-run", "--json"], env);
    assert.equal(imp.status, 0, imp.stderr);
    const impJson = JSON.parse(imp.stdout);
    assert.deepEqual(impJson.sources, []);
    assert.deepEqual(impJson.imported, []);

    // 11b. unknown flag typo --dryrun rejected non-zero
    const badTypo = runCli(["ask", "alpha", "hi", "--dryrun"], env);
    assert.notEqual(badTypo.status, 0);
    assert.match(badTypo.stderr, /unknown option '--dryrun'/);

    // 12. claude-cli provider validation on create and ask
    const ccCreate = runCli(
      [
        "create",
        "ccbot",
        "--slug",
        "ccbot",
        "--workspace",
        workspace,
        "--access",
        "readonly",
        "--provider",
        "claude-cli",
        "--json",
      ],
      env,
    );
    assert.equal(ccCreate.status, 0, ccCreate.stderr);
    assert.equal(JSON.parse(ccCreate.stdout).provider, "claude-cli");

    const badCreate = runCli(
      ["create", "badbot", "--slug", "badbot", "--workspace", workspace, "--provider", "bogus"],
      env,
    );
    assert.notEqual(badCreate.status, 0);

    const badAsk = runCli(["ask", "alpha", "hi", "--provider", "bogus", "--dry-run"], env);
    assert.notEqual(badAsk.status, 0);

    // 13. jeo-skills token optimization (SKILL.toon preference, abstention, budget telemetry) & 3-tier memory
    const extSkills = path.join(tmpBase, "ext-skills");
    for (const [name, desc] of [
      ["rattle-audit", "Verify formal Rattle specs and static parity"],
      ["sqlite-wal", "Manage SQLite WAL storage and FTS5 recall"],
      ["docker-ops", "Inspect container builds and compose stacks"],
    ]) {
      const sdir = path.join(extSkills, name);
      fs.mkdirSync(sdir, { recursive: true });
      fs.writeFileSync(path.join(sdir, "SKILL.toon"), `N:${name}\nD:${desc}\n`);
      fs.writeFileSync(
        path.join(sdir, "SKILL.md"),
        `# ${name}\n${desc}\n${"Detailed skill documentation line.\n".repeat(90)}`,
      );
    }
    const routedAsk = runCli(
      ["ask", "alpha", "Check rattle-audit parity", "--skills-dir", extSkills, "--dry-run", "--json"],
      env,
    );
    assert.equal(routedAsk.status, 0, routedAsk.stderr);
    const routedBudget = JSON.parse(routedAsk.stdout).budget;
    assert.equal(routedBudget.skills_total, 3);
    assert.equal(routedBudget.skills_selected, 1);
    assert.equal(routedBudget.toon_skills_used, 1);
    assert.ok(routedBudget.estimated_tokens_saved > 0);
    assert.ok(routedBudget.savings_percent > 50);

    const abstainAsk = runCli(
      ["ask", "alpha", "hello thanks ok", "--skills-dir", extSkills, "--dry-run", "--json"],
      env,
    );
    assert.equal(abstainAsk.status, 0, abstainAsk.stderr);
    const abstainBudget = JSON.parse(abstainAsk.stdout).budget;
    assert.equal(abstainBudget.skills_selected, 0);
    assert.ok(abstainBudget.estimated_tokens_saved > 0);

    for (const fact of [
      "Old quarterly budget note archived",
      "Old onboarding checklist archived",
      "Recent standup preference kept",
    ]) {
      const addRes = runCli(["memory", "add", "alpha", fact, "--json"], env);
      assert.equal(addRes.status, 0, addRes.stderr);
    }
    const compactRes = runCli(["memory", "compact", "alpha", "--keep", "1", "--json"], env);
    assert.equal(compactRes.status, 0, compactRes.stderr);
    const compactJson = JSON.parse(compactRes.stdout);
    assert.equal(compactJson.kept_core_lines, 1);
    assert.equal(compactJson.archived_lines, 2);

    const statsRes = runCli(["memory", "stats", "alpha", "--json"], env);
    assert.equal(statsRes.status, 0, statsRes.stderr);
    const statsJson = JSON.parse(statsRes.stdout);
    assert.equal(statsJson.core_lines, 1);
    assert.ok(statsJson.archival_files.includes("archive.md"));
    assert.equal(statsJson.archival_lines, 2);

    const recallAsk = runCli(
      ["ask", "alpha", "What about quarterly budget note?", "--dry-run", "--json"],
      env,
    );
    assert.equal(recallAsk.status, 0, recallAsk.stderr);
    const recallBudget = JSON.parse(recallAsk.stdout).budget;
    assert.equal(recallBudget.core_memory_lines, 1);
    assert.ok(recallBudget.recall_hits >= 1);

    // 14. CLAUDE_CONFIG_DIR parent-env pass-through with ambient harness & secrets stripped, plus --system-prompt-file
    if (process.platform !== "win32") {
      const stubBinDir = path.join(tmpBase, "stub-bin");
      fs.mkdirSync(stubBinDir, { recursive: true });
      const stubPath = path.join(stubBinDir, "claude");
      fs.writeFileSync(
        stubPath,
        `#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "2.1.0"
  exit 0
fi
if [ "$1" = "auth" ] && [ "$2" = "status" ]; then
  if [ "\${CLAUDE_CONFIG_DIR:-MISSING}" = "/tmp/expected-cfg-dir" ] && [ -z "\${HARNESS_SESSION_ID:-}" ] && [ -z "\${GITHUB_TOKEN:-}" ]; then
    printf '{"loggedIn":true,"authMethod":"claude.ai"}\\n'
    exit 0
  fi
  printf '{"loggedIn":false}\\n'
  exit 1
fi
cat >/dev/null
HAS_PFILE=0
for arg in "$@"; do
  if [ "$arg" = "--system-prompt-file" ]; then HAS_PFILE=1; fi
done
if [ "$HAS_PFILE" = "1" ] && [ "\${CLAUDE_CONFIG_DIR:-MISSING}" = "/tmp/expected-cfg-dir" ] && [ -z "\${HARNESS_SESSION_ID:-}" ] && [ -z "\${GITHUB_TOKEN:-}" ]; then
  printf '{"is_error":false,"result":"CFG_OK"}\\n'
  exit 0
fi
printf '{"is_error":true,"result":"BAD_ENV"}\\n'
exit 2
`,
        { mode: 0o755 },
      );
      const cliEnv = {
        ...env,
        PATH: `${stubBinDir}${path.delimiter}${env.PATH}`,
        CLAUDE_CONFIG_DIR: "/tmp/expected-cfg-dir",
        HARNESS_SESSION_ID: "must-be-stripped",
        GITHUB_TOKEN: "ghp_must_be_stripped",
      };
      const ccLive = runCli(["ask", "ccbot", "ping", "--provider", "claude-cli", "--json"], cliEnv);
      assert.equal(ccLive.status, 0, ccLive.stderr);
      assert.equal(JSON.parse(ccLive.stdout).text, "CFG_OK");

      // R3-L1: When JEO_BOT_HOME is unset, shared ~/.jeobts/tmp is used and stale prompt files are swept.
      const unsetHomeEnv = { ...cliEnv };
      delete unsetHomeEnv.JEO_BOT_HOME;
      const defaultSharedTmp = path.join(unsetHomeEnv.HOME, ".jeobts", "tmp");
      fs.mkdirSync(defaultSharedTmp, { recursive: true });
      const stalePrompt = path.join(defaultSharedTmp, "prompt-999999-stale.txt");
      fs.writeFileSync(stalePrompt, "stale secret memory");
      const ccCreateDefault = runCli(
        ["create", "ccdef", "--slug", "ccdef", "--workspace", workspace, "--provider", "claude-cli", "--json"],
        unsetHomeEnv,
      );
      assert.equal(ccCreateDefault.status, 0, ccCreateDefault.stderr);
      const ccDefaultAsk = runCli(
        ["ask", "ccdef", "ping", "--provider", "claude-cli", "--json"],
        unsetHomeEnv,
      );
      assert.equal(ccDefaultAsk.status, 0, ccDefaultAsk.stderr);
      assert.equal(fs.existsSync(stalePrompt), false, "R3-L1: stale prompt file must be swept with JEO_BOT_HOME unset");

      // Fail-closed check: unauthenticated auth status must still be rejected.
      const loggedOutEnv = { ...cliEnv, CLAUDE_CONFIG_DIR: "/tmp/logged-out-cfg-dir" };
      const ccLoggedOutAsk = runCli(
        ["ask", "ccbot", "ping", "--provider", "claude-cli", "--json"],
        loggedOutEnv,
      );
      assert.notEqual(ccLoggedOutAsk.status, 0, "unauthenticated claude-cli must fail closed");
      assert.match(ccLoggedOutAsk.stderr, /not logged in|auth login claude/i);
    }

    // 15. Discord & Slack channels CLI lifecycle, env-var-only secrets, redaction, chunking, and rm guard
    const rawSecretAdd = runCli(
      ["channel", "add", "bad-raw", "--kind", "slack", "--bot", "alpha", "--token-env", "xoxb-raw-secret"],
      env,
    );
    assert.notEqual(rawSecretAdd.status, 0);
    assert.match(rawSecretAdd.stderr, /raw secret|environment variable/i);
    assert.ok(!rawSecretAdd.stderr.includes("xoxb-raw-secret"), "R2-L9: must not echo raw secret");

    const badEnvName = "alphaSecretNotEnv99";
    const badEnvAdd = runCli(
      ["channel", "add", "bad-name", "--kind", "slack", "--bot", "alpha", "--token-env", badEnvName],
      env,
    );
    assert.notEqual(badEnvAdd.status, 0);
    assert.ok(!badEnvAdd.stderr.includes(badEnvName), "R2-L9: must not echo invalid env name value");

    // R2-L10: schedule add --delivery discord|slack requires a target/channel
    const badSchedDisc = runCli(
      [
        "schedule",
        "add",
        "--bot",
        "alpha",
        "--name",
        "bad-disc",
        "--every-ms",
        "60000",
        "--prompt",
        "hi",
        "--delivery",
        "discord",
      ],
      env,
    );
    assert.notEqual(badSchedDisc.status, 0);
    assert.match(badSchedDisc.stderr, /target|channel|webhook/i);

    const badChFlag = runCli(["channel", "list", "--bogus"], env);
    assert.notEqual(badChFlag.status, 0);
    assert.match(badChFlag.stderr, /unknown option '--bogus'/);

    const secretSentinel = "xoxb-SUPER-SECRET-SENTINEL-VALUE-9999";
    const chEnv = { ...env, E2E_SLACK_BOT_TOKEN: secretSentinel };
    const chSlackAdd = runCli(
      [
        "channel",
        "add",
        "ops-slack",
        "--kind",
        "slack",
        "--bot",
        "alpha",
        "--token-env",
        "E2E_SLACK_BOT_TOKEN",
        "--signing-secret-env",
        "E2E_SLACK_SIGNING_SECRET",
        "--channel-id",
        "C01234567",
        "--json",
      ],
      chEnv,
    );
    assert.equal(chSlackAdd.status, 0, chSlackAdd.stderr);
    const chSlackJson = JSON.parse(chSlackAdd.stdout);
    assert.equal(chSlackJson.env_status.token_env_set, true);
    assert.equal(chSlackJson.env_status.signing_secret_env_set, false);
    assert.ok(!chSlackAdd.stdout.includes(secretSentinel), "channel add must never echo secret values");

    const chShow = runCli(["channel", "show", "ops-slack", "--json"], chEnv);
    assert.equal(chShow.status, 0, chShow.stderr);
    assert.ok(!chShow.stdout.includes(secretSentinel), "channel show must never echo secret values");
    assert.equal(JSON.parse(chShow.stdout).env_status.token_env_set, true);

    const chDiscAdd = runCli(
      [
        "channel",
        "add",
        "ops-discord",
        "--kind",
        "discord",
        "--bot",
        "alpha",
        "--webhook-env",
        "E2E_DISCORD_WEBHOOK_URL",
        "--public-key-env",
        "E2E_DISCORD_PUBLIC_KEY",
        "--json",
      ],
      chEnv,
    );
    assert.equal(chDiscAdd.status, 0, chDiscAdd.stderr);

    const chTest = runCli(["channel", "test", "ops-discord", "--dry-run", "--json"], chEnv);
    assert.equal(chTest.status, 0, chTest.stderr);
    const chTestJson = JSON.parse(chTest.stdout);
    assert.equal(chTestJson.dry_run, true);
    assert.deepEqual(chTestJson.payloads[0].allowed_mentions, { parse: [] });

    const longKo = "한글🚀".repeat(1200);
    const fakeDiscHook = "https://discord.com/api/webhooks/123456789/SECRETTOKEN_XYZ";
    const fakePtbHook = "https://ptb.discord.com/api/webhooks/111/SECRET_PTB";
    const fakeCanaryHook = "https://canary.discord.com/api/v10/webhooks/222/SECRET_CANARY";
    const fakeSlackHook = "https://hooks.slack.com/services/T111/B222/SECRET_SLACK_XYZ";
    const chSend = runCli(
      [
        "channel",
        "send",
        "ops-slack",
        "--message",
        `ping <!everyone> <!subteam^S12345|@eng>\napi_key: leaked-val\n${fakeDiscHook}\n${fakePtbHook}\n${fakeCanaryHook}\n${fakeSlackHook}\n${longKo}`,
        "--dry-run",
        "--json",
      ],
      chEnv,
    );
    assert.equal(chSend.status, 0, chSend.stderr);
    const chSendJson = JSON.parse(chSend.stdout);
    assert.ok(chSendJson.payloads.length >= 2);
    assert.ok(chSendJson.redacted_lines >= 5);
    const joinedSlack = chSendJson.payloads.map((p) => p.text).join("");
    assert.ok(!joinedSlack.includes("leaked-val"));
    assert.ok(!joinedSlack.includes("SECRETTOKEN_XYZ"), "R2-L2: discord webhook URL must be redacted");
    assert.ok(!joinedSlack.includes("SECRET_PTB"), "R3-L2: ptb discord webhook URL must be redacted");
    assert.ok(!joinedSlack.includes("SECRET_CANARY"), "R3-L2: canary versioned discord webhook URL must be redacted");
    assert.ok(!joinedSlack.includes("SECRET_SLACK_XYZ"), "R2-L2: slack webhook URL must be redacted");
    assert.ok(joinedSlack.includes("&lt;!everyone&gt;"));
    assert.ok(joinedSlack.includes("&lt;!subteam^S12345|@eng&gt;"), "R2-L3: subteam mention must be neutralized");

    // Interval guard outside 5..=3600
    const badInterval = runCli(
      ["channel", "listen", "ops-slack", "--once", "--interval-secs", "2"],
      chEnv,
    );
    assert.notEqual(badInterval.status, 0);
    assert.match(badInterval.stderr, /interval-secs must be in 5\.\.=3600/);

    const highInterval = runCli(
      ["channel", "listen", "ops-slack", "--once", "--interval-secs", "3601"],
      chEnv,
    );
    assert.notEqual(highInterval.status, 0);
    assert.match(highInterval.stderr, /interval-secs must be in 5\.\.=3600/);

    // remove_bot refused while referenced by channels
    const blockedRm = runCli(["rm", "alpha"], chEnv);
    assert.notEqual(blockedRm.status, 0);
    assert.match(blockedRm.stderr, /referenced by channel/);

    assert.equal(runCli(["channel", "remove", "ops-slack", "--json"], chEnv).status, 0);
    assert.equal(runCli(["channel", "remove", "ops-discord", "--json"], chEnv).status, 0);
    assert.equal(runCli(["rm", "alpha", "--json"], chEnv).status, 0);
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});

test("jbs setup wizard, router CLI, SSRF/secret guards, and router_trace E2E", () => {
  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-router-e2e-"));
  try {
    const { env, botHome, workspace } = makeIsolatedEnv(tmpBase);

    // 1. doctor --json exposes router_configured=false, router_available_routes=0 initially
    const docBefore = runCli(["doctor", "--json"], env);
    assert.equal(docBefore.status, 0, docBefore.stderr);
    const docBeforeJson = JSON.parse(docBefore.stdout);
    assert.equal(docBeforeJson.router_configured, false);
    assert.equal(docBeforeJson.router_available_routes, 0);

    // 2. setup --non-interactive --dry-run is strictly read-only
    const setupDry = runCli(
      [
        "setup",
        "--non-interactive",
        "--dry-run",
        "--skip-ollama-probe",
        "--strategy",
        "task_auto",
        "--providers",
        "openai,gemini",
        "--default-bot",
        "router-sec",
        "--workspace",
        workspace,
        "--json",
      ],
      env,
    );
    assert.equal(setupDry.status, 0, setupDry.stderr);
    const dryJson = JSON.parse(setupDry.stdout);
    assert.equal(dryJson.dry_run, true);
    assert.equal(dryJson.router_config.strategy, "task_auto");
    assert.equal(fs.existsSync(path.join(botHome, "router.json")), false);

    // 2b. setup on piped stdin without --yes/--non-interactive fails closed (L5)
    const setupNoYes = runCli(["setup", "--skip-ollama-probe", "--providers", "openai"], env);
    assert.notEqual(setupNoYes.status, 0);
    assert.match(setupNoYes.stderr, /--yes|--non-interactive/i);
    assert.equal(fs.existsSync(path.join(botHome, "router.json")), false);

    // 3. setup --non-interactive --yes writes 0600 router.json and creates router-backed default bot
    const rEnv = {
      ...env,
      OPENAI_API_KEY: "test-openai-sentinel-never-echoed",
      GEMINI_API_KEY: "test-gemini-sentinel-never-echoed",
    };
    const setupLive = runCli(
      [
        "setup",
        "--non-interactive",
        "--yes",
        "--skip-ollama-probe",
        "--strategy",
        "task_auto",
        "--providers",
        "openai,gemini",
        "--default-bot",
        "router-sec",
        "--workspace",
        workspace,
        "--json",
      ],
      rEnv,
    );
    assert.equal(setupLive.status, 0, setupLive.stderr);
    assert.ok(!setupLive.stdout.includes("test-openai-sentinel-never-echoed"));
    assert.ok(!setupLive.stdout.includes("test-gemini-sentinel-never-echoed"));
    const routerJsonPath = path.join(botHome, "router.json");
    assert.equal(fs.existsSync(routerJsonPath), true);
    if (process.platform !== "win32") {
      const mode = fs.statSync(routerJsonPath).mode & 0o777;
      assert.equal(mode, 0o600);
    }

    // 3b. setup overwrite requires --force (L5)
    const setupOverwriteNoForce = runCli(
      [
        "setup",
        "--non-interactive",
        "--yes",
        "--skip-ollama-probe",
        "--providers",
        "openai,gemini",
      ],
      rEnv,
    );
    assert.notEqual(setupOverwriteNoForce.status, 0);
    assert.match(setupOverwriteNoForce.stderr, /--force/i);

    const setupOverwriteForce = runCli(
      [
        "setup",
        "--non-interactive",
        "--yes",
        "--force",
        "--skip-ollama-probe",
        "--providers",
        "openai,gemini",
      ],
      rEnv,
    );
    assert.equal(setupOverwriteForce.status, 0, setupOverwriteForce.stderr);

    // 4. doctor --json now reports router_configured=true and >= 2 available routes
    const docAfter = runCli(["doctor", "--json"], rEnv);
    assert.equal(docAfter.status, 0, docAfter.stderr);
    const docAfterJson = JSON.parse(docAfter.stdout);
    assert.equal(docAfterJson.router_configured, true);
    assert.ok(docAfterJson.router_available_routes >= 2);

    // 5. router show / add (reject raw secret without echo, reject bad provider without echo, reject SSRF, accept valid route)
    const badProv = runCli(
      ["router", "add", "--provider", "sk-proj-KEYINPROVIDER999", "--model", "m"],
      rEnv,
    );
    assert.notEqual(badProv.status, 0);
    assert.ok(
      !badProv.stderr.toLowerCase().includes("keyinprovider999"),
      "router add must never echo rejected --provider value (L1)",
    );

    const show = runCli(["router", "show", "--json"], rEnv);
    assert.equal(show.status, 0, show.stderr);
    assert.equal(JSON.parse(show.stdout).routes.length, 2);

    const rawSecret = "sk-proj-RAWSECRETVALUE9876543210";
    const badEnv = runCli(
      [
        "router",
        "add",
        "--provider",
        "openai",
        "--model",
        "gpt-4o",
        "--api-key-env",
        rawSecret,
      ],
      rEnv,
    );
    assert.notEqual(badEnv.status, 0);
    assert.ok(!badEnv.stderr.includes(rawSecret), "router add must never echo rejected secret");

    for (const badArgs of [
      [
        "router",
        "add",
        "--provider",
        "openai",
        "--model",
        "gpt-4o",
        "--base-url",
        "http://api.openai.com/v1",
      ],
      [
        "router",
        "add",
        "--provider",
        "ollama",
        "--model",
        "llama3.2",
        "--base-url",
        "http://169.254.169.254/latest/meta-data/",
      ],
    ]) {
      const ssrf = runCli(badArgs, rEnv);
      assert.notEqual(ssrf.status, 0, `expected SSRF reject for ${badArgs.join(" ")}`);
      assert.match(ssrf.stderr, /SSRF/i);
    }

    const addOk = runCli(
      [
        "router",
        "add",
        "--provider",
        "anthropic",
        "--model",
        "claude-sonnet-4-20250514",
        "--profile",
        "coding",
        "--priority",
        "5",
        "--cost",
        "high",
        "--api-key-env",
        "ANTHROPIC_API_KEY",
        "--json",
      ],
      rEnv,
    );
    assert.equal(addOk.status, 0, addOk.stderr);
    assert.equal(JSON.parse(addOk.stdout).routes.length, 3);

    // 6. router test --dry-run / status / reset-health / remove
    const testRes = runCli(
      [
        "router",
        "test",
        "--prompt",
        "Refactor this rust fn and fix compile error",
        "--profile",
        "coding",
        "--dry-run",
        "--json",
      ],
      rEnv,
    );
    assert.equal(testRes.status, 0, testRes.stderr);
    const testJson = JSON.parse(testRes.stdout);
    assert.equal(testJson.dry_run, true);
    assert.equal(testJson.decision.task_kind, "coding");
    assert.equal(testJson.decision.profile, "coding");
    assert.ok(testJson.decision.candidates.length >= 2);

    const statusRes = runCli(["router", "status", "--json"], rEnv);
    assert.equal(statusRes.status, 0, statusRes.stderr);
    const statusJson = JSON.parse(statusRes.stdout);
    assert.equal(statusJson.configured, true);
    assert.ok(!statusRes.stdout.includes("test-openai-sentinel-never-echoed"));

    const resetRes = runCli(["router", "reset-health", "--json"], rEnv);
    assert.equal(resetRes.status, 0, resetRes.stderr);
    assert.equal(JSON.parse(resetRes.stdout).ok, true);

    // 7. ask --provider router --profile coding --dry-run --json includes router_trace
    const askRouter = runCli(
      [
        "ask",
        "router-sec",
        "refactor this rust fn",
        "--provider",
        "router",
        "--profile",
        "coding",
        "--dry-run",
        "--json",
      ],
      rEnv,
    );
    assert.equal(askRouter.status, 0, askRouter.stderr);
    const askJson = JSON.parse(askRouter.stdout);
    assert.equal(askJson.dry_run, true);
    assert.ok(askJson.router_trace, "ask --provider router must emit router_trace");
    assert.equal(askJson.router_trace.profile, "coding");
    assert.equal(askJson.router_trace.fallback_attempts, 0);
    assert.equal(askJson.router_trace.fallback_used, false);
    assert.ok(askJson.router_trace.selected_provider);
    assert.ok(askJson.router_trace.selected_model);

    // 7b. ask --provider router --model <m> is rejected (L9/N1)
    const badRouterModel = runCli(
      ["ask", "router-sec", "hi", "--provider", "router", "--model", "opus", "--dry-run"],
      rEnv,
    );
    assert.notEqual(badRouterModel.status, 0);
    assert.match(badRouterModel.stderr, /--profile/i);

    // 7c. create --provider router --model opus rejected; edit --provider router clears model; legacy bot.json works (N1)
    const badCreateRouter = runCli(
      ["create", "bad-rtr", "--workspace", workspace, "--provider", "router", "--model", "opus"],
      rEnv,
    );
    assert.notEqual(badCreateRouter.status, 0);
    assert.match(badCreateRouter.stderr, /--profile/i);

    const createCc = runCli(
      [
        "create",
        "edit-rtr",
        "--slug",
        "edit-rtr",
        "--workspace",
        workspace,
        "--provider",
        "claude-cli",
        "--model",
        "opus",
        "--json",
      ],
      rEnv,
    );
    assert.equal(createCc.status, 0, createCc.stderr);
    assert.equal(JSON.parse(createCc.stdout).model, "opus");

    const editToRouter = runCli(["edit", "edit-rtr", "--provider", "router", "--json"], rEnv);
    assert.equal(editToRouter.status, 0, editToRouter.stderr);
    const editedBot = JSON.parse(editToRouter.stdout);
    assert.equal(editedBot.provider, "router");
    assert.equal(editedBot.model ?? null, null);

    // Simulate legacy bot.json with provider="router" and saved model="opus"
    const legacyBotPath = path.join(botHome, "bots", "edit-rtr", "bot.json");
    const legacyBot = JSON.parse(fs.readFileSync(legacyBotPath, "utf8"));
    legacyBot.model = "opus";
    fs.writeFileSync(legacyBotPath, JSON.stringify(legacyBot, null, 2));

    const askLegacy = runCli(["ask", "edit-rtr", "hello", "--dry-run", "--json"], rEnv);
    assert.equal(askLegacy.status, 0, askLegacy.stderr);
    assert.ok(JSON.parse(askLegacy.stdout).router_trace, "legacy router bot must succeed on ask");

    const rmRes = runCli(
      [
        "router",
        "remove",
        "--provider",
        "anthropic",
        "--model",
        "claude-sonnet-4-20250514",
        "--json",
      ],
      rEnv,
    );
    assert.equal(rmRes.status, 0, rmRes.stderr);
    assert.equal(JSON.parse(rmRes.stdout).routes.length, 2);

    // 8. strict unknown flag rejection on setup & router
    assert.notEqual(runCli(["setup", "--bogus"], rEnv).status, 0);
    assert.notEqual(runCli(["router", "status", "--bogus"], rEnv).status, 0);
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});

test("Stage 1 E2E: --thinking precedence, tasks ledger redaction, and plain/non-TTY fallback", () => {
  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-stage1-"));
  const { env, workspace: ws } = makeIsolatedEnv(tmpBase);
  try {
    assert.equal(runCli(["init", "--json"], env).status, 0);
    const created = runCli(
      ["create", "sec", "--workspace", ws, "--provider", "mock", "--thinking", "high", "--json"],
      env,
    );
    assert.equal(created.status, 0, created.stderr);
    assert.equal(JSON.parse(created.stdout).thinking, "high");

    // 3-tier precedence: bot=high, session override=low
    const askBot = runCli(["ask", "sec", "hello", "--dry-run", "--json"], env);
    assert.equal(askBot.status, 0, askBot.stderr);
    assert.equal(JSON.parse(askBot.stdout).thinking_level, "high");

    const askOverride = runCli(
      ["ask", "sec", "hello", "--thinking", "low", "--dry-run", "--json"],
      env,
    );
    assert.equal(askOverride.status, 0, askOverride.stderr);
    assert.equal(JSON.parse(askOverride.stdout).thinking_level, "low");

    // Clear bot thinking with --thinking ""
    const cleared = runCli(["edit", "sec", "--thinking", "", "--json"], env);
    assert.equal(cleared.status, 0, cleared.stderr);
    assert.equal(JSON.parse(cleared.stdout).thinking ?? null, null);

    // Invalid thinking value never echoes raw secret-like input
    const badThink = runCli(["ask", "sec", "hi", "--thinking", "sk-ant-SUPERSECRET9999"], env);
    assert.notEqual(badThink.status, 0);
    assert.ok(!badThink.stderr.includes("SUPERSECRET9999"));

    // tasks submit/list/show/cancel + secret redaction in stored SQLite row
    const fakeKey = "sk-ant-api03-TESTREDACT9876543210";
    const sub = runCli(
      ["tasks", "submit", "sec", `Summarize token ${fakeKey}`, "--thinking", "medium", "--dry-run", "--json"],
      env,
    );
    assert.equal(sub.status, 0, sub.stderr);
    const task = JSON.parse(sub.stdout);
    assert.equal(task.state, "queued");
    assert.equal(task.requested_thinking, "medium");
    assert.ok(!JSON.stringify(task).includes("TESTREDACT9876543210"));

    const shown = runCli(["tasks", "show", String(task.id), "--json"], env);
    assert.equal(shown.status, 0, shown.stderr);
    assert.ok(!shown.stdout.includes("TESTREDACT9876543210"));

    const listed = runCli(["tasks", "list", "--json"], env);
    assert.equal(listed.status, 0, listed.stderr);
    assert.equal(JSON.parse(listed.stdout).tasks.length, 1);

    const cancelled = runCli(["tasks", "cancel", String(task.id), "--json"], env);
    assert.equal(cancelled.status, 0, cancelled.stderr);
    assert.equal(JSON.parse(cancelled.stdout).state, "cancelled");

    // Non-TTY / --plain falls back cleanly to plain REPL and exits on /quit
    const repl = spawnSync(process.execPath, [binScript, "--plain"], {
      env,
      input: "/status\n/thinking max\n/model 한국어모델\n/quit\n",
      encoding: "utf8",
    });
    assert.equal(repl.status, 0, repl.stderr);
    assert.ok(repl.stdout.includes("plain mode"), repl.stdout);
    assert.ok(repl.stdout.includes("thinking set to max"), repl.stdout);
    assert.ok(!repl.stderr.includes("panicked"), repl.stderr);

    // Persisted --dry-run and OSC 52 terminal sanitization on tasks list/show
    const dryOsc = spawnSync(
      process.execPath,
      [
        binScript,
        "tasks",
        "submit",
        "sec",
        "check \u001b]52;c;cHduZWQ=\u0007 title",
        "--dry-run",
        "--json",
      ],
      { env, encoding: "utf8" },
    );
    assert.equal(dryOsc.status, 0, dryOsc.stderr);
    const dryOscJson = JSON.parse(dryOsc.stdout);
    assert.equal(dryOscJson.dry_run, true);
    const oscList = spawnSync(process.execPath, [binScript, "tasks", "list"], {
      env,
      encoding: "utf8",
    });
    assert.equal(oscList.status, 0, oscList.stderr);
    assert.ok(!oscList.stdout.includes("\u001b"), oscList.stdout);
    const oscShow = spawnSync(
      process.execPath,
      [binScript, "tasks", "show", String(dryOscJson.id)],
      { env, encoding: "utf8" },
    );
    assert.equal(oscShow.status, 0, oscShow.stderr);
    assert.ok(!oscShow.stdout.includes("\u001b"), oscShow.stdout);

    // Unknown explicit --bot on tui fails cleanly and leaves queued tasks untouched
    const liveQueued = runCli(["tasks", "submit", "sec", "LIVEkeep", "--json"], env);
    assert.equal(liveQueued.status, 0, liveQueued.stderr);
    const liveTask = JSON.parse(liveQueued.stdout);
    const badBot = runCli(["tui", "--bot", "nonexistent-bot", "--plain"], env);
    assert.notEqual(badBot.status, 0);
    assert.ok(badBot.stderr.includes("not found"), badBot.stderr);
    const liveAfter = runCli(["tasks", "show", String(liveTask.id), "--json"], env);
    assert.equal(liveAfter.status, 0, liveAfter.stderr);
    assert.equal(JSON.parse(liveAfter.stdout).task.state, "queued");
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.listen(0, "127.0.0.1", () => {
      const addr = srv.address();
      srv.close(() => resolve(addr.port));
    });
    srv.on("error", reject);
  });
}

async function waitForServer(url, child, timeoutMs = 5000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    if (child && (child.exitCode !== null || child.signalCode !== null)) {
      throw new Error(`Server exited early (code=${child.exitCode}, signal=${child.signalCode})`);
    }
    try {
      const res = await fetch(url);
      if (res.ok) return;
    } catch {
      // retry until ready
    }
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`Timed out waiting for ${url}`);
}

async function readSseUntil(reader, decoder, acc, needle, timeoutMs = 4000) {
  let text = acc;
  const deadline = Date.now() + timeoutMs;
  let timer = null;
  let pendingRead = null;
  try {
    while (!text.includes(needle)) {
      const rem = deadline - Date.now();
      if (rem <= 0) break;
      if (!pendingRead) {
        pendingRead = reader.read();
      }
      const next = await Promise.race([
        pendingRead.then((v) => ({ kind: "data", v })),
        new Promise((r) => {
          timer = setTimeout(() => r({ kind: "timeout" }), rem);
        }),
      ]);
      if (timer) {
        clearTimeout(timer);
        timer = null;
      }
      if (next.kind === "timeout") break;
      pendingRead = null;
      if (next.v.done) break;
      if (next.v.value) {
        text += decoder.decode(next.v.value, { stream: true });
      }
    }
  } finally {
    if (timer) clearTimeout(timer);
  }
  return text;
}

test("Stage 2 E2E: jbs ui auth cookie, Origin 403, headers, SSE, task confirm, and guards", async () => {
  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-stage2-ui-"));
  const { env, workspace: ws } = makeIsolatedEnv(tmpBase);
  let child = null;
  let reader = null;
  const ac = new AbortController();
  try {
    assert.equal(runCli(["init", "--json"], env).status, 0);
    const created = runCli(
      ["create", "sec", "--workspace", ws, "--provider", "mock", "--thinking", "medium", "--json"],
      env,
    );
    assert.equal(created.status, 0, created.stderr);

    // Unknown explicit --bot fails cleanly before starting executor
    const badBot = runCli(["ui", "--bot", "no-such-bot", "--port", "0"], env);
    assert.notEqual(badBot.status, 0);
    assert.match(badBot.stderr, /not found/);

    // Non-loopback bind without auth/opt-in fails closed
    const badBind = runCli(["ui", "--host", "0.0.0.0", "--port", "0"], env);
    assert.notEqual(badBind.status, 0);

    const token = "stage2-e2e-ui-token-0123456789abcdef0123456789";
    const port = await pickFreePort();
    const baseUrl = `http://127.0.0.1:${port}`;
    child = spawn(
      process.execPath,
      [
        binScript,
        "ui",
        "--bot",
        "sec",
        "--host",
        "127.0.0.1",
        "--port",
        String(port),
        "--token-env",
        "JEO_TEST_UI_TOKEN",
        "--dry-run",
      ],
      {
        env: { ...env, JEO_TEST_UI_TOKEN: token },
        stdio: ["ignore", "pipe", "pipe"],
        detached: process.platform !== "win32",
      },
    );
    let stderrBuf = "";
    child.stderr.on("data", (d) => {
      stderrBuf += d.toString();
    });
    await waitForServer(`${baseUrl}/`, child);
    assert.ok(!stderrBuf.includes(token), "startup logs must never leak env token");

    // Static page + security headers + no CORS wildcard
    const page = await fetch(`${baseUrl}/`);
    assert.equal(page.status, 200);
    assert.match(page.headers.get("content-security-policy") || "", /default-src 'self'/);
    assert.equal(page.headers.get("x-content-type-options"), "nosniff");
    assert.equal(page.headers.get("referrer-policy"), "no-referrer");
    assert.equal(page.headers.get("cache-control"), "no-store");
    assert.equal(page.headers.get("access-control-allow-origin"), null);

    // Unauthenticated API -> 401
    const unauth = await fetch(`${baseUrl}/api/ui/state`);
    assert.equal(unauth.status, 401);

    // External Origin -> 403
    const evilOrigin = await fetch(`${baseUrl}/api/ui/state`, {
      headers: {
        Origin: "https://evil.example",
        Authorization: `Bearer ${token}`,
      },
    });
    assert.equal(evilOrigin.status, 403);
    assert.equal(evilOrigin.headers.get("access-control-allow-origin"), null);

    // Authenticate via POST /api/ui/auth cookie
    const authRes = await fetch(`${baseUrl}/api/ui/auth`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Origin: baseUrl,
      },
      body: JSON.stringify({ token }),
    });
    assert.equal(authRes.status, 200);
    const authJson = await authRes.json();
    assert.equal(typeof authJson.csrf_token, "string");
    assert.equal(authJson.csrf_token.length, 64);
    const csrf = authJson.csrf_token;
    const setCookie = authRes.headers.get("set-cookie") || "";
    assert.match(setCookie, /HttpOnly/);
    assert.match(setCookie, /SameSite=Strict/);
    const cookie = setCookie.split(";")[0];

    // Phase C evolve endpoints enforce Origin 403, GET 405 on mutations, and CSRF 403
    const evolveEvil = await fetch(`${baseUrl}/api/ui/evolve/overview`, {
      headers: { Origin: "https://evil.example", Cookie: cookie },
    });
    assert.equal(evolveEvil.status, 403);
    const evolveOvRes = await fetch(`${baseUrl}/api/ui/evolve/overview`, {
      headers: { Cookie: cookie, Origin: baseUrl },
    });
    assert.equal(evolveOvRes.status, 200);
    const evolveOv = await evolveOvRes.json();
    assert.equal(evolveOv.cua.enabled, false);
    assert.equal(evolveOv.rattle_compiler_executed, false);
    const rbGet = await fetch(`${baseUrl}/api/ui/evolve/ontology/rollback`, {
      headers: { Cookie: cookie, Origin: baseUrl },
    });
    assert.equal(rbGet.status, 405);
    const rbNoCsrf = await fetch(`${baseUrl}/api/ui/evolve/ontology/rollback`, {
      method: "POST",
      headers: { "Content-Type": "application/json", Cookie: cookie, Origin: baseUrl },
      body: JSON.stringify({ bot: "sec", version: 1 }),
    });
    assert.equal(rbNoCsrf.status, 403);

    // Open SSE stream via cookie (no query token!)
    const sseRes = await fetch(`${baseUrl}/api/ui/events`, {
      headers: { Cookie: cookie, Origin: baseUrl },
      signal: ac.signal,
    });
    assert.equal(sseRes.status, 200);
    reader = sseRes.body.getReader();
    const decoder = new TextDecoder();
    let sseText = await readSseUntil(reader, decoder, "", "event: snapshot", 4000);
    assert.match(sseText, /event: snapshot/);
    assert.ok(sseText.includes('"evolve"'), "snapshot should include evolve payload");

    // Missing CSRF on POST /api/ui/tasks fails closed with 403
    const noCsrfTask = await fetch(`${baseUrl}/api/ui/tasks`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Cookie: cookie,
        Origin: baseUrl,
      },
      body: JSON.stringify({ bot: "sec", prompt: "blocked", dry_run: true }),
    });
    assert.equal(noCsrfTask.status, 403);

    // Submit confirm-gated task with ANSI-split fake secret and await needs_confirm BEFORE confirming
    const subRes = await fetch(`${baseUrl}/api/ui/tasks`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Cookie: cookie,
        Origin: baseUrl,
        "X-Jeo-Csrf-Token": csrf,
      },
      body: JSON.stringify({
        bot: "sec",
        prompt: "Test sk-ant-\u001b[0mapi03-REDACTED1234567890 <script>alert(1)</script>",
        dry_run: true,
        require_confirm: true,
      }),
    });
    assert.equal(subRes.status, 201);
    const subJson = await subRes.json();
    assert.ok(!JSON.stringify(subJson).includes("REDACTED1234567890"));
    const tid = subJson.task.id;

    sseText = await readSseUntil(reader, decoder, sseText, "event: needs_confirm", 4000);
    assert.match(sseText, /event: needs_confirm/);
    assert.ok(!sseText.includes("REDACTED1234567890"));

    const confRes = await fetch(`${baseUrl}/api/ui/tasks/${tid}/confirm`, {
      method: "POST",
      headers: {
        "Content-Type": "application/json",
        Cookie: cookie,
        Origin: baseUrl,
        "X-Jeo-Csrf-Token": csrf,
      },
      body: JSON.stringify({ choice_index: 0 }),
    });
    assert.equal(confRes.status, 200);

    sseText = await readSseUntil(reader, decoder, sseText, '"state":"done"', 5000);
    assert.ok(sseText.includes('"state":"done"'), sseText);
  } finally {
    if (reader) {
      await reader.cancel().catch(() => {});
    }
    ac.abort();
    if (child) {
      const killGroup = (sig) => {
        if (process.platform !== "win32" && typeof child.pid === "number") {
          try {
            process.kill(-child.pid, sig);
            return;
          } catch {
            // fall through to direct kill
          }
        }
        try {
          child.kill(sig);
        } catch {
          // already exited
        }
      };
      if (child.exitCode === null && child.signalCode === null) {
        killGroup("SIGTERM");
        let killTimer = null;
        await Promise.race([
          new Promise((resolve) => child.once("exit", resolve)),
          new Promise((resolve) => {
            killTimer = setTimeout(() => {
              killGroup("SIGKILL");
              resolve();
            }, 3000);
          }),
        ]);
        if (killTimer) clearTimeout(killTimer);
      } else {
        killGroup("SIGKILL");
      }
      child.stdout?.destroy();
      child.stderr?.destroy();
    }
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});

test("Phase C E2E: evolve status/cua-status, R4-L1/L3 memory forget, and R4-L5 README checks", () => {
  const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), "jeo-bot-phase-c-"));
  try {
    const { env, workspace: ws } = makeIsolatedEnv(tmpBase);
    assert.equal(runCli(["init", "--json"], env).status, 0);
    assert.equal(
      runCli(
        ["create", "sec", "--workspace", ws, "--provider", "mock", "--json"],
        env,
      ).status,
      0,
    );

    const stRes = runCli(["evolve", "status", "--bot", "sec", "--json"], env);
    assert.equal(stRes.status, 0, stRes.stderr);
    const st = JSON.parse(stRes.stdout);
    assert.equal(st.cua.enabled, false);
    assert.equal(st.rattle_compiler_executed, false);

    const cuaRes = runCli(["evolve", "cua-status", "--bot", "sec", "--json"], env);
    assert.equal(cuaRes.status, 0, cuaRes.stderr);
    const cua = JSON.parse(cuaRes.stdout);
    assert.equal(cua.enabled, false);
    assert.equal(cua.evaluated_count, 0);
    assert.equal(cua.receipt_coverage_pct, null);

    // M1: live-wired `evolve cua-eval` defaults to deny (`stage === "opt_in"`) with 64-hex Receipt v2
    const evalRes = runCli(["evolve", "cua-eval", "sec", "--action", "click", "--json"], env);
    assert.equal(evalRes.status, 0, evalRes.stderr);
    const evalJson = JSON.parse(evalRes.stdout);
    assert.equal(evalJson.allowed, false);
    assert.equal(evalJson.stage, "opt_in");
    assert.match(evalJson.receipt_sha256, /^[0-9a-f]{64}$/);
    const cuaAfter = JSON.parse(runCli(["evolve", "cua-status", "--bot", "sec", "--json"], env).stdout);
    assert.equal(cuaAfter.evaluated_count, 1);
    assert.equal(cuaAfter.receipt_coverage_pct, 100);

    // N2: mistyped JSON fields rejected cleanly by `evolve cua-eval --input-json`
    const badBool = runCli(
      ["evolve", "cua-eval", "sec", "--input-json", '{"action":"click","probe_failed":"true"}', "--json"],
      env,
    );
    assert.notEqual(badBool.status, 0, "mistyped probe_failed string must fail");
    const badText = runCli(
      ["evolve", "cua-eval", "sec", "--input-json", '{"action":"type","text":["rm -rf ~"]}', "--json"],
      env,
    );
    assert.notEqual(badText.status, 0, "mistyped text array must fail");

    // M8: URL credentials and query parameters stripped from `evolve status` and `evolve jev status`
    const jevCfgPath = path.join(env.JEO_BOT_HOME, "jev.json");
    fs.writeFileSync(
      jevCfgPath,
      JSON.stringify({
        mode: "off",
        qev_gateway_url:
          "http://user:secretpass@127.0.0.1:8017/v1?token=sk-proj-1234567890abcdef1234567890abcdef",
      }),
    );
    const stDirtyRes = runCli(["evolve", "status", "--bot", "sec", "--json"], env);
    assert.equal(stDirtyRes.status, 0, stDirtyRes.stderr);
    assert.ok(!stDirtyRes.stdout.includes("secretpass"), stDirtyRes.stdout);
    assert.ok(!stDirtyRes.stdout.includes("sk-proj-"), stDirtyRes.stdout);
    const stDirty = JSON.parse(stDirtyRes.stdout);
    assert.equal(stDirty.jev.qev_gateway_url, "http://127.0.0.1:8017/v1");

    const jevDirtyRes = runCli(["evolve", "jev", "status", "--json"], env);
    assert.equal(jevDirtyRes.status, 0, jevDirtyRes.stderr);
    assert.ok(!jevDirtyRes.stdout.includes("secretpass"), jevDirtyRes.stdout);
    assert.ok(!jevDirtyRes.stdout.includes("sk-proj-"), jevDirtyRes.stdout);
    const jevDirty = JSON.parse(jevDirtyRes.stdout);
    assert.equal(jevDirty.qev_gateway_url, "http://127.0.0.1:8017/v1");

    // R4-L1 + R4-L3: Hangul left boundary + additional count without plaintext echo
    const add1 = JSON.parse(runCli(["memory", "add", "sec", "GIRAFFE77", "--json"], env).stdout);
    assert.equal(runCli(["memory", "add", "sec", "비번GIRAFFE77", "--json"], env).status, 0);
    assert.equal(runCli(["memory", "add", "sec", "암호는GIRAFFE77입니다", "--json"], env).status, 0);
    assert.equal(runCli(["memory", "add", "sec", "XGIRAFFE77", "--json"], env).status, 0);
    assert.equal(runCli(["memory", "add", "sec", "GIRAFFE778", "--json"], env).status, 0);

    const memId = add1.id || add1.entry?.id;
    assert.ok(memId, `expected memory id in ${JSON.stringify(add1)}`);
    const fgRes = runCli(["memory", "forget", memId, "--json"], env);
    assert.equal(fgRes.status, 0, fgRes.stderr);
    assert.ok(!fgRes.stdout.includes("GIRAFFE77"), "forget output must not echo secret plaintext");
    const fg = JSON.parse(fgRes.stdout);
    assert.equal(fg.ok, true);
    assert.equal(fg.removed_count, 3);
    assert.equal(fg.additional_removed, 2);

    const left = runCli(["memory", "list", "--bot", "sec", "--json"], env).stdout;
    assert.ok(left.includes("XGIRAFFE77"));
    assert.ok(left.includes("GIRAFFE778"));
    assert.ok(!left.includes("비번GIRAFFE77"));
    assert.ok(!left.includes("암호는GIRAFFE77입니다"));

    // R4-L5 & L7: README and EVALUATION docs reflect 12 crates, kg.db v2, and all 13 Rattle spec crates
    for (const file of ["README.md", "README.ko.md"]) {
      const content = fs.readFileSync(path.join(root, file), "utf8");
      assert.ok(!content.includes("9-Crate"), `${file} still mentions 9-Crate`);
      assert.ok(!content.includes("all 9 crates"), `${file} still mentions all 9 crates`);
      assert.ok(content.includes("skill_lifecycle_fsm"), `${file} missing skill_lifecycle_fsm`);
      assert.ok(content.includes("trust_ladder_fsm"), `${file} missing trust_ladder_fsm`);
      assert.ok(content.includes("kg.db"), `${file} missing kg.db`);
      assert.ok(content.includes("rattleCompilerExecuted: false"), `${file} missing honesty note`);
      assert.ok(content.includes("336"), `${file} missing 336 parity count`);
      assert.ok(content.includes("36"), `${file} missing 36 transitions count`);
      assert.ok(content.includes("9"), `${file} missing 9 session transitions count`);
    }
    const evalEn = fs.readFileSync(path.join(root, "docs/EVALUATION.md"), "utf8");
    const evalKo = fs.readFileSync(path.join(root, "docs/EVALUATION.ko.md"), "utf8");
    assert.ok(!evalEn.includes("all 9 crates"), "docs/EVALUATION.md still mentions all 9 crates");
    assert.ok(!evalKo.includes("9개 전체 크레이트"), "docs/EVALUATION.ko.md still mentions 9개 전체 크레이트");
  } finally {
    fs.rmSync(tmpBase, { recursive: true, force: true });
  }
});
