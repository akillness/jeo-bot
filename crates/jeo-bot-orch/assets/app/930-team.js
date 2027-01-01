  function tf(key, vars) {
    return t(key).replace(/\{(\w+)\}/g, function (whole, name) {
      return vars[name] === undefined ? whole : String(vars[name]);
    });
  }

  function asPercent(p) {
    return Math.round(Math.max(0, Math.min(1, Number(p) || 0)) * 100);
  }

  /* --- Bots and their pictures --- */
  function findBot(slug) {
    for (let i = 0; i < state.bots.length; i += 1) {
      if (state.bots[i].slug === slug) return state.bots[i];
    }
    const seen = teamUi.page ? teamUi.page.workers : [];
    return seen.find(function (w) { return w.slug === slug; }) || null;
  }

  function botName(slug) {
    const bot = findBot(slug);
    return safeStr((bot && bot.name) || slug);
  }

  function atBot(slug) {
    return "@" + safeStr(slug);
  }

  /* The bot's picture, or its initials when it has none or the image cannot be loaded. */
  function makeAvatar(id, monogram, colorKey, sizeClass) {
    const base = "bot-avatar" + (sizeClass ? " " + sizeClass : "");
    const box = el("span", base + " bot-av-" + botColorIndex(colorKey), monogram);
    box.setAttribute("aria-hidden", "true");
    if (AVATAR_IDS.indexOf(id) < 0 || missingAvatars.has(id)) return box;
    const img = el("img", "bot-avatar-img");
    img.alt = "";
    img.decoding = "async";
    img.addEventListener("load", function () { box.className = base + " has-image"; });
    img.addEventListener("error", function () {
      missingAvatars.add(id);
      if (img.parentNode) img.parentNode.removeChild(img);
    });
    img.src = "/assets/avatars/" + id + ".webp";
    box.appendChild(img);
    return box;
  }

  function makeBotAvatar(botOrSlug, sizeClass) {
    const slug = typeof botOrSlug === "string" ? botOrSlug : safeStr(botOrSlug.slug);
    const bot = typeof botOrSlug === "string" ? findBot(slug) : botOrSlug;
    return makeAvatar(bot && bot.avatar, botMonogram(bot || slug), slug, sizeClass);
  }

  /* --- Settings: the saved copy, the owner's draft and what changed elsewhere --- */
  function isRecord(value) {
    return Boolean(value) && typeof value === "object" && !Array.isArray(value);
  }

  function stableJson(value) {
    if (Array.isArray(value)) return "[" + value.map(stableJson).join(",") + "]";
    if (!isRecord(value)) return String(JSON.stringify(value));
    return "{" + Object.keys(value).sort().map(function (key) {
      return JSON.stringify(key) + ":" + stableJson(value[key]);
    }).join(",") + "}";
  }

  function cloneJson(value) {
    return JSON.parse(JSON.stringify(value));
  }

  /* The server leaves empty lists out; the page wants them all. */
  function normalizeTeam(config) {
    const cfg = Object.assign({ workers: [], pools: [], rules: [], outlier: { failures: 2, rest_secs: 120 } }, cloneJson(config || {}));
    cfg.rules.forEach(function (rule) {
      rule.when = Object.assign({ keywords: [], skills: [], wants_coding: null, lang: null }, rule.when);
    });
    cfg.workers.forEach(function (worker) { if (!worker.mode) worker.mode = null; });
    return cfg;
  }

  function teamConfig() {
    return teamUi.draft || teamUi.base;
  }

  function isTeamDirty() {
    return Boolean(teamUi.draft) && stableJson(teamUi.draft) !== stableJson(teamUi.base);
  }

  /* Three-way merge: a value only one side changed is taken from that side. Lists of members,
     rules and groups are merged entry by entry. `clashes` collects what both sides changed. */
  function mergeTeam(base, mine, theirs, path, clashes) {
    const b = stableJson(base);
    const m = stableJson(mine);
    const o = stableJson(theirs);
    if (m === b || m === o) return theirs;
    if (o === b) return mine;
    if (isRecord(mine) && isRecord(theirs)) {
      const out = {};
      Object.keys(Object.assign({}, theirs, mine)).forEach(function (key) {
        const value = mergeTeam(isRecord(base) ? base[key] : undefined, mine[key], theirs[key], path || key, clashes);
        if (value !== undefined) out[key] = value;
      });
      return out;
    }
    const idOf = function (entry) { return isRecord(entry) ? entry.slug || entry.name || "" : ""; };
    if (Array.isArray(mine) && Array.isArray(theirs) && mine.concat(theirs).every(idOf)) {
      const pick = function (list, id) {
        return (Array.isArray(list) ? list : []).find(function (entry) { return idOf(entry) === id; });
      };
      const out = [];
      mine.forEach(function (entry) {
        const id = idOf(entry);
        const value = mergeTeam(pick(base, id), entry, pick(theirs, id), path, clashes);
        if (value !== undefined) out.push(value);
      });
      theirs.forEach(function (entry) {
        const id = idOf(entry);
        if (!pick(mine, id) && !pick(base, id)) out.push(entry);
      });
      return out;
    }
    if (clashes.indexOf(path) < 0) clashes.push(path);
    return mine;
  }

  /* Take newer saved settings and keep the owner's unsaved edits on top of them. */
  function takeTeamConfig(raw, noticeKey) {
    const theirs = normalizeTeam(raw);
    if (!isTeamDirty()) {
      teamUi.base = theirs;
      teamUi.draft = null;
      return;
    }
    if (teamUi.base.updated_at === theirs.updated_at) return;
    const clashes = [];
    teamUi.draft = mergeTeam(teamUi.base, teamUi.draft, theirs, "", clashes);
    teamUi.base = theirs;
    const names = [];
    clashes.forEach(function (field) {
      const label = t(TEAM_LABELS[field] || "teamFieldOther");
      if (names.indexOf(label) < 0) names.push(label);
    });
    teamUi.notice = {
      kind: "warn",
      text: t(noticeKey) + (names.length > 0 ? " " + tf("teamClash", { list: names.join(", ") }) : "")
    };
  }

  /* Change the draft. Text fields pass `false`: the page already shows what was typed. "left" comes from
     a field while the focus goes on to the next control. The page is drawn when it has arrived there,
     or it would be lost. */
  function editTeam(change, rebuild) {
    if (!teamUi.base) return;
    if (!teamUi.draft) teamUi.draft = cloneJson(teamUi.base);
    change(teamUi.draft);
    dropTryResult();
    if (rebuild !== false && rebuild !== "left" && !state.pressedTarget) renderTeamView(true);
    else {
      state.dirty.team = true;
      renderTeamSaveBar();
    }
    if (rebuild === "left") window.setTimeout(function () { if (!state.pressedTarget && teamUi.page) renderTeamView(true); }, 0);
  }

  /* The first thing the server would refuse, in plain words. */
  function teamProblem(cfg) {
    if (cfg.enabled && !cfg.host_slug) return t(state.bots.length > 0 ? "teamBadHost" : "teamBadNoBot");
    const inRange = function (value, min, max) { return Number.isInteger(value) && value >= min && value <= max; };
    for (let i = 0; i < TEAM_NUMBERS.length; i += 1) {
      const n = TEAM_NUMBERS[i];
      if (!inRange(cfg[n[0]], n[2], n[3])) return tf("teamBadRange", { field: t(n[1]), min: n[2], max: n[3] });
    }
    if (!inRange(cfg.outlier.failures, 0, 10)) return tf("teamBadRange", { field: t("teamRestAfter"), min: 0, max: 10 });
    if (!inRange(cfg.outlier.rest_secs, 10, 1800)) return tf("teamBadRange", { field: t("teamRestSecs"), min: 10, max: 1800 });
    for (let i = 0; i < cfg.workers.length; i += 1) {
      const worker = cfg.workers[i];
      const at = function (key) { return atBot(worker.slug) + " · " + t(key); };
      if (!inRange(worker.priority, 0, 10)) return tf("teamBadRange", { field: at("teamPriority"), min: 0, max: 10 });
      if (!inRange(worker.max_parallel, 1, 3)) return tf("teamBadRange", { field: at("teamParallel"), min: 1, max: 3 });
    }
    const distinct = function (list) {
      const seen = list.map(function (entry) { return entry.name.trim().toLowerCase(); });
      return seen.every(function (name, at) { return name && seen.indexOf(name) === at; });
    };
    if (!distinct(cfg.pools)) return t("teamBadGroupName");
    for (let i = 0; i < cfg.pools.length; i += 1) {
      if (cfg.pools[i].workers.length === 0) return tf("teamBadGroupEmpty", { name: cfg.pools[i].name });
      if (!inRange(cfg.pools[i].max_parallel, 1, 3)) {
        return tf("teamBadRange", { field: cfg.pools[i].name + " · " + t("teamMaxParallel"), min: 1, max: 3 });
      }
    }
    if (!distinct(cfg.rules)) return t("teamBadRuleName");
    const active = cfg.rules.filter(function (rule) { return rule.enabled; });
    for (let i = 0; i < cfg.rules.length; i += 1) {
      const rule = cfg.rules[i];
      if (rule.send_to.length === 0 || rule.send_to.indexOf("") >= 0) return tf("teamBadRuleTo", { name: rule.name });
      if (isCatchAll(rule) && active.indexOf(rule) >= 0 && active.indexOf(rule) < active.length - 1) {
        return tf("teamBadRuleOrder", { name: rule.name });
      }
    }
    return "";
  }

  function isCatchAll(rule) {
    const when = rule.when;
    return when.keywords.length === 0 && when.skills.length === 0 && typeof when.wants_coding !== "boolean" && !when.lang;
  }

  /* --- Loading, saving and live updates --- */
  async function loadTeam(force) {
    if (!state.authenticated) return;
    if (!force) {
      if (teamUi.inFlight) return teamUi.inFlight;
      if (teamUi.lastAt > 0 && Date.now() - teamUi.lastAt < TEAM_REFRESH_MS) return;
    }
    const seq = ++teamUi.fetchSeq;
    const run = (async function () {
      const res = await apiFetch("/api/ui/team");
      if (seq !== teamUi.fetchSeq) return;
      teamUi.lastAt = Date.now();
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) {
        teamUi.loadError = extractErrMsg(res.data, res.status);
      } else {
        teamUi.loadError = "";
        teamUi.page = res.data;
        // While a save is on its way, its own answer brings the newer settings.
        const told = teamUi.notice;
        if (!teamUi.saving) takeTeamConfig(res.data.config, "teamMerged");
        if (teamUi.notice !== told && isPage("team")) tellNotice(teamUi.notice.text);
        res.data.runs.forEach(keepListedRun);
      }
      scheduleRender({ team: true, chat: true, sidebar: true });
    })();
    teamUi.inFlight = run;
    try {
      await run;
    } finally {
      if (seq === teamUi.fetchSeq) teamUi.inFlight = null;
    }
  }

  /* While a bot works on a part only the part changes, so a run is as new as its newest part. */
  function runStamp(run) {
    return run.items.reduce(function (last, item) { return item.updated_at > last ? item.updated_at : last; }, run.updated_at);
  }

  function runStep(run) {
    return JSON.stringify([run.state, run.updated_at, run.items.map(function (item) {
      return [item.state, item.attempt, item.updated_at, item.worker_slug, item.owner_worker, item.acceptance];
    })]);
  }

  function isSameStep(a, b) {
    return runStep(a) === runStep(b);
  }

  function keepRun(run) {
    if (!run || !run.id) return;
    const listed = teamUi.runs.get(run.id);
    const whole = teamUi.fullRuns.get(run.id);
    const known = listed || whole;
    if (known && runStamp(known) > runStamp(run)) return;
    if (run.cut === undefined) teamUi.fullRuns.set(run.id, run);
    refreshOldRun(run);
    // An old one that only a page asked for does not stand among the newest.
    if (!listed && whole && !isRunOpen(run)) return;
    teamUi.runs.set(run.id, run);
    if (teamUi.runs.size <= TEAM_RUNS_KEPT) return;
    const oldest = teamRunList().filter(function (r) { return !isRunOpen(r); }).pop();
    if (oldest) forgetRun(oldest.id);
  }

  /* A loaded conversation has its own copy of its runs. One with whole texts stays until the run goes on. */
  function refreshOldRun(run) {
    state.histories.forEach(function (store) {
      const known = store.runs.get(run.id);
      if (known && !(run.cut && isSameStep(known, run)) && runStamp(known) <= runStamp(run)) store.runs.set(run.id, run);
    });
  }

  function forgetRun(runId) {
    teamUi.runs.delete(runId);
    teamUi.fullRuns.delete(runId);
  }

  /* A run from a list, where long texts are cut. Texts loaded before belong to the older step. */
  function keepListedRun(run) {
    keepRun(run);
    const now = teamUi.runs.get(run.id);
    const full = teamUi.fullRuns.get(run.id);
    if (!now || !full || isSameStep(now, full)) return;
    if (now.cut) askWholeRun(run.id, now);
    else teamUi.fullRuns.delete(run.id);
  }

  /* A run whose whole text was loaded is shown whole until it changes. */
  function wholeRun(run) {
    const full = teamUi.fullRuns.get(run.id);
    return full && isSameStep(full, run) ? full : run;
  }

  /* Newest first. */
  function teamRunList() {
    const list = Array.from(teamUi.runs.values()).map(wholeRun);
    list.sort(function (a, b) { return a.created_at < b.created_at ? 1 : -1; });
    return list;
  }

  /* `runById` knows the newest runs and those of the loaded conversations. This one knows as well what
     only a page asked for, and takes the whole texts where they are loaded. `null`: not loaded yet. */
  function findRun(runId) {
    const run = runById(runId);
    return run ? wholeRun(run) : teamUi.fullRuns.get(runId) || null;
  }

  /* A page that shows a run wants its whole texts. It asks once at each step, so a failure does not
     make it ask again and again. */
  function askWholeRun(runId, run) {
    if (run && !run.cut) return;
    if (teamUi.asked.get(runId) !== (run ? runStep(run) : "")) loadWholeRun(runId, true);
  }

  /* `quiet`: the page asks by itself, so a failure is not worth a message. It stands on the card. */
  async function loadWholeRun(runId, quiet) {
    const now = findRun(runId);
    teamUi.asked.set(runId, now ? runStep(now) : "");
    teamUi.lost.delete(runId);
    const res = await apiFetch("/api/ui/team/runs/" + encodeURIComponent(runId));
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (res.status === 404) forgetRun(runId);
    if (res.ok) {
      teamUi.asked.delete(runId);
      // Without a place in the list it is an old one: only its page shows it.
      if (!teamUi.runs.has(runId)) teamUi.fullRuns.set(runId, res.data.run);
      keepRun(res.data.run);
    } else {
      const text = res.status === 404 ? t("teamRunGone") : extractErrMsg(res.data, res.status);
      teamUi.lost.set(runId, text);
      if (!quiet) showToast(text, "error");
    }
    scheduleRender({ team: true, chat: true });
  }

  /* The bot that leads the team while the team is on. */
  function teamHostSlug() {
    const live = teamUi.live;
    return live && live.enabled && findBot(live.host_slug) ? live.host_slug : "";
  }

  /* The live payload brings the newest runs. Members, their status and the report need a reload. */
  function applyTeamLive(live) {
    if (!live || typeof live !== "object") return;
    teamUi.live = live;
    if (Array.isArray(live.runs)) {
      live.runs.forEach(keepListedRun);
      // Every open run is in the list. One that is missing has ended behind newer runs.
      const listed = new Set(live.runs.map(function (run) { return run.id; }));
      teamUi.runs.forEach(function (run) {
        if (isRunOpen(run) && !listed.has(run.id)) loadWholeRun(run.id, true);
      });
    }
    if (!isPage("team") || !teamUi.page || teamUi.refreshTimer !== null) return;
    const wait = Math.max(150, TEAM_REFRESH_MS - (Date.now() - teamUi.lastAt));
    teamUi.refreshTimer = window.setTimeout(function () {
      teamUi.refreshTimer = null;
      if (isPage("team")) loadTeam(true);
    }, wait);
  }

  function clearTeam() {
    window.clearTimeout(teamUi.refreshTimer);
    teamUi.fetchSeq += 1;
    teamUi.runs.clear();
    teamUi.fullRuns.clear();
    teamUi.busy.clear();
    teamUi.open.clear();
    teamUi.asked.clear();
    teamUi.lost.clear();
    Object.assign(teamUi, {
      page: null, live: null, base: null, draft: null, notice: null, loadError: "", saving: false,
      inFlight: null, lastAt: 0, refreshTimer: null, starters: null, tryText: "",
      tryResult: null, tryError: "", tryBusy: false, cancelAsk: null
    });
    clearNode(byId("team-try"));
    renderedSigs.delete(byId("team-try"));
    dropBotEdits(true);
  }

  async function saveTeam() {
    if (teamUi.saving || !isTeamDirty() || teamProblem(teamUi.draft)) return;
    const sent = cloneJson(teamUi.draft);
    teamUi.saving = true;
    teamUi.notice = null;
    renderTeamSaveBar();
    const res = await apiFetch("/api/ui/team/config", {
      method: "POST",
      body: { config: sent, expected_updated_at: teamUi.base.updated_at }
    });
    teamUi.saving = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (res.status === 409 && res.data.config) {
      takeTeamConfig(res.data.config, "teamConflict");
    } else if (!res.ok) {
      teamUi.notice = { kind: "danger", text: extractErrMsg(res.data, res.status) };
    } else {
      const saved = normalizeTeam(res.data.config);
      // Keep what the owner typed while the request was on its way.
      const later = stableJson(teamUi.draft) !== stableJson(sent);
      teamUi.draft = later ? mergeTeam(sent, teamUi.draft, saved, "", []) : null;
      teamUi.base = saved;
      const removed = Array.isArray(res.data.removed) ? res.data.removed : [];
      if (removed.length > 0) teamUi.notice = { kind: "info", text: tf("teamRemovedNote", { list: removed.join(", ") }) };
      showToast(t("teamSaved"), "success");
      loadTeam(true);
    }
    renderTeamView(true);
    if (teamUi.notice) {
      // What was not saved, or saved in another way, stands at the top. The button is at the bottom.
      if (isPage("team")) byId("team-notice").scrollIntoView({ block: "nearest" });
      else if (!res.ok) showToast(t("pageTeam") + ": " + teamUi.notice.text, "error");
      say(teamUi.notice.text);
    }
    // The button was off for a moment, and the bar may be gone.
    if (document.activeElement === document.body) (isTeamDirty() ? byId("team-save") : dom.popupTitle).focus({ preventScroll: true });
    renderSidebar();
  }

  function dropTeamEdits() {
    teamUi.draft = null;
    teamUi.notice = null;
    renderTeamView(true);
    renderSidebar();
  }

  function discardTeam() {
    dropTeamEdits();
    dom.popupTitle.focus({ preventScroll: true });
    showToast(t("teamDiscarded"), "success");
  }

  async function addStarters(ids) {
    if (teamUi.busy.has("starters")) return;
    teamUi.busy.add("starters");
    renderStarterBots();
    const res = await apiFetch("/api/ui/team/templates", { method: "POST", body: { ids: ids, lang: state.lang === "ko" ? "ko" : "en" } });
    teamUi.busy.delete("starters");
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
    } else {
      teamUi.starters = null;
      const kept = isTeamDirty();
      takeTeamConfig(res.data.config, "teamMerged");
      if (teamUi.page) teamUi.page.workers = res.data.workers;
      if (kept) teamUi.notice = { kind: "info", text: t("teamStarterUnsaved") };
      showToast(t("teamStarterAdded"), "success");
      await loadTeam(true);
    }
    renderTeamView(true);
    renderStarterBots();
    // On to the team, where the new members are now, and the switch.
    const below = popup.layers[popup.layers.length - 2];
    if (res.ok && isPage("newbot")) {
      if (below && below.name === "team") backPopup();
      else {
        openPopup("team", undefined, { swap: true });
        focusAction("team-enabled", true);
      }
    // The button that was pressed may be gone.
    } else if (document.activeElement === document.body) dom.popupTitle.focus({ preventScroll: true });
  }

  /* --- Runs: start, answer, correct --- */
  async function postRun(path, body, busyKey, okText) {
    if (teamUi.busy.has(busyKey)) return false;
    teamUi.busy.add(busyKey);
    refreshRuns();
    const res = await apiFetch(path, { method: "POST", body: body });
    teamUi.busy.delete(busyKey);
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      // Someone else was faster: show how things stand now.
      if (res.status === 409) loadTeam(true);
    } else {
      keepRun(res.data.run);
      teamUi.open.add("acted:" + res.data.run.id);
      if (okText) showToast(okText, "success");
    }
    refreshRuns();
    // The button that was pressed is gone: go on at its run.
    const run = res.ok ? res.data.run.id : "";
    if (run) { focusAction("run-open:" + run); focusAction("run:" + run); }
    // A long card that became one row leaves the page far below it.
    const at = document.activeElement;
    if (run && dom.popupBody.contains(at)) at.scrollIntoView({ block: "nearest" });
    return res.ok;
  }

  function refreshRuns() {
    markDirty({ team: true, chat: true, sidebar: true, topbar: true });
    if (isPage("team")) renderTeamView(true);
    flushRender();
  }

  function runPath(runId, rest) {
    return "/api/ui/team/runs/" + encodeURIComponent(runId) + rest;
  }

  /* A result belongs to the words and settings it was made for. */
  function dropTryResult() {
    teamUi.trySeq += 1;
    if (!teamUi.tryResult && !teamUi.tryError) return;
    teamUi.tryResult = null;
    teamUi.tryError = "";
    const out = document.querySelector("#team-try .team-try-out");
    if (out) clearNode(out);
  }

  async function tryTeam() {
    const text = teamUi.tryText.trim();
    if (!text || teamUi.tryBusy) return;
    const seq = ++teamUi.trySeq;
    // The server would refuse settings that are not finished, in words for the terminal.
    const problem = isTeamDirty() ? teamProblem(teamUi.draft) : "";
    if (problem) {
      teamUi.tryResult = null;
      teamUi.tryError = problem;
      renderTeamView(true);
      return;
    }
    teamUi.tryBusy = true;
    teamUi.tryError = "";
    renderTeamView(true);
    const body = { text: text };
    if (isTeamDirty()) body.config = teamUi.draft;
    const res = await apiFetch("/api/ui/team/route-preview", { method: "POST", body: body });
    teamUi.tryBusy = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    const current = seq === teamUi.trySeq;
    teamUi.tryResult = current && res.ok ? res.data : null;
    teamUi.tryError = current && !res.ok ? extractErrMsg(res.data, res.status) : "";
    renderTeamView(true);
    // The preview asked JEV as well, so the status line knows more now.
    if (res.ok && teamConfig().use_jev) loadTeam(true);
  }

  async function runTeam() {
    const text = teamUi.tryText.trim();
    if (!text) return;
    const ok = await postRun("/api/ui/team/run", { request: text }, "run", "");
    if (!ok) return;
    teamUi.tryText = "";
    teamUi.tryResult = null;
    byId("team-try-text").value = "";
    renderTeamView(true);
    syncTryButtons();
    // It stands right below, and on a phone that is below the edge.
    if (isPage("team")) byId("team-runs").scrollIntoView({ block: "nearest" });
  }

  /* --- Plain words for what the router did --- */
  /* The words a pick was made for. The router ends its log line with them: matches 'a', 'b'. */
  function matchedWords(detail) {
    const found = / matches '(.*)'$/.exec(safeStr(detail));
    return found ? found[1].split("', '") : [];
  }

  function quoteWords(words) {
    return words.map(function (word) { return "'" + word + "'"; }).join(", ");
  }

  const TEAM_REASON_KEYS = {
    "bot no longer exists": "teamStGone",
    "switched off in the team": "teamStOff",
    "bot is paused": "teamStPaused",
    "ready": "teamStReady",
    "busy": "teamReasonBusy",
    "leads the team": "teamReasonHost",
    "not on the team": "teamReasonNotMember",
    "may not change files": "teamReasonReadOnly",
    "already tried": "teamReasonTried",
    "cannot work right now": "teamStBlocked",
    "resting after bad results": "teamStRestingOpen",
    "its login had trouble, waiting a little": "teamReasonLogin",
    "unknown provider": "teamReasonProvider",
    "its app is not installed": "teamReasonApp",
    "sign-in needed": "teamStCoolingOpen",
    "api key missing": "teamReasonKey",
    "its settings cannot be read": "teamReasonBroken",
    "no ai is connected": "teamReasonNoAi",
    "the router does not use the connected ai": "teamReasonNotRouted"
  };

  function reasonText(reason) {
    const key = TEAM_REASON_KEYS[safeStr(reason).toLowerCase()];
    return key ? t(key) : safeStr(reason);
  }

  /* The server words these errors for the terminal; here a button leads to the next step.
     The keys of the text and of its button, or null for any other error. */
  function noAiKeys(error) {
    const text = safeStr(error);
    if (text.indexOf("no AI is connected") >= 0 || text.indexOf("연결된 AI가 없습니다") >= 0) return ["teamNoAi", "teamNoAiGo"];
    if (text.indexOf("the router does not use") >= 0 || text.indexOf("라우터가 연결된 AI를 쓰지 않습니다") >= 0) return ["teamNotRouted", "teamNotRoutedGo"];
    return null;
  }

  function connectAiButton(action, label) {
    return makeButton(action, "btn-ghost btn-xs", t(label), openAiSetup);
  }

  /* An error of an AI as the server words it, see AiError in jeo-bot-ai. The words of the AI or of its
     program come last. */
  const AI_ERROR = /(?:(?:http error|http \d{3}|cli error|timeout|unexpected response) from provider|cli agent|missing API key env var '[^']*' for provider) '([a-z.-]+)'[\s\S]*/;
  /* What such an error says for sure, the first line that fits. The words of a program are sorted as in
     cli_failure_code() of the server. A limit first: a plan that is used up is often called "unauthorized". */
  const AI_ERROR_KINDS = [
    ["errAiMissing", /^cli agent '[^']*' is not installed/],
    ["errAiSignIn", /^cli agent '[^']*' is not authenticated/],
    ["errAiNoKey", /^missing api key/],
    ["errAiSlow", /^timeout from/],
    ["errAiNoNetwork", /^http error from/],
    ["errAiKey", /^http 401 from/],
    ["errAiLimit", /^http 429 from|hit your limit|(session|usage|spend|5-hour|rate)[ _]limit|limit reached|usage credits|credit balance|quota exceeded|exceeded your current quota|insufficient_quota|too many requests/],
    ["errAiKey", /(invalid|incorrect) api key|api key not valid/],
    ["errAiSignIn", /^cli error [\s\S]*(token expired|invalid_grant|re-authenticate|unauthorized|not (signed|logged) in|signed out|sign in|log in|\/login|login required|(auth|session) expired|authentication failed|unauthenticated|no credential for)/],
    ["errAiNoNetwork", /^cli error [\s\S]*(fetch failed|enotfound|econnrefused|eai_again|getaddrinfo|network is unreachable|could not resolve host)/],
    ["errAiSlow", /^cli error [\s\S]*(timed out|request timeout|deadline exceeded|execution timed out)/]
  ];

  /* The part of an error that comes from an AI, its key and the id of the AI. `null`: it comes from
     somewhere else. What no line fits is only said to have failed: a guess would send the owner the
     wrong way. */
  function aiFailure(text) {
    const found = AI_ERROR.exec(text);
    if (!found) {
      const at = text.search(/ai error: (?!the run was cancelled)/);
      return at < 0 ? null : { at: at, key: "errAiNone", ai: "" };
    }
    const words = found[0].replace(/[\u2018\u2019]/g, "'").toLowerCase();
    const kind = AI_ERROR_KINDS.find(function (item) { return item[1].test(words); });
    const aiId = found[1];
    let key = kind ? kind[0] : "errAi";
    if (key === "errAiKey" && ["llama-cpp", "vllm", "ollama"].indexOf(aiId) >= 0) {
      const apiList = Array.isArray(state.apiProviders) ? state.apiProviders : [];
      const ap = apiList.find(function (p) { return p && p.provider === aiId; });
      if (!ap || (!ap.has_stored_key && !ap.env_key_present)) key = "errAiLocalAuth";
    }
    return { at: text.slice(0, found.index).replace(/ai error: $/, "").length, key: key, ai: aiId };
  }

  /* "codex-cli" is "OpenAI Codex", and "Codex" as long as the list of the AIs is not loaded. */
  function shortAiName(id) {
    const agent = agentList().find(function (a) { return a.agent === id || a.agent + "-cli" === id; });
    const name = agent ? aiName(agent) : apiName(id);
    if (name !== id) return name.replace(/ (API|Server)$/, "");
    return id.charAt(0).toUpperCase() + id.slice(1).replace(/-cli$/, "");
  }

  /* An error in plain words. What an AI or its program said itself stays readable below. */
  function makeErrorNote(error) {
    if (error === "bot_removed") return el("div", "msg-error", t("teamStGone"));
    const keys = noAiKeys(error);
    if (keys) {
      const note = el("div", "msg-error", t(keys[0]) + " ");
      note.appendChild(connectAiButton("connect-ai", keys[1]));
      return note;
    }
    const text = safeStr(error);
    // Nobody worked on it any longer, see recover_stale_running_tasks() of the server. Its words stand in the steps.
    if (text.indexOf("recovered stale task") >= 0) return el("div", "msg-error", t("errClosed"));
    const failure = aiFailure(text);
    if (!failure) return el("div", "msg-error", text);
    // Before it may stand that the work goes on: "trying again: ".
    const note = el("div", "msg-error", text.slice(0, failure.at) + tf(failure.key, { ai: shortAiName(failure.ai) }));
    if (state.isOwner && ["errAiMissing", "errAiSignIn", "errAiNoKey", "errAiKey"].indexOf(failure.key) >= 0) {
      note.appendChild(connectAiButton("connect-ai", "pageAi"));
    }
    const fold = makeFold("said:" + truncate(text, 160), el("summary", "team-fold-head", t("errAiSaid")), "team-fold said-fold");
    fold.appendChild(el("pre", "code-block is-text", text));
    note.appendChild(fold);
    return note;
  }

  /* The same reason in the middle of a sentence. */
  function reasonInText(reason) {
    const text = reasonText(reason);
    return /^[A-Z][a-z]/.test(text) ? text.charAt(0).toLowerCase() + text.slice(1) : text;
  }

  /* How a bot compares for one request: how well its words fit, and what keeps it from working. */
  function candidateText(c) {
    const fit = c.score > 0 ? tf("teamReasonFit", { p: asPercent(c.score) }) : t("teamReasonNoSkill");
    return safeStr(c.reason) === "ready" ? fit : fit + " · " + reasonText(c.reason);
  }

  /* A rule target: a group, `@bot`, `host` or `team`. */
  function targetText(target) {
    if (target === "host") return t("teamToHost");
    if (target === "team") return t("teamToAll");
    return safeStr(target);
  }

  /* The slug behind `host` in a stored decision. */
  function pickText(slug, hostSlug) {
    return atBot(slug === "host" ? hostSlug : slug);
  }

  /* The bots the owner asked for could not take the work: a sentence, or "". */
  function askedAwayText(route, hostSlug) {
    // The router keeps no more than its log line about why the host steps in.
    const asked = safeStr(route.source) === "fallback_host" ? askedAway(safeStr(route.detail)) : [];
    if (asked.length === 0) return "";
    if (asked.length === 1) return tf("teamWhyAskedAway", { asked: asked[0].bot, why: asked[0].why, bot: atBot(hostSlug) });
    const all = asked.map(function (one) { return tf("teamWhyAskedOne", one); });
    const last = all.pop();
    return tf("teamWhyAskedAwayAll", { asked: all.join(", ") + t("teamAnd") + last, bot: atBot(hostSlug) });
  }

  /* Another bot had the work first. */
  function movedText(route) {
    const tried = (route.candidates || []).filter(function (c) { return c.reason === "already tried"; });
    if (tried.length > 0) return tf("teamWhyMoved", { bots: tried.map(function (c) { return atBot(c.slug); }).join(", ") });
    return (route.flags || []).indexOf("rerouted") >= 0 ? t("teamFlag_rerouted") : "";
  }

  /* What did not go as it was asked. A run says this at the part itself, see teamWhy(). */
  const PICK_NOTES = ["coding_as_text", "nobody"];
  function pickNotes(route, hostSlug) {
    if (!route) return [];
    const flags = PICK_NOTES.filter(function (flag) { return (route.flags || []).indexOf(flag) >= 0; });
    return [askedAwayText(route, hostSlug), movedText(route)].concat(flags.map(function (flag) { return t("teamFlag_" + flag); })).filter(Boolean);
  }

  /* One or two sentences from fixed templates that say why `worker` was picked. `inRun`: without what
     pickNotes() says. */
  function teamWhy(route, worker, hostSlug, inRun) {
    if (!route || !worker) return "";
    const bot = pickText(worker, hostSlug);
    const out = [];
    const words = matchedWords(route.detail);
    const jev = route.jev || null;
    const jevSays = jev ? { bot: bot, p: asPercent(jev.p), pick: jev.pick && jev.pick !== "none" ? pickText(jev.pick, hostSlug) : "" } : null;
    const source = safeStr(route.source);
    const toHost = source === "fallback_host";
    const log = safeStr(route.detail);
    const asked = askedAwayText(route, hostSlug);
    if (asked) return inRun ? "" : asked;
    if (route.rule && toHost) {
      const direct = log.indexOf("rule '") === 0;
      out.push(direct ? tf("teamWhyRule", { rule: route.rule, to: t("teamToHost") }) : tf("teamWhyRuleHost", { rule: route.rule, bot: atBot(hostSlug) }));
    } else if (route.rule) {
      // Without a group the rule names the bot itself.
      const to = route.pool ? targetText(route.pool) : (source === "rule" ? bot : "");
      out.push(to ? tf("teamWhyRule", { rule: route.rule, to: to }) : tf("teamWhyRulePlain", { rule: route.rule }));
    }
    if (source === "rule" || (route.rule && toHost)) {
      // The rule is the whole reason.
    } else if (toHost && jevSays && jev.note === "changed_pick") {
      out.push(tf("teamWhyJevHost", { p: jevSays.p, bot: atBot(hostSlug) }));
    } else if (source === "mention") out.push(tf("teamWhyMention", { bot: bot }));
    else if (source === "skills") out.push(words.length > 0 ? tf("teamWhySkills", { bot: bot, words: quoteWords(words) }) : tf("teamWhySkillsPlain", { bot: bot }));
    else if (source === "profile") out.push(words.length > 0 ? tf("teamWhyProfileWords", { bot: bot, words: quoteWords(words) }) : tf("teamWhyProfile", { bot: bot }));
    else if (source === "plan") out.push(tf("teamWhyPlan", { bot: bot }));
    else if (source === "host_pick") out.push(tf("teamWhyHostPick", { bot: bot }));
    else if (source === "least_busy") out.push(tf("teamWhyLeastBusy", { bot: bot }));
    else if (source === "round_robin") out.push(tf("teamWhyRoundRobin", { bot: bot }));
    else if (source === "least_bad") out.push(tf("teamWhyLeastBad", { bot: bot }));
    else if (toHost) {
      const away = bestAway(route);
      if (away) out.push(tf("teamWhyAway", { away: atBot(away.slug), why: reasonInText(away.reason), bot: atBot(hostSlug) }));
      else out.push(tf(log.indexOf("no worker matches") === 0 ? "teamWhyNoFit" : "teamWhyFallback", { bot: atBot(hostSlug) }));
    }
    else if (source === "jev" && jevSays) {
      out.push(tf("teamWhyJev", jevSays));
      if (route.baseline === "host") out.push(t("teamWhyJevNobody"));
      else if (route.baseline && route.baseline !== worker) out.push(tf("teamWhyJevOther", { other: pickText(route.baseline, hostSlug) }));
    } else out.push(tf("teamWhyOther", { bot: bot }));
    if (jevSays && source !== "jev") {
      if (jev.note === "agreed") out.push(tf("teamJevAgreed", jevSays));
      else if (jev.note === "outvoted") out.push(tf(jevSays.pick ? "teamJevOutvoted" : "teamJevNone", jevSays));
      else if (jev.note === "unsure") out.push(t("teamJevUnsure"));
      else if (jev.note === "not_available" && jevSays.pick) out.push(tf("teamJevNotAvailable", jevSays));
      else if (jev.note === "watched" && jevSays.pick) out.push(tf("teamJevWatched", jevSays));
      // A run says so once, in its facts. Who never set up JEV did not ask it.
      else if (jev.note === "unavailable" && !inRun && isJevSetUp()) out.push(t("teamJevNoAnswer"));
    }
    if (!inRun) out.push(movedText(route));
    (route.flags || []).forEach(function (flag) {
      if (flag !== "rerouted" && TEAM_I18N.en["teamFlag_" + flag] && !(inRun && PICK_NOTES.indexOf(flag) >= 0)) out.push(t("teamFlag_" + flag));
    });
    return out.filter(Boolean).join(" ");
  }

  /* The bots the owner named, none of which can work: `@nubi: bot is paused, @tok: not on the team, so @jeo answers`. */
  function askedAway(log) {
    const named = /^(@[a-z0-9-]+: .*), so @/.exec(log);
    if (!named) return [];
    return named[1].split(/, (?=@[a-z0-9-]+: )/).map(function (one) {
      const at = one.indexOf(": ");
      return { bot: one.slice(0, at), why: reasonInText(one.slice(at + 2)) };
    });
  }

  /* The bot whose words fit best, when it could not take the work. */
  function bestAway(route) {
    const list = route.candidates || [];
    const best = list.reduce(function (top, c) { return !top || c.score > top.score ? c : top; }, null);
    return best && best.score >= TEAM_FIT_MIN && !best.eligible && best.reason !== "already tried" ? best : null;
  }

  function gatePartsText(gate) {
    return typeof gate.parts === "number" ? tf("teamGateParts", { p: asPercent(gate.parts) }) : "";
  }

  function gateText(gate) {
    if (!gate) return "";
    const why = TEAM_I18N.en["teamGate_" + gate.source] ? t("teamGate_" + gate.source) : "";
    return [why, gatePartsText(gate)].filter(Boolean).join(" ");
  }

  function ruleText(rule) {
    const when = [];
    if (rule.when.keywords.length > 0) when.push(tf("teamRuleReadsWords", { words: quoteWords(rule.when.keywords) }));
    if (rule.when.skills.length > 0) when.push(tf("teamRuleReadsSkills", { words: quoteWords(rule.when.skills) }));
    if (rule.when.wants_coding === true) when.push(t("teamRuleReadsFiles"));
    if (rule.when.wants_coding === false) when.push(t("teamRuleReadsText"));
    if (rule.when.lang) when.push(t(rule.when.lang === "ko" ? "teamRuleReadsKo" : "teamRuleReadsOther"));
    const to = rule.send_to.filter(Boolean).map(targetText).join(t("teamThen")) || "…";
    return when.length === 0 ? tf("teamRuleReadsAlways", { to: to }) : tf("teamRuleReads", { when: when.join(t("teamAnd")), to: to });
  }

  function clockTime(unixSecs) {
    return new Date(unixSecs * 1000).toLocaleTimeString(state.lang === "ko" ? "ko-KR" : "en-GB", { hour: "2-digit", minute: "2-digit", hour12: false });
  }

  /* Starter texts hold English first and Korean after it. */
  function localHalf(text) {
    const full = safeStr(text);
    const at = full.search(/[\uac00-\ud7a3]/);
    if (at < 0) return full;
    return (state.lang === "ko" ? full.slice(at) : full.slice(0, at)).trim() || full;
  }

  /* Words of the owner may mix both languages, so only a starter text is cut. */
  function botDescription(bot) {
    return bot.is_starter_text ? localHalf(bot.description) : safeStr(bot.description);
  }

  /* What a member can do right now: [tone, text]. */
  function memberStatus(worker, seen) {
    if (!worker.enabled) return ["off", t("teamStOff")];
    if (!seen) return ["off", t("teamStNew")];
    if (seen.paused) return ["bad", t("teamStPaused")];
    const health = seen.health || { state: seen.eligible ? "ready" : "blocked" };
    const when = health.until ? { time: clockTime(health.until) } : null;
    if (health.state === "busy") return ["busy", t("teamStBusy")];
    if (health.state === "resting") return ["warn", when ? tf("teamStResting", when) : t("teamStRestingOpen")];
    if (health.state === "cooling") return ["bad", when ? tf("teamStCooling", when) : t("teamStCoolingOpen")];
    if (health.state === "blocked") return ["bad", seen.reason && seen.reason !== "ready" && !seen.in_team ? t("teamStNew") : (reasonText(seen.reason) || t("teamStBlocked"))];
    return ["ok", t("teamStReady")];
  }

  /* --- Small form parts. Every control carries `data-action`, so a rebuild keeps the focus. --- */
  function makeButton(action, className, label, onClick, disabled) {
    const btn = el("button", "btn " + className, label);
    btn.type = "button";
    btn.setAttribute("data-action", action);
    btn.disabled = Boolean(disabled);
    btn.addEventListener("click", onClick);
    return btn;
  }

  /* A control that is gone lost the focus: go on at `action`. `force` moves it in any case. */
  function focusAction(action, force) {
    const active = document.activeElement;
    if (!force && active && active !== document.body) return;
    // The conversation below an open page shows the same runs, but nothing in it can take the focus.
    const next = Array.from(document.querySelectorAll("[data-action]")).find(function (node) {
      return node.getAttribute("data-action") === action && node.offsetParent !== null && !node.closest("[inert]");
    });
    if (next) next.focus({ preventScroll: !force });
  }

  /* The action names a control for focus and forms. */
  function nameControl(control, action) {
    control.setAttribute("data-action", action);
    control.name = action;
  }

  /* Say below a field why its value was not taken. Typing in it takes the message away. */
  function markField(field, control, text) {
    const note = el("span", "msg-error", text);
    note.id = "error-" + control.name.replace(/[^a-z0-9-]+/gi, "-");
    note.setAttribute("role", "alert");
    const before = control.getAttribute("aria-describedby");
    control.setAttribute("aria-invalid", "true");
    control.setAttribute("aria-describedby", note.id + (before ? " " + before : ""));
    control.addEventListener("input", function () {
      control.removeAttribute("aria-invalid");
      if (before) control.setAttribute("aria-describedby", before);
      else control.removeAttribute("aria-describedby");
      note.remove();
    }, { once: true });
    field.insertBefore(note, control.nextSibling);
  }

  /* Take the message away before the value is sent again, as if something was typed. */
  function clearMark(control) {
    if (control.getAttribute("aria-invalid")) control.dispatchEvent(new Event("input"));
  }

  function makeSelect(action, options, value, onChange) {
    const select = el("select", "select-input");
    nameControl(select, action);
    options.forEach(function (option) {
      const node = el("option", "", option[1]);
      node.value = option[0];
      select.appendChild(node);
    });
    select.value = value;
    select.addEventListener("change", function () { onChange(select.value); });
    return select;
  }

  function makeNumber(action, value, min, max, onInput) {
    const input = el("input", "text-input team-number");
    input.type = "number";
    input.min = min;
    input.max = max;
    input.step = 1;
    input.setAttribute("inputmode", "numeric");
    nameControl(input, action);
    input.value = Number.isFinite(value) ? value : "";
    input.addEventListener("input", function () { onInput(input.value.trim() === "" ? null : Number(input.value)); });
    return input;
  }

  function makeText(action, value, max, placeholder, onInput, rows) {
    const input = el(rows ? "textarea" : "input", "text-input" + (rows ? " team-textarea" : ""));
    if (rows) input.rows = rows;
    else input.type = "text";
    input.maxLength = max;
    nameControl(input, action);
    if (placeholder) input.placeholder = placeholder;
    input.value = safeStr(value);
    input.addEventListener("input", function () { onInput(input.value); });
    return input;
  }

  function isImeKey(e) {
    return e.isComposing || e.keyCode === 229;
  }

  /* A list of words: each can be removed, Enter or a comma adds the typed one. `onChange(list, left)`:
     "left" when the field was left with a word in it, see editTeam(). */
  function makeChips(action, label, list, max, addLabel, onChange) {
    const wrap = el("div", "team-chips");
    wrap.setAttribute("role", "group");
    wrap.setAttribute("aria-label", label);
    // Leaving the field adds a typed word before a click on another one arrives here.
    let now = list;
    const update = function (next, left) { now = next; onChange(next, left); };
    list.forEach(function (word) {
      const chip = el("span", "team-chip", word);
      const remove = el("button", "team-chip-x", "×");
      remove.type = "button";
      remove.setAttribute("aria-label", tf("teamChipRemove", { word: word }));
      remove.setAttribute("data-action", action + ":remove:" + word);
      remove.addEventListener("click", function () {
        update(now.filter(function (w) { return w !== word; }));
        // The button is gone; the field next to it is the closest place to continue.
        const next = document.querySelector("[data-action='" + action + ":add']");
        if (next) next.focus({ preventScroll: true });
      });
      chip.appendChild(remove);
      wrap.appendChild(chip);
    });
    // On a paired device a list is only there to read.
    if (list.length >= max || !state.isOwner) return wrap;
    const input = el("input", "text-input team-chip-input");
    input.type = "text";
    input.maxLength = TEAM_MAX.word * 2;
    input.placeholder = addLabel;
    input.setAttribute("aria-label", label + ": " + addLabel);
    nameControl(input, action + ":add");
    const add = function (left) {
      const known = now.map(function (w) { return w.toLowerCase(); });
      const fresh = [];
      input.value.split(",").forEach(function (raw) {
        const word = raw.trim().slice(0, TEAM_MAX.word);
        if (!word || known.indexOf(word.toLowerCase()) >= 0) return;
        known.push(word.toLowerCase());
        fresh.push(word);
      });
      input.value = "";
      if (fresh.length > 0) update(now.concat(fresh).slice(0, max), left);
    };
    input.addEventListener("keydown", function (e) {
      if (isImeKey(e) || (e.key !== "Enter" && e.key !== ",")) return;
      e.preventDefault();
      add();
    });
    input.addEventListener("change", function () { add("left"); });
    wrap.appendChild(input);
    return wrap;
  }

  /* An expandable part that stays open across rebuilds. `open`: it is open until the owner closes it. */
  function makeFold(key, summary, className, open) {
    const fold = el("details", className);
    const shut = "shut:" + key;
    fold.open = teamUi.open.has(key) || (Boolean(open) && !teamUi.open.has(shut));
    summary.setAttribute("data-action", "fold:" + key);
    fold.appendChild(summary);
    let was = fold.open;
    fold.addEventListener("toggle", function () {
      // It also comes for a fold that was made open.
      if (fold.open === was) return;
      was = fold.open;
      teamUi.open.delete(was ? shut : key);
      if (was) teamUi.open.add(key);
      else if (open) teamUi.open.add(shut);
    });
    return fold;
  }

  /* `tip`: the key of its explanation. It describes `control`, or else the title itself. */
  function cardHead(title, side, tip, control) {
    const head = el("div", "card-head");
    const name = el("h3", "card-title", title);
    head.appendChild(tip ? withTip(name, title, tip, control) : name);
    if (side) head.appendChild(side);
    return head;
  }

  /* A name and its "i" beside it. */
  function withTip(name, text, tip, control) {
    const row = el("div", "field-name");
    row.appendChild(name);
    row.appendChild(explain(control || name, text, tip));
    return row;
  }

  function botOptions(slugs) {
    return slugs.map(function (slug) { return [slug, botName(slug) + " (@" + slug + ")"]; });
  }

  /* --- The page --- */
  // A part is left alone while the owner types in it or presses something in it.
  function isTeamHeld(box) {
    const active = document.activeElement;
    if (active && box.contains(active) && /^(TEXTAREA|INPUT)$/.test(active.tagName) && active.type !== "checkbox") return true;
    return Boolean(state.pressedTarget && box.contains(state.pressedTarget));
  }

  function renderTeamPart(id, sig, mine, build) {
    const box = byId(id);
    const full = state.lang + JSON.stringify(sig);
    if (renderedSigs.get(box) === full) return;
    if (!mine && isTeamHeld(box)) { state.dirty.team = true; return; }
    const restoreFocus = captureActionFocus(box);
    clearNode(box);
    build(box);
    renderedSigs.set(box, full);
    restoreFocus();
  }

  /* `mine` marks a change the owner just made, which must show at once. */
  function renderTeamView(mine) {
    const cfg = teamConfig();
    const page = teamUi.page;
    byId("team-layout").hidden = !page;
    byId("team-advanced").hidden = !page || cfg.workers.length === 0;
    byId("team-activity").hidden = !page || cfg.workers.length === 0;
    renderTeamPart("team-notice", [teamUi.notice, teamUi.loadError, Boolean(page)], true, buildTeamNotice);
    renderTeamSaveBar();
    if (!page) return;
    const bots = state.bots.map(function (b) { return [b.slug, b.name, b.avatar, b.access_mode, b.paused]; });
    renderTeamPart("team-settings", [cfg.enabled, teamUi.base.enabled, cfg.host_slug, cfg.auto_delegate, cfg.use_jev, cfg.jev_mode, cfg.approval, bots, runsThatEnd(cfg), teamNoAiKeys()], mine, buildTeamSettings);
    renderJevStatus();
    renderTeamPart("team-members", [cfg.workers.length, cfg.host_slug, freeBots(cfg), openStarters(cfg).length, state.isOwner], mine, buildTeamMembers);
    renderMemberList(mine);
    renderTeamPart("team-try", [teamUi.tryResult, teamUi.tryError, teamUi.tryBusy, teamUi.busy.has("run"), teamUi.base.enabled, isTeamDirty(), page.executor_live, bots], mine, buildTeamTry);
    renderTeamRuns(mine);
    byId("team-advanced-title").textContent = t("teamAdvanced");
    renderTeamPart("team-adv-jev", [cfg.use_jev, cfg.jev_mode, cfg.min_confidence_pct, (page.jev || {}).effective], mine, buildTeamJev);
    renderTeamPart("team-adv-rules", [cfg.rules, cfg.pools, cfg.workers, cfg.host_slug, bots], mine, buildTeamRules);
    renderTeamPart("team-adv-groups", [cfg.pools, cfg.workers, bots], mine, buildTeamGroups);
    renderTeamPart("team-adv-limits", [cfg.routing, cfg.max_items, cfg.max_parallel, cfg.max_retries, cfg.item_timeout_secs, cfg.outlier, cfg.planner, cfg.synthesize, cfg.fallback_to_host, cfg.save_to_memory], mine, buildTeamLimits);
    renderTeamPart("team-adv-words", [cfg.host_instructions, cfg.synthesis_instructions], mine, buildTeamWords);
    renderTeamPart("team-adv-report", [page.route_report, isJevSetUp()], mine, buildTeamReport);
  }

  function buildTeamNotice(box) {
    const banner = function (kind, text, button) {
      const node = el("div", "alert-banner is-" + kind + " team-banner");
      node.appendChild(el("span", "", text));
      if (button) node.appendChild(button);
      box.appendChild(node);
    };
    const retry = makeButton("team-retry", "btn-ghost btn-xs", t("teamRetry"), function () { loadTeam(true); });
    if (teamUi.loadError) banner("danger", t("teamLoadFailed") + " " + teamUi.loadError, retry);
    else if (!teamUi.page) box.appendChild(el("div", "empty-state", t("teamLoading")));
    if (teamUi.notice) banner(teamUi.notice.kind, teamUi.notice.text);
  }

  /* A notice stands at the top of its page. Further down it is said once in a short message. */
  function tellNotice(text) {
    if (dom.popupBody.scrollTop > 0) showToast(text);
    else say(text);
  }

  function renderTeamSaveBar() {
    renderPopupFoot();
    if (!isTeamDirty()) return;
    const problem = teamProblem(teamUi.draft);
    const text = byId("team-savebar-text");
    const words = problem || t("teamUnsaved");
    if (text.textContent !== words) text.textContent = words;
    text.classList.toggle("is-problem", Boolean(problem));
    const save = byId("team-save");
    save.textContent = teamUi.saving ? t("teamSaving") : t("teamSave");
    save.disabled = teamUi.saving || Boolean(problem);
    const discard = byId("team-discard");
    discard.textContent = t("teamDiscard");
    discard.disabled = teamUi.saving;
  }

  /* Has somebody set up JEV here? The team asks it from the start, so the switch alone says nothing.
     JEV was switched on in the settings, or it has answered. */
  function isJevSetUp() {
    const page = teamUi.page || {};
    const report = page.route_report || {};
    const own = (state.evolve && !state.evolve.error && state.evolve.jev) || {};
    return page.jev_elsewhere_off === false || Boolean(own.mode && own.mode !== "off") || Boolean(page.jev && page.jev.reachable) || report.decisions > report.unavailable;
  }

  function isJevInTeam(cfg) {
    return cfg.use_jev && cfg.jev_mode !== "off";
  }

  /* Whether JEV is really helping, in one line: [tone, text]. Without JEV nothing is wrong. */
  function jevStatus(cfg) {
    const jev = teamUi.page.jev || {};
    if (!isJevInTeam(cfg)) return ["off", ""];
    if (jev.busy || jev.shed) return ["ok", t("teamJevBusy")];
    if (jev.reachable === true) return ["ok", tf("teamJevWorking", { ms: Math.round(jev.latency_ms || 0) })];
    if (jev.reachable === false) return isJevSetUp() ? ["warn", t("teamJevDown")] : ["off", t("teamJevMissing")];
    return ["off", t("teamJevReady")];
  }

  /* It changes with each answer of JEV, so only this line is written again. */
  function renderJevStatus() {
    const line = byId("team-jev-status");
    const status = jevStatus(teamConfig());
    const look = "team-tone is-" + status[0];
    if (!line) return;
    if (line.className !== look) line.className = look;
    if (line.textContent !== status[1]) line.textContent = status[1];
    line.hidden = status[1] === "";
  }

  /* Work that ends when the team is saved as off. */
  function runsThatEnd(cfg) {
    return !cfg.enabled && teamUi.base.enabled && teamUi.live ? teamUi.live.active_runs : 0;
  }

  function toneLine(status) {
    return el("span", "team-tone is-" + status[0], status[1]);
  }

  function resumeButton(action, slug, next) {
    return makeButton(action, "btn-ghost btn-xs", t("botResume"), async function () {
      await toggleBotPause(slug, false);
      await loadTeam(true);
      flushRender();
      focusAction(next);
    });
  }

  function teamNoAiKeys() {
    const found = teamUi.page.workers.find(function (w) { return w.in_team && noAiKeys(w.reason); });
    return found ? noAiKeys(found.reason) : null;
  }

  function buildTeamSettings(box) {
    const cfg = teamConfig();
    if (!teamUi.base.enabled) box.appendChild(makeArt("team", 528, 165));
    box.appendChild(makeSwitch("team-enabled", t("teamOn"), "teamOnHint", cfg.enabled, function (on) {
      editTeam(function (c) { c.enabled = on; });
    }));
    const openRuns = runsThatEnd(cfg);
    if (openRuns > 0) box.appendChild(el("div", "alert-banner is-warn", tf("teamOffWarn", { n: openRuns })));
    // With no bot there is no host to choose, so the first step stands here.
    if (state.bots.length === 0) {
      const first = el("div", "alert-banner is-info team-banner");
      first.appendChild(el("span", "", t("teamNoBots")));
      if (state.isOwner) first.appendChild(makeButton("team-first-bots", "btn-primary btn-sm", t("teamNoBotsGo"), function () { openPopup("newbot"); }));
      box.appendChild(first);
    }
    const slugs = state.bots.map(function (b) { return b.slug; });
    if (cfg.host_slug && slugs.indexOf(cfg.host_slug) < 0) slugs.unshift(cfg.host_slug);
    const hostRow = el("div", "team-host");
    if (cfg.host_slug) hostRow.appendChild(makeBotAvatar(cfg.host_slug, "is-lg"));
    hostRow.appendChild(makeField(t("teamHost"), makeSelect("team-host", [["", t("teamHostNone")]].concat(botOptions(slugs)), cfg.host_slug || "", function (slug) {
      editTeam(function (c) {
        if (slug) c.host_slug = slug;
        else delete c.host_slug;
        // The host leads, so it cannot also be a member.
        if (slug) dropMember(c, slug);
      });
    }), "teamHostHint"));
    box.appendChild(hostRow);
    if ((findBot(cfg.host_slug) || {}).paused) {
      const note = el("div", "alert-banner is-warn team-banner");
      note.appendChild(el("span", "", tf("teamHostPaused", { bot: botName(cfg.host_slug) })));
      note.appendChild(resumeButton("team-host-resume", cfg.host_slug, "team-host"));
      box.appendChild(note);
    }
    const noAi = teamNoAiKeys();
    if (noAi) {
      const note = el("div", "alert-banner is-warn team-banner");
      note.appendChild(el("span", "", t(noAi[0])));
      note.appendChild(connectAiButton("team-connect-ai", noAi[1]));
      box.appendChild(note);
    }
    box.appendChild(makeSwitch("team-auto", t("teamAuto"), "teamAutoHint", cfg.auto_delegate, function (on) {
      editTeam(function (c) { c.auto_delegate = on; });
    }));
    const jevRow = el("div", "team-jev-row");
    jevRow.appendChild(makeSwitch("team-jev", t("teamJev"), "teamJevHint", isJevInTeam(cfg), function (on) {
      editTeam(function (c) {
        c.use_jev = on;
        if (on && c.jev_mode === "off") c.jev_mode = "advisory";
      });
    }));
    const status = toneLine(jevStatus(cfg));
    status.id = "team-jev-status";
    status.hidden = status.textContent === "";
    jevRow.appendChild(status);
    box.appendChild(jevRow);
    box.appendChild(makeField(t("teamApproval"), makeSelect("team-approval", ["coding_only", "plan", "every_item"].map(function (v) {
      return [v, t("teamApproval_" + v)];
    }), cfg.approval, function (value) {
      editTeam(function (c) { c.approval = value; });
    }), "teamApprovalHint"));
  }

  /* --- Members --- */
  function newMember(slug, extra) {
    return Object.assign({
      slug: slug, enabled: true, title: "", skills: [], use_when: "", avoid_when: "",
      priority: 5, max_parallel: 1, allow_coding: false, mode: null
    }, extra);
  }

  /* Take a bot off the team, out of the groups and out of the rules, as the server would. */
  function dropMember(cfg, slug) {
    if (!cfg.workers.some(function (w) { return w.slug === slug; })) return;
    const gone = [];
    cfg.workers = cfg.workers.filter(function (w) { return w.slug !== slug; });
    cfg.pools.forEach(function (pool) {
      pool.workers = pool.workers.filter(function (w) { return w !== slug; });
      if (pool.workers.length === 0) gone.push(pool.name);
    });
    cfg.pools = cfg.pools.filter(function (pool) { return pool.workers.length > 0; });
    cfg.rules.forEach(function (rule) {
      rule.send_to = rule.send_to.filter(function (to) { return to !== atBot(slug) && gone.indexOf(to) < 0; });
    });
    const emptied = cfg.rules.filter(function (rule) { return rule.send_to.length === 0; });
    cfg.rules = cfg.rules.filter(function (rule) { return rule.send_to.length > 0; });
    emptied.forEach(function (rule) { gone.push(rule.name); });
    if (gone.length === 0) return;
    teamUi.notice = { kind: "info", text: tf("teamRemoveAlso", { list: gone.join(", ") }) };
    tellNotice(teamUi.notice.text);
  }

  function editMember(slug, change, rebuild) {
    editTeam(function (cfg) {
      const worker = cfg.workers.find(function (w) { return w.slug === slug; });
      if (worker) change(worker);
    }, rebuild);
  }

  /* Bots that could join. */
  function freeBots(cfg) {
    if (cfg.workers.length >= TEAM_MAX.workers) return [];
    return botOptions(state.bots.map(function (b) { return b.slug; }).filter(function (slug) {
      return slug !== cfg.host_slug && !cfg.workers.some(function (w) { return w.slug === slug; });
    }));
  }

  function openStarters(cfg) {
    return teamUi.page.templates.filter(function (p) {
      return p.id !== cfg.host_slug && !cfg.workers.some(function (w) { return w.slug === p.id; });
    });
  }

  /* The list and what adds to it. The members themselves are drawn one by one. */
  function buildTeamMembers(box) {
    const cfg = teamConfig();
    const count = el("span", "group-count-pill", tf("teamMembersCount", { n: cfg.workers.length }));
    box.appendChild(cardHead(
      t("teamMembers"),
      cfg.workers.length > 0 ? count : null,
      cfg.workers.length === 0 ? "teamMembersEmpty" : null
    ));
    const list = el("div", "team-member-list");
    list.id = "team-member-list";
    box.appendChild(list);
    renderMemberList(true);
    // The server lets a paired device change nothing here.
    if (!state.isOwner) return;
    const left = openStarters(cfg).length;
    if (left > 0) {
      const more = makeLinkRow("team-starters", t("teamStarter"), tf("teamStarterLeft", { n: left }), function () { openPopup("newbot"); });
      box.appendChild(makeLinkList([more]));
    }
    const free = freeBots(cfg);
    if (free.length === 0) return;
    box.appendChild(makeField(t("teamAddBot"), makeSelect("team-add-bot", [["", t("teamAddBotPick")]].concat(free), "", function (slug) {
      if (slug) editTeam(function (c) { c.workers.push(newMember(slug)); });
    })));
  }

  /* One member changes while another one is edited. A member the owner types in waits. */
  function renderMemberList(mine) {
    const list = byId("team-member-list");
    if (!list) return;
    const keyOf = function (worker) { return "member:" + worker.slug; };
    reconcileChildren(list, teamConfig().workers, keyOf, function (worker) {
      const card = Array.from(list.children).find(function (node) { return node.getAttribute("data-node-key") === keyOf(worker); });
      if (mine || !card || !isTeamHeld(card)) return memberSig(worker);
      state.dirty.team = true;
      return renderedSigs.get(card);
    }, buildMember);
  }

  function memberSig(worker) {
    const page = teamUi.page;
    const seen = page.workers.find(function (w) { return w.slug === worker.slug; }) || {};
    const bot = findBot(worker.slug) || {};
    return JSON.stringify([
      state.lang, worker, memberTitle(worker), memberStatus(worker, seen.slug ? seen : null), seen.borrowed_role, seen.paused,
      bot.name, bot.avatar, bot.access_mode || seen.access, page.no_coding_folder[worker.slug], state.isOwner, hasBotEdits(worker.slug)
    ]);
  }

  /* The job title. An unchanged one of a starter bot is shown in the language of the page. */
  function memberTitle(worker) {
    const starter = teamUi.page.templates.find(function (p) {
      return p.id === worker.slug && (worker.title === p.title_en || worker.title === p.title_ko);
    });
    if (!starter) return worker.title;
    return state.lang === "ko" ? starter.title_ko : starter.title_en;
  }

  /* What a bot still needs before it can change files: the end of a text key, or "".
     `gap` comes from the server: no project folder yet ("none"), or one that cannot be used ("gone"). */
  function missingForCode(readOnly, gap) {
    if (readOnly) return gap === "none" ? "both" : "access";
    return gap === "none" ? "folder" : safeStr(gap);
  }

  function buildMember(worker) {
    const slug = worker.slug;
    const seen = teamUi.page.workers.find(function (w) { return w.slug === slug; }) || null;
    const starter = teamUi.page.templates.find(function (p) { return seen && p.id === seen.borrowed_role; });
    const borrowed = worker.skills.length === 0 && starter ? starter.skills : [];
    const words = worker.skills.length > 0 ? worker.skills : borrowed;

    // First line: face, name, how it is. What it is good at stands in the fold.
    const summary = el("summary", "team-member-head");
    summary.appendChild(makeBotAvatar(slug, "is-lg"));
    const main = el("span", "team-member-main");
    const name = el("span", "team-member-name");
    name.appendChild(el("strong", "", botName(slug)));
    name.appendChild(el("span", "team-member-title", memberTitle(worker) || atBot(slug)));
    main.appendChild(name);
    const access = (findBot(slug) || {}).access_mode || (seen && seen.access);
    const missing = missingForCode(access === "readonly", teamUi.page.no_coding_folder[slug]);
    const line = el("span", "team-member-state");
    line.appendChild(toneLine(memberStatus(worker, seen)));
    if (worker.allow_coding && !missing) line.appendChild(el("span", "team-member-title", t("teamMayChange")));
    if (hasBotEdits(slug)) line.appendChild(el("span", "team-member-title", t("notSaved")));
    main.appendChild(line);
    summary.appendChild(main);

    const card = makeFold("member:" + slug, summary, "team-member" + (worker.enabled ? "" : " is-off"));
    const body = el("div", "team-member-body");
    const act = "member:" + slug + ":";
    const toggles = el("div", "team-toggles");
    toggles.appendChild(makeSwitch(act + "on", t("teamMemberOn"), "", worker.enabled, function (on) {
      editMember(slug, function (w) { w.enabled = on; });
    }));
    const setUp = function () { openBotEditor(slug, missing === "folder" || missing === "gone" ? "coding_workspace" : "access_mode", true); };
    toggles.appendChild(makeSwitch(act + "code", t("teamMayChange"), "teamMayChangeHint", worker.allow_coding, function (on) {
      editMember(slug, function (w) { w.allow_coding = on; });
      // The switch alone would do nothing, so go on where the rest is set.
      if (on && missing && state.isOwner) setUp();
    }));
    body.appendChild(toggles);
    if (worker.allow_coding && missing) {
      const note = el("div", "alert-banner is-warn team-banner");
      // A paired device may not change a bot, so it is told where that works.
      note.appendChild(el("span", "", t("teamNeed_" + missing) + (state.isOwner ? "" : " " + t("teamSetUpThere"))));
      if (state.isOwner) note.appendChild(makeButton(act + "access", "btn-ghost btn-xs", t("teamSetUp"), setUp));
      body.appendChild(note);
    }

    const skills = el("div", "team-field");
    const own = makeChips(act + "skill", t("teamSkills"), worker.skills, TEAM_MAX.skills, t("teamSkillAdd"), function (list, left) {
      editMember(slug, function (w) { w.skills = list; }, left);
    });
    own.id = "words-" + slug;
    skills.appendChild(withTip(el("span", "compact-label", t("teamSkills")), t("teamSkills"), "teamSkillsHint", own));
    if (own.childNodes.length > 0) skills.appendChild(own);
    if (words.length === 0) skills.appendChild(el("p", "form-hint", t("teamNoSkills")));
    if (borrowed.length > 0) {
      const lent = el("div", "team-chips");
      lent.id = "lent-" + slug;
      lent.setAttribute("role", "group");
      lent.setAttribute("aria-label", t("teamBorrowedName"));
      borrowed.forEach(function (word) { lent.appendChild(el("span", "team-chip is-borrowed", word)); });
      const row = el("div", "team-borrow");
      row.appendChild(withTip(el("span", "form-hint", t("teamBorrowedName")), t("teamBorrowedName"), "teamBorrowed", lent));
      row.appendChild(makeButton(act + "borrow", "btn-ghost btn-xs", t("teamUseThese"), function () {
        editMember(slug, function (w) { w.skills = borrowed.slice(0, TEAM_MAX.skills); });
        focusAction(act + "skill:add");
      }));
      skills.appendChild(row);
      skills.appendChild(lent);
    }
    body.appendChild(skills);

    const more = makeFold("member-more:" + slug, el("summary", "team-fold-head", t("teamMoreSettings")), "team-fold");
    const grid = el("div", "team-stack");
    const text = function (key, label, max, rows) {
      grid.appendChild(makeField(t(label), makeText(act + key, worker[key], max, "", function (value) {
        editMember(slug, function (w) { w[key] = rows ? value : value.trim(); }, false);
      }, rows)));
    };
    text("title", "teamTitleField", TEAM_MAX.title, 0);
    text("use_when", "teamUseWhen", TEAM_MAX.hint, 2);
    text("avoid_when", "teamAvoidWhen", TEAM_MAX.hint, 2);
    grid.appendChild(makeField(t("teamPriority"), makeNumber(act + "priority", worker.priority, 0, 10, function (value) {
      editMember(slug, function (w) { w.priority = value; }, false);
    }), "teamPriorityHint"));
    grid.appendChild(makeField(t("teamParallel"), makeNumber(act + "parallel", worker.max_parallel, 1, 3, function (value) {
      editMember(slug, function (w) { w.max_parallel = value; }, false);
    })));
    more.appendChild(grid);
    body.appendChild(more);

    const actions = el("div", "creator-actions");
    if (seen && seen.paused) actions.appendChild(resumeButton(act + "resume", slug, "fold:member:" + slug));
    actions.appendChild(makeButton(act + "edit", "btn-ghost btn-sm", t(state.isOwner ? "teamEditBot" : "teamLookBot") + (hasBotEdits(slug) ? " · " + t("notSaved") : ""), function () { openBotEditor(slug); }));
    actions.appendChild(makeButton(act + "remove", "btn-danger btn-sm", t("teamRemove"), function () {
      editTeam(function (c) { dropMember(c, slug); });
      focusAction("team-add-bot");
    }));
    body.appendChild(actions);
    card.appendChild(body);
    return card;
  }

  /* The ready-made bots, on page "newbot". The ids of the ticked ones. */
  function chosenStarters() {
    const cfg = teamConfig();
    return openStarters(cfg).map(function (p) { return p.id; }).filter(function (id) {
      // All of them for a new team, none for one that has members.
      return teamUi.starters ? teamUi.starters.has(id) : cfg.workers.length === 0;
    });
  }

  function buildStarter(p) {
    const row = el("label", "team-starter");
    const tick = el("input");
    tick.type = "checkbox";
    nameControl(tick, "starter:" + p.id);
    tick.addEventListener("change", function () {
      const next = new Set(chosenStarters());
      if (tick.checked) next.add(p.id);
      else next.delete(p.id);
      teamUi.starters = next;
      renderStarterBots();
    });
    row.appendChild(tick);
    const name = state.lang === "ko" ? p.name_ko : p.name_en;
    row.appendChild(makeAvatar(p.avatar, botMonogram(p.name_en), p.id, "is-lg"));
    const text = el("span", "team-starter-text");
    const head = el("span", "team-member-name");
    head.appendChild(el("strong", "", name));
    head.appendChild(el("span", "team-member-title", state.lang === "ko" ? p.title_ko : p.title_en));
    text.appendChild(head);
    text.appendChild(el("span", "form-hint", localHalf(p.description)));
    row.appendChild(text);
    return row;
  }

  function buildStarterPart(part) {
    if (part === "wait") return makeWaitLine(t("teamLoading"));
    if (part === "head") return cardHead(t("teamStarter"), null, "teamStarterHint");
    if (part === "list") return el("div", "team-starters");
    return makeButton("starters-add", "btn-primary btn-sm team-inline-btn", "", function () { addStarters(chosenStarters()); });
  }

  /* Each row stays the same element while its bot is offered, so a tick or something that comes in live
     takes neither the focus nor a press away. */
  function renderStarterBots() {
    if (!isPage("newbot")) return;
    const box = dom.starterBots;
    const open = teamUi.page ? openStarters(teamConfig()) : [];
    const waits = !teamUi.page && !teamUi.loadError;
    reconcileChildren(box, open.length > 0 ? ["head", "list", "add"] : waits ? ["wait"] : [], function (part) { return part; }, function () { return state.lang; }, buildStarterPart);
    if (open.length === 0) return;
    const chosen = chosenStarters();
    const list = box.children[1];
    reconcileChildren(list, open, function (p) { return p.id; }, function (p) { return JSON.stringify([state.lang, p]); }, buildStarter);
    open.forEach(function (p, i) { list.children[i].firstChild.checked = chosen.indexOf(p.id) >= 0; });
    const add = box.children[2];
    add.textContent = tf("teamStarterAdd", { n: chosen.length });
    add.disabled = chosen.length === 0 || teamUi.busy.has("starters");
  }

  /* --- Try it --- */
  function buildTeamTry(box) {
    const input = makeText("team-try-text", teamUi.tryText, 20000, t("teamTryPlaceholder"), function (value) {
      teamUi.tryText = value;
      dropTryResult();
      syncTryButtons();
    }, 3);
    input.id = "team-try-text";
    input.setAttribute("aria-label", t("teamTryLabel"));
    box.appendChild(cardHead(t("teamTry"), null, "teamTryHint", input));
    input.addEventListener("keydown", function (e) {
      if (isImeKey(e) || e.key !== "Enter" || e.shiftKey) return;
      e.preventDefault();
      tryTeam();
    });
    box.appendChild(input);
    const row = el("div", "creator-actions");
    const check = makeButton("team-try", "btn-primary btn-sm", teamUi.tryBusy ? t("teamTrying") : t("teamTryButton"), tryTeam);
    check.id = "team-try-btn";
    row.appendChild(check);
    const run = makeButton("team-run", "btn-ghost btn-sm", t("teamRunButton"), runTeam);
    run.id = "team-run-btn";
    row.appendChild(run);
    box.appendChild(row);
    if (!teamUi.base.enabled) row.appendChild(infoDot(t("teamRunButton"), "teamRunNeedsOn"));
    else if (isTeamDirty()) row.appendChild(infoDot(t("teamRunButton"), "teamRunUsesSaved"));
    if (!teamUi.page.executor_live) row.appendChild(infoDot(t("teamRunButton"), "teamRunNoEngine"));
    const out = el("div", "team-try-out");
    out.setAttribute("aria-live", "polite");
    if (teamUi.tryError) out.appendChild(el("div", "msg-error", teamUi.tryError));
    if (teamUi.tryResult) buildTryResult(out, teamUi.tryResult);
    box.appendChild(out);
    syncTryButtons();
  }

  function syncTryButtons() {
    const empty = !teamUi.tryText.trim();
    byId("team-try-btn").disabled = empty || teamUi.tryBusy;
    byId("team-run-btn").disabled = empty || !teamUi.base.enabled || teamUi.busy.has("run");
  }

  function buildTryResult(out, result) {
    const cfg = teamConfig();
    const gate = result.gate || {};
    const route = gate.route || result.route || {};
    const list = route.candidates || [];
    // The pick leads the list, unless the host answers or nobody may.
    const nobody = (route.flags || []).indexOf("nobody") >= 0;
    const pick = route.source === "fallback_host" || nobody || list.length === 0 ? cfg.host_slug : list[0].slug;
    const onlyHost = gate.shape === "direct";
    const card = el("div", "team-pick");
    const byHost = onlyHost || gate.shape === "team";
    card.appendChild(makeBotAvatar(byHost ? cfg.host_slug : pick, "is-lg"));
    const text = el("div", "team-pick-text");
    text.appendChild(el("strong", "", byHost ? t("teamShape_" + gate.shape) : botName(pick)));
    // The reason of the pick names the rule or the mention, so the gate's sentence adds nothing.
    // When nobody can take it, or the one that fits is resting, only the route knows why.
    const named = gate.source === "rule" || gate.source === "mention";
    const steppedIn = onlyHost && route.source === "fallback_host" && (named || gate.source === "nobody_matches" || gate.source === "one_job");
    const why = [steppedIn || (named && !byHost) ? gatePartsText(gate) : gateText(gate)];
    if (!byHost || steppedIn) why.push(teamWhy(route, pick, cfg.host_slug));
    text.appendChild(el("p", "team-why", why.filter(Boolean).join(" ")));
    card.appendChild(text);
    out.appendChild(card);
    if (list.length === 0) return;
    const fold = makeFold("try-all", el("summary", "team-fold-head", t("teamEveryone")), "team-fold");
    const rows = el("ul", "team-compare");
    list.forEach(function (c) {
      const row = el("li", c.eligible ? "" : "is-out");
      row.appendChild(makeBotAvatar(c.slug, "is-sm"));
      row.appendChild(el("span", "team-compare-name", botName(c.slug)));
      row.appendChild(el("span", "team-why", candidateText(c)));
      rows.appendChild(row);
    });
    fold.appendChild(rows);
    out.appendChild(fold);
  }

  /* --- Advanced --- */
  function buildTeamJev(box) {
    const cfg = teamConfig();
    const on = isJevInTeam(cfg);
    const mode = on ? cfg.jev_mode : "advisory";
    const pick = makeSelect("team-jev-mode", ["shadow", "advisory", "enforce"].map(function (v) {
      return [v, t("teamJevMode_" + v)];
    }), mode, function (value) {
      editTeam(function (c) { c.jev_mode = value; });
    });
    pick.disabled = !on;
    box.appendChild(makeField(t("teamJevMode"), pick, "teamJevModeHint_" + mode));
    // The status knows only the saved mode, so an unsaved switch to Strict gets the note as well.
    if (on && mode === "enforce" && teamUi.page.jev.effective !== "enforce") {
      box.appendChild(el("div", "alert-banner is-warn", t("teamJevStrictNote")));
    }
    const least = makeNumber("team-jev-min", cfg.min_confidence_pct, 0, 100, function (value) {
      editTeam(function (c) { c.min_confidence_pct = value; }, false);
    });
    least.disabled = !on;
    box.appendChild(makeField(t("teamJevMin"), least));
  }

  function moveEntry(list, from, to) {
    list.splice(to, 0, list.splice(from, 1)[0]);
  }

  function freshName(key, list) {
    let n = list.length + 1;
    const taken = list.map(function (entry) { return entry.name; });
    while (taken.indexOf(tf(key, { n: n })) >= 0) n += 1;
    return tf(key, { n: n });
  }

  function buildTeamRules(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamRules"), null, "teamRulesHint"));
    if (cfg.rules.length === 0) box.appendChild(infoDot(t("teamRules"), "teamRulesEmpty"));
    const list = el("ol", "team-rule-list");
    cfg.rules.forEach(function (rule, at) { list.appendChild(buildRule(cfg, rule, at)); });
    if (cfg.rules.length > 0) box.appendChild(list);
    box.appendChild(makeButton("rule-add", "btn-ghost btn-sm team-inline-btn", t("teamRuleAdd"), function () {
      let place = 0;
      editTeam(function (c) {
        const name = freshName("teamRuleNew", c.rules);
        const rule = { name: name, enabled: true, when: { keywords: [], skills: [], wants_coding: null, lang: null }, send_to: [""] };
        // A rule that always fits stays last.
        const last = c.rules.length > 0 && isCatchAll(c.rules[c.rules.length - 1]) ? c.rules.length - 1 : c.rules.length;
        c.rules.splice(last, 0, rule);
        teamUi.open.add("rule:" + name);
        place = last;
      });
      focusAction("rule-fold:" + place, true);
    }, cfg.rules.length >= TEAM_MAX.rules));
  }

  function buildRule(cfg, rule, at) {
    const act = "rule:" + at + ":";
    const edit = function (change, rebuild) { editTeam(function (c) { change(c.rules[at], c); }, rebuild); };
    const item = el("li", "team-rule" + (rule.enabled ? "" : " is-off"));
    const bar = el("div", "team-rule-bar");
    const use = el("input");
    use.type = "checkbox";
    use.checked = rule.enabled;
    use.title = t("teamRuleOn");
    use.setAttribute("aria-label", tf("teamRuleOnFor", { name: rule.name }));
    use.setAttribute("role", "switch");
    nameControl(use, act + "on");
    use.addEventListener("change", function () { edit(function (r) { r.enabled = use.checked; }); });
    bar.appendChild(use);
    const arrow = function (key, sign, to) {
      const btn = makeButton(act + key, "btn-ghost btn-xs team-arrow", sign, function () {
        editTeam(function (c) { moveEntry(c.rules, at, to); });
        // Follow the rule to its new place. At the end of the list this arrow is off, so go to the rule itself:
        // the same arrow of its neighbor would take it back.
        const moved = document.querySelector("[data-action='rule:" + to + ":" + key + "']");
        (moved && !moved.disabled ? moved : document.querySelector("[data-action='rule-fold:" + to + "']")).focus();
      }, to < 0 || to >= cfg.rules.length);
      btn.setAttribute("aria-label", tf(key === "up" ? "teamRuleUp" : "teamRuleDown", { name: rule.name }));
      return btn;
    };
    bar.appendChild(arrow("up", "↑", at - 1));
    bar.appendChild(arrow("down", "↓", at + 1));

    const summary = el("summary", "team-rule-head");
    summary.appendChild(el("strong", "", rule.name || "…"));
    summary.appendChild(el("span", "team-why", ruleText(rule)));
    const fold = makeFold("rule:" + rule.name, summary, "team-rule-fold");
    const body = el("div", "team-stack");
    const oldName = rule.name;
    body.appendChild(makeField(t("teamRuleName"), makeText(act + "name", rule.name, TEAM_MAX.name, "", function (value) {
      edit(function (r) {
        teamUi.open.delete("rule:" + r.name);
        r.name = value.trim();
        if (fold.open) teamUi.open.add("rule:" + r.name);
      }, false);
    })));
    if (oldName) summary.setAttribute("data-action", "rule-fold:" + at);
    const whenName = el("span", "section-label", t("teamRuleWhen"));
    whenName.id = "rule-when-" + at;
    body.appendChild(withTip(whenName, t("teamRuleWhen"), "teamRuleWhenHint"));
    const words = function (key, label) {
      const wrap = el("div", "team-field");
      wrap.appendChild(el("span", "compact-label", t(label)));
      wrap.appendChild(makeChips(act + key, t(label), rule.when[key], TEAM_MAX.terms, t("teamSkillAdd"), function (next, left) {
        edit(function (r) { r.when[key] = next; }, left);
      }));
      body.appendChild(wrap);
    };
    words("keywords", "teamRuleWords");
    words("skills", "teamRuleSkills");
    const files = typeof rule.when.wants_coding === "boolean" ? (rule.when.wants_coding ? "yes" : "no") : "any";
    body.appendChild(makeField(t("teamRuleFiles"), makeSelect(act + "files", ["any", "yes", "no"].map(function (v) {
      return [v, t("teamRuleFiles_" + v)];
    }), files, function (value) {
      edit(function (r) { r.when.wants_coding = value === "any" ? null : value === "yes"; });
    })));
    body.appendChild(makeField(t("teamRuleLang"), makeSelect(act + "lang", ["any", "ko", "other"].map(function (v) {
      return [v, t("teamRuleLang_" + v)];
    }), rule.when.lang || "any", function (value) {
      edit(function (r) { r.when.lang = value === "any" ? null : value; });
    })));
    if (isCatchAll(rule)) body.appendChild(el("p", "form-hint", t("teamRuleAlways")));

    body.appendChild(el("span", "section-label", t("teamRuleTo")));
    const targets = el("ol", "team-targets");
    const all = [["", t("teamHostNone")], ["team", t("teamToAll")], ["host", t("teamToHost")]]
      .concat(cfg.pools.map(function (p) { return [p.name, t("teamStepGroup") + ": " + p.name]; }))
      .concat(cfg.workers.map(function (w) { return [atBot(w.slug), botName(w.slug) + " (@" + w.slug + ")"]; }));
    rule.send_to.forEach(function (target, n) {
      const row = el("li", "team-target");
      const free = all.filter(function (option) { return option[0] === target || rule.send_to.indexOf(option[0]) < 0; });
      const select = makeSelect(act + "to:" + n, free, target, function (value) {
        edit(function (r) { r.send_to[n] = value; });
      });
      select.setAttribute("aria-label", t("teamRuleTo") + " " + (n + 1));
      row.appendChild(select);
      if (rule.send_to.length > 1) {
        const drop = makeButton(act + "to-remove:" + n, "btn-ghost btn-xs", "×", function () {
          edit(function (r) { r.send_to.splice(n, 1); });
          focusAction(act + "to-add", true);
        });
        drop.setAttribute("aria-label", tf("teamRuleToRemove", { n: n + 1 }));
        row.appendChild(drop);
      }
      targets.appendChild(row);
    });
    body.appendChild(targets);
    const actions = el("div", "creator-actions");
    actions.appendChild(makeButton(act + "to-add", "btn-ghost btn-xs", t("teamRuleToAdd"), function () {
      edit(function (r) { r.send_to.push(""); });
    }, rule.send_to.length >= TEAM_MAX.targets || rule.send_to.indexOf("") >= 0));
    const remove = makeButton(act + "delete", "btn-danger btn-xs", t("teamDelete"), function () {
      editTeam(function (c) { c.rules.splice(at, 1); });
      // The next rule has this number now, and a second press must not delete it as well.
      focusAction("rule-add", true);
    });
    remove.setAttribute("aria-label", tf("teamDeleteNamed", { name: rule.name }));
    actions.appendChild(remove);
    body.appendChild(actions);
    fold.appendChild(body);
    item.appendChild(fold);
    item.appendChild(bar);
    return item;
  }

  function buildTeamGroups(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamGroups"), null, "teamGroupsHint"));
    if (cfg.pools.length === 0) box.appendChild(infoDot(t("teamGroups"), "teamGroupsEmpty"));
    cfg.pools.forEach(function (pool, at) { box.appendChild(buildGroup(cfg, pool, at)); });
    box.appendChild(makeButton("group-add", "btn-ghost btn-sm team-inline-btn", t("teamGroupAdd"), function () {
      let place = 0;
      editTeam(function (c) {
        const name = freshName("teamGroupNew", c.pools);
        place = c.pools.push({ name: name, workers: [], lb: "auto", max_parallel: 3 }) - 1;
        teamUi.open.add("group:" + name);
      });
      focusAction("group-fold:" + place, true);
    }, cfg.pools.length >= TEAM_MAX.pools || cfg.workers.length === 0));
  }

  function buildGroup(cfg, pool, at) {
    const act = "group:" + at + ":";
    const edit = function (change, rebuild) { editTeam(function (c) { change(c.pools[at], c); }, rebuild); };
    const summary = el("summary", "team-group-head");
    summary.appendChild(el("strong", "", pool.name));
    const faces = el("span", "team-faces");
    pool.workers.forEach(function (slug) { faces.appendChild(makeBotAvatar(slug, "is-sm")); });
    summary.appendChild(faces);
    const fold = makeFold("group:" + pool.name, summary, "team-group");
    summary.setAttribute("data-action", "group-fold:" + at);
    const body = el("div", "team-stack");
    // Rules name the group, so a new name is taken over in one step when the field is left.
    const name = makeText(act + "name", pool.name, TEAM_MAX.name, "", function () {});
    name.addEventListener("change", function () {
      const next = name.value.trim();
      const taken = ["team", "host"].concat(cfg.pools.filter(function (p) { return p !== pool; }).map(function (p) { return p.name.toLowerCase(); }));
      if (!next || next.charAt(0) === "@" || taken.indexOf(next.toLowerCase()) >= 0) {
        showToast(t("teamNameTaken"), "warn");
        name.value = pool.name;
        return;
      }
      const old = pool.name;
      if (teamUi.open.delete("group:" + old)) teamUi.open.add("group:" + next);
      edit(function (p, c) {
        p.name = next;
        c.rules.forEach(function (rule) {
          rule.send_to = rule.send_to.map(function (to) { return to === old ? next : to; });
        });
      }, "left");
    });
    body.appendChild(makeField(t("teamRuleName"), name));
    const members = el("fieldset", "team-checks");
    members.appendChild(el("legend", "compact-label", t("teamGroupMembers")));
    cfg.workers.forEach(function (worker) {
      const slug = worker.slug;
      const label = el("label", "team-check");
      const tick = el("input");
      tick.type = "checkbox";
      tick.checked = pool.workers.indexOf(slug) >= 0;
      nameControl(tick, act + "member:" + slug);
      tick.addEventListener("change", function () {
        edit(function (p, c) {
          // Keep the order of the team, so the list does not depend on the order of clicks.
          p.workers = c.workers.map(function (w) { return w.slug; }).filter(function (s) {
            return s === slug ? tick.checked : p.workers.indexOf(s) >= 0;
          });
        });
      });
      label.appendChild(tick);
      label.appendChild(makeBotAvatar(slug, "is-sm"));
      label.appendChild(el("span", "", botName(slug)));
      members.appendChild(label);
    });
    body.appendChild(members);
    body.appendChild(makeField(t("teamShare"), sharingSelect(act + "lb", pool.lb, function (value) {
      edit(function (p) { p.lb = value; });
    })));
    body.appendChild(makeField(t("teamMaxParallel"), makeNumber(act + "parallel", pool.max_parallel, 1, 3, function (value) {
      edit(function (p) { p.max_parallel = value; }, false);
    })));
    const remove = makeButton(act + "delete", "btn-danger btn-xs team-inline-btn", t("teamDelete"), function () {
      editTeam(function (c) {
        const name = c.pools[at].name;
        c.pools.splice(at, 1);
        c.rules.forEach(function (rule) {
          rule.send_to = rule.send_to.filter(function (to) { return to !== name; });
          // Keep the rule and let the owner choose a new target.
          if (rule.send_to.length === 0) rule.send_to.push("");
        });
      });
      focusAction("group-add", true);
    });
    remove.setAttribute("aria-label", tf("teamDeleteNamed", { name: pool.name }));
    body.appendChild(remove);
    fold.appendChild(body);
    return fold;
  }

  function sharingSelect(action, value, onChange) {
    return makeSelect(action, ["auto", "host_pick", "least_busy", "round_robin"].map(function (v) {
      return [v, t("teamShare_" + v)];
    }), value, onChange);
  }

  function buildTeamLimits(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamLimits")));
    box.appendChild(makeField(t("teamShare"), sharingSelect("team-routing", cfg.routing, function (value) {
      editTeam(function (c) { c.routing = value; });
    })));
    box.appendChild(makeField(t("teamPlanner"), makeSelect("team-planner", ["llm", "rules"].map(function (v) {
      return [v, t("teamPlanner_" + v)];
    }), cfg.planner, function (value) {
      editTeam(function (c) { c.planner = value; });
    }), cfg.planner === "rules" ? "teamPlannerRulesHint" : ""));
    TEAM_NUMBERS.slice(0, 4).forEach(function (n) {
      box.appendChild(makeField(t(n[1]), makeNumber("team-" + n[0], cfg[n[0]], n[2], n[3], function (value) {
        editTeam(function (c) { c[n[0]] = value; }, false);
      })));
    });
    box.appendChild(makeField(t("teamRestAfter"), makeNumber("team-rest-after", cfg.outlier.failures, 0, 10, function (value) {
      editTeam(function (c) { c.outlier.failures = value; }, false);
    }), "teamRestAfterHint"));
    box.appendChild(makeField(t("teamRestSecs"), makeNumber("team-rest-secs", cfg.outlier.rest_secs, 10, 1800, function (value) {
      editTeam(function (c) { c.outlier.rest_secs = value; }, false);
    })));
    [["synthesize", "teamSynthesize", ""], ["fallback_to_host", "teamFallback", ""], ["save_to_memory", "teamMemory", "teamMemoryHint"]].forEach(function (s) {
      box.appendChild(makeSwitch("team-" + s[0], t(s[1]), s[2], cfg[s[0]], function (on) {
        editTeam(function (c) { c[s[0]] = on; });
      }));
    });
  }

  function buildTeamWords(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamWords")));
    [["host_instructions", "teamHostWords"], ["synthesis_instructions", "teamAnswerWords"]].forEach(function (w) {
      box.appendChild(makeField(t(w[1]), makeText("team-" + w[0], cfg[w[0]], TEAM_MAX.text, t(w[1] + "Hint"), function (value) {
        editTeam(function (c) { c[w[0]] = value; }, false);
      }, 3)));
    });
  }

  function buildTeamReport(box) {
    const r = teamUi.page.route_report || {};
    box.appendChild(cardHead(t("teamReport")));
    const lines = [];
    const compared = r.decisions > 0 && isJevSetUp();
    if (compared) {
      lines.push(tf("teamReportAsked", { n: r.decisions, days: r.days, agreed: r.agreed, down: r.unavailable }));
      if (r.p95_ms) lines.push(tf("teamReportSlow", { ms: r.p95_ms }));
    }
    if (r.changed_picks > 0) lines.push(tf("teamReportChanged", { n: r.changed_picks }));
    if (r.corrected > 0) lines.push(tf("teamReportFixed", { n: r.corrected, rules: r.rules_right, jev: r.jev_right, asked: r.corrected_with_jev }));
    if (lines.length === 0) lines.push(t("teamReportEmpty"));
    lines.forEach(function (line) { box.appendChild(el("p", "team-report-line", line)); });
    if (compared) box.appendChild(el("p", "form-hint", t("teamReportNote")));
    if (r.suggest_strict) box.appendChild(el("div", "alert-banner is-info", t("teamReportStrict")));
  }

  PAGES.team = {
    size: "page", node: "view-team", tip: "tipTeam", marks: ["team"], foot: "team-savebar",
    // To try a request, to run it, and to answer for a run.
    looks: /^(team-(try|run|retry)|run-|item-task:|answer:|correct:|confirm-|member:[^:]+:edit$)/,
    title: function () { return t("pageTeam"); },
    open: function () {
      // A question of the last visit, and what was answered then, is over.
      teamUi.cancelAsk = null;
      teamUi.open.forEach(function (key) { if (key.indexOf("acted:") === 0) teamUi.open.delete(key); });
      loadTeam();
    },
    draw: function () {
      renderTeamView(false);
      // Back from another page: what changed meanwhile was not loaded. Right after a load this does nothing.
      loadTeam();
    },
    dirty: isTeamDirty,
    drop: dropTeamEdits
  };

