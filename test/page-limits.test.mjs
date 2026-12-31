// What nobody uses goes out of the page: functions, texts, elements, style rules and fields of the state.
// And two limits for its words: a bubble stays short, and no text names a place that is gone.
// The three files are only read here. Nothing of them runs, except the blocks of texts.
import assert from "node:assert/strict";
import test from "node:test";
import vm from "node:vm";
import { asset, pageConst, partAt } from "./page-parts.mjs";

/* Still in files of the other lanes. Each line is one finding, word for word as the test says it. Whoever
   takes the thing out also takes its line out: a line without a finding fails too. A finished page has
   none, and then this list goes away. */
const STILL_THERE = `
  function composerMode   app/200-chat-state.js
  function routeBadgeText   app/200-chat-state.js
  function thinkingBadgeText   app/200-chat-state.js
  function runById   app/340-history.js
  function renderChatSessionBar   app/600-chat.js
  function withTeamRuns   app/940-runs.js
  function buildRunTurn   app/940-runs.js
  text chatNoSessionOpt   app/050-head-texts.js
  text filterArchived   app/050-head-texts.js
  text providersSetPrimaryBtn   app/050-head-texts.js
  text agentsSetDefault   app/050-head-texts.js
  text noAiPhone, which a later block replaces   app/600-chat.js
  text sendWaits, which a later block replaces   app/600-chat.js
  text olderFailed, which a later block replaces   app/600-chat.js
  text tryAgain, which a later block replaces   app/600-chat.js
  text msgDetails, which a later block replaces   app/600-chat.js
  text testDone, which a later block replaces   app/600-chat.js
  text toastTaskCancelled   app/650-activity.js
  text modelRouter   app/760-plus.js
  text botEdit   app/920-team-texts.js
  field dom.designToggleLabel   app/100-state.js
  field dom.ccPubkeyWrap   app/100-state.js
  field dom.ccSigningWrap   app/100-state.js
  field dom.chatSessionKindPill   app/100-state.js
  field dom.threadHeaderMeta   app/100-state.js
  field dom.composerRoleSwitch   app/100-state.js
  field dom.composerParentBar   app/100-state.js
  field dom.composerParentLabel   app/100-state.js
  style .task-id   css/050-chat.css
  style .msg-actions   css/050-chat.css
  style .coding-plan-grid   css/050-chat.css
  style .is-accent   css/070-experts.css
  style .team-run-row   css/110-team.css
  id cc-pubkey-wrap   index.html
  id cc-signing-wrap   index.html
  id old-parts   index.html
  id chat-session-kind-pill   index.html
  id thread-header-meta   index.html
  id composer-parent-bar   index.html
  id composer-parent-label   index.html
  words of teamStCooling, EN: provider   app/920-team-texts.js
  field state.backends   app/050-head-texts.js
  field state.sessionsCount   app/050-head-texts.js
  field state.channelsCount   app/050-head-texts.js
  field state.roomsCount   app/050-head-texts.js
  field state.expandedChannelAudit   app/050-head-texts.js
  field state.channelDrafts   app/050-head-texts.js
  field state.schemaVersion   app/050-head-texts.js
  field state.sseAttempt   app/050-head-texts.js
  field state.sseProbing   app/050-head-texts.js
  field state.sessionsBarSig   app/050-head-texts.js
  field state.lastRenderedDetailTaskId   app/050-head-texts.js
`;

