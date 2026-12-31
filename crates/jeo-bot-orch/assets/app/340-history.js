  /* --- What was said before, and what is being typed --- */
  const STORAGE_DRAFTS_KEY = "jeo_ui_drafts";

  function taskById(id) {
    return state.tasksById.get(id) || state.tasksById.get(Number(id)) || null;
  }

  /* The messages of a conversation. For now these are the ones that are loaded: the newest 150 tasks
     of all bots and the runs of the team. `tasks` and `runs` are Maps by id; the tasks of a run are
     only in the run. `more`: the server has older ones, from `next` on.
     `state`: "loading", "ready" or "failed". */
  function historyOf(key) {
    const byIdOf = function (items) {
      return new Map(items.filter(function (item) {
        return key.indexOf("bot:") === 0
          ? !item.session_id && "bot:" + (item.bot_slug || item.host_slug) === key
          : String(item.session_id || "") === key;
      }).map(function (item) { return [item.id, item]; }));
    };
    return {
      tasks: byIdOf(Array.from(state.tasksById.values()).filter(function (task) { return !isTeamTask(task); })),
      runs: byIdOf(teamRunList()),
      more: false,
      next: "",
      state: "ready"
    };
  }

  /* Load the newest messages of a conversation. */
  function loadConversation(key) {
    return Promise.resolve(historyOf(key));
  }

  /* Load the messages before the ones that are shown. */
  function loadOlder(key) {
    return Promise.resolve(historyOf(key));
  }

  function renderHistory() {
    dom.olderBtn.hidden = !historyOf(currentChatKey()).more;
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
    state.draftKey = "";
    dom.promptInput.value = "";
    try { window.sessionStorage.removeItem(STORAGE_DRAFTS_KEY); } catch (_err) { /* nothing was kept */ }
  }

  function bindHistory() {
    dom.olderBtn.addEventListener("click", function () { loadOlder(currentChatKey()); });
    dom.promptInput.addEventListener("input", function () {
      keepDraft(state.draftKey, { text: dom.promptInput.value });
      fitPromptInput();
    });
  }
