  /* --- Page "settings": one row each with name, state in words and arrow ---
     What the server has not told yet is not said: never "off" or "none" for a moment. Three dots as long
     as it is on its way, and nothing when it did not come. */
  const ON_ITS_WAY = "\u2026";

  function aiState() {
    if (state.providersVaultError) return t("setLookAt");
    if (!state.agents) return state.providersInFlight ? ON_ITS_WAY : "";
    const names = connectedAis();
    if (names.length === 0) return t("setAiNone");
    return names.length === 1 ? tf("setAiOne", { name: names[0] }) : tf("setAiMany", { name: names[0], n: names.length - 1 });
  }

  function teamState() {
    if (isTeamDirty() || isAnyBotDirty()) return t("notSaved");
    const live = teamUi.live;
    if (live && !live.enabled) return t("setOff");
    if (!live || (!teamUi.base && !teamUi.loadError)) return teamUi.loadError ? "" : ON_ITS_WAY;
    const n = teamUi.base ? teamUi.base.workers.length : 0;
    if (n === 0) return t("setOn");
    return tf(n === 1 ? "setTeamOnOne" : "setTeamOn", { bot: botName(live.host_slug), n: n });
  }

  function channelState() {
    const silent = state.channels.filter(function (ch) { return !isChannelConnected(ch); }).length;
    if (silent > 0) return tf("setCannot", { n: silent });
    return state.channels.length > 0 ? tf("setConnected", { n: state.channels.length }) : t("setNone");
  }

  function runState() {
    const ex = state.executor;
    if (!ex) return "";
    return t(!ex.enabled ? "setWatching" : (ex.dry_run ? "setTest" : "setRunning"));
  }

  function skillState() {
    const waiting = waitingSkills().length;
    return waiting > 0 ? tf("setWaits", { n: waiting }) : t("setQuiet");
  }

  function memoryState(evolve) {
    const drift = (evolve.ontology && evolve.ontology.drift) || {};
    const problems = Array.isArray(drift.violations) ? drift.violations.length : 0;
    return t(drift.drift_halted || problems > 0 ? "setLookAt" : "setFine");
  }

  function jevState(evolve) {
    const jev = evolve.jev || {};
    if (jev.config_error) return t("setLookAt");
    const mode = jevModeName(safeStr(jev.mode));
    return jevExceptions(jev).length > 0 ? tf("setJevExcept", { mode: mode }) : mode;
  }

  function lookState() {
    const theme = t({ light: "themeLight", dark: "themeDark" }[state.themeMode] || "themeAuto");
    return theme + " · " + t("langNow");
  }

  /* The last value says whether the owner has something to do there. */
  function renderSettings() {
    const evolve = state.evolve && !state.evolve.error ? state.evolve : null;
    const none = state.evolveInFlight && !state.evolve ? ON_ITS_WAY : "";
    const waiting = evolve ? skillState() : none;
    const memory = evolve ? memoryState(evolve) : none;
    const jev = evolve ? jevState(evolve) : none;
    [
      ["nav-jev-state", aiState(), Boolean(state.providersVaultError || state.agents) && connectedAis().length === 0],
      ["nav-team-state", teamState(), isTeamDirty() || isAnyBotDirty()],
      ["nav-channels-state", channelState(), state.channels.some(function (ch) { return !isChannelConnected(ch); })],
      ["nav-look-state", lookState()],
      ["nav-status-state", runState()],
      ["nav-skills-state", waiting, waiting !== none && waiting !== t("setQuiet")],
      ["nav-ontology-state", memory, memory === t("setLookAt")],
      ["nav-cua-state", evolve ? t(evolve.cua && evolve.cua.enabled ? "setOn" : "setOff") : none],
      ["nav-jev-mode-state", jev, jev === t("setLookAt")]
    ].forEach(function (row) {
      const box = byId(row[0]);
      if (box.textContent !== row[1]) box.textContent = row[1];
      box.classList.toggle("is-todo", Boolean(row[2]));
    });
    renderWorkspacesDrawer();
    renderPluginsSandboxDrawer();
    renderPcLinkPanel();
    renderS4dCompanionPanel();
  }

  /* --- Page "look" --- */
  function hasMouse() {
    return Boolean(window.matchMedia) && window.matchMedia("(hover: hover) and (pointer: fine)").matches;
  }

  /* Two choices side by side, like the colours above them. */
  function renderDensity() {
    const box = byId("density-segmented");
    reconcileChildren(box, [["framed", "lookWide"], ["compact", "lookTight"]], function (choice) { return choice[0]; }, function (choice) {
      return t(choice[1]) + (state.designMode === choice[0]);
    }, function (choice) {
      const active = state.designMode === choice[0];
      const button = makeButton("density:" + choice[0], "", t(choice[1]), function () {
        applyDesignMode(choice[0], true);
        renderDensity();
      });
      button.className = "theme-seg-btn" + (active ? " is-active" : "");
      button.setAttribute("aria-pressed", active ? "true" : "false");
      return button;
    });
  }

  /* The keys, only where there is a keyboard to press them. */
  function renderLook() {
    renderDensity();
    const box = dom.keyList;
    box.hidden = !hasMouse();
    if (box.hidden || renderedSigs.get(box) === state.lang) return;
    renderedSigs.set(box, state.lang);
    clearNode(box);
    box.appendChild(el("h3", "menu-group-title", t("keysTitle")));
    box.appendChild(el("p", "form-hint", t("keysNote")));
    const list = el("dl", "keys");
    [
      ["1", "keyList"], ["2", "pageChannels"], ["3", "keyField"], ["4", "navActivity"], ["5", "pageAi"], ["6", "pageSkills"],
      ["7", "pageMemory"], ["8", "pageScreen"], ["9", "pageTeam"], ["0", "navPhone"], ["Esc", "keyBack"],
      [t("keyEnter"), "keySend"], [t("keyShiftEnter"), "keyLine"]
    ].forEach(function (row) {
      const line = el("div", "key-row");
      const name = el("dt", "");
      name.appendChild(el("kbd", "", row[0]));
      line.appendChild(name);
      line.appendChild(el("dd", "", t(row[1])));
      list.appendChild(line);
    });
    box.appendChild(list);
  }

  /* --- Page "status" --- */
  function linkText() {
    if (state.sseStatus === "live") return t("stLive");
    return t(state.sseStatus === "connecting" ? "stLinking" : "stLost");
  }

  function renderStatus() {
    const orch = state.orch || {};
    const place = safeStr(orch.resolved || orch.configured || "headless");
    const listening = state.channels.filter(function (ch) { return ch.listener && ch.listener.running; }).length;
    const rows = [
      [t("stLink"), linkText()],
      [t("stNow"), String((state.executor && state.executor.in_flight) || 0)],
      [t("stBots"), String(state.bots.length)],
      [t("stGroups"), String(state.rooms.length)],
      [t("stChannels"), state.channels.length === 0 ? t("setNone") : tf("stOf", { a: listening, n: state.channels.length })],
      [t("stPlace"), place === "headless" ? t("stQuietPlace") : place]
    ];
    reconcileChildren(dom.sessionsKpiBar, [rows], function () { return "facts"; }, function (item) { return JSON.stringify(item); }, makeFacts);
  }

  PAGES.settings = {
    size: "page", node: "pg-settings", marks: ["sidebar", "channels", "team", "jev", "skills", "ontology", "cua"],
    title: function () { return t("navSettings"); },
    open: function () {
      loadTeam();
      loadEvolveOverview();
      loadPcLinkData();
      loadS4dData();
    },
    draw: renderSettings
  };

  PAGES.look = {
    size: "page", node: "pg-look", marks: [],
    title: function () { return t("pageLook"); },
    draw: renderLook
  };

  PAGES.status = {
    size: "page", node: "pg-status", marks: ["sessions", "sidebar", "channels"],
    title: function () { return t("pageStatus"); },
    open: function () { loadOrch(); },
    draw: renderStatus
  };

  /* Read everything anew from the server. */
  async function loadAllAgain() {
    if (!state.authenticated) return;
    dom.globalRefreshBtn.disabled = true;
    try {
      const res = await loadEverything();
      if (res.ok) showToast(t("loadedAgain"), "success");
      else if (res.status !== 401) showToast(extractErrMsg(res.data, res.status), "error");
    } finally {
      dom.globalRefreshBtn.disabled = false;
      if (isPage("status")) focusAction("load-again");
    }
  }

  async function loadEverything() {
    const res = await apiFetch("/api/ui/state");
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return res; }
    if (res.ok && res.data) {
      applySnapshot(res.data, false);
      if (!state.sseSource) connectSse();
    }
    await Promise.all([
      loadTasksInitial(), loadOrch({ force: true }), loadEvolveOverview({ force: true }), loadProviders(false, { force: true }), reloadActiveRoom(), loadSuperagentData(), loadPcLinkData(), loadS4dData(), loadMascotBrief()
    ]);
    return res;
  }

  function bindSettings() {
    [dom.themeOptLight, dom.themeOptDark, dom.themeOptSystem].forEach(function (btn) {
      btn.addEventListener("click", function () {
        applyThemeMode(this.getAttribute("data-theme-mode"), true);
      });
    });
    dom.langToggle.addEventListener("click", function () {
      state.lang = state.lang === "en" ? "ko" : "en";
      safeStorageSet(STORAGE_LANG_KEY, state.lang);
      applyStaticI18n();
      state.dirty.page = true;
      renderAll(false);
      renderAgentsSection({ forceAll: true });
      renderConnectorsCatalog();
      renderSkillsV2Panel();
      renderMilestonesStrip();
      renderWorkspacesDrawer();
      renderPluginsSandboxDrawer();
      renderS4aIntelPanel();
      renderS4bSkillsPanel();
      renderPcLinkPanel();
      renderS4dCompanionPanel();
      renderMascotBriefPopover();
    });
    // What could not be drawn while a field of an AI was in use can be drawn now.
    dom.agentsRouterSection.addEventListener("focusout", function (e) { if (isEditableElement(e.target)) flushHeldCards(); });
    dom.globalRefreshBtn.setAttribute("data-action", "load-again");
    dom.globalRefreshBtn.addEventListener("click", loadAllAgain);
  }

