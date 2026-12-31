  /* --- What was said before, and what is being typed --- */
  const STORAGE_DRAFTS_KEY = "jeo_ui_drafts";
  const HISTORIES_KEPT = 5;
  const HISTORY_PAGE = 50;
  const HISTORY_AGAIN_MS = 10000;
  const HISTORY_WAIT_MS = 8000;

  /* The conversations that were opened last, whole as the server gave them: chat key -> store. Never in
     `state.tasksById` or `teamUi.runs`: every new live connection empties the first, and both drop what
     is old. */
  state.histories = new Map();
  // The runs that came with a conversation: their request, answer and error are whole.
  const wholeRuns = new WeakSet();

  function taskById(id) {
    const live = state.tasksById.get(id) || state.tasksById.get(Number(id));
    if (live) return live;
    const stores = state.histories ? Array.from(state.histories.values()) : [];
    const store = stores.find(function (item) { return item.tasks.has(Number(id)); });
    return store ? store.tasks.get(Number(id)) : null;
  }

  function runById(id) {
    const live = teamRunList().find(function (run) { return run.id === id; }) || null;
    const stores = state.histories ? Array.from(state.histories.values()) : [];
    const store = stores.find(function (item) { return item.runs.has(id); });
    return store ? newerRun(live, store.runs.get(id)) : live;
  }

  /* The newer one of the same run. In the list of the team a long text is cut, in a conversation the
     answer is whole. */
  function newerRun(live, stored) {
    if (!live || !stored) return live || stored;
    if (runStamp(stored) !== runStamp(live)) return runStamp(stored) > runStamp(live) ? stored : live;
    return live.cut && isSameStep(live, stored) ? stored : live;
  }

  function hasWholeTexts(run) {
    return !run.cut || wholeRuns.has(run) || [run.request, run.result, run.error].every(function (text) { return safeStr(text).length < 2000; });
  }

  /* The messages of a conversation. `tasks` and `runs` are Maps by id; the tasks of a run are only in
     the run. `more`: the server has older ones, from `next` on. `state`: "loading", "ready" or "failed". */
  function historyOf(key) {
    const byIdOf = function (items) {
      return new Map(items.filter(function (item) {
        return key.indexOf("bot:") === 0
          ? !item.session_id && "bot:" + (item.bot_slug || item.host_slug) === key
          : String(item.session_id || "") === key;
      }).map(function (item) { return [item.id, item]; }));
    };
    const tasks = byIdOf(Array.from(state.tasksById.values()).filter(function (task) { return !isTeamTask(task); }));
    const runs = byIdOf(teamRunList());
    const store = state.histories ? state.histories.get(key) : null;
    if (!store) return { tasks: tasks, runs: runs, more: false, next: "", state: "ready" };
    takeLive(store, tasks, runs);
    return { tasks: store.tasks, runs: store.runs, more: store.more, next: store.next, state: store.state };
  }

  /* What came in live belongs to the stored conversation as well, and is newer. Something older than the
     first loaded message waits for "Older messages": between the two there may be a gap. */
  function takeLive(store, tasks, runs) {
    const from = store.more ? store.next.split("~")[0] : "";
    const take = function (item, isOpen) {
      if (item.created_at < from && !isOpen) return false;
      if (store.source === state.sseSource && item.created_at > store.seenTo) store.seenTo = item.created_at;
      return true;
    };
    tasks.forEach(function (task) {
      if (take(task, !isTerminalState(task.state))) store.tasks.set(task.id, task);
    });
    runs.forEach(function (run) {
      if (take(run, isRunOpen(run))) store.runs.set(run.id, newerRun(run, store.runs.get(run.id)));
    });
  }

  /* A group loads its messages by itself, and a new conversation has none. */
  function hasHistory(key) {
    return key.indexOf("bot:") === 0 || key.indexOf("sess-") === 0;
  }

  /* The conversation that is open. It is asked for once, and again after every new live connection: the
     stream does not repeat what happened while it was down. */
  function openHistory(key) {
    if (!hasHistory(key) || !state.authenticated) return;
    const store = state.histories.get(key);
    if (store) {
      state.histories.delete(key);
      state.histories.set(key, store);
      const missed = state.sseSource && store.source !== state.sseSource;
      if (store.asked || !missed || Date.now() < store.notBefore) return;
    }
    loadConversation(key);
  }

  function historyPath(key, before) {
    return "/api/ui/tasks?conversation=" + encodeURIComponent(key) + "&limit=" + HISTORY_PAGE +
      (before ? "&before=" + encodeURIComponent(before) : "");
  }

  /* Load the newest messages of a conversation. A second call shares the request that is on its way. */
  function loadConversation(key) {
    if (!hasHistory(key)) return Promise.resolve(historyOf(key));
    let store = state.histories.get(key);
    if (!store) {
      store = {
        tasks: new Map(), runs: new Map(), more: false, next: "", state: "loading",
        older: "", asked: null, source: null, seenTo: "", notBefore: 0, blocks: false
      };
      state.histories.set(key, store);
      if (state.histories.size > HISTORIES_KEPT) state.histories.delete(state.histories.keys().next().value);
    }
    if (!store.asked) store.asked = askNewest(key, store);
    return store.asked;
  }

  async function askNewest(key, store) {
    const res = await apiFetch(historyPath(key, ""));
    store.asked = null;
    // Signed out, or five other conversations were opened since.
    if (state.histories.get(key) !== store) return historyOf(key);
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return historyOf(key); }
    const first = store.state !== "ready";
    if (res.ok && res.data && Array.isArray(res.data.tasks)) {
      res.data.runs.forEach(function (run) { wholeRuns.add(run); });
      putNewest(store, res.data);
      store.state = "ready";
      store.blocks = false;
      store.source = state.sseSource;
    } else {
      if (first) store.state = "failed";
      store.source = null;
      store.notBefore = Date.now() + HISTORY_AGAIN_MS;
      window.setTimeout(function () { showHistory(key, false); }, HISTORY_AGAIN_MS + 100);
      await loadLastOf(key, store);
    }
    showHistory(key, first);
    return historyOf(key);
  }

  /* `page` is the newest page. What was loaded before stays, if nothing can be missing between the two. */
  function putNewest(store, page) {
    const items = page.tasks.concat(page.runs);
    const times = items.map(function (item) { return item.created_at; }).sort();
    const goesOn = page.more && store.seenTo && times[0] <= store.seenTo;
    if (!goesOn) {
      store.tasks = new Map();
      store.runs = new Map();
      store.more = Boolean(page.more);
      store.next = safeStr(page.next);
    }
    page.tasks.forEach(function (task) { store.tasks.set(task.id, task); });
    page.runs.forEach(function (run) { store.runs.set(run.id, newerRun(store.runs.get(run.id), run)); });
    if (times.length > 0) store.seenTo = times[times.length - 1];
  }

  /* Without the old messages: at least the last one, so that an answer can go on from it. */
  async function loadLastOf(key, store) {
    const sess = getSessionById(key);
    const id = sess ? Number(sess.last_task_id || 0) : 0;
    if (!id || taskById(id)) return;
    const res = await apiFetch("/api/ui/tasks/" + id);
    if (res.ok && res.data && res.data.task && !isTeamTask(res.data.task)) store.tasks.set(id, res.data.task);
  }

  /* Messages that were loaded later are not news: a screen reader does not read them. */
  function showHistory(key, quiet) {
    if (currentChatKey() !== key) return;
    if (quiet) hushThread();
    markDirty({ chat: true, topbar: true });
    flushRender();
  }

  /* Load the messages before the ones that are shown. */
  async function loadOlder(key) {
    const store = state.histories.get(key);
    if (!store || !store.more || store.older === "loading") return historyOf(key);
    const from = store.next;
    store.older = "loading";
    showHistory(key, false);
    const res = await apiFetch(historyPath(key, from));
    store.older = "";
    // Meanwhile the conversation was loaded again, from another place on.
    if (state.histories.get(key) !== store || store.next !== from) return historyOf(key);
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return historyOf(key); }
    if (res.ok && res.data && Array.isArray(res.data.tasks)) {
      res.data.tasks.forEach(function (task) { if (!store.tasks.has(task.id)) store.tasks.set(task.id, task); });
      res.data.runs.forEach(function (run) { wholeRuns.add(run); store.runs.set(run.id, newerRun(store.runs.get(run.id), run)); });
      store.more = Boolean(res.data.more);
      store.next = safeStr(res.data.next);
    } else store.older = "failed";
    showHistory(key, true);
    return historyOf(key);
  }

  /* The button above the messages. `cut`: the owner has hidden what comes before. */
  function renderHistory(cut) {
    const key = currentChatKey();
    const store = state.histories.get(key);
    const failed = Boolean(store) && (store.state === "failed" || store.older === "failed");
    const loading = Boolean(store) && (store.older === "loading" || (failed && Boolean(store.asked)));
    // Without any message the empty conversation says that it could not be loaded.
    const open = Boolean(store) && !cut && (store.more || (failed && store.tasks.size + store.runs.size > 0));
    const hadFocus = document.activeElement === dom.olderBtn;
    dom.olderBtn.hidden = !open;
    const first = hadFocus && !open ? dom.threadList.querySelector(".msg-more") : null;
    if (first) first.focus({ preventScroll: true });
    const text = loading ? t("loading") : (failed ? t("olderFailed") + " " + t("tryAgain") : t("older"));
    if (dom.olderBtn.textContent !== text) dom.olderBtn.textContent = text;
    dom.olderBtn.setAttribute("aria-busy", String(loading));
  }

  function tryHistoryAgain(key) {
    const store = state.histories.get(key);
    if (!store || store.state === "ready") { loadOlder(key); return; }
    if (store.tasks.size + store.runs.size === 0) store.state = "loading";
    loadConversation(key);
    showHistory(key, false);
  }

  /* Before a message goes out: without the old messages the bot would answer as if nothing had been
     said. Waits a few seconds for them. False: do not send, the line above the field says why. */
  async function conversationReady(key) {
    const known = state.histories.get(key);
    if (!hasHistory(key) || (known && known.state === "ready") || state.parentCleared || state.replyParentId !== null) return true;
    await Promise.race([loadConversation(key), new Promise(function (done) { window.setTimeout(done, HISTORY_WAIT_MS); })]);
    const store = state.histories.get(key);
    const ready = !store || store.state === "ready" || resolveComposerParentId() !== null;
    if (store) store.blocks = !ready;
    scheduleRender({ topbar: true, chat: true });
    return ready;
  }

  /* The server does not have this task any more. */
  function dropStoredTask(taskId) {
    state.histories.forEach(function (store) { store.tasks.delete(Number(taskId)); });
  }

  /* --- What you typed: one text for each chat. Messages and answers are never kept here. --- */
  function readDrafts() {
    try {
      const all = JSON.parse(window.sessionStorage.getItem(STORAGE_DRAFTS_KEY) || "{}");
      return all && typeof all === "object" ? all : {};
    } catch (_err) {
      return {};
    }
  }

  function draftOf(key) {
    const draft = readDrafts()[key];
    return draft && typeof draft === "object" ? draft : { text: "" };
  }

  function keepDraft(key, change) {
    if (!key) return;
    const all = readDrafts();
    const next = Object.assign({ text: "" }, all[key], change);
    delete all[key];
    if (Object.keys(next).some(function (name) { return Boolean(next[name]); })) all[key] = next;
    try { window.sessionStorage.setItem(STORAGE_DRAFTS_KEY, JSON.stringify(all)); } catch (_err) { /* no room, or not allowed */ }
  }

  /* Another chat is open: its text goes into the field. */
  function syncDraft() {
    const key = currentChatKey();
    if (key === state.draftKey) return;
    state.draftKey = key;
    dom.promptInput.value = safeStr(draftOf(key).text);
    fitPromptInput();
  }

  function setPromptText(text) {
    dom.promptInput.value = text;
    keepDraft(state.draftKey, { text: text });
    fitPromptInput();
  }

  /* One line, and more while writing. Most browsers do it by themselves with `field-sizing`. */
  function fitPromptInput() {
    if (window.CSS && CSS.supports && CSS.supports("field-sizing", "content")) return;
    const field = dom.promptInput;
    // The hint says who sees the answer. On a phone it may need a second line.
    const hint = field.value || !isNarrow() ? 0 : Array.from(safeStr(field.placeholder)).reduce(function (width, c) {
      return width + (c > "\u1100" ? 15 : 8);
    }, 36);
    field.rows = hint > field.clientWidth && field.clientWidth > 0 ? 2 : Math.min(6, Math.max(1, field.value.split("\n").length));
  }

  function clearHistory() {
    state.histories.clear();
    state.draftKey = "";
    dom.promptInput.value = "";
    try { window.sessionStorage.removeItem(STORAGE_DRAFTS_KEY); } catch (_err) { /* nothing was kept */ }
  }

  function bindHistory() {
    dom.olderBtn.addEventListener("click", function () { tryHistoryAgain(currentChatKey()); });
    dom.promptInput.addEventListener("input", function () {
      keepDraft(state.draftKey, { text: dom.promptInput.value });
      fitPromptInput();
    });
  }