/* --- Names that the script puts together while it runs --- */
/* [the texts, what stands in the script, why]. Both sides must exist, so the list cannot get old. */
const BUILT_TEXTS = [
  [/^taskStep_/, '"taskStep_", ', "the step of a task, from the server"],
  [/^taskTitle_/, '"taskTitle_" + ', "a task that the team made"],
  [/^confirmAsk_/, '"confirmAsk_" + ', "the kind of a question, from the server"],
  [/^channelProblem_/, '"channelProblem_" + ', "why a channel cannot answer, from the server"],
  [/^botSlugErr_/, '"botSlugErr_" + ', "why a short name is refused, from the server"],
  [/^aboutAccess_/, '"aboutAccess_" + ', "what a bot may do"],
  [/^pass_/, '"pass_", ', "how a pass between two bots stands, from the server"],
  [/^ccChannelIdTip_/, '"ccChannelIdTip_" + ', "slack or discord"],
  [/^think[A-Z]/, '"think", ', "a level of thinking time"],
  [/^teamRun_/, '"teamRun_", ', "how a run stands"],
  [/^teamItem_/, '"teamItem_" + ', "how a part of a run stands"],
  [/^teamChecks_/, '"teamChecks_" + ', "what the check of a result said"],
  [/^teamGate_/, '"teamGate_" + ', "who said whether the team takes a request"],
  [/^teamShape_/, '"teamShape_" + ', "alone or with the team"],
  [/^teamFlag_/, '"teamFlag_" + ', "what the server says about a part"],
  [/^teamNeed_/, '"teamNeed_" + ', "what a bot needs before it may change files"],
  [/^team(?:Approval|Share|Planner|JevMode|JevModeHint|RuleFiles|RuleLang)_/, '"teamShare_" + ', "a value of the settings of the team"],
  [/^team(?:HostWords|AnswerWords)Hint$/, 't(w[1] + "Hint")', "the example in an empty field"],
  [/^botEditAccess_/, '"botEditAccess_" + ', "what a bot may do, in its editor"],
  [/^botEditFolder_/, '"botEditFolder_" + ', "why a folder is refused, from the server"],
  [/^botEditNeed_/, '"botEditNeed_" + ', "what a bot needs before it may change files"],
  [/^hostErr_/, '"hostErr_" + ', "a refusal of the server"],
  [/^hostGuide(?:Iphone|Android|Mac|Windows)\d$/, '"hostGuideIphone", 3', "the steps of a guide, by number"],
  [/^phoneErr_/, '"phoneErr_" + ', "a refusal of the server"],
  [/^phone_[a-z_]+_(?:title|text|do|tip)$/, '"phone_" + view + ', "a state of the phone access, from the server"],
  [/^(?:phone|nav)\w+Device$/, 'key + "Device"', "the words for a device that is no phone"]
];
/* [the ids, what stands in the script, why] */
const BUILT_IDS = [
  [/^nav-[a-z-]+-label$/, 'byId(item[0] + "-label")', "the names of the buttons in NAV_LABELS"]
];
/* [the classes, what stands in the script, why]. All of them by name: "is-" + something could be any of them. */
const BUILT_CLASSES = [
  ["bot-av-0 bot-av-1 bot-av-2 bot-av-3 bot-av-4", '" bot-av-" + ', "the colour behind the initials of a bot"],
  ["is-discord is-slack", '"chat-mark is-" + ', "the kind of a channel"],
  ["is-direct is-room", '"kind-badge is-" + ', "the kind of a conversation"],
  ["status-queued status-running status-needs_confirm status-done status-failed status-cancelled", '"status-pill status-" + tone', "a run of the team and its parts"],
  ["status-quiet status-capped status-cancelled_by_stop status-dead_mail", '"status-pill status-" + pass[1]', "a pass between two bots, from the server"],
  ["is-success is-error is-warn", '" is-" + kind', "a short message"],
  ["is-files is-note", '"chip is-" + ', "a chip above the message field"],
  ["is-running is-needs_confirm is-failed", '"act-row" + (tone ? " is-" + tone', "a row of Activity, and the head of Details"],
  ["is-completed is-failure is-error", '"timeline-item is-" + ', "a step of a task, from the server"],
  ["is-half_open is-open", '"breaker-pill is-" + ', "a breaker of JEV, from the server"],
  ["is-bad is-ok is-off", '"team-tone is-" + ', "how JEV answers"],
  ["is-now is-you", '"team-step is-" + ', "a step of a run"],
  ["is-lost is-no-ai", '"connection-line is-" + ', "the line under the head"],
  ["badge-live badge-dry badge-neutral", '"badge badge-" + ', "what runs, on page Status"]
];
/* Ids that only somebody else needs. */
const ASKED_ELSEWHERE = { "tab-evolve": "a test in src/ui.rs" };

