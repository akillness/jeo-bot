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
    const { page, texts } = pageParts([...BASICS, "phoneStep", "addLeft", "addPortNote", "phoneLine", "phoneButton", "phoneOutLink", "phoneTitle", "phoneVars", "withoutScheme"], {
      phoneUi: { data, arrived: null, left: null }, hostingUi: { data: null },
      PHONE_STARTS: pageConst("PHONE_STARTS"), PHONE_PUBLIC: pageConst("PHONE_PUBLIC"), PHONE_ALARMS: pageConst("PHONE_ALARMS")
    }, lang);
    const seen = new Set();
    for (const view of states.filter((state) => !["on", "working"].includes(state))) {
      const box = new FakeNode("div");
      const vars = page.phoneVars();
      const title = page.phoneTitle(view, vars);
      // The server knows the page to open, also the one of the other window of JeoBts.
      const link = presses[view]?.includes("link") ? "https://tailscale.com/download" : null;
      const keys = [];
      page.phoneStep(view, { ...data, link }, vars, (key, sig, build) => { keys.push(key); box.appendChild(build()); });
      assert.equal(new Set(keys).size, keys.length, `${view}: two parts with one key are drawn again and again`);
      const isFirstUse = ["not_installed", "not_running", "off", "signed_out", "ready"].includes(view);
      assert.equal(keys.includes("art"), isFirstUse, `${view}: a picture only before the first use`);
      for (const text of [title, box.textContent]) {
        assert.ok(text && !/[{}]|undefined|null/.test(text), `${lang} ${view}: ${text}`);
        assert.equal(HANGUL.test(text), lang === "ko", text);
      }
      seen.add(title);
      const pressed = box.all((n) => n.getAttribute("data-action")).map((n) => n.getAttribute("data-action").replace("phone:", ""));
      assert.deepEqual(pressed, presses[view] ?? [], view);
      if (!pressed.length && !["fixed", "unsafe_forward"].includes(view)) assert.ok(box.textContent.includes(texts.phoneGoesOn), view);
    }
    // Who can open the address, told as it will be: with devices on an address that Tailscale has already, everybody of the network.
    const said = (more) => {
      const box = new FakeNode("div");
      page.phoneStep("ready", { ...data, ...more }, page.phoneVars(), (_key, _sig, build) => box.appendChild(build()));
      return box.textContent.includes(texts.phone_ready_text) ? "mine" : (box.textContent.includes(texts.phone_ready_all) ? "all" : "");
    };
    assert.deepEqual([said({}), said({ adopt: true, devices: 0 }), said({ adopt: true, devices: 1 }), said({ devices: 1 }), said({ only_me_possible: false })], ["mine", "mine", "all", "mine", "all"]);
    // An error of Tailscale and no answer of Tailscale have the same title.
    assert.equal(seen.size, states.length - 3);
    for (const view of ["on", "working", "stopping", "phone_missing", "connected"]) assert.ok(texts[`phone_${view}_title`], view);
  }
});

