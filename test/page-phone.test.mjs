// Devices, pairing, the connection and what the server sends.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { BASICS, FakeNode, GONE, HANGUL, asset, pageConst, pageParts } from "./page-parts.mjs";

/* Time that only moves when the test says so. */
function pretendTime() {
  const jobs = new Map();
  const clock = { now: 1_000_000, last: 0 };
  clock.setTimeout = (run, ms) => { clock.last += 1; jobs.set(clock.last, { run, at: clock.now + ms }); return clock.last; };
  clock.clearTimeout = (id) => jobs.delete(id);
  clock.pass = async (ms) => {
    const end = clock.now + ms;
    for (;;) {
      for (let i = 0; i < 20; i += 1) await null;
      const [id, job] = [...jobs].filter(([, one]) => one.at <= end).sort((x, y) => x[1].at - y[1].at)[0] ?? [];
      if (!job) break;
      jobs.delete(id);
      clock.now = job.at;
      job.run();
    }
    clock.now = end;
  };
  clock.world = { window: clock, Date: { now: () => clock.now }, AbortController };
  return clock;
}

test("the QR code of the server is drawn square by square, black on white with its white border", () => {
  const rows = ["1011", "0100", "0010", "1111"];
  const { page } = pageParts([...BASICS, "makeQrSvg"], {
    svgEl: (tag, given) => { const node = new FakeNode(tag); for (const [name, value] of Object.entries(given)) node.setAttribute(name, value); return node; }
  });
  const svg = page.makeQrSvg(rows, "phoneQrLabel");
  assert.equal(svg.getAttribute("viewBox"), "0 0 12 12");
  assert.ok(svg.getAttribute("aria-label"));
  const [ground, dark] = svg.children;
  assert.deepEqual([ground.getAttribute("width"), ground.getAttribute("height"), ground.getAttribute("fill")], ["12", "12", "#ffffff"]);
  assert.equal(dark.getAttribute("fill"), "#000000", "never a colour of the look: a dark page has to scan too");
  const drawn = rows.map((row) => [...row].map(() => "0"));
  const path = dark.getAttribute("d");
  for (const [, x, y] of path.matchAll(/M(\d+) (\d+)h1v1h-1z/g)) drawn[y - 4][x - 4] = "1";
  assert.deepEqual(drawn.map((row) => row.join("")), rows);
  assert.equal(path.replace(/M\d+ \d+h1v1h-1z/g, ""), "");
  assert.doesNotMatch(asset("app.js"), /function qrMatrix/, "the encoder is in the program, see qr.rs");
});

test("every state of phone access has a title, a sentence and a next step in both languages", () => {
  const rust = readFileSync(new URL("../crates/jeo-bot-orch/src/tailscale.rs", import.meta.url), "utf8");
  const listed = rust.slice(rust.indexOf("pub enum PhoneState {")).split("\n}")[0];
  const states = [...listed.matchAll(/^ {4}([A-Z]\w+),/gm)].map(([, name]) => name.replace(/(?<!^)[A-Z]/g, "_$&").toLowerCase());
  assert.equal(states.length, 24);
  // What the owner can press. The others go on by themselves, or a command has to be run.
  const presses = {
    ready: ["start"], address_changed: ["start"], account_changed: ["start"], port_moved: ["start"], gone: ["start"], failed: ["start"],
    timeout: ["start"], funnel_on: ["start"], no_permission: ["start"], other_address: ["keep", "start"], no_port: ["other"],
    not_installed: ["link"], too_old: ["link"], needs_approval: ["link"], https_off: ["link"], other_window: ["link"]
  };
  const data = {
    version: "1.40.0", name: "my-mac.example.ts.net", old_name: "old-mac.example.ts.net", old_port: 4789, other: "https://bots.example.com",
    port: 443, busy_port: null, message: "the node is locked", only_me_possible: true
  };
  for (const lang of ["en", "ko"]) {
    const { page, texts } = pageParts([...BASICS, "phoneStep", "addPortNote", "phoneLine", "phoneButton", "phoneOutLink", "phoneTitle", "phoneVars", "withoutScheme"], {
      phoneUi: { data, arrived: null, left: null }, hostingUi: { data: null },
      PHONE_STARTS: pageConst("PHONE_STARTS"), PHONE_PUBLIC: pageConst("PHONE_PUBLIC"), PHONE_ALARMS: pageConst("PHONE_ALARMS")
    }, lang);
    const seen = new Set();
    for (const view of states.filter((state) => !["on", "working"].includes(state))) {
      const box = new FakeNode("div");
      const vars = page.phoneVars();
      const title = page.phoneTitle(view, vars);
      // The server knows the page to open, except for the other window of JeoBts.
      const link = presses[view]?.includes("link") && view !== "other_window" ? "https://tailscale.com/download" : null;
      page.phoneStep(view, { ...data, link }, vars, (key, sig, build) => box.appendChild(build()));
      for (const text of [title, box.textContent]) {
        assert.ok(text && !/[{}]|undefined|null/.test(text), `${lang} ${view}: ${text}`);
        assert.equal(HANGUL.test(text), lang === "ko", text);
      }
      seen.add(title);
      const pressed = box.all((n) => n.getAttribute("data-action")).map((n) => n.getAttribute("data-action").replace("phone:", ""));
      assert.deepEqual(pressed, presses[view] ?? [], view);
      if (!pressed.length && !["fixed", "unsafe_forward"].includes(view)) assert.ok(box.textContent.includes(texts.phoneGoesOn), view);
    }
    // An error of Tailscale and no answer of Tailscale have the same title.
    assert.equal(seen.size, states.length - 3);
    for (const view of ["on", "working", "stopping", "phone_missing", "connected"]) assert.ok(texts[`phone_${view}_title`], view);
  }
});

