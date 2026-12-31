  /* --- Pages "settings", "look" and "status" --- */
  const SETTINGS_I18N = {
    en: {
      setExperts: "For experts",
      setAiNone: "No AI yet",
      setAiOne: "{name} is connected",
      setAiMany: "{name} and {n} more",
      setTeamOn: "On · {bot} leads {n} bots",
      setTeamOnOne: "On · {bot} leads 1 bot",
      setOff: "Off",
      setOn: "On",
      setNone: "None",
      setConnected: "{n} connected",
      setCannot: "{n} cannot answer yet",
      setRunning: "Running",
      setWatching: "Only watching",
      setTest: "Test mode",
      setWaits: "{n} waits for you",
      setQuiet: "Nothing waits",
      setFine: "No problems",
      setLookAt: "Needs a look",
      setShadow: "Shadow",
      setAdvisory: "Advisory",
      setEnforce: "Enforce",
      loadAgain: "Load again",
      lookTheme: "Colours",
      lookLayout: "Layout",
      lookLang: "Language",
      lookWide: "Roomy",
      lookTight: "Compact",
      langToggle: "한국어로 바꾸기",
      langNow: "English",
      keysTitle: "Keys",
      keysNote: "They work while no field is being written in.",
      keyList: "The list of chats",
      keyField: "Back to the conversation",
      keyBack: "One step back",
      keySend: "Send",
      keyLine: "New line",
      keyEnter: "Enter",
      keyShiftEnter: "Shift + Enter"
    },
    ko: {
      setExperts: "전문가용",
      setAiNone: "아직 AI가 없음",
      setAiOne: "{name} 연결됨",
      setAiMany: "{name} 외 {n}개",
      setTeamOn: "켜짐 · 대표 {bot}, 봇 {n}개",
      setTeamOnOne: "켜짐 · 대표 {bot}, 봇 1개",
      setOff: "꺼짐",
      setOn: "켜짐",
      setNone: "없음",
      setConnected: "{n}개 연결됨",
      setCannot: "{n}개가 아직 답할 수 없음",
      setRunning: "실행 중",
      setWatching: "보기만 함",
      setTest: "시험 모드",
      setWaits: "확인할 일 {n}건",
      setQuiet: "확인할 일 없음",
      setFine: "문제 없음",
      setLookAt: "확인 필요",
      setShadow: "관찰만",
      setAdvisory: "의견만",
      setEnforce: "적용",
      loadAgain: "다시 불러오기",
      lookTheme: "색",
      lookLayout: "간격",
      lookLang: "언어",
      lookWide: "넓게",
      lookTight: "좁게",
      langToggle: "Switch to English",
      langNow: "한국어",
      keysTitle: "단축키",
      keysNote: "입력란에 글을 쓰고 있지 않을 때 작동합니다.",
      keyList: "대화 목록",
      keyField: "대화로 돌아가기",
      keyBack: "한 단계 뒤로",
      keySend: "보내기",
      keyLine: "줄 바꿈",
      keyEnter: "Enter",
      keyShiftEnter: "Shift + Enter"
    }
  };
  Object.assign(I18N.en, SETTINGS_I18N.en);
  Object.assign(I18N.ko, SETTINGS_I18N.ko);

  /* --- One row each: name, state in words, arrow --- */
  function aiState() {
    const agents = state.agents && Array.isArray(state.agents.agents) ? state.agents.agents : [];
    const names = agents.filter(function (a) { return a && a.logged_in; }).map(function (a) { return safeStr(a.display_name || a.agent); })
      .concat(state.apiProviders.filter(function (p) { return p && p.available; }).map(function (p) { return safeStr(p.display_name || p.provider); }));
    if (names.length === 0) return t("setAiNone");
    return names.length === 1 ? tf("setAiOne", { name: names[0] }) : tf("setAiMany", { name: names[0], n: names.length - 1 });
  }

  function teamState() {
    if (isTeamDirty()) return t("notSaved");
    const live = teamUi.live;
    if (!live || !live.enabled) return t("setOff");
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
    const ex = state.executor || {};
    return t(!ex.enabled ? "setWatching" : (ex.dry_run ? "setTest" : "setRunning"));
  }

  function skillState(evolve) {
    const waiting = evolve.skills && Array.isArray(evolve.skills.pending_confirm) ? evolve.skills.pending_confirm.length : 0;
    return waiting > 0 ? tf("setWaits", { n: waiting }) : t("setQuiet");
  }

  function memoryState(evolve) {
    const drift = (evolve.ontology && evolve.ontology.drift) || {};
    const problems = Array.isArray(drift.violations) ? drift.violations.length : 0;
    return t(drift.drift_halted || problems > 0 ? "setLookAt" : "setFine");
  }

  function jevState(evolve) {
    const mode = safeStr(evolve.jev && evolve.jev.mode) || "off";
    return { off: t("setOff"), shadow: t("setShadow"), advisory: t("setAdvisory"), enforce: t("setEnforce") }[mode] || mode;
  }

  function lookState() {
    const theme = t({ light: "themeLight", dark: "themeDark" }[state.themeMode] || "themeAuto");
    return theme + " · " + t("langNow");
  }

  function renderSettings() {
    const evolve = state.evolve && !state.evolve.error ? state.evolve : null;
    [
      ["nav-jev-state", aiState()],
      ["nav-team-state", teamState()],
      ["nav-channels-state", channelState()],
      ["nav-look-state", lookState()],
      ["nav-status-state", runState()],
      ["nav-skills-state", evolve ? skillState(evolve) : ""],
      ["nav-ontology-state", evolve ? memoryState(evolve) : ""],
      ["nav-cua-state", evolve ? t(evolve.cua && evolve.cua.enabled ? "setOn" : "setOff") : ""],
      ["nav-jev-mode-state", evolve ? jevState(evolve) : ""]
    ].forEach(function (row) {
      const box = byId(row[0]);
      if (box.textContent !== row[1]) box.textContent = row[1];
    });
  }

  /* --- Look and language --- */
  function hasMouse() {
    return Boolean(window.matchMedia) && window.matchMedia("(hover: hover) and (pointer: fine)").matches;
  }

  /* The keys, only where there is a keyboard to press them. */
  function renderLook() {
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

  PAGES.settings = {
    size: "page", node: "pg-settings", marks: ["sidebar", "channels", "team", "jev", "skills", "ontology", "cua"],
    title: function () { return t("navSettings"); },
    open: function () {
      loadTeam();
      loadEvolveOverview();
    },
    draw: renderSettings
  };

  PAGES.look = {
    size: "page", node: "pg-look", marks: [],
    title: function () { return t("pageLook"); },
    draw: renderLook
  };

  PAGES.status = {
    size: "page", node: "pg-status", marks: ["sessions", "sidebar"],
    title: function () { return t("pageStatus"); },
    open: function () { loadOrch(); },
    draw: renderKpiTiles
  };

  /* Read everything anew from the server. */
  async function loadAllAgain() {
    if (!state.authenticated) return;
    const res = await apiFetch("/api/ui/state");
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (res.ok && res.data) {
      applySnapshot(res.data, false);
      if (!state.sseSource) {
        state.sseForbidden = false;
        state.sseAttempt = 0;
        connectSse();
      }
    }
    await Promise.all([
      loadTasksInitial(), loadOrch({ force: true }), loadEvolveOverview({ force: true }), loadProviders(false, { force: true }), reloadActiveRoom()
    ]);
  }

  function bindSettings() {
    [dom.themeOptLight, dom.themeOptDark, dom.themeOptSystem].forEach(function (btn) {
      btn.addEventListener("click", function () {
        applyThemeMode(this.getAttribute("data-theme-mode"), true);
      });
    });
    // Design mode toggle (framed | compact)
    dom.designToggle.addEventListener("click", function () {
      applyDesignMode(state.designMode === "compact" ? "framed" : "compact", true);
    });
    dom.langToggle.addEventListener("click", function () {
      state.lang = state.lang === "en" ? "ko" : "en";
      safeStorageSet(STORAGE_LANG_KEY, state.lang);
      applyStaticI18n();
      state.dirty.page = true;
      renderAll(false);
      renderAgentsSection({ forceAll: true });
    });
    dom.globalRefreshBtn.addEventListener("click", loadAllAgain);
  }

