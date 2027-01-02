  function updateBotConfig(patch) {
    const bot = getSelectedBotObj();
    if (!bot) return Promise.resolve(false);
    const targetSlug = bot.slug;
    const run = async function () {
      const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(targetSlug) + "/config", { method: "POST", body: patch });
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); syncSelectors(); return false; }
      const data = res.data || {};
      if (data.bot && typeof data.bot === "object") {
        for (let i = 0; i < state.bots.length; i += 1) {
          if (state.bots[i].slug === targetSlug) { state.bots[i] = data.bot; break; }
        }
      } else {
        for (let i = 0; i < state.bots.length; i += 1) {
          if (state.bots[i].slug === targetSlug) {
            if (data.execution_mode !== undefined) state.bots[i].execution_mode = data.execution_mode;
            if (data.effective_thinking !== undefined) state.bots[i].effective_thinking = data.effective_thinking;
            if (data.thinking_source !== undefined) state.bots[i].thinking_source = data.thinking_source;
            if (patch.thinking !== undefined) state.bots[i].thinking = patch.thinking;
            break;
          }
        }
      }
      state.modeSelectSig = "";
      state.thinkingSelectSig = "";
      syncSelectors();
      renderSidebar();
      renderTopbar();
      showToast(t("toastConfigUpdated"), "success");
      if (patch.mode !== undefined) checkChannelsOf(targetSlug);
      return true;
    };
    return queueConfigUpdate(run);
  }

  /* Model and thinking time of the menu belong to the conversation. The bot stays as it is set. */
  function updateComposerConfig(patch) {
    const sess = getActiveSession();
    if (!sess) {
      keepDraft(currentChatKey(), patch);
      afterOption();
      return Promise.resolve(true);
    }
    const before = {};
    Object.keys(patch).forEach(function (name) { before[name] = sess[name]; });
    Object.assign(sess, patch);
    afterOption();
    return queueConfigUpdate(async function () {
      const ok = await updateSession(sess.id, patch, true);
      if (!ok) {
        Object.assign(getSessionById(sess.id) || sess, before);
        afterOption();
      }
      return ok;
    });
  }

  /* "Always for ...": the choice of this conversation becomes the setting of its bot. Then it is
     normal here too, and nothing is left to mention. `name`: "mode" or "thinking". */
  async function keepForBot(name) {
    const key = currentChatKey();
    const value = chosenOptions()[name];
    if (!value) return;
    const own = {};
    own[name] = isAutoMode(value) ? "auto" : value;
    if (!(await updateBotConfig(own)) || currentChatKey() !== key) return;
    own[name] = null;
    await updateComposerConfig(own);
    // The button is gone.
    if (isPage("plus") && document.activeElement === document.body) (name === "mode" ? dom.modeSelect : dom.thinkingSelect).focus();
  }

  // Run config writes one at a time; submitPrompt waits for the queue to drain.
  function queueConfigUpdate(run) {
    state.pendingConfigCount += 1;
    const next = state.pendingConfigPromise.then(run, run);
    state.pendingConfigPromise = next.then(
      function () { state.pendingConfigCount = Math.max(0, state.pendingConfigCount - 1); },
      function () { state.pendingConfigCount = Math.max(0, state.pendingConfigCount - 1); }
    );
    return next;
  }

  async function resetChat() {
    const bot = getSelectedBotObj();
    if (!bot) return;
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(bot.slug) + "/reset-chat", { method: "POST", body: {} });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    bot.reset_after_task_id = res.data && res.data.reset_after_task_id !== undefined ? Number(res.data.reset_after_task_id) : 0;
    setChoices(chatKey("bot", bot.slug), { reply: null, fresh: false, after: 0 });
    markDirty({ chat: true });
    flushRender();
    showToast(t("toastChatReset"), "success");
  }

  /* --- A new conversation. Nothing is saved before its first message. --- */
  function beginChat(slug, channel) {
    state.selectedSessionId = null;
    leaveRoom();
    closeCustomPinned();
    switchBot(slug, false);
    state.newChat = { bot: slug, channel: channel };
    syncSelectors();
    markDirty({ sidebar: true, topbar: true, chat: true, forceScrollThread: true });
  }

  function startNewChat(slug) {
    if (!findBot(slug)) return;
    beginChat(slug, "");
    // Also the place of a new conversation is kept: what is typed there must be in sight after a reload.
    if (state.authenticated) safeStorageSet(STORAGE_PLACE_KEY, JSON.stringify({ key: currentChatKey() }));
    showChat(function () {
      flushRender();
      dom.promptInput.focus();
    });
  }

  /* The conversation with the bot of a channel you have not written to yet. */
  function startChannelChat(name) {
    const channel = findChannel(name);
    if (channel) beginChat(channel.bot_slug || state.selectedBot, name);
  }

  /* The first line of the message, cut at a space. */
  function titleFromText(text) {
    const line = text.trim().split("\n")[0].trim();
    if (Array.from(line).length <= 40) return line;
    const cut = Array.from(line).slice(0, 40).join("");
    return cut.lastIndexOf(" ") > 15 ? cut.slice(0, cut.lastIndexOf(" ")) : cut;
  }

  /* Stores the new conversation, and opens it. If the message then fails, the next try goes there. */
  async function saveNewChat(text) {
    const chat = state.newChat;
    const key = currentChatKey();
    const own = chosenOptions();
    const options = {};
    if (own.mode) options.mode = own.mode;
    if (own.thinking) options.thinking = own.thinking;
    let id = null;
    if (chat.channel) {
      id = await ensureChannelSession(chat.channel);
      if (id && Object.keys(options).length > 0 && !(await updateSession(id, options, true))) return false;
    } else {
      const body = Object.assign({ title: titleFromText(text), kind: "direct", bot_slug: chat.bot }, options);
      const res = await apiFetch("/api/ui/sessions", { method: "POST", body: body });
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
      if (!res.ok || !res.data || !res.data.session) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
      id = String(res.data.session.id);
      if (!getSessionById(id)) state.sessions = [res.data.session].concat(state.sessions);
    }
    if (!id) return false;
    // The list of conversations could not be loaded. Without it the message would go to another one.
    if (!getSessionById(id)) { showToast(t("networkError"), "error"); return false; }
    // Another chat may have been opened in the meantime.
    if (state.newChat !== chat) { sayNotSent(key); return false; }
    // Text and choices move with it; model and thinking time are in the conversation now.
    const draft = draftOf(key);
    keepDraft(id, { text: draft.text, folder: draft.folder, ask: draft.ask, test: draft.test });
    keepDraft(key, { text: "", mode: "", thinking: "", folder: "", ask: false, test: false });
    chosenIn.set(id, Object.assign({}, chosenIn.get(key)));
    chosenIn.delete(key);
    state.newChat = null;
    state.selectedSessionId = id;
    state.draftKey = id;
    keepPlace();
    return true;
  }

  /* --- Which answer the message follows --- */
  const HISTORY_WAIT_MS = 8000;

  function setSendNote(key, note) {
    if (note) sendNotes.set(key, note);
    else if (!sendNotes.delete(key)) return;
    if (currentChatKey() === key) syncComposerRoleUi();
  }

  /* The newest messages of a conversation must be known, or the bot would answer as if nothing had been
     said before. Resolves to: are they there? */
  async function waitForHistory(key) {
    if (historyOf(key).state === "ready") return true;
    // Most of the time they come at once, and then nobody needs to read about it.
    const slow = window.setTimeout(function () { setSendNote(key, "sendWaits"); }, 400);
    const load = async function () {
      try { await loadConversation(key); } catch (_err) { /* its state says it */ }
    };
    await Promise.race([load(), new Promise(function (late) { window.setTimeout(late, HISTORY_WAIT_MS); })]);
    window.clearTimeout(slow);
    setSendNote(key, "");
    return historyOf(key).state === "ready";
  }

  /* What to say when it did not come. Something may stand there already, that came in live. */
  function notLoaded(key) {
    const history = historyOf(key);
    return history.tasks.size + history.runs.size > 0 ? "olderFailed" : "chatFailed";
  }

  /* The newest answer, as the server knows it, or null. Only a stored conversation has one. */
  async function lastAnswer(key) {
    const sess = getSessionById(key);
    if (!sess || !sess.last_task_id) return null;
    const res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(sess.last_task_id)));
    const task = res.ok && res.data ? res.data.task || res.data : null;
    return task && task.state === "done" && !isTeamTask(task) && !isChannelTask(task) ? task.id : null;
  }

  /* The task that the next message follows: its number, null for none, undefined when nobody can say. */
  async function followedTask(key, mine) {
    if (mine.fresh) return null;
    if (mine.reply !== null || (await waitForHistory(key))) return resolveComposerParentId();
    const last = await lastAnswer(key);
    if (last !== null) return last;
    setSendNote(key, notLoaded(key));
    return undefined;
  }

  /* "Try again" above the field: loads the messages. Sending stays with the owner. */
  async function loadForSending() {
    const key = currentChatKey();
    setSendNote(key, "sendWaits");
    if (!(await waitForHistory(key))) setSendNote(key, notLoaded(key));
    markDirty({ chat: true });
    flushRender();
    // The pressed button is gone. On a phone the field would bring the keyboard up over the answers.
    if (currentChatKey() === key) (isNarrow() ? dom.plusBtn : dom.promptInput).focus();
  }

  function sayNotSent(key) {
    const chat = chatInfo(key);
    showToast(tf("sendLeft", { bot: chat && chat.bot ? botName(chat.bot) : t("fieldNobody") }), "warn");
  }

  /* --- Sending --- */
  /* A typed folder that no server could use, or "". The one that is set is shown shortened, so it is
     never looked at. */
  function typedFolderProblem(key, bot) {
    const typed = safeStr(draftOf(key).folder);
    if (typed) return /^(~?\/|~\\|\\\\|[A-Za-z]:[\\/])/.test(typed) ? "" : t("plusErrWhole");
    return defaultCodingWorkspace(bot) ? "" : t("codingWorkspaceRequired");
  }

  /* What the server says to a message it does not take. Who paused something goes on with it in About. */
  function sendErrorText(res, bot) {
    const said = safeStr(res.data && res.data.error);
    if (/^session is paused/.test(said)) return t("sendChatPaused");
    if (/^bot '.*' is paused/.test(said)) return tf(state.isOwner ? "sendBotPaused" : "sendBotPausedPhone", { bot: botName(bot) });
    return extractErrMsg(res.data, res.status);
  }

  /* Sends what stands in the field. `clicked`: with the button, not with the Enter key. */
  async function submitPrompt(clicked) {
    takeWaitingText();
    if (state.composerBusy) return;
    let key = currentChatKey();
    const mine = openChoices();
    // With the chip "Post" only the button publishes, so nothing meant for the bot lands in the channel.
    if (mine.post && !clicked) return;
    const typed = dom.promptInput.value;
    const prompt = typed.trim();
    if (!prompt) { showToast(t("toastEmptyPrompt"), "warn"); return; }
    const opened = getActiveSession();
    if (opened && opened.status === "archived") { showToast(t("sessionArchivedReadOnly"), "warn"); return; }
    if (opened && opened.status === "paused") { showToast(t("sendChatPaused"), "warn"); return; }
    const isRoom = key.indexOf("room:") === 0;
    if (!isRoom && !getSelectedBotObj()) { showToast(t("toastNoBot"), "warn"); return; }
    const folderProblem = mine.files ? typedFolderProblem(key, getSelectedBotObj()) : "";
    if (folderProblem) { showFolderError(key, folderProblem); return; }

    const dryRun = Boolean(state.executor.dry_run) || mine.test;
    let res = null;
    let newFolder = "";
    state.composerBusy = true;
    syncComposerRoleUi();
    try {
      if (isRoom) {
        if (await postRoomMessage(key.slice(5), prompt, dryRun)) clearSent(key, typed);
        return;
      }
      const isNew = Boolean(state.newChat);
      if (isNew && !(await saveNewChat(prompt))) return;
      key = currentChatKey();
      while (state.pendingConfigCount > 0) await state.pendingConfigPromise;
      // A post, a request for the team and the first message follow nothing.
      const parentId = mine.post || mine.team || isNew ? null : await followedTask(key, mine);
      if (parentId === undefined || !state.authenticated) return;
      if (currentChatKey() !== key) { sayNotSent(key); return; }
      const bot = getSelectedBotObj();
      if (!bot) { showToast(t("toastNoBot"), "warn"); return; }
      const activeSess = getActiveSession();
      const own = chosenOptions();

      if (mine.post) {
        const path = "/api/ui/sessions/" + encodeURIComponent(String(activeSess.id)) + "/dispatch";
        res = await apiFetch(path, { method: "POST", body: { prompt: prompt, action: "send", dry_run: dryRun } });
      } else if (mine.team) {
        const request = { request: prompt, dry_run: dryRun };
        if (activeSess) request.session_id = activeSess.id;
        res = await apiFetch("/api/ui/team/run", { method: "POST", body: request });
      } else if (mine.files) {
        const defaultWs = defaultCodingWorkspace(bot);
        const ws = safeStr(draftOf(key).folder) || defaultWs;
        const codePayload = { bot: bot.slug, prompt: prompt, dry_run: dryRun };
        if (activeSess) codePayload.session_id = activeSess.id;
        if (ws && ws !== defaultWs) newFolder = codePayload.workspace = ws;
        if (parentId !== null) codePayload.parent_task_id = parentId;
        if (own.thinking) codePayload.thinking = own.thinking;
        const modeVal = own.mode || safeStr(bot.execution_mode);
        if (modeVal.indexOf("agent:") === 0) {
          const rest = modeVal.slice(6);
          const slashIdx = rest.indexOf("/");
          codePayload.agent = slashIdx > 0 ? rest.slice(0, slashIdx) : rest;
          if (slashIdx > 0) codePayload.model = rest.slice(slashIdx + 1);
        }
        res = await apiFetch("/api/ui/code", { method: "POST", body: codePayload });
      } else if (!mine.post && !mine.team && !mine.files && !mine.ask && /(투두|할\s?일|\btodos?\b|스케줄|예약|매일|매주|\bschedule\b|\bcron\b|mcp\s*도구|\bmcp\b|워크스페이스\s*파일|브라우저|\bbrowser\b|화면\s*조작)/i.test(prompt)) {
        const dispatchPayload = { bot: bot.slug, prompt: prompt, dry_run: dryRun };
        if (activeSess) dispatchPayload.session_id = activeSess.id;
        setMascot("thinking", t("mascotRouting"), null);
        res = await apiFetch("/api/ui/agent/dispatch", { method: "POST", body: dispatchPayload });
      } else {
        const payload = { bot: bot.slug, prompt: prompt, dry_run: dryRun };
        if (activeSess) payload.session_id = activeSess.id;
        if (parentId !== null) payload.parent_task_id = parentId;
        // Only an answer picked by the owner keeps the team out of this message.
        payload.auto_parent = mine.reply === null;
        if (own.thinking) payload.thinking = own.thinking;
        // Without a choice nothing is sent: the bot's own mode would look like one. "Automatic" is a
        // choice when the bot has a fixed model, and it is never "auto": that is the bot's own mode.
        const modeVal = own.mode;
        if (modeVal && modeVal !== "auto") payload.mode = modeVal;
        if (mine.ask) payload.require_confirm = true;
        res = await apiFetch("/api/ui/tasks", { method: "POST", body: payload });
      }
    } finally {
      state.composerBusy = false;
      syncComposerRoleUi();
      // The button could not keep the focus while it was off.
      const lost = document.activeElement === document.body || document.activeElement === dom.sendBtn;
      if (lost && !state.page && currentChatKey() === key) dom.promptInput.focus();
    }

    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      const problem = mine.files ? folderErrorText(res, newFolder) : "";
      if (problem) showFolderError(key, problem);
      else if (!res.unsure) showToast(sendErrorText(res, chatInfo(key) ? chatInfo(key).bot : state.selectedBot), "error");
      return;
    }
    clearSent(key, typed);
    if (newFolder) keepFolder(key, newFolder);
    keepAnswer(key, mine, prompt, res.data || {});
    renderAll(true);
  }

  /* What the server says to a message that it took. */
  function keepAnswer(key, mine, prompt, data) {
    // The plan of a test stays until the next message.
    if (state.lastCodingPlan && state.lastCodingPlan.key === key) state.lastCodingPlan = null;
    const result = data.result || {};
    if (mine.post) {
      showToast(t(result.dry_run ? "channelToastDry" : "sessionToastDispatched"), result.dry_run ? "warn" : "success");
      loadOrch({ force: true });
    } else if (data.run_id && data.initial_intent) {
      setMascot("thinking", t("mascotRouting"), { kind: "agent", id: data.run_id });
      window.setTimeout(loadTodos, 600);
    } else if (data.run) {
      keepRun(data.run);
    } else if (data.task) {
      upsertTask(data.task);
      state.selectedTaskId = data.task.id;
      // Why the team did not take it. It stands under the message.
      if (data.notice) state.notices.set(data.task.id, data.notice);
    } else if (data.dry_run && result.plan) {
      state.lastCodingPlan = { key: key, bot: state.selectedBot, prompt: prompt, plan: result.plan, receipt_sha256: result.receipt_sha256 };
      say(t("testDone"));
    } else showToast(t("codingDoneToast"), "success");
  }

  /* The folder works, so the conversation keeps it. For a bot with full access the server refuses that:
     there the folder stays beside the typed text and goes with each message. */
  async function keepFolder(key, folder) {
    const chat = getSessionById(key);
    const bot = chat ? findBot(chat.bot_slug) : null;
    if (!bot || bot.access_mode === "full") return;
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(key) + "/update", { method: "POST", body: { workspace: folder } });
    const sess = getSessionById(key);
    if (!res.ok || !sess || !res.data || !res.data.session || draftOf(key).folder !== folder) return;
    sess.workspace = res.data.session.workspace;
    keepDraft(key, { folder: "" });
    if (currentChatKey() === key) syncComposerRoleUi();
  }

  /* The message is on its way. Its text goes, also when another chat was opened in the meantime; what
     was typed behind it is the next message. */
  function takeSentText(key, typed) {
    const now = state.draftKey === key ? dom.promptInput.value : safeStr(draftOf(key).text);
    const rest = now.indexOf(typed) === 0 ? now.slice(typed.length).replace(/^\s+/, "") : now;
    if (state.draftKey === key) setPromptText(rest);
    else keepDraft(key, { text: rest });
  }

  // While a Korean syllable is being typed, the field must stay as it is: a new value would cut the
  // syllable into its letters. The text that was sent goes right after it: [key, text] or null.
  let waitingText = null;

  function takeWaitingText() {
    if (!waitingText || isComposingInside(dom.composerForm)) return;
    const sent = waitingText;
    waitingText = null;
    takeSentText(sent[0], sent[1]);
  }

  /* "Only for the next message" switches itself off. */
  function clearSent(key, typed) {
    setSendNote(key, "");
    waitingText = [key, typed];
    takeWaitingText();
    setChoices(key, { ask: false, test: false, reply: null, fresh: false, team: false, post: false });
    afterOption();
  }

  /* --- "Other model" --- */
  function openCustomPinned() {
    state.customPinnedOpen = true;
    const cur = chosenOptions().mode;
    dom.customPinnedInput.value = cur.indexOf("pinned:") === 0 ? cur.slice(7) : "";
    dom.customPinnedWrap.hidden = false;
    dom.customPinnedInput.focus();
  }

  function closeCustomPinned() {
    const wasOpen = state.customPinnedOpen;
    state.customPinnedOpen = false;
    dom.customPinnedWrap.hidden = true;
    clearMark(dom.customPinnedInput);
    if (!wasOpen) return;
    syncSelectors();
    if (isPage("plus")) dom.modeSelect.focus();
  }

  function applyCustomPinned() {
    let raw = dom.customPinnedInput.value.trim();
    if (raw.indexOf("pinned:") === 0) raw = raw.slice(7).trim();
    const slashIdx = raw.indexOf("/");
    clearMark(dom.customPinnedInput);
    if (/\s/.test(raw) || slashIdx <= 0 || slashIdx >= raw.length - 1) {
      markField(dom.customPinnedWrap, dom.customPinnedInput, t("customPinnedInvalid"));
      dom.customPinnedInput.focus();
      return;
    }
    closeCustomPinned();
    updateComposerConfig({ mode: "pinned:" + raw });
  }

  /* The keyboard of a phone has no Shift+Enter: there Enter makes a new line, and the arrow sends. */
  function onTouch() {
    return Boolean(window.matchMedia) && window.matchMedia("(pointer: coarse)").matches;
  }

  function bindComposer() {
    dom.composerForm.addEventListener("submit", function (e) { e.preventDefault(); submitPrompt(true); });
    // Some keyboards write the syllable only after this event.
    dom.promptInput.addEventListener("compositionend", function () { window.setTimeout(takeWaitingText, 0); });
    dom.promptInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      // With the chip "Post" it makes a new line, like in every other text.
      if (e.key !== "Enter" || e.shiftKey || onTouch() || openChoices().post) return;
      e.preventDefault();
      // The press that opened this chat may still be held: it does not send the draft.
      if (!e.repeat) submitPrompt(false);
    });
    dom.modeSelect.addEventListener("change", function () {
      const val = dom.modeSelect.value;
      if (val === CUSTOM_PINNED_VALUE) { openCustomPinned(); return; }
      closeCustomPinned();
      updateComposerConfig({ mode: val || null });
    });
    dom.customPinnedInput.name = "custom-pinned";
    dom.customPinnedApply.addEventListener("click", applyCustomPinned);
    dom.customPinnedCancel.addEventListener("click", closeCustomPinned);
    dom.customPinnedInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter") { e.preventDefault(); applyCustomPinned(); }
      else if (e.key === "Escape") { e.preventDefault(); closeCustomPinned(); }
    });
    dom.thinkingSelect.addEventListener("change", function () {
      updateComposerConfig({ thinking: dom.thinkingSelect.value ? dom.thinkingSelect.value : null });
    });
    // Where the messages end. The place in the page is for what stands above the field.
    dom.threadList.after(dom.codingPlanCard);
  }