test("a refusal of the server has words of the page in both languages", () => {
  for (const lang of ["en", "ko"]) {
    const { page } = pageParts([...BASICS, "isTaskGone", "extractErrMsg", "hostingRefusal"], {}, lang);
    for (const error of ["name_changed", "address_exists", "phone_busy", "not_on_local_address", "address_fixed", "only_me_not_possible", "phone_access_off", "too_many_connections", "webhooks_busy"]) {
      const text = page.hostingRefusal({ status: 409, data: { error, message: "words of the server" } });
      assert.ok(!text.includes(error) && !text.includes("words of the server") && HANGUL.test(text) === (lang === "ko"), text);
    }
    assert.equal(page.hostingRefusal({ status: 500, data: { error: "odd", message: "words of the server" } }), "words of the server");
  }
});

test("phone access is only switched on by a press, and goes on after the page of Tailscale", () => {
  let starts = 0;
  const phoneUi = { data: null, pressed: false };
  const { page } = pageParts(["takePhone"], { phoneUi, PHONE_NEEDS_LOOK: [], loadHosting: () => {}, startPhone: () => { starts += 1; } });
  for (const state of ["off", "ready", "https_off", "ready", "working", "on", "gone", "failed"]) page.takePhone({ state });
  assert.equal(starts, 0, "nobody has pressed anything");
  phoneUi.pressed = true;
  for (const state of ["ready", "failed", "gone", "on", "ready"]) page.takePhone({ state });
  assert.equal(starts, 0);
  for (const state of ["https_off", "https_off", "ready"]) page.takePhone({ state });
  assert.equal(starts, 1);
});