test("the device that has just come stands first, then the way out, then the rest", () => {
  const device = (id, label) => ({ id, label, last_seen_at: "2026-01-01T09:00:00Z", expires_at: "2026-01-31T09:00:00Z" });
  const phoneUi = { arrived: { id: "d2", label: "iPhone" }, serviceOpen: false, askOff: false };
  const hostingUi = { data: { devices: [device("d1", "iPad")], config: { phone: {} }, service: { supported: true, install_command: "jbs service install" } }, revokeAsk: null, tries: 0 };
  const { page, texts } = pageParts([...BASICS, "connectedBlocks", "phoneFootBlocks", "buildDevice", "buildDeviceList", "phoneButton", "phoneDay", "makeActRow", "makeLinkRow", "makeLinkList", "hostingPart", "explain", "staysVisible", "serviceNodes", "makeHostCommand"], {
    phoneUi, hostingUi, state: { lang: "en" }, STAYS: pageConst("STAYS"), STAYS_LIKE: pageConst("STAYS_LIKE"), bubbleCount: 0
  });
  const data = { running_as_service: false, only_me: true, only_me_possible: true };
  const draw = () => {
    const blocks = [];
    const add = (key, _sig, build) => blocks.push([key, build()]);
    page.connectedBlocks(data, add);
    page.phoneFootBlocks("connected", data, add);
    return Object.fromEntries(blocks);
  };
  let shown = draw();
  assert.deepEqual(Object.keys(shown), ["arrived", "done", "next", "only-me", "devices", "other", "off"]);
  assert.match(shown.arrived.textContent, /^iPhoneLoading/, "at first only its name is known");
  hostingUi.data.devices.push(device("d2", "iPhone"));
  shown = draw();
  assert.match(shown.arrived.textContent, /^iPhoneLast used .* until 31 Jan/);
  assert.ok(shown.devices.textContent.includes("iPad") && !shown.devices.textContent.includes("iPhone"), "no device stands there twice");
  assert.equal(shown.next.textContent, texts.phone_connected_more + texts.phoneKeepRunning + texts.phoneStops);
  phoneUi.serviceOpen = true;
  assert.ok(draw().next.textContent.includes("jbs service install"));
  hostingUi.data.devices.shift();
  data.running_as_service = true;
  shown = draw();
  assert.equal(shown.devices, undefined);
  assert.equal(shown.next.textContent, texts.phone_connected_more, "the service goes on by itself");
});

