  /* SSE */
  function handleSseJson(eventName, rawData) {
    let payload = null;
    try { payload = JSON.parse(rawData); } catch (_err) { return; }
    if (eventName === "snapshot") {
      applySnapshot(payload, true);
      if (!Array.isArray(payload.tasks) && !state.hasTasksSnapshot) loadTasksInitial();
      // The stream replays nothing written while it was down, so refetch what the snapshot leaves out.
      if (state.activeView === "chat") reloadActiveRoom();
      if (state.inspectorOpen && state.selectedTaskId !== null) selectTask(state.selectedTaskId);
      return;
    }
    if (eventName === "task_update" || eventName === "needs_confirm") {
      if (payload.task) upsertTask(payload.task);
      if (payload.task && payload.event) appendTaskEvent(payload.task.id, payload.event);
      if (payload.counts) applyCounts(payload.counts);
      else applyCounts(null);
      if (eventName === "needs_confirm" && payload.task && !state.notifiedConfirmIds.has(payload.task.id)) {
        state.notifiedConfirmIds.add(payload.task.id);
        showToast(t("toastNeedsConfirm") + payload.task.id, "warn");
      }
      scheduleRender({
        sidebar: true,
        topbar: true,
        sessions: true,
        chat: true,
        tasks: true,
        team: true,
        detail: Boolean(payload.task && payload.task.id === state.selectedTaskId)
      });
      return;
    }
    if (eventName === "bot_update") {
      applySnapshot(payload, false);
      state.providersStale = true;
      if (state.activeView === "jev" || state.activeView === "chat") loadProviders(false, { force: true });
      return;
    }
    if (eventName === "orch_update") {
      state.lastOrchAt = Date.now();
      applyOrchPayload(payload);
      syncSelectors();
      syncFormOptions();
      scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, team: true });
      if (state.activeView === "chat") reloadActiveRoom();
      return;
    }
    if (eventName === "evolve_update") {
      if (state.selectedBot && payload && payload.bot !== state.selectedBot) {
        return;
      }
      state.evolve = payload;
      state.lastEvolveAt = Date.now();
      scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
      return;
    }
    if (eventName === "ping") {
      if (state.sseStatus !== "live") updateSseBadge("live");
    }
  }

  function markSseActivity() {
    state.lastSseActivityAt = Date.now();
  }

  function scheduleSseReconnect() {
    if (!state.authenticated || state.sseForbidden || state.sseRetryTimer !== null) return;
    const exp = Math.min(SSE_MAX_BACKOFF_MS, SSE_BASE_BACKOFF_MS * Math.pow(2, state.sseAttempt));
    const jitter = Math.floor(Math.random() * 400);
    state.sseAttempt += 1;
    state.sseRetryTimer = window.setTimeout(function () {
      state.sseRetryTimer = null;
      if (state.authenticated && !state.sseForbidden) connectSse();
    }, exp + jitter);
  }

  async function probeStateAfterSseError() {
    if (state.sseProbing || !state.authenticated) return;
    state.sseProbing = true;
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (res.status === 403) {
        closeSse();
        updateSseBadge("disconnected");
        if (!state.sseForbidden) {
          state.sseForbidden = true;
          showToast(extractErrMsg(res.data, 403), "error");
        }
        return;
      }
      if (res.ok && res.data) applySnapshot(res.data, false);
      if (!state.hasTasksSnapshot) loadTasksInitial();
      scheduleSseReconnect();
    } catch (_err) {
      scheduleSseReconnect();
    } finally {
      state.sseProbing = false;
    }
  }

  function connectSse() {
    closeSse();
    if (!state.authenticated || state.sseForbidden) return;
    updateSseBadge(state.sseAttempt > 0 ? "reconnecting" : "connecting");
    const sseUrl = state.selectedBot
      ? ("/api/ui/events?bot=" + encodeURIComponent(state.selectedBot))
      : "/api/ui/events";
    const source = new EventSource(sseUrl);
    state.sseSource = source;
    markSseActivity();

    state.sseWatchdogTimer = window.setInterval(function () {
      if (!state.authenticated || state.sseForbidden) {
        closeSse();
        return;
      }
      if (state.sseSource === source && Date.now() - state.lastSseActivityAt > SSE_WATCHDOG_MS) {
        state.sseAttempt = 0;
        connectSse();
      }
    }, Math.min(10000, Math.floor(SSE_WATCHDOG_MS / 3)));

    source.addEventListener("open", function () {
      if (state.sseSource !== source) return;
      state.sseAttempt = 0;
      markSseActivity();
      updateSseBadge("live");
    });

    ["snapshot", "task_update", "needs_confirm", "bot_update", "orch_update", "evolve_update", "ping"].forEach(function (evtName) {
      source.addEventListener(evtName, function (e) {
        if (state.sseSource !== source) return;
        markSseActivity();
        if (typeof e.data === "string") handleSseJson(evtName, e.data);
      });
    });

    source.addEventListener("error", function () {
      if (state.sseSource !== source) return;
      closeSse();
      updateSseBadge("reconnecting");
      probeStateAfterSseError();
    });
  }

  async function loadTasksInitial() {
    const res = await apiFetch("/api/ui/tasks?limit=150");
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return true; }
    if (res.data && Array.isArray(res.data.tasks)) {
      state.hasTasksSnapshot = true;
      state.tasksById.clear();
      for (let i = 0; i < res.data.tasks.length; i += 1) upsertTask(res.data.tasks[i], true);
      pruneTerminalTasks();
    }
    if (res.data && res.data.counts) applyCounts(res.data.counts);
    renderAll(true);
    return true;
  }

  async function bootstrapSession() {
    state.hasTasksSnapshot = false;
    updateSseBadge("connecting");
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) { showAuthOverlay(""); return; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); updateSseBadge("disconnected"); return; }
      // The cookie is valid but this browser has no token for changes.
      if (!readCsrfToken()) { showAuthOverlay(""); return; }
      hideAuthOverlay();
      applySnapshot(res.data, false);
      if (state.authenticated) {
        connectSse();
        loadProviders(false);
        if (state.activeView === "jev" || state.activeView === "channels") loadHosting();
        if (state.sessionFilter === "archived") loadArchivedSessions();
      }
    } catch (_err) {
      updateSseBadge("disconnected");
      showToast(t("toastLoadFailed"), "error");
    }
  }