test("a phone that is connected does not use up a code, another one uses it once", async () => {
  const world = (known) => {
    const sent = [];
    const signIn = { code: "", sent: "", open: "", why: "", here: false, tries: 0 };
    const state = { authenticated: false, sseRetryTimer: null };
    const at = [];
    const made = pageParts(["takePairCodeFromAddress", "bootstrapSession", "askToSignIn", "useLinkCode", "connectWithCode", "safeStr"], {
      signIn, state, PAIR_WAIT_MS: 1, net: { starting: false },
      hostingUi: { usePairing: false, pairName: { value: "Phone" }, pairCode: { value: "" } }, dom: { authOverlay: { hidden: true } },
      window: { location: { hash: "#pair=ABCDE-FGH23", pathname: "/" }, history: { replaceState: (_state, _title, path) => at.push(path) } },
      document: { visibilityState: "visible" }, isIos: () => false, isPage: () => false,
      readCsrfToken: () => (known.yes ? "token" : ""), storeCsrfToken: () => { known.yes = true; },
      askState: async () => (known.yes ? { ok: true, status: 200, data: {} } : { ok: false, status: 401, data: {} }),
      hideAuthOverlay: () => { state.authenticated = true; },
      apiFetch: async (path, options) => { sent.push([path, options.body.code]); return { ok: true, status: 200, data: { csrf_token: "token", open: { key: "bot:nubi" } } }; }
    });
    return { ...made, sent, signIn, state, at };
  };
  const known = world({ yes: true });
  known.page.takePairCodeFromAddress();
  assert.deepEqual(known.at, ["/"], "the code leaves the address");
  await known.page.bootstrapSession();
  assert.deepEqual(known.sent, []);
  // A second scan, while the page is open.
  known.page.takePairCodeFromAddress();
  assert.deepEqual(known.sent, []);

  const fresh = world({ yes: false });
  fresh.page.takePairCodeFromAddress();
  assert.deepEqual(fresh.sent, [], "first the server is asked who this is");
  await fresh.page.bootstrapSession();
  for (let i = 0; i < 20; i += 1) await null;
  assert.deepEqual(fresh.sent, [["/api/ui/pair", "ABCDE-FGH23"]]);
  assert.deepEqual([fresh.state.authenticated, fresh.signIn.open, fresh.signIn.code], [true, "bot:nubi", ""]);
});

const CONNECTION = ["askState", "markConnection", "scheduleSseReconnect", "loseConnection", "tellWhy", "forgetLoss", "endLoss", "whyLost", "isPhoneOffline"];
const LIMITS = Object.fromEntries(["ANSWER_WAIT_MS", "REFRESH_WAIT_MS", "CHANGE_CHECK_MS", "MESSAGE_PATHS", "GIVE_UP_MS", "SHORT_MS", "SSE_BASE_BACKOFF_MS", "SSE_MAX_BACKOFF_MS"].map((name) => [name, pageConst(name)]));
const lostAt = () => ({ since: 0, why: "", words: "", attempt: 0, probed: false, seq: 0, asking: null, openTimer: null, tellTimer: null, giveUpTimer: null, openedAt: 0, hiddenAt: 0, starting: false, unsure: null });

test("the start of the page goes on trying until the computer answers", async () => {
  const clock = pretendTime();
  const asked = [];
  let answer = { ok: false, status: 0, data: {} };
  let opened = 0;
  const net = lostAt();
  const state = { authenticated: false, sseRetryTimer: null };
  const { page } = pageParts([...BASICS, ...CONNECTION, "bootstrapSession"], {
    ...clock.world, ...LIMITS, net, state, navigator: { onLine: true }, isLocalAddress: () => false, isPage: () => false, readCsrfToken: () => "token",
    apiFetch: async (path) => { asked.push([path, clock.now - 1_000_000]); return answer; },
    hideAuthOverlay: () => { state.authenticated = true; }, connectSse: () => { opened += 1; }
  });
  page.bootstrapSession();
  await clock.pass(40_000);
  assert.deepEqual(asked.map(([, at]) => at / 1000), [0, 1, 3, 7, 15, 30], "1, 2, 4, 8 seconds later, then every 15");
  assert.ok(asked.every(([path]) => path === "/api/ui/state"));
  assert.equal(net.why, "no_computer");
  answer = { ok: true, status: 200, data: { bots: [] } };
  await clock.pass(5_000);
  assert.deepEqual([asked.length, opened, net.starting], [7, 1, false]);
  await clock.pass(60_000);
  assert.equal(asked.length, 7, "then nobody asks any more");
});