test("while the phone page loads it has the shape of what comes, and nothing below that", () => {
  const drawn = [];
  const phoneUi = { body: new FakeNode("div"), title: new FakeNode("h3"), data: null, failed: "", busy: "", timer: 1, here: true, arrived: null };
  const hostingUi = { data: null, failed: false, revokeAsk: null };
  const { page, texts } = pageParts([...BASICS, "renderPhone", "loadingBlocks", "phoneView", "phoneTitle", "phoneVars", "withoutScheme", "phoneFootBlocks", "makeWaitLine"], {
    phoneUi, hostingUi, dom: {}, state: { isOwner: true }, PHONE_ALARMS: [], drawBlocks: (_box, blocks) => drawn.push(blocks.map((block) => block.key).join())
  });
  const draw = () => { page.renderPhone(); return [phoneUi.title.textContent, phoneUi.title.className.includes("sr-only"), drawn.pop()]; };
  assert.deepEqual(draw(), [texts.hostLoading, true, ""], "nobody knows yet what comes");
  hostingUi.data = { config: { phone: null }, devices: [{}] };
  assert.deepEqual(draw(), [texts.hostLoading, true, "art,text"]);
  hostingUi.data.config.phone = {};
  assert.deepEqual(draw(), [texts.hostLoading, false, "code"]);
  phoneUi.busy = "start";
  assert.deepEqual(draw(), [texts.phone_working_title, false, "text"]);
  Object.assign(phoneUi, { busy: "", failed: "no answer" });
  assert.equal(draw()[2], "failed,devices,other", "the other ways are there when this one does not answer");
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

test("a pairing code that the server refuses is not asked for again by itself", async () => {
  let asked = 0;
  const phoneUi = { codes: 0, pair: null, making: false, fresh: true, known: [], data: {} };
  const { page } = pageParts(["tendPhoneCode", "makePhoneCode"], {
    phoneUi, hostingUi: {}, CODES_BY_ITSELF: pageConst("CODES_BY_ITSELF"), phoneView: () => "on", isPhoneWatched: () => true,
    askPairCode: async () => { asked += 1; return null; }, redrawPhone: () => page.tendPhoneCode()
  });
  page.tendPhoneCode();
  for (let i = 0; i < 40; i += 1) await null;
  assert.equal(asked, 1);
  assert.equal(phoneUi.making, false);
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
const LIMITS = Object.fromEntries(["ANSWER_WAIT_MS", "REFRESH_WAIT_MS", "CHANGE_CHECK_MS", "MESSAGE_PATHS", "GIVE_UP_MS", "SHORT_MS", "SSE_WATCHDOG_MS", "SSE_BASE_BACKOFF_MS", "SSE_MAX_BACKOFF_MS"].map((name) => [name, pageConst(name)]));
const lostAt = () => ({ since: 0, why: "", words: "", heard: false, attempt: 0, probed: false, seq: 0, asking: null, openTimer: null, tellTimer: null, giveUpTimer: null, openedAt: 0, hiddenAt: 0, starting: false, unsure: [] });

test("a phone that scans the code opens the chat of the computer, also a group and a stored conversation", async () => {
  // The answer about the state has the bots only.
  for (const [key, loads] of [["bot:memo", 0], ["sess-1", 1], ["room:room-1", 1]]) {
    const known = new Set(["bot:memo"]);
    const kept = new Map([["place", JSON.stringify({ key: "bot:jeo" })]]);
    const signIn = { open: key };
    let asked = 0;
    let opened = "";
    const { page } = pageParts(["openFirstPlace"], {
      signIn, state: { authenticated: true }, STORAGE_PLACE_KEY: "place", safeStorageSet: (name, value) => kept.set(name, value),
      chatInfo: (one) => known.has(one), loadOrch: async () => { asked += 1; known.add("sess-1").add("room:room-1"); },
      openLastPlace: () => { const last = JSON.parse(kept.get("place")).key; opened = known.has(last) ? last : ""; }
    });
    await page.openFirstPlace();
    assert.equal(opened, key, "the chat of the computer, not the one of last time");
    assert.equal(asked, loads);
    assert.equal(signIn.open, "", "only once");
  }
});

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
    fetch: (path, options) => new Promise((_done, fail) => { sent.push([options.method, path, options.headers]); options.signal.addEventListener("abort", () => fail(new Error("aborted"))); }),
    sentMessage: (path, body) => ({ key: "bot:memo", text: body.prompt }), keepUnsure: (message) => unsure.push(message.text),
    checkConnection: (stop) => checked.push([Boolean(stop), clock.now - 1_000_000]), deviceText: (key) => texts[key]
  });
  const track = (promise) => { const one = { at: null }; promise.then((res) => Object.assign(one, { at: (clock.now - 1_000_000) / 1000, res })); return one; };
  const question = track(page.apiFetch("/api/ui/state"));
  const long = track(page.apiFetch("/api/ui/agents?refresh=1"));
  await clock.pass(7_900);
  assert.equal(question.at, null);
  await clock.pass(200);
  assert.deepEqual([question.at, question.res.status, question.res.data.error, long.at], [8, 0, texts.phoneNoAnswer, null]);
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
  assert.deepEqual([message.res.status, message.res.data.error, message.res.unsure], [0, texts.phoneMaybeSent, true]);
  assert.deepEqual(unsure, ["Remember the milk"]);
  await clock.pass(300_000);
  assert.deepEqual(sent.filter(([method]) => method === "POST").map(([method, path]) => [method, path]), [["POST", "/api/ui/tasks"]]);
  // The browser itself may repeat it when the connection is cut. The server knows it by its id.
  page.apiFetch("/api/ui/tasks", { method: "POST", body: { prompt: "Remember the milk" } });
  const ids = sent.map(([method, , headers]) => [method, headers["X-Jeo-Once"]]);
  assert.ok(ids.every(([method, id]) => (method === "GET" ? id === undefined : /^[a-z0-9]{8,64}$/.test(id))), ids.join());
  assert.equal(new Set(ids.filter(([method]) => method === "POST").map(([, id]) => id)).size, 2, "a second tap is another message");
});

test("a lost connection is told where a phone shows something: over the chat, the list or a page", () => {
  const connectionLine = { name: "line" };
  const state = { page: "", drawerOpen: false };
  const connection = { state: "no_computer", shown: true };
  let narrow = true;
  let at = "topbar-title";
  const head = (id) => ({ closest: () => ({ get nextElementSibling() { return at === id ? connectionLine : null; }, after: () => { at = id; } }) });
  const { page } = pageParts(["placeConnectionLine"], {
    dom: { connectionLine }, state, connection, isNarrow: () => narrow, byId: head, PAGES: { activity: { size: "page" }, plus: { size: "menu" } }
  });
  const place = (more) => { Object.assign(state, { page: "", drawerOpen: false }, more); page.placeConnectionLine(); return at; };
  assert.equal(place({}), "topbar-title");
  assert.equal(place({ drawerOpen: true }), "list-title");
  assert.equal(place({ drawerOpen: true, page: "activity" }), "popup-title");
  assert.equal(place({ page: "plus" }), "topbar-title", "a small menu leaves the chat in sight");
  narrow = false;
  assert.equal(place({ page: "activity" }), "topbar-title");
  narrow = true;
  connection.shown = false;
  assert.equal(place({ page: "activity" }), "topbar-title", "nothing else is worth a line there");
});

