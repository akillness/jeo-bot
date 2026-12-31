  async function apiFetch(path, options) {
    const opts = options || {};
    const method = (opts.method || "GET").toUpperCase();
    const headers = { Accept: "application/json" };
    if (method !== "GET" && method !== "HEAD" && path !== "/api/ui/auth" && path !== "/api/ui/pair") {
      headers["X-Jeo-Csrf-Token"] = readCsrfToken();
    }
    let body = undefined;
    if (opts.body !== undefined) {
      headers["Content-Type"] = "application/json";
      body = JSON.stringify(opts.body);
    }
    let res = null;
    try {
      res = await fetch(path, {
        method: method,
        credentials: "same-origin",
        headers: headers,
        body: body
      });
    } catch (_err) {
      return { ok: false, status: 0, data: { error: t("networkError") } };
    }
    let data = null;
    try {
      const text = await res.text();
      data = text ? JSON.parse(text) : {};
    } catch (_err) {
      data = {};
    }
    // Another sign-in replaced this one, or its token is gone from storage.
    if (res.status === 403 && data && data.error === "invalid_or_missing_csrf_token" && state.authenticated) {
      showAuthOverlay(t("hostSignInAgain"));
    }
    return { ok: res.ok, status: res.status, data: data };
  }

  function extractErrMsg(data, status) {
    if (data && typeof data === "object") {
      if (data.error === "owner_session_required") return t("hostOwnerOnly");
      if (data.error === "public_address_not_saved") return t("hostNoAddress");
      if (data.error === "invalid_host") return t("hostWrongAddress");
      if (isTaskGone({ status: status, data: data })) return t("taskGone");
      if (typeof data.error === "string" && data.error) return data.error;
      if (typeof data.message === "string" && data.message) return data.message;
    }
    return t("toastLoadFailed") + " (" + status + ")";
  }

  function closeSse() {
    if (state.sseRetryTimer !== null) {
      window.clearTimeout(state.sseRetryTimer);
      state.sseRetryTimer = null;
    }
    if (state.sseWatchdogTimer !== null) {
      window.clearInterval(state.sseWatchdogTimer);
      state.sseWatchdogTimer = null;
    }
    if (state.sseSource) {
      state.sseSource.close();
      state.sseSource = null;
    }
  }

  function resetFormSigs() {
    state.formSigs = {
      botThinking: "",
      scThinking: "",
      ccBot: "",
      ccRoom: "",
      rcMembers: ""
    };
  }

  function clearDirtyFlags() {
    const d = state.dirty;
    d.sidebar = false;
    d.topbar = false;
    d.sessions = false;
    d.channels = false;
    d.chat = false;
    d.tasks = false;
    d.detail = false;
    d.jev = false;
    d.skills = false;
    d.ontology = false;
    d.cua = false;
    d.team = false;
    d.page = false;
    d.forceScrollThread = false;
  }

  /* What was typed and not sent, on every page. The keys of an AI account are among it. */
  function clearFields() {
    dom.popupBody.querySelectorAll("form").forEach(function (form) { form.reset(); });
    [dom.promptInput, dom.listSearch, dom.taskSearchInput, dom.codingWorkspaceInput, dom.customPinnedInput].forEach(function (field) { field.value = ""; });
    dom.requireConfirmCheckbox.checked = false;
    clearNode(dom.agentsRouterSection);
  }

  function clearSessionData() {
    if (state.renderRafId !== null && typeof window.cancelAnimationFrame === "function") {
      window.cancelAnimationFrame(state.renderRafId);
      state.renderRafId = null;
    }
    if (state.searchTimer !== null) {
      window.clearTimeout(state.searchTimer);
      state.searchTimer = null;
    }
    state.searchComposing = false;
    state.isComposing = false;
    state.providersRenderDeferred = false;
    state.lastSseActivityAt = 0;
    state.sseForbidden = false;
    clearDirtyFlags();
    state.csrfToken = "";
    state.bots = [];
    state.activeBot = null;
    state.selectedBot = "";
    state.orch = null;
    state.backends = [];
    state.sessions = [];
    state.channels = [];
    state.rooms = [];
    state.sessionsCount = 0;
    state.channelsCount = 0;
    state.roomsCount = 0;
    state.archivedSessions = [];
    state.archivedSessionsLoaded = false;
    state.hasTasksSnapshot = false;
    state.orchFetchSeq += 1;
    state.orchInFlight = null;
    state.lastOrchAt = 0;
    state.providersFetchSeq += 1;
    state.providersInFlight = null;
    state.lastProvidersAt = 0;
    state.providersStale = false;
    state.archivedFetchSeq += 1;
    state.archivedInFlight = null;
    state.lastArchivedAt = 0;
    state.lastEvolveAt = 0;
    state.evolveInFlight = null;
    state.evolveInFlightBot = "";
    state.taskDetailFetchSeq += 1;
    state.lastRenderedDetailTaskId = null;
    state.selectedSessionId = null;
    state.newChat = null;
    state.newOptions = {};
    state.activeRoomDetail = null;
    state.roomFetchSeq += 1;
    state.editingChannelName = null;
    state.expandedChannelAudit.clear();
    state.channelPollDrafts = Object.create(null);
    state.channelDrafts = Object.create(null);
    state.sessionDrafts = Object.create(null);
    state.pendingConfirmKey = null;
    state.router = null;
    state.agents = null;
    state.agentsBusy = false;
    state.apiProviders = [];
    state.providersBusy = false;
    state.providersVaultError = null;
    state.providerDrafts = Object.create(null);
    state.agentPicks = Object.create(null);
    state.composerRole = "chat";
    state.lastCodingPlan = null;
    state.evolve = null;
    state.evolveFetchSeq += 1;
    state.evolveOwnerChecks.clear();
    state.evolveBusy.clear();
    state.expandedHashes.clear();
    state.pendingRollbackConfirmKey = null;
    state.latestEventId = 0;
    state.tasksById.clear();
    state.taskEventsById.clear();
    state.selectedTaskId = null;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    state.pendingConfirm.clear();
    state.pendingCancel.clear();
    state.notifiedConfirmIds.clear();
    state.knowsQuestions = false;
    state.notices.clear();
    clearToasts();
    state.counts = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    state.sessionsBarSig = "";
    resetFormSigs();
    state.searchQuery = "";
    clearFields();
    clearHistory();
    clearTeam();
    showChat();
    renderAll(false);
  }

  function showAuthOverlay(errorText) {
    state.authenticated = false;
    storeCsrfToken("");
    clearHosting();
    applyPairingScreen();
    closeSse();
    dropBotEdits();
    closeBubble();
    showChat();
    updateSseBadge("auth");
    // A refused sign-in is reported by the forms; a reason given here means the session ended.
    hostingUi.pairError.textContent = errorText ? t("hostSignInAgain") : "";
    hostingUi.pairError.hidden = !errorText;
    if (errorText) {
      dom.authError.textContent = t("hostSignInAgain");
      dom.authError.hidden = false;
    } else {
      dom.authError.textContent = "";
      dom.authError.hidden = true;
    }
    dom.authOverlay.hidden = false;
    syncModalInert();
    window.setTimeout(focusSignIn, 20);
  }

  function hideAuthOverlay() {
    state.authenticated = true;
    state.sseForbidden = false;
    dom.authError.hidden = true;
    dom.authError.textContent = "";
    dom.authOverlay.hidden = true;
    syncModalInert();
  }

  function recomputeCountsFallback() {
    const c = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.tasksById.forEach(function (task) {
      if (task && c[task.state] !== undefined) c[task.state] += 1;
    });
    return c;
  }

  function applyCounts(counts) {
    if (counts && typeof counts === "object") {
      state.counts = {
        queued: Number(counts.queued || 0),
        running: Number(counts.running || 0),
        needs_confirm: Number(counts.needs_confirm || 0),
        done: Number(counts.done || 0),
        failed: Number(counts.failed || 0),
        cancelled: Number(counts.cancelled || 0)
      };
    } else {
      state.counts = recomputeCountsFallback();
    }
  }

  function pruneTerminalTasks() {
    if (state.tasksById.size <= MAX_TERMINAL_TASKS) return;
    let terminalCount = 0;
    const evictable = [];
    state.tasksById.forEach(function (task) {
      if (!task || !isTerminalState(task.state)) return;
      terminalCount += 1;
      if (task.id !== state.selectedTaskId) evictable.push(task);
    });
    if (terminalCount <= MAX_TERMINAL_TASKS) return;
    let excess = terminalCount - MAX_TERMINAL_TASKS;
    evictable.sort(function (a, b) { return Number(a.id || 0) - Number(b.id || 0); });
    for (let i = 0; i < evictable.length && excess > 0; i += 1) {
      const tid = evictable[i].id;
      state.tasksById.delete(tid);
      state.taskEventsById.delete(tid);
      excess -= 1;
    }
  }

  function upsertTask(task, skipPrune) {
    if (!task || typeof task.id !== "number") return;
    state.tasksById.set(task.id, task);
    if (!skipPrune) pruneTerminalTasks();
  }

  /* For a task that JeoBts does not have any more. */
  function dropTask(taskId) {
    state.tasksById.delete(taskId);
    state.taskEventsById.delete(taskId);
    if (state.replyParentId === taskId) state.replyParentId = null;
    if (state.selectedTaskId !== taskId) return;
    state.selectedTaskId = null;
    closeInspector();
  }

  function isTaskGone(res) {
    return res.status === 404 && /^task[ _]not[ _]found/.test(safeStr(res.data && res.data.error));
  }

  /* The tasks of a bot go with it, also when it was removed in the terminal or on another page. */
  function setBots(bots) {
    const gone = new Set(state.bots.map(function (b) { return b.slug; }));
    bots.forEach(function (b) { gone.delete(b.slug); });
    // A bot is also missing while its file cannot be read. Its tasks come back with it.
    const back = bots.filter(function (b) { return state.goneBots.delete(b.slug); }).length > 0;
    gone.forEach(function (slug) { state.goneBots.add(slug); });
    state.bots = bots.slice();
    if (back) connectSse();
    if (gone.size === 0) return;
    Array.from(state.tasksById.values()).forEach(function (task) {
      if (gone.has(task.bot_slug)) dropTask(task.id);
    });
  }

  function appendTaskEvent(taskId, evt) {
    if (typeof taskId !== "number" || !evt || typeof evt !== "object") return;
    let list = state.taskEventsById.get(taskId);
    if (!list) {
      list = [];
      state.taskEventsById.set(taskId, list);
    }
    const exists = list.some(function (item) { return item && evt.id !== undefined && item.id === evt.id; });
    if (!exists) {
      list.push(evt);
      list.sort(function (a, b) { return Number(a.id || 0) - Number(b.id || 0); });
    }
    if (typeof evt.id === "number" && evt.id > state.latestEventId) {
      state.latestEventId = evt.id;
    }
  }

  function normalizeChannel(entry) {
    if (!entry || typeof entry !== "object") return null;
    const base = (entry.channel && typeof entry.channel === "object") ? entry.channel : entry;
    return Object.assign({}, base, {
      env_status: entry.env_status || base.env_status || {},
      cursor: entry.cursor !== undefined ? entry.cursor : (base.cursor || null),
      recent_events: Array.isArray(entry.recent_events) ? entry.recent_events : (Array.isArray(base.recent_events) ? base.recent_events : []),
      recent_audit: Array.isArray(entry.recent_audit) ? entry.recent_audit : (Array.isArray(base.recent_audit) ? base.recent_audit : []),
      listener: entry.listener || base.listener || null,
      problems: Array.isArray(entry.problems) ? entry.problems : []
    });
  }

  function formatAuditDetail(detail) {
    if (detail === null || detail === undefined || detail === "") return "";
    if (typeof detail === "string") return detail;
    try {
      return JSON.stringify(detail);
    } catch (_err) {
      return safeStr(detail);
    }
  }

  /* The open group is not there any more: it was removed on another device or in the terminal. */
  function leaveGoneRoom(roomId) {
    state.selectedSessionId = null;
    leaveRoom();
    if (isPage("about")) closePopup();
    if (state.removingRoomId !== roomId) showToast(t("roomGone"), "warn");
  }

  function applyOrchPayload(payload) {
    if (!payload || typeof payload !== "object") return;
    const here = currentChatKey();
    if (payload.orch && typeof payload.orch === "object") state.orch = payload.orch;
    if (Array.isArray(payload.backends)) state.backends = payload.backends.slice();
    if (Array.isArray(payload.sessions)) {
      state.sessions = payload.sessions.slice();
      state.sessionsCount = state.sessions.length;
    } else if (typeof payload.sessions_count === "number") {
      state.sessionsCount = payload.sessions_count;
    }
    if (Array.isArray(payload.channels)) {
      state.channels = payload.channels.map(normalizeChannel).filter(Boolean);
      state.channelsCount = state.channels.length;
    } else if (typeof payload.channels_count === "number") {
      state.channelsCount = payload.channels_count;
    }
    if (Array.isArray(payload.rooms)) {
      state.rooms = payload.rooms.slice();
      state.roomsCount = state.rooms.length;
    } else if (typeof payload.rooms_count === "number") {
      state.roomsCount = payload.rooms_count;
    }
    if (payload.ingress_paths && typeof payload.ingress_paths === "object") {
      state.ingressPaths = {
        slack: safeStr(payload.ingress_paths.slack || state.ingressPaths.slack),
        discord: safeStr(payload.ingress_paths.discord || state.ingressPaths.discord)
      };
    }
    if (payload.team) applyTeamLive(payload.team);
    if (here.indexOf("room:") === 0 && Array.isArray(payload.rooms) && !getRoomById(here.slice(5))) leaveGoneRoom(here.slice(5));
    if (state.selectedSessionId && !getSessionById(state.selectedSessionId) && Array.isArray(payload.sessions)) {
      state.selectedSessionId = null;
      leaveRoom();
    }
  }

  function applySnapshot(payload, replaceTasks) {
    if (!payload || typeof payload !== "object") return;
    if (Array.isArray(payload.bots)) setBots(payload.bots);
    if (typeof payload.active_bot === "string") state.activeBot = payload.active_bot;
    if (typeof payload.is_owner === "boolean" && payload.is_owner !== state.isOwner) {
      state.isOwner = payload.is_owner;
      applyAriaLabels();
      lockPage();
    }
    if (payload.router && typeof payload.router === "object") state.router = payload.router;
    if (payload.executor && typeof payload.executor === "object") state.executor = payload.executor;
    if (Array.isArray(payload.thinking_levels) && payload.thinking_levels.length > 0) {
      state.thinkingLevels = payload.thinking_levels.slice();
    }
    if (Array.isArray(payload.profiles) && payload.profiles.length > 0) {
      state.profiles = payload.profiles.slice();
    }
    if (typeof payload.schema_version === "number") state.schemaVersion = payload.schema_version;
    if (typeof payload.csrf_token === "string" && payload.csrf_token) state.csrfToken = payload.csrf_token;
    if (payload.evolve && typeof payload.evolve === "object") {
      if (!state.selectedBot || !payload.evolve.bot || payload.evolve.bot === state.selectedBot) {
        state.evolve = payload.evolve;
        state.lastEvolveAt = Date.now();
      }
    }
    if (typeof payload.latest_event_id === "number" && payload.latest_event_id > state.latestEventId) {
      state.latestEventId = payload.latest_event_id;
    }
    if (Array.isArray(payload.tasks)) {
      state.hasTasksSnapshot = true;
      if (replaceTasks) state.tasksById.clear();
      for (let i = 0; i < payload.tasks.length; i += 1) {
        upsertTask(payload.tasks[i], true);
      }
      pruneTerminalTasks();
    }
    if (payload.counts) applyCounts(payload.counts);
    else if (Array.isArray(payload.tasks)) applyCounts(null);

    if (Array.isArray(payload.sessions) || Array.isArray(payload.channels) || Array.isArray(payload.rooms)) {
      state.lastOrchAt = Date.now();
    }
    applyOrchPayload(payload);

    const validSelected = state.bots.some(function (b) { return b.slug === state.selectedBot; });
    if (!validSelected) {
      let next = state.bots.length > 0 ? state.bots[0].slug : "";
      if (state.activeBot && state.bots.some(function (b) { return b.slug === state.activeBot; })) next = state.activeBot;
      // A bot removed by the CLI or another tab must not leave its session open or the stream on it.
      if (state.selectedBot && next) switchBot(next, false);
      else state.selectedBot = next;
    }
    updateExecutorUi();
    syncSelectors();
    syncFormOptions();
    scheduleRender({
      sidebar: true,
      topbar: true,
      sessions: true,
      channels: true,
      chat: true,
      tasks: true,
      detail: isPage("details"),
      jev: true,
      skills: true,
      ontology: true,
      cua: true,
      team: true
    });
  }