test("a question without an answer ends after 8 seconds, a message is sent once and never again", async () => {
  const clock = pretendTime();
  const sent = [];
  const unsure = [];
  const checked = [];
  const { page, texts } = pageParts([...BASICS, "apiFetch", "giveUpChanges"], {
    ...clock.world, ...LIMITS, openChanges: new Map(), state: { authenticated: true }, isPhoneOffline: () => false, readCsrfToken: () => "token",
    fetch: (path, options) => new Promise((_done, fail) => { sent.push([options.method, path]); options.signal.addEventListener("abort", () => fail(new Error("aborted"))); }),
    sentMessage: (path, body) => ({ key: "bot:memo", text: body.prompt }), keepUnsure: (message) => unsure.push(message.text),
    checkConnection: (stop) => checked.push([Boolean(stop), clock.now - 1_000_000]), deviceText: (key) => texts[key]
  });
  const track = (promise) => { const one = { at: null }; promise.then((res) => Object.assign(one, { at: (clock.now - 1_000_000) / 1000, res })); return one; };
  const question = track(page.apiFetch("/api/ui/state"));
  const long = track(page.apiFetch("/api/ui/agents?refresh=1"));
  await clock.pass(7_900);
  assert.equal(question.at, null);
  await clock.pass(200);
  assert.deepEqual([question.at, question.res.status, question.res.data.error, long.at], [8, 0, texts.networkError, null]);
  await clock.pass(60_000);
  assert.equal(long.at, 60);

  const from = clock.now - 1_000_000;
  const message = track(page.apiFetch("/api/ui/tasks", { method: "POST", body: { prompt: "Remember the milk" } }));
  await clock.pass(3_000);
  assert.deepEqual(checked, [[true, from + 3_000]], "after 3 seconds somebody looks whether the computer is there");
  await clock.pass(120_000);
  assert.equal(message.at, null, "a change may take minutes");
  page.giveUpChanges();
  await clock.pass(0);
  assert.deepEqual([message.res.status, message.res.data.error], [0, texts.phoneMaybeSent]);
  assert.deepEqual(unsure, ["Remember the milk"]);
  await clock.pass(300_000);
  assert.deepEqual(sent.filter(([method]) => method === "POST"), [["POST", "/api/ui/tasks"]]);
});

test("a message whose answer was lost leaves the field only when it is in the conversation", async () => {
  for (const [found, cleared] of [["Remember the milk", ["bot:memo"]], ["Something else", []]]) {
    const net = { unsure: { key: "bot:memo", text: "Remember the milk", task: 4, runs: new Set() } };
    const gone = [];
    const { page } = pageParts(["findUnsure", "hasArrived", "safeStr"], {
      net, state: { draftKey: "bot:memo" }, dom: { promptInput: { value: "Remember the milk" } }, clearSent: (key) => gone.push(key),
      loadConversation: async () => ({ state: "ready", runs: new Map(), tasks: new Map([[4, { id: 4, prompt: "Remember the milk" }], [5, { id: 5, prompt: found }]]) }),
      apiFetch: () => assert.fail("nothing is sent")
    });
    await page.findUnsure();
    assert.deepEqual([gone, net.unsure], [cleared, null]);
  }
});

test("each reason for a lost connection has its own sentence", () => {
  const answers = [
    ["offline", false, 0, {}], ["no_computer", true, 0, {}], ["no_jbs", true, 502, {}], ["other_account", true, 403, {}],
    ["refused", true, 403, { error: "invalid_host" }]
  ];
  for (const lang of ["en", "ko"]) {
    for (const word of ["phone", ""]) {
      const seen = new Set();
      for (const [why, onLine, status, data] of answers) {
        const net = { ...lostAt(), since: 1 };
        const connection = { state: why, shown: true };
        const { page, texts } = pageParts([...BASICS, "whyLost", "isPhoneOffline", "extractErrMsg", "isTaskGone", "connectionWords", "deviceText", "deviceKey"], {
          ...LIMITS, net, connection, state: { authenticated: true }, navigator: { onLine }, isLocalAddress: () => false, guessDeviceName: () => (word ? "Android" : "Mac"), isIos: () => false
        }, lang);
        assert.equal(page.whyLost({ status, data }), why);
        net.words = page.extractErrMsg(data, status);
        const words = page.connectionWords();
        assert.ok(words && words !== texts.phoneReconnecting && HANGUL.test(words) === (lang === "ko"), words);
        // Only JeoBts answers with JSON. Without it the bare 403 comes from Tailscale.
        if (status === 403) assert.equal(net.words, words);
        seen.add(words);
      }
      assert.equal(seen.size, answers.length);
    }
  }
});