/* --- Words for places that are gone. "미룸" (put off) is not "룸" (room). --- */
const OLD_PLACES = /\bproviders?\b|\bsessions?\b|\brooms?\b|\bdashboard\b|\bhosting\b|\borchestrat\w+|\bpages?\b|\bscreen\b|프로바이더|세션|(?<!미)룸|대시보드|호스팅|오케스트레이터|페이지|화면/i;
/* The same words where they mean something else, and why. */
const OTHER_MEANINGS = [
  ["called a session", "the word of the terminal, said once"], ["세션이라고 부릅니다", "the same in Korean"],
  ["home screen", "of a phone"], ["홈 화면", "of a phone"],
  ["Screen control", "the name of a page"], ["화면 조작", "the name of a page"], ["화면과 언어", "the name of a page"],
  ["the screen", "what a bot would click on"], ["your screen", "what a bot would click on"], ["브라우저나 화면", "what a bot would click on"],
  ["밝은 화면 또는 어두운 화면", "light or dark"],
  ["Tailscale page", "at Tailscale"], ["Tailscale 페이지", "at Tailscale"], ["Open the page and agree", "at Tailscale"], ["페이지를 열고 동의", "at Tailscale"],
  ["그 페이지", "at Tailscale"], ["download page", "at Tailscale"], ["다운로드 페이지", "at Tailscale"],
  ["sign-in page", "what others see"], ["로그인 화면", "what others see"], ["web pages", "of other people"], ["웹 페이지", "of other people"],
  ["this page", "JeoBts in the browser"], ["이 페이지", "JeoBts in the browser"], ["이 화면", "JeoBts in the browser"],
  ["the page not open", "JeoBts in the browser"], ["페이지가 열리지", "JeoBts in the browser"],
  ["hosting.json", "the name of a file"]
];