test("a message whose answer was lost leaves the field only when it is in the conversation", async () => {
  const long = "Compare the two laptops for travel. ".repeat(60).trim();
  const cases = [
    ["Remember the milk", "Remember the milk", true], ["Remember the milk", "Something else", false], ["Remember the milk", "Remember the bread", false],
    // What the server shows is masked, and a very long text is cut.
    ["Write to anna@example.com about ~/notes", "Write to a***@example.com about ~/notes", true],
    ["Read /Users/anna/notes/list.txt first", "Read ~/notes/list.txt first", true], [long, long.slice(0, 2000), true], [long, long.slice(0, 40), false]
  ];
  for (const [text, shown, arrived] of cases) {
    const message = { key: "bot:memo", text, task: 4, runs: new Set() };
    const net = { unsure: [message] };
    const gone = [];
    const notes = new Map([["bot:memo", "phoneMaybeSent"]]);
    const { page } = pageParts([...BASICS, "findUnsure", "hasArrived", "isSameText", "safeStr"], {
      net, state: { draftKey: "bot:memo" }, dom: { promptInput: { value: text } }, clearSent: (key) => gone.push(key), setSendNote: (key, note) => notes.set(key, note),
      CUT_TEXT_CHARS: pageConst("CUT_TEXT_CHARS"),
      loadConversation: async () => ({ state: "ready", runs: new Map(), tasks: new Map([[4, { id: 4, prompt: text }], [5, { id: 5, prompt: shown }]]) }),
      apiFetch: () => assert.fail("nothing is sent")
    });
    await page.findUnsure();
    assert.deepEqual([gone, net.unsure, notes.get("bot:memo")], [arrived ? ["bot:memo"] : [], [], arrived ? "" : "phoneMaybeSent"], shown);
  }
});

test("two messages whose answers were lost are looked for in their own chats", async () => {
  const net = { unsure: [] };
  const drafts = { "bot:tok": { text: "First" }, "bot:pixel": { text: "Second" } };
  const gone = [];
  const notes = [];
  const { page } = pageParts([...BASICS, "keepUnsure", "findUnsure", "hasArrived", "isSameText", "safeStr"], {
    net, state: { draftKey: "bot:memo" }, dom: { promptInput: { value: "" } }, draftOf: (key) => drafts[key], clearSent: (key) => gone.push(key),
    setSendNote: (...one) => notes.push(one), CUT_TEXT_CHARS: pageConst("CUT_TEXT_CHARS"), apiFetch: () => assert.fail("nothing is sent"),
    loadConversation: async (key) => ({ state: "ready", runs: new Map(), tasks: new Map(key === "bot:tok" ? [[5, { id: 5, prompt: "First" }]] : []) })
  });
  page.keepUnsure({ key: "bot:tok", text: "First", task: 4, runs: new Set() });
  page.keepUnsure({ key: "bot:pixel", text: "Second", task: 4, runs: new Set() });
  assert.deepEqual(notes.splice(0), [["bot:tok", "phoneMaybeSent"], ["bot:pixel", "phoneMaybeSent"]], "each chat has its own warning");
  await page.findUnsure();
  assert.deepEqual([gone, net.unsure, notes], [["bot:tok"], [], [["bot:tok", ""]]], "the warning stays for the one that is not there");
});