test("an address or a number of days that is refused is explained with the words of the page", async () => {
  for (const lang of ["en", "ko"]) {
    let data;
    const toasts = [];
    const { page, texts } = pageParts([...BASICS, "postHosting", "hostingRefusal", "extractErrMsg", "isTaskGone"], {
      hostingUi: {}, state: { authenticated: true }, apiFetch: async () => ({ ok: false, status: 400, data }),
      showToast: (text) => toasts.push(text)
    }, lang);
    for (const reason of ["https", "port", "host", "ip", "localhost", "days"]) {
      data = { error: "invalid_config", reason, message: "public_origin must look like https://bots.example.com" };
      await page.postHosting("/config", {});
      const [text] = toasts.splice(0);
      assert.ok(text.includes(texts[reason === "days" ? "hostTtlLabel" : "hostAddressLabel"]), `${lang} ${reason}: ${text}`);
      assert.ok(!/public_origin|device_ttl|[{}]/.test(text), text);
      assert.equal(HANGUL.test(text), lang === "ko");
    }
    data = { error: "invalid_config", reason: "file", message: "team.toml: line 3" };
    await page.postHosting("/config", {});
    assert.deepEqual(toasts, ["team.toml: line 3"], "a broken file has its own message");
  }
});

test("the tasks of a bot that was removed elsewhere leave the page with it", () => {
  const state = {
    bots: [{ slug: "jeo" }, { slug: "dalkak" }], tasksById: new Map(), taskEventsById: new Map([[44, []]]),
    selectedBot: "jeo", selectedTaskId: 44, replyParentId: 44, thinkingLevels: [], profiles: [], goneBots: new Set()
  };
  let closed = 0;
  let asked = 0;
  const { page } = pageParts([...BASICS, ...GONE, "applySnapshot", "upsertTask"], {
    state, closeInspector: () => { closed += 1; }, connectSse: () => { asked += 1; }
  });
  const add = (id, bot_slug) => state.tasksById.set(id, { id, bot_slug, state: "needs_confirm" });
  add(43, "jeo");
  add(44, "dalkak");
  // The server still lists this task, although it no longer knows its bot.
  add(45, "old");
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "dalkak" }, { slug: "tok" }] }, false);
  assert.deepEqual([...state.tasksById.keys()], [43, 44, 45]);
  page.applySnapshot({ counts: {} }, false);
  assert.equal(state.tasksById.size, 3, "without a list of bots nothing is known about them");
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }], counts: {} }, false);
  assert.deepEqual([...state.tasksById.keys()], [43, 45]);
  assert.equal(state.taskEventsById.size, 0);
  assert.deepEqual([state.selectedTaskId, state.replyParentId, closed], [null, null, 1], "nothing on the page points to it");
  // The file of a bot could not be read for a moment. The page asks for everything once more.
  assert.equal(asked, 0);
  page.applySnapshot({ bots: [{ slug: "tok" }] }, false);
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }] }, false);
  page.applySnapshot({ bots: [{ slug: "jeo" }, { slug: "tok" }] }, false);
  assert.equal(asked, 1);
  // Every answer with a list of bots goes the same way.
  assert.doesNotMatch(asset("app.js"), /state\.bots = (res\.data|payload)\.bots/);
});

test("a page under an address that is no longer the saved one says so", () => {
  for (const [lang, sentence] of [["en", /^The address of this page is not the one saved in JeoBts\./], ["ko", /^이 페이지의 주소가 JeoBts에 저장된 주소와 다릅니다\./]]) {
    const { page } = pageParts([...BASICS, "isTaskGone", "extractErrMsg"], {}, lang);
    assert.match(page.extractErrMsg({ error: "invalid_host" }, 403), sentence);
  }
});

test("a field that is edited keeps its part of the page, a switch shows at once what the server took", () => {
  const field = { type: "text" };
  const lever = { type: "checkbox" };
  const node = { contains: (one) => one === field || one === lever };
  const document = { activeElement: field };
  const state = { pressedTarget: null };
  const { page } = pageParts(["isBlockHeld"], { document, state, holdsBubble: () => false, isCardHeld: () => true });
  assert.equal(page.isBlockHeld(node), true);
  document.activeElement = lever;
  assert.equal(page.isBlockHeld(node), false);
  state.pressedTarget = lever;
  assert.equal(page.isBlockHeld(node), true, "not while it is pressed");
});