/* --- Reading the script --- */
/* The script without its comments and with empty strings, each letter still in its place, and the strings. */
function readScript(js) {
  const code = js.split("");
  const strings = [];
  const blank = (from, to) => { for (let i = from; i < to; i += 1) if (code[i] !== "\n") code[i] = " "; };
  // What stood before, to tell a division from a regular expression.
  let before = "";
  for (let at = 0; at < js.length; at += 1) {
    const sign = js[at];
    const two = js.slice(at, at + 2);
    if (two === "//" || two === "/*") {
      const end = two === "//" ? js.indexOf("\n", at) : js.indexOf("*/", at) + 2;
      blank(at, end);
      at = end - 1;
    } else if (sign === '"' || sign === "'" || sign === "`") {
      let end = at + 1;
      while (js[end] !== sign) end += js[end] === "\\" ? 2 : 1;
      strings.push({ at, end: end + 1, text: js.slice(at + 1, end) });
      blank(at + 1, end);
      at = end;
      before = "string";
    } else if (sign === "/" && /^(?:|[(,=:[!&|?{};+*%~^<>-]|return)$/.test(before)) {
      let end = at + 1;
      let isInSet = false;
      while (js[end] !== "/" || isInSet) {
        if (js[end] === "\\") end += 1;
        else if (js[end] === "[") isInSet = true;
        else if (js[end] === "]") isInSet = false;
        end += 1;
      }
      blank(at + 1, end);
      at = end;
      before = "string";
    } else if (/\S/.test(sign)) before = /\w/.test(sign) ? js.slice(Math.max(0, at - 6), at + 1).match(/\w+$/)[0] : sign;
  }
  return { code: code.join(""), strings };
}

/* The bracket that opens at `at` is closed before the place that this returns. */
function behindBracket(code, at) {
  const [open, close] = { "(": "()", "[": "[]", "{": "{}" }[code[at]];
  let depth = 0;
  for (let i = at; i < code.length; i += 1) {
    if (code[i] === open) depth += 1;
    if (code[i] === close) depth -= 1;
    if (depth === 0) return i + 1;
  }
  return code.length;
}

/* `const <name> = {`, which must stand at the first level: where it begins and ends. */
function blockOf(js, name) {
  const from = js.indexOf(`\n  const ${name} = {`);
  assert.ok(from >= 0, `no ${name}`);
  return { from, to: js.indexOf("\n  };", from) + 5 };
}

/* Everything that breaks a rule: { what: "text foo", file, at }. */
function findings({ js, css, html }) {
  const found = [];
  const add = (what, file, at) => found.push({ what, file, at });
  const { code, strings } = readScript(js);

  /* (a) Functions, constants and variables of the first level that nobody reaches. A function that only
     another dead one calls is dead too. */
  const functions = [...code.matchAll(/^  (?:async )?function (\w+)\(/gm)].map((m) => ({ name: m[1], at: m.index, end: code.indexOf("\n  }\n", m.index) + 5 }));
  const values = [...code.matchAll(/^  (?:const|let) (\w+) = /gm)].map((m) => ({ name: m[1], at: m.index }));
  assert.ok(functions.length > 300, `${functions.length} functions`);
  const calledIn = new Map([...functions, ...values].map((item) => [item.name, new Set()]));
  // They stand one after the other, so the last one that begins before `at` is the only one it can be in.
  const home = (at) => {
    let [low, high] = [0, functions.length];
    while (low < high) {
      const middle = (low + high) >> 1;
      if (functions[middle].at <= at) low = middle + 1;
      else high = middle;
    }
    const last = functions[low - 1];
    return last && at < last.end ? last.name : "";
  };
  for (const m of code.matchAll(/(?<![\w$.])[A-Za-z_]\w*/g)) {
    if (!calledIn.has(m[0]) || /(?:function|const|let) $/.test(code.slice(Math.max(0, m.index - 9), m.index))) continue;
    // `{ name: ... }` only names a field.
    if (code[m.index + m[0].length] === ":" && /[{,]\s*$/.test(code.slice(Math.max(0, m.index - 99), m.index))) continue;
    calledIn.get(m[0]).add(home(m.index));
  }
  const alive = new Set([""]);
  for (let size = 0; size !== alive.size;) {
    size = alive.size;
    for (const { name } of functions) if ([...calledIn.get(name)].some((by) => by !== name && alive.has(by))) alive.add(name);
  }
  for (const { name, at } of functions) if (!alive.has(name)) add(`function ${name}`, "app.js", at);
  for (const { name, at } of values) if (![...calledIn.get(name)].some((by) => alive.has(by))) add(`const ${name}`, "app.js", at);
  const isAlive = (at) => alive.has(home(at));

  /* (b) Texts. One that a later block replaces is never seen either. */
  const blocks = [...js.matchAll(/^  const ((?:\w+_)?I18N) = \{$/gm)].map(([, name]) => {
    const { from, to } = blockOf(js, name);
    return { name, from, to, dict: vm.runInNewContext(`${js.slice(from, to)}\n${name}`) };
  });
  const isText = (at) => blocks.some((block) => at >= block.from && at < block.to);
  const said = strings.filter((string) => !isText(string.at) && isAlive(string.at));
  // The names of icons, classes, events and fields are no texts, also when a text is called the same.
  const NO_TEXT = [
    /\b(?:makeSvgIcon|makeArt|isPage|openPopup|byId|svgEl|focusAction|apiFetch|safeStorage\w+|(?:set|get|has|remove)Attribute|\w+EventListener|querySelector\w*|closest|matches|createElement|indexOf|startsWith|split|join|classList\.\w+|el)\($/,
    /[=!]== $/, /\bel\("[\w#-]+", $/, /\bsetAttribute\("[\w-]+", $/
  ];
  const spoken = new Set([
    ...said.filter((string) => !NO_TEXT.some((rule) => rule.test(js.slice(Math.max(0, string.at - 50), string.at)))).map((string) => string.text),
    ...[...html.matchAll(/ data-(?:tip|name)="(\w+)"/g)].map(([, key]) => key),
    ...[...code.matchAll(/\bI18N\.(?:en|ko)\.(\w+)/g)].filter((m) => isAlive(m.index)).map(([, key]) => key)
  ]);
  const english = {};
  const korean = {};
  for (const block of blocks) { Object.assign(english, block.dict.en); Object.assign(korean, block.dict.ko); }
  blocks.forEach((block, i) => {
    for (const key of Object.keys(block.dict.en)) {
      const isReplaced = blocks.slice(i + 1).some((later) => later.dict.en[key] !== undefined);
      if (!isReplaced && (spoken.has(key) || BUILT_TEXTS.some(([rule]) => rule.test(key)))) continue;
      add(`text ${key}${isReplaced ? ", which a later block replaces" : ""}`, "app.js", js.indexOf(`\n      ${key}:`, block.from));
    }
  });

  /* (c) Fields of `dom`, and ids of the page. */
  const domBlock = blockOf(js, "dom");
  const fields = [...js.slice(domBlock.from, domBlock.to).matchAll(/^    (\w+):(?: byId\("([^"]+)"\))?/gm)];
  assert.ok(fields.length > 100, `${fields.length} fields of dom`);
  const asked = new Set([...code.matchAll(/\bdom\.(\w+)/g)].filter((m) => isAlive(m.index)).map((m) => m[1]));
  const usedIds = new Set([
    ...said.filter((string) => string.at < domBlock.from || string.at > domBlock.to).map((string) => string.text),
    ...[...html.matchAll(/ (?:for|form|aria-labelledby|aria-controls|data-for)="([^"]+)"/g)].flatMap(([, ids]) => ids.split(" "))
  ]);
  for (const m of fields) {
    if (asked.has(m[1])) usedIds.add(m[2]);
    else add(`field dom.${m[1]}`, "app.js", domBlock.from + m.index);
  }

  /* (d) Classes and ids of the style sheet. */
  const plainCss = css.replace(/\/\*[\s\S]*?\*\//g, (note) => note.replace(/[^\n]/g, " "));
  const styled = new Map();
  for (const rule of plainCss.matchAll(/([^{}]*)\{/g)) {
    if (/^\s*@/.test(rule[1])) continue;
    for (const m of rule[1].matchAll(/([.#])(-?[A-Za-z_][\w-]*)/g)) if (!styled.has(m[0])) styled.set(m[0], rule.index + m.index);
  }
  const classes = new Set([
    ...[...html.matchAll(/ class="([^"]+)"/g)].flatMap(([, names]) => names.split(/\s+/)),
    ...said.flatMap((string) => string.text.split(/\s+/)),
    ...BUILT_CLASSES.flatMap(([names]) => names.split(" "))
  ]);
  const ids = [...html.matchAll(/ id="([^"]+)"/g)];
  const known = new Set([...ids.map(([, id]) => id), ...said.map((string) => string.text)]);
  for (const [name, at] of styled) {
    if (name[0] === "." ? !classes.has(name.slice(1)) : !known.has(name.slice(1))) add(`style ${name}`, "app.css", at);
    if (name[0] === "#") usedIds.add(name.slice(1));
  }
  for (const m of ids) {
    if (!usedIds.has(m[1]) && !ASKED_ELSEWHERE[m[1]] && !BUILT_IDS.some(([rule]) => rule.test(m[1]))) add(`id ${m[1]}`, "index.html", m.index);
  }

  /* (e) A bubble is read in one breath. What must stay in sight stands in a line and may be longer. */
  const stays = pageConst("STAYS");
  const staysLike = pageConst("STAYS_LIKE");
  for (const key of explained({ js, html, code, strings, english })) {
    const words = english[key].split(/\s+/).filter((word) => /\w/.test(word)).length;
    if (words > 25 && !stays.has(key) && !staysLike.test(key)) add(`bubble ${key} has ${words} words`, "app.js", js.indexOf(`\n      ${key}:`));
  }

  /* (f) Old places, in the texts that are shown and in the words the page brings along. */
  const without = OTHER_MEANINGS.reduce((next, [words]) => (text) => next(text).replace(new RegExp(words, "gi"), ""), (text) => text);
  for (const [lang, dict] of [["EN", english], ["KO", korean]]) {
    for (const key of Object.keys(dict)) {
      const old = typeof dict[key] === "string" ? without(dict[key]).match(OLD_PLACES) : null;
      if (old) add(`words of ${key}, ${lang}: ${old[0]}`, "app.js", js.lastIndexOf(`\n      ${key}:`));
    }
  }
  for (const m of html.replace(/<!--[\s\S]*?-->/g, (note) => note.replace(/[^\n]/g, " ")).matchAll(/>([^<>]*\w[^<>]*)<|(?:placeholder|title|aria-label)="([^"]+)"/g)) {
    const old = without(m[1] ?? m[2]).match(OLD_PLACES);
    if (old) add(`words in the page: ${(m[1] ?? m[2]).trim()}`, "index.html", m.index);
  }

  /* (g) Fields of `state` that are only written. */
  const stateBlock = blockOf(js, "state");
  const reads = new Map([...js.slice(stateBlock.from, stateBlock.to).matchAll(/^    (\w+):/gm)].map((m) => [m[1], { at: stateBlock.from + m.index, count: 0 }]));
  assert.ok(reads.size > 60, `${reads.size} fields of state`);
  for (const m of code.matchAll(/(?<![\w$.])state\.(\w+)/g)) {
    if (!reads.has(m[1])) reads.set(m[1], { at: m.index, count: 0 });
    if (isAlive(m.index) && !isWrite(code, m.index, m[0].length)) reads.get(m[1]).count += 1;
  }
  // `fillSelect` gets the name of its field as a string.
  for (const string of said) if (/^\w+Sig$/.test(string.text) && reads.has(string.text)) reads.get(string.text).count += 1;
  for (const [name, { at, count }] of reads) if (count === 0) add(`field state.${name}`, "app.js", at);
  return found;
}

/* Is the field at `at` only given a value there? `state.a = 1`, `state.a[key] = 1`, `delete state.a[key]`,
   and as a whole statement `state.a += 1` and `state.a.add(1)`. */
function isWrite(code, at, length) {
  const lead = code.slice(code.lastIndexOf("\n", at) + 1, at);
  let end = at + length;
  if (code[end] === "[") end = behindBracket(code, end);
  const next = code.slice(end, end + 12);
  if (/\bdelete $/.test(lead) || /^ = /.test(next)) return true;
  return /(?:^|[;{})]|\belse)\s*$/.test(lead) && /^(?: [+-]= |\.(?:add|set|delete|clear|push)\()/.test(next);
}

/* The keys of all texts that go into a bubble, or into the line that stands in for one. */
function explained({ js, html, code, strings, english }) {
  const keys = new Set([...html.matchAll(/ data-tip="(\w+)"/g)].map(([, key]) => key));
  for (const [, key] of js.matchAll(/^ .* tip: "(\w+)"/gm)) keys.add(key);
  for (const m of code.matchAll(/(?<!function )\b(?:infoDot|explain|describeControl|makeField|formField|makeSwitch|phoneLine)\(/g)) {
    const from = m.index + m[0].length - 1;
    const to = behindBracket(code, from);
    for (const string of strings) if (string.at > from && string.at < to) keys.add(string.text);
  }
  // Some come from a list, or are put together: what they are called says what they are for.
  const named = Object.keys(english).filter((key) => /^tip[A-Z]|(?:Tip|Hint|_tip)$|(?:Tip|Hint)_/.test(key));
  const all = [...new Set([...keys, ...named])].filter((key) => typeof english[key] === "string");
  assert.ok(all.length > 60, `${all.length} explanations`);
  return all;
}

const page = () => ({ js: asset("app.js"), css: asset("app.css"), html: asset("index.html") });

test("nothing stays in the page that nobody uses, and its words are short and name no old place", () => {
  const found = findings(page()).map(({ what, file, at }) => `${what}   ${partAt(file, at)}`);
  const allowed = STILL_THERE.split("\n").map((line) => line.trim()).filter(Boolean);
  assert.deepEqual(found.filter((line) => !allowed.includes(line)), [], "take it out, or use it");
  assert.deepEqual(allowed.filter((line) => !found.includes(line)), [], "it is gone, so its line in STILL_THERE goes too");
});

test("the names that are put together are still put together", () => {
  const { js } = page();
  const { strings } = readScript(js);
  assert.ok(strings.length > 5000, `${strings.length} strings`);
  const keys = [...js.matchAll(/^      (\w+): "/gm)].map(([, key]) => key);
  const ids = [...asset("index.html").matchAll(/ id="([^"]+)"/g)].map(([, id]) => id);
  for (const [rule, code] of BUILT_TEXTS) assert.ok(js.includes(code) && keys.some((key) => rule.test(key)), `${rule}: ${code}`);
  for (const [rule, code] of BUILT_IDS) assert.ok(js.includes(code) && ids.some((id) => rule.test(id)), `${rule}: ${code}`);
  for (const [names, code] of BUILT_CLASSES) assert.ok(js.includes(code), `${names}: ${code}`);
  const { js: _js, css, html } = page();
  const all = `${js}${css}${html}`;
  for (const [words] of OTHER_MEANINGS) assert.ok(all.toLowerCase().includes(words.toLowerCase()), `nobody says "${words}"`);
});

test("each rule finds what it is made for", () => {
  const files = page();
  const before = new Set(findings(files).map(({ what }) => what));
  const planted = (change) => {
    const next = { ...files };
    for (const [file, from, to] of change) {
      assert.ok(next[file].includes(from), from);
      next[file] = next[file].replace(from, () => to);
    }
    return findings(next).map(({ what }) => what).filter((what) => !before.has(what));
  };
  const end = "\n})();\n";
  const texts = (en, ko) => [["js", "const SHELL_I18N = {\n    en: {\n", `const SHELL_I18N = {\n    en: {\n${en}`], ["js", "\n    ko: {\n      title: \"JeoBts\",\n", `\n    ko: {\n      title: "JeoBts",\n${ko}`]];
  const dead = "\n  function lonelyOne() {\n    lonelyTwo();\n  }\n\n  function lonelyTwo() {\n    lonelyOne();\n  }\n";
  assert.deepEqual(planted([["js", end, dead + end]]), ["function lonelyOne", "function lonelyTwo"], "they only call each other");
  assert.deepEqual(planted([["js", end, "\n  const LONELY = [\"a\"];\n" + end]]), ["const LONELY"]);
  assert.deepEqual(planted(texts('      lonelyText: "Hello",\n', '      lonelyText: "안녕",\n')), ["text lonelyText"]);
  assert.deepEqual(planted(texts('      listTitle: "Rows",\n', '      listTitle: "줄",\n')), ["text listTitle, which a later block replaces"]);
  assert.deepEqual(planted([["js", "  const dom = {\n", '  const dom = {\n    lonelyField: byId("lonely-part"),\n'], ["html", '<div id="popup-backdrop"', '<div id="lonely-part"></div><div id="popup-backdrop"']]), ["field dom.lonelyField", "id lonely-part"]);
  assert.deepEqual(planted([["js", "  const dom = {\n", '  const dom = {\n    lonelyField: document.querySelector(".chat-row"),\n']]), ["field dom.lonelyField"]);
  assert.deepEqual(planted([["css", "\n.popup {", "\n.lonely-class .popup {\n  color: red;\n}\n\n#lonely-id {\n  color: red;\n}\n\n.popup {"]]), ["style .lonely-class", "style #lonely-id"]);
  const long = `${"word ".repeat(25)}word.`;
  assert.deepEqual(planted([...texts(`      tipLonely: "${long}",\n`, '      tipLonely: "길어요",\n'), ["js", 'tip: "tipChannels"', 'tip: "tipLonely", also: "tipChannels"']]), ["bubble tipLonely has 26 words"]);
  assert.deepEqual(planted([...texts('      lonelyPlace: "Open the Team page.",\n', '      lonelyPlace: "세션에서 여세요.",\n'), ["js", end, '\n  document.title = t("lonelyPlace");\n' + end]]), ["words of lonelyPlace, EN: page", "words of lonelyPlace, KO: 세션"]);
  assert.deepEqual(planted([["html", '<div id="popup-backdrop"', '<p>Bot Sessions</p><div id="popup-backdrop"']]), ["words in the page: Bot Sessions"]);
  assert.deepEqual(planted([["js", "\n  const state = {\n", "\n  const state = {\n    lonelyState: 0,\n"], ["js", end, "\n  state.lonelyState += 1;\n  state.lonelyState = 2;\n" + end]]), ["field state.lonelyState"]);
  // A field that is read, also in the same line as it is written, stays.
  assert.deepEqual(planted([["js", "\n  const state = {\n", "\n  const state = {\n    lonelyState: 0,\n"], ["js", end, "\n  document.title = String(state.lonelyState);\n" + end]]), []);
});