test("a stream that ends as soon as it is open is asked for less and less, a refused one is no silence", async () => {
  for (const kind of ["short", "refused", "silent", "asleep"]) {
    const clock = pretendTime();
    const net = lostAt();
    const state = { authenticated: true, sseSource: null, sseRetryTimer: null, sseWatchdogTimer: null, selectedBot: "memo", hasTasksSnapshot: true, lastSseActivityAt: 0 };
    const asked = [];
    const said = [];
    let ended = 0;
    class Stream {
      constructor() {
        const on = {};
        Object.assign(this, { addEventListener: (name, run) => { on[name] = run; }, close() {} });
        if (kind === "short") clock.setTimeout(() => on.open(), 10);
        if (["short", "refused"].includes(kind)) clock.setTimeout(() => on.error(), 60);
      }
    }
    const { page } = pageParts([
      ...BASICS, "connectSse", "endStream", "onSseLost", "closeSse", "scheduleSseReconnect", "probeStateAfterSseError", "askState", "loseConnection",
      "isUnheard", "tellWhy", "forgetLoss", "endLoss", "whyLost"
    ], {
      ...clock.world, ...LIMITS, window: { ...clock, setInterval: () => 1, clearInterval: () => {} }, EventSource: Stream, net, state, isPhoneOffline: () => false,
      apiFetch: async () => { asked.push(clock.now); return kind === "asleep" ? { ok: false, status: 0, data: {} } : { ok: true, status: 200, data: {} }; }, markConnection: () => {}, markSseActivity: () => {}, endOldMessages: () => {},
      setConnection: (why) => said.push(why), applySnapshot: () => {}, dropToast: () => {}, giveUpChanges: () => { ended += 1; }
    });
    page.connectSse();
    await clock.pass(60_000);
    assert.ok(asked.length <= 8, `${kind}: ${asked.length} questions in a minute`);
    const reasons = said.filter((why, i) => !["", "lost", said[i - 1]].includes(why));
    // Before the first answer nobody knows better.
    assert.deepEqual(reasons, { short: [], refused: [], silent: ["no_computer"], asleep: ["no_computer"] }[kind], kind);
    assert.equal(ended, kind === "asleep" ? 1 : 0, `${kind}: what is being sent only counts as lost when nobody answers`);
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
      await page.postHosting("/config", () => ({}));
      const [text] = toasts.splice(0);
      assert.ok(text.includes(texts[reason === "days" ? "hostTtlLabel" : "hostAddressLabel"]), `${lang} ${reason}: ${text}`);
      assert.ok(!/public_origin|device_ttl|[{}]/.test(text), text);
      assert.equal(HANGUL.test(text), lang === "ko");
    }
    data = { error: "invalid_config", reason: "file", message: "team.toml: line 3" };
    await page.postHosting("/config", () => ({}));
    assert.deepEqual(toasts, ["team.toml: line 3"], "a broken file has its own message");
  }
});

test("a press waits for the change before it and is not lost", async () => {
  const sent = [];
  const answers = [];
  const hostingUi = { data: { config: { updated_at: "one" } }, busy: null, fetchSeq: 0, revokeAsk: "dev-1", askedAt: 0 };
  const { page } = pageParts([...BASICS, "postHosting", "saveHosting", "askPairCode", "revokeDevice"], {
    hostingUi, phoneUi: { arrived: null }, state: { authenticated: true }, currentChatKey: () => "bot:jeo", showToast: () => {}, redrawHosting: () => {}, loadHosting: () => {},
    apiFetch: (path, options) => { sent.push([path.replace("/api/ui/hosting", ""), options.body]); return new Promise((done) => answers.push(done)); }
  });
  const answer = async (data) => { answers.shift()({ ok: true, status: 200, data }); for (let i = 0; i < 20; i += 1) await null; };
  const all = [page.askPairCode(), page.saveHosting({ run_schedules: true }), page.saveHosting({ resume_channels: true }), page.revokeDevice("dev-1")];
  assert.equal(sent.length, 1);
  await answer({ code: "ABCDE-FGHJK", expires_in_secs: 300 });
  await answer({ config: { updated_at: "two", run_schedules: true } });
  await answer({ config: { updated_at: "three", run_schedules: true, resume_channels: true } });
  await answer({});
  await Promise.all(all);
  assert.deepEqual(sent.map(([path]) => path), ["/pair-code", "/config", "/config", "/devices/dev-1/revoke"]);
  assert.equal(sent[1][1].expected_updated_at, "one");
  assert.equal(sent[2][1].expected_updated_at, "two", "else the server takes it for a change made elsewhere");
  assert.equal(hostingUi.busy, null);
});

