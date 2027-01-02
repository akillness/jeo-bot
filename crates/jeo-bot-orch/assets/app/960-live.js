  /* SSE */
  function handleSseJson(eventName, rawData) {
    let payload = null;
    try { payload = JSON.parse(rawData); } catch (_err) { return; }
    if (eventName === "snapshot") {
      // The stream of another bot brings the messages that were not loaded yet.
      if (state.snapshotBot !== state.selectedBot) { state.snapshotBot = state.selectedBot; state.readThread = ""; }
      applySnapshot(payload, true);
      if (!Array.isArray(payload.tasks) && !state.hasTasksSnapshot) loadTasksInitial();
      // The stream replays nothing written while it was down, so refetch what the snapshot leaves out.
      reloadActiveRoom();
      if (isPage("details") && state.selectedTaskId !== null) selectTask(state.selectedTaskId);
      findUnsure();
      return;
    }
    if (eventName === "task_update" || eventName === "needs_confirm") {
      if (payload.task) upsertTask(payload.task);
      if (payload.task && payload.event) appendTaskEvent(payload.task.id, payload.event);
      applyCounts(payload.counts);
      syncMascotFromTasks();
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
      loadProviders(false, { force: true });
      return;
    }
    if (eventName === "orch_update") {
      state.lastOrchAt = Date.now();
      applyOrchPayload(payload);
      syncSelectors();
      syncFormOptions();
      scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, team: true });
      reloadActiveRoom();
      return;
    }
    if (eventName === "evolve_update") {
      if (state.selectedBot && payload && payload.bot !== state.selectedBot) {
        return;
      }
      state.evolve = payload;
      state.lastEvolveAt = Date.now();
      // Work of the team says something about the check only when JEV checks.
      scheduleRender({ sidebar: true, topbar: true, chat: true, team: true, jev: true, skills: true, ontology: true, cua: true });
      return;
    }
    if (eventName === "ping") {
      // Somebody is being asked right now: that answer says more.
      if (state.sseStatus !== "live" && !net.asking) endLoss("live");
      return;
    }
    if (eventName.indexOf("agent_") === 0 || eventName === "todo_update") {
      handleAgentSseEvent(eventName, payload);
    }
  }

  function markSseActivity() {
    state.lastSseActivityAt = Date.now();
  }

  /* --- The connection: lost, why, and back again without a tap ---
     `since`: when it was lost, 0 while all is well. `why`: the reason, see setConnection(). `words`:
     what the server said, for "refused". `heard`: the last question was answered. `probed`: the first
     question went out without a pause. `openedAt`: since when the stream is open, 0 if it never was.
     `seq` and `asking`: the last question, an older one is over. `starting`: the page has not got
     anything yet. `unsure`: the messages that may have arrived. */
  const net = {
    since: 0, why: "", words: "", heard: false, attempt: 0, probed: false, seq: 0, asking: null, openTimer: null, tellTimer: null,
    giveUpTimer: null, openedAt: 0, hiddenAt: 0, starting: false, unsure: []
  };
  const GIVE_UP_MS = 10000;
  const SHORT_MS = 5000;

  function isPhoneOffline() {
    return !isLocalAddress() && navigator.onLine === false;
  }

  /* The page "status" names it while it is open. */
  function markConnection(status) {
    const changed = state.sseStatus !== status;
    state.sseStatus = status;
    if (!changed || !isPage("status")) return;
    state.dirty.page = true;
    scheduleRender({});
  }

  /* The computer cannot be reached since `since`. What the page shows stays there. */
  function loseConnection(since) {
    if (net.since === 0) {
      net.since = since || Date.now();
      const left = function (ms) { return Math.max(0, net.since + ms - Date.now()); };
      net.tellTimer = window.setTimeout(function () { if (!net.why && isUnheard()) tellWhy(isPhoneOffline() ? "offline" : "no_computer"); }, left(ANSWER_WAIT_MS));
      net.giveUpTimer = window.setTimeout(function () { if (isUnheard()) giveUpChanges(); }, left(GIVE_UP_MS));
    }
    markConnection("reconnecting");
    setConnection(net.why || "lost");
  }

  /* Nobody answers. When only the stream is refused, the computer does answer: then it is not away. */
  function isUnheard() {
    return !net.heard || Boolean(net.asking);
  }

  function tellWhy(why, words) {
    net.why = why;
    net.words = words || "";
    setConnection(why || "lost");
  }

  /* The clock starts anew, and the reason of before is old. */
  function forgetLoss() {
    window.clearTimeout(net.tellTimer);
    window.clearTimeout(net.giveUpTimer);
    net.since = 0;
    net.why = "";
    net.words = "";
  }

  /* The connection is there again, or there is nothing to connect to: "live" or "auth". */
  function endLoss(status) {
    forgetLoss();
    net.starting = false;
    if (net.asking) net.asking.abort();
    net.seq += 1;
    markConnection(status);
    setConnection("");
    dropToast(t("phoneNoAnswer"));
  }

  /* What an answer that is no answer of JeoBts says about the reason: "" as long as nobody can know. */
  function whyLost(res) {
    const words = safeStr(res.data && res.data.error);
    if (res.status === 0) return isPhoneOffline() ? "offline" : (net.why === "no_computer" || Date.now() - net.since >= ANSWER_WAIT_MS ? "no_computer" : "");
    if (res.status === 429 || words === "too_many_connections") return "";
    if (words) return "refused";
    if (res.status === 403) return "other_account";
    return res.status >= 502 && res.status <= 504 ? "no_jbs" : "refused";
  }

  /* After 1, 2, 4 and 8 seconds, then every 15. */
  function scheduleSseReconnect() {
    if (state.sseRetryTimer !== null) return;
    const wait = Math.min(SSE_MAX_BACKOFF_MS, SSE_BASE_BACKOFF_MS * Math.pow(2, net.attempt));
    net.attempt += 1;
    state.sseRetryTimer = window.setTimeout(function () {
      state.sseRetryTimer = null;
      if (state.authenticated) probeStateAfterSseError();
      else if (net.starting) bootstrapSession();
    }, wait);
  }

  /* Asks for everything, and takes the reason out of an answer that is none. Null: a newer question
     is on its way, or the session is over. */
  async function askState() {
    if (net.asking) net.asking.abort();
    net.asking = new AbortController();
    net.seq += 1;
    const seq = net.seq;
    const askedAt = Date.now();
    const res = await apiFetch("/api/ui/state", { stop: net.asking });
    if (seq !== net.seq) return null;
    net.asking = null;
    net.heard = res.status !== 0;
    if (res.ok || res.status === 401) return res;
    loseConnection(askedAt);
    tellWhy(whyLost(res), extractErrMsg(res.data, res.status));
    scheduleSseReconnect();
    return null;
  }

  /* Who is there, and since when not? The stream is opened again as soon as somebody answers. */
  async function probeStateAfterSseError() {
    const res = await askState();
    if (!res || !state.authenticated) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (res.data) applySnapshot(res.data, false);
    if (!state.hasTasksSnapshot) loadTasksInitial();
    connectSse();
  }

  /* A change waits for its answer longer than usual, or got none. */
  function checkConnection(stop) {
    if (stop && net.since !== 0 && Date.now() - net.since >= GIVE_UP_MS) { stop.abort(); return; }
    if (!state.authenticated || net.since !== 0 || net.asking) return;
    // The stream may be dead without knowing it. Until somebody answers it counts as lost.
    loseConnection();
    askState().then(function (res) {
      if (!res) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (state.sseSource && net.openTimer === null) endLoss("live");
      else connectSse();
      findUnsure();
    });
  }

  /* Only a stream that has lasted lets the pauses begin anew: one that ends as soon as it is open must
     not be asked for in a loop. True: it was such a short one. */
  function endStream() {
    const lasted = net.openedAt === 0 ? 0 : Date.now() - net.openedAt;
    const isShort = net.openedAt !== 0 && lasted < SHORT_MS;
    if (lasted >= SHORT_MS) Object.assign(net, { attempt: 0, probed: false, heard: false });
    net.openedAt = 0;
    closeSse();
    return isShort;
  }

  /* Opens a new stream. Until it is there the connection counts as lost, but nobody sees that in the
     first two seconds. */
  function connectSse() {
    endStream();
    if (!state.authenticated) return;
    forgetLoss();
    loseConnection();
    const sseUrl = state.selectedBot
      ? ("/api/ui/events?bot=" + encodeURIComponent(state.selectedBot))
      : "/api/ui/events";
    const source = new EventSource(sseUrl);
    state.sseSource = source;
    markSseActivity();
    // A computer that sleeps gives no error.
    net.openTimer = window.setTimeout(function () { onSseLost(source); }, ANSWER_WAIT_MS);

    state.sseWatchdogTimer = window.setInterval(function () {
      if (state.sseSource === source && Date.now() - state.lastSseActivityAt > SSE_WATCHDOG_MS) connectSse();
    }, Math.min(10000, Math.floor(SSE_WATCHDOG_MS / 3)));

    source.addEventListener("open", function () {
      if (state.sseSource !== source) return;
      window.clearTimeout(net.openTimer);
      net.openTimer = null;
      net.openedAt = Date.now();
      markSseActivity();
      endOldMessages(net.since);
      endLoss("live");
    });

    ["snapshot", "task_update", "needs_confirm", "bot_update", "orch_update", "evolve_update", "ping",
      "agent_step_started", "agent_step_progress", "agent_tool_call", "agent_blocked", "agent_recovery_applied",
      "agent_heartbeat", "agent_completed", "todo_update"].forEach(function (evtName) {
      source.addEventListener(evtName, function (e) {
        if (state.sseSource !== source) return;
        markSseActivity();
        if (typeof e.data === "string") handleSseJson(evtName, e.data);
      });
    });

    source.addEventListener("error", function () { onSseLost(source); });
  }

  function onSseLost(source) {
    if (state.sseSource !== source) return;
    const isShort = endStream();
    loseConnection();
    // Once without a pause.
    if (net.probed || isShort) { scheduleSseReconnect(); return; }
    net.probed = true;
    probeStateAfterSseError();
  }

  /* "Try now", the network is back, or the page is seen again: at once, without waiting for the next try. */
  function connectNow() {
    Object.assign(net, { attempt: 0, probed: false, heard: false });
    if (!isPhoneOffline()) dropToast(deviceText("phoneNoNet"));
    if (state.authenticated) connectSse();
    else if (net.starting) { forgetLoss(); bootstrapSession(); }
  }

  function bindConnection() {
    window.addEventListener("online", connectNow);
    window.addEventListener("offline", function () {
      if (!isPhoneOffline() || (!state.authenticated && !net.starting)) return;
      closeSse();
      if (state.authenticated) loseConnection();
      tellWhy("offline");
      scheduleSseReconnect();
    });
    document.addEventListener("visibilitychange", function () {
      if (document.visibilityState !== "visible") { net.hiddenAt = Date.now(); return; }
      // A stream that died meanwhile says nothing about it.
      if (Date.now() - net.hiddenAt >= SHORT_MS || net.since !== 0 || net.starting) connectNow();
    });
    window.addEventListener("pageshow", function (e) { if (e.persisted) connectNow(); });
  }

  /* --- A message whose answer never came ---
     Nobody knows whether it has arrived, and a task that runs twice is worse than one that waits. So it
     is never sent again by itself: its text stays in the field until it is found in the conversation. */
  function sentMessage(path, body) {
    const room = /\/rooms\/([^/]+)\/post$/.exec(path);
    const session = /\/sessions\/([^/]+)\/dispatch$/.exec(path);
    const id = session ? decodeURIComponent(session[1]) : safeStr(body.session_id);
    const posts = state.activeRoomDetail ? state.activeRoomDetail.messages || [] : [];
    return {
      key: room ? chatKey("room", decodeURIComponent(room[1])) : (id || (body.bot ? chatKey("bot", body.bot) : state.draftKey)),
      text: safeStr(body.prompt || body.text || body.request).trim(),
      // What the page knew before. Numbers, because the clocks of two devices differ.
      task: Math.max(0, ...state.tasksById.keys()),
      runs: new Set(teamRunList().map(function (run) { return run.id; })),
      post: Math.max(0, ...posts.map(function (post) { return Number(post.sequence || 0); }))
    };
  }

  /* A message that went out before the connection broke may never get its answer. */
  function endOldMessages(since) {
    openChanges.forEach(function (change, stop) {
      if (change.message && change.at < since) window.setTimeout(function () { stop.abort(); }, 2 * ANSWER_WAIT_MS);
    });
  }

  function keepUnsure(message) {
    net.unsure = net.unsure.concat(message);
    setSendNote(message.key, "phoneMaybeSent");
  }

  /* The server shows a message a little otherwise than it was typed: addresses and folders are masked,
     and a very long one is cut. */
  const CUT_TEXT_CHARS = 1000;
  function isSameText(shown, typed) {
    const seen = safeStr(shown).trim();
    if (seen === typed || (seen.length >= CUT_TEXT_CHARS && typed.indexOf(seen) === 0)) return true;
    const words = seen.split(/\s+/);
    const own = typed.split(/\s+/);
    const isCut = seen.length >= CUT_TEXT_CHARS && words.length < own.length;
    return (isCut || words.length === own.length) && words.every(function (word, i) {
      return word === own[i] || (/[*~\[]/.test(word) && /[@\/\\]/.test(own[i])) || (isCut && i === words.length - 1 && own[i].indexOf(word) === 0);
    });
  }

  /* Is there a message with this text now that was not there before? True, false, or null: not loaded. */
  async function hasArrived(message) {
    if (message.key.indexOf("room:") === 0) {
      const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(message.key.slice(5)));
      if (!res.ok || !Array.isArray(res.data.messages)) return null;
      return res.data.messages.some(function (post) { return Number(post.sequence || 0) > message.post && isSameText(post.text, message.text); });
    }
    const history = await loadConversation(message.key);
    if (!history || history.state !== "ready") return null;
    return Array.from(history.tasks.values()).some(function (task) { return task.id > message.task && isSameText(task.prompt, message.text); })
      || Array.from(history.runs.values()).some(function (run) { return !message.runs.has(run.id) && isSameText(run.request, message.text); });
  }

  /* Each message is looked for in its own conversation. The warning goes when all of them are there. */
  async function findUnsure() {
    if (net.unsure.length === 0) return;
    await Promise.all(net.unsure.map(async function (message) {
      const arrived = await hasArrived(message);
      if (arrived === null || net.unsure.indexOf(message) < 0) return;
      net.unsure = net.unsure.filter(function (other) { return other !== message; });
      if (!arrived) return;
      setSendNote(message.key, "");
      // Meanwhile something else may have been typed.
      const typed = safeStr(state.draftKey === message.key ? dom.promptInput.value : draftOf(message.key).text);
      if (typed.trim() === message.text) clearSent(message.key, typed);
    }));
  }

  /* Takes a short message away, also one that waits for its turn. */
  function dropToast(text) {
    laterErrors = laterErrors.filter(function (later) { return later !== text; });
    Array.from(dom.toastContainer.children).forEach(function (toast) {
      if (toast.firstChild && toast.firstChild.textContent === text) endToast(toast);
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
    if (res.data) applyCounts(res.data.counts);
    renderAll(true);
    return true;
  }

  /* The start of the page, and again after signing in. Without an answer it goes on trying. */
  async function bootstrapSession() {
    state.hasTasksSnapshot = false;
    net.starting = true;
    if (state.sseRetryTimer !== null) { window.clearTimeout(state.sseRetryTimer); state.sseRetryTimer = null; }
    loseConnection();
    const hadToken = Boolean(readCsrfToken());
    if (!hadToken) {
      endLoss("auth");
      askToSignIn(false);
      return;
    }
    const res = await askState();
    if (!res) return;
    // A cookie without a token for changes is of no use either.
    if (res.status === 401 || !readCsrfToken()) {
      endLoss("auth");
      askToSignIn(hadToken);
      return;
    }
    net.starting = false;
    hideAuthOverlay();
    applySnapshot(res.data, false);
    // The answer may have been the last one of this session.
    if (!state.authenticated) return;
    connectSse();
    loadProviders(false);
    openFirstPlace();
    // So that the settings and the page of the team are complete when they are opened.
    loadTeam();
    loadTodos();
    loadSuperagentData();
    syncMascotFromTasks();
    if (isPage("hosting") || isPage("channels")) loadHosting();
    if (state.sessionFilter === "archived") loadArchivedSessions();
  }