test("switching phone access off says what is still open", async () => {
  for (const lang of ["en", "ko"]) {
    const toasts = [];
    let answer, asked = 0;
    const phoneUi = { busy: "", seq: 0, left: null };
    const { page, texts } = pageParts([...BASICS, "stopPhone", "addLeft", "makeHostCommand"], {
      phoneUi, PHONE_PATH: "/phone", PHONE_STOP_WAIT_MS: 1, apiFetch: async () => answer, showToast: (text, kind) => toasts.push([text, kind]),
      askPhone: () => { asked += 1; }, askPhoneLater: () => {}, takePhone: () => {}, dropPhoneCode: () => {}, redrawPhone: () => {}, loadHosting: () => {}
    }, lang);
    const shown = () => { let box = null; page.addLeft((_key, _sig, build) => { box = build(); }); return box; };
    const old = { left: true, command: null, message: "it belongs to the old name old-mac.example.ts.net" };
    answer = { ok: true, status: 200, data: old };
    await page.stopPhone();
    assert.equal(shown().textContent, texts.phoneLeftOld, "no command helps here, and none is offered");
    answer = { ok: true, status: 200, data: { left: true, command: "tailscale serve --https=443 off" } };
    await page.stopPhone();
    assert.ok(shown().action("copy:tailscale serve --https=443 off"));
    answer = { ok: true, status: 200, data: { left: false, command: null } };
    await page.stopPhone();
    assert.equal(shown(), null);
    // What was saved is cleared, the address of the command line stays open.
    answer = { ok: false, status: 409, data: { error: "address_fixed", message: "words of the server" } };
    await page.stopPhone();
    assert.deepEqual([toasts, asked], [[[texts.phoneStillFixed, "error"]], 1]);
  }
});

test("a new address is saved although its old entry in Tailscale stays, and the command to remove it is there", async () => {
  const command = "tailscale serve --https=443 off";
  for (const lang of ["en", "ko"]) {
    const toasts = [];
    const drawn = [];
    let answer = { ok: false, status: 409, data: { error: "phone_entry_left", message: "words of the server", command } };
    const hostingUi = { data: { config: { updated_at: "one" }, can_manage: true }, busy: null, fetchSeq: 0, addressDraft: "bots.example.com", section: new FakeNode("div") };
    const phoneUi = { left: null };
    const ends = new FakeNode("p");
    const { page, texts } = pageParts([...BASICS, "postHosting", "saveHosting", "renderHosting", "addLeft", "makeHostCommand"], {
      hostingUi, phoneUi, dom: {}, byId: () => ends, state: { authenticated: true }, showToast: (text, kind) => toasts.push([text, kind]), apiFetch: async () => answer,
      loadHosting: async () => { hostingUi.data = { config: { updated_at: "two" }, can_manage: true }; },
      drawBlocks: (_box, blocks) => { const left = blocks.find((block) => block.key === "left"); drawn.push(left ? left.build() : null); }
    }, lang);
    hostingUi.data.config.phone = {};
    page.renderHosting();
    assert.deepEqual([drawn.pop(), ends.hidden], [null, false], "another address ends phone access");
    await page.saveHosting({ public_origin: "https://bots.example.com" });
    assert.deepEqual(toasts.splice(0), [[texts.hostSaved, "success"]]);
    assert.deepEqual([hostingUi.addressDraft, hostingUi.busy, hostingUi.data.config.updated_at], [null, null, "two"]);
    page.renderHosting();
    assert.ok(drawn[0].textContent.startsWith(texts.phoneLeftFailed + command));
    assert.ok(drawn[0].action(`copy:${command}`), "it can be copied");
    assert.equal(ends.hidden, true, "it has ended, also while the address is still being typed");
    // A switch changes nothing about it, the next address does.
    answer = { ok: true, status: 200, data: { config: { updated_at: "three" }, can_manage: true } };
    await page.saveHosting({ run_schedules: true });
    assert.equal(phoneUi.left.command, command);
    await page.saveHosting({ public_origin: null });
    page.renderHosting();
    assert.equal(drawn[1], null);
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
