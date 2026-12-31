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

  // Mode and thinking picked in the composer belong to the open session, or to the bot without one.
  function updateComposerConfig(patch) {
    const sess = getComposerSession();
    if (!sess) return updateBotConfig(patch);
    if (!sess.id) {
      Object.assign(state.newOptions, patch);
      syncSelectors();
      afterOption();
      return Promise.resolve(true);
    }
    return queueConfigUpdate(async function () {
      const ok = await updateSession(sess.id, patch);
      if (!ok) syncSelectors();
      return ok;
    });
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
    dom.resetChatBtn.disabled = true;
    let res = null;
    try {
      res = await apiFetch("/api/ui/bots/" + encodeURIComponent(bot.slug) + "/reset-chat", { method: "POST", body: {} });
    } finally {
      dom.resetChatBtn.disabled = !getSelectedBotObj();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    bot.reset_after_task_id = res.data && res.data.reset_after_task_id !== undefined ? Number(res.data.reset_after_task_id) : 0;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    markDirty({ chat: true });
    flushRender();
    showToast(t("toastChatReset") + bot.reset_after_task_id, "success");
  }

  /* --- A new conversation. Nothing is saved before its first message. --- */
  function beginChat(slug, channel) {
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    state.lastCodingPlan = null;
    state.selectedSessionId = null;
    state.newOptions = {};
    leaveRoom();
    closeCustomPinned();
    switchBot(slug, false);
    state.newChat = { bot: slug, channel: channel };
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    syncSelectors();
    markDirty({ sidebar: true, topbar: true, chat: true, forceScrollThread: true });
  }

  function startNewChat(slug) {
    if (!findBot(slug)) return;
    beginChat(slug, "");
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
    let id = null;
    if (chat.channel) id = await ensureChannelSession(chat.channel);
    else {
      const body = { title: titleFromText(text), kind: "direct", bot_slug: chat.bot };
      if (state.newOptions.mode) body.mode = state.newOptions.mode;
      if (state.newOptions.thinking) body.thinking = state.newOptions.thinking;
      const res = await apiFetch("/api/ui/sessions", { method: "POST", body: body });
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
      if (!res.ok || !res.data || !res.data.session) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
      id = String(res.data.session.id);
      if (!getSessionById(id)) state.sessions = [res.data.session].concat(state.sessions);
    }
    // Another chat may have been opened in the meantime.
    if (!id || state.newChat !== chat) return false;
    const key = currentChatKey();
    keepDraft(id, draftOf(key));
    keepDraft(key, { text: "" });
    state.newChat = null;
    state.newOptions = {};
    state.selectedSessionId = id;
    state.draftKey = id;
    keepPlace();
    return true;
  }

  async function submitPrompt() {
    if (state.composerBusy) return;
    const prompt = dom.promptInput.value.trim();
    if (!prompt) { showToast(t("toastEmptyPrompt"), "warn"); return; }

    if (state.newChat) {
      state.composerBusy = true;
      syncComposerRoleUi();
      let saved = false;
      try { saved = await saveNewChat(prompt); }
      finally { state.composerBusy = false; syncComposerRoleUi(); }
      if (!saved) return;
    }
    const draftKey = state.draftKey;
    const activeSess = getActiveSession();
    if (activeSess && activeSess.status === "archived") { showToast(t("sessionArchivedReadOnly"), "warn"); return; }
    const isRoom = Boolean((activeSess && activeSess.kind === "room") || (!activeSess && state.activeRoomDetail));
    if (isRoom) {
      const targetRoomId = (activeSess && activeSess.room_id) || (state.activeRoomDetail && state.activeRoomDetail.room && state.activeRoomDetail.room.id);
      if (!targetRoomId) return;
      state.composerBusy = true;
      dom.sendBtn.disabled = true;
      const ok = await postRoomMessage(targetRoomId, prompt);
      state.composerBusy = false;
      dom.sendBtn.disabled = false;
      if (ok) clearSent(draftKey);
      dom.promptInput.focus();
      return;
    }

    const initialBot = getSelectedBotObj();
    if (!initialBot) { showToast(t("toastNoBot"), "warn"); return; }

    state.composerBusy = true;
    dom.sendBtn.disabled = true;
    const isCoding = state.composerRole === "coding";
    syncComposerRoleUi();

    let res = null;
    try {
      while (state.pendingConfigCount > 0) await state.pendingConfigPromise;
      if (!state.authenticated) return;
      const bot = getSelectedBotObj();
      if (!bot) { showToast(t("toastNoBot"), "warn"); return; }

      if (isCoding) {
        const ws = dom.codingWorkspaceInput.value.trim();
        const defaultWs = defaultCodingWorkspace(bot);
        if (!ws && !defaultWs) {
          showToast(t("codingWorkspaceRequired"), "warn");
          dom.codingWorkspaceInput.focus();
          return;
        }
        const codePayload = {
          bot: bot.slug,
          prompt: prompt,
          dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked)
        };
        if (activeSess) codePayload.session_id = activeSess.id;
        if (ws && ws !== defaultWs) codePayload.workspace = ws;
        const parentId = resolveComposerParentId();
        if (parentId !== null) codePayload.parent_task_id = parentId;
        if (dom.thinkingSelect.value) codePayload.thinking = dom.thinkingSelect.value;
        const modeVal = (state.customPinnedOpen ? composerMode() : dom.modeSelect.value) || safeStr(bot.execution_mode);
        if (modeVal && modeVal.indexOf("agent:") === 0) {
          const rest = modeVal.slice(6);
          const slashIdx = rest.indexOf("/");
          if (slashIdx > 0) { codePayload.agent = rest.slice(0, slashIdx); codePayload.model = rest.slice(slashIdx + 1); }
          else if (rest) codePayload.agent = rest;
        }
        res = await apiFetch("/api/ui/code", { method: "POST", body: codePayload });
      } else {
        const payload = {
          bot: bot.slug,
          prompt: prompt,
          dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked)
        };
        if (activeSess) payload.session_id = activeSess.id;
        const parentId = resolveComposerParentId();
        if (parentId !== null) payload.parent_task_id = parentId;
        // Only an answer picked by the owner keeps the team out of this message.
        payload.auto_parent = state.replyParentId === null;
        if (dom.thinkingSelect.value) payload.thinking = dom.thinkingSelect.value;
        const modeVal = (state.customPinnedOpen ? composerMode() : dom.modeSelect.value) || safeStr(bot.execution_mode);
        // The bot's own mode needs no mention; sending it would look like a choice for this message.
        if (modeVal && modeVal !== CUSTOM_PINNED_VALUE && modeVal !== "auto" && modeVal !== "router:default" && modeVal !== safeStr(bot.execution_mode)) {
          payload.mode = modeVal;
        }
        if (dom.requireConfirmCheckbox.checked) payload.require_confirm = true;
        res = await apiFetch("/api/ui/tasks", { method: "POST", body: payload });
      }
    } finally {
      state.composerBusy = false;
      dom.sendBtn.disabled = false;
      syncComposerRoleUi();
    }

    if (!res) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    clearSent(draftKey);
    state.replyParentId = null;
    state.parentCleared = false;
    if (isCoding) {
      if (res.data && res.data.task) {
        upsertTask(res.data.task);
        state.selectedTaskId = res.data.task.id;
        state.lastCodingPlan = null;
        applyCounts(null);
      } else if (res.data && res.data.dry_run && res.data.result) {
        state.lastCodingPlan = res.data.result;
      } else {
        state.lastCodingPlan = null;
        showToast(t("codingDoneToast"), "success");
      }
    } else if (res.data && res.data.run) {
      keepRun(res.data.run);
    } else if (res.data && res.data.task) {
      upsertTask(res.data.task);
      state.selectedTaskId = res.data.task.id;
      applyCounts(null);
      // Why the team did not take it. It stands under the message.
      if (res.data.notice) state.notices.set(res.data.task.id, res.data.notice);
    }
    renderAll(true);
    dom.promptInput.focus();
  }

  /* The message is on its way. Its text goes, also when another chat was opened in the meantime.
     "Only for the next message" switches itself off. */
  function clearSent(key) {
    if (state.draftKey === key) setPromptText("");
    else keepDraft(key, { text: "" });
    dom.requireConfirmCheckbox.checked = false;
    dom.dryRunCheckbox.checked = Boolean(state.executor.dry_run);
    afterOption();
  }

  function openCustomPinned() {
    state.customPinnedOpen = true;
    const cur = composerMode();
    dom.customPinnedInput.value = cur.indexOf("pinned:") === 0 ? cur.slice(7) : "";
    dom.customPinnedWrap.hidden = false;
    dom.customPinnedInput.focus();
  }

  function closeCustomPinned() {
    state.customPinnedOpen = false;
    dom.customPinnedWrap.hidden = true;
    if (composerMode() || getComposerSession()) dom.modeSelect.value = composerMode();
  }

  async function applyCustomPinned() {
    let raw = dom.customPinnedInput.value.trim();
    if (raw.indexOf("pinned:") === 0) raw = raw.slice(7).trim();
    const slashIdx = raw.indexOf("/");
    if (!raw || /\s/.test(raw) || slashIdx <= 0 || slashIdx >= raw.length - 1) {
      showToast(t("customPinnedInvalid"), "warn");
      dom.customPinnedInput.focus();
      return;
    }
    dom.customPinnedApply.disabled = true;
    let ok = false;
    try { ok = await updateComposerConfig({ mode: "pinned:" + raw }); }
    finally { dom.customPinnedApply.disabled = false; }
    if (ok) { state.customPinnedOpen = false; dom.customPinnedWrap.hidden = true; }
  }

  function bindComposer() {
    dom.composerForm.addEventListener("submit", function (e) { e.preventDefault(); submitPrompt(); });
    dom.promptInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submitPrompt(); }
    });
    dom.modeSelect.addEventListener("change", function () {
      const val = dom.modeSelect.value;
      if (val === CUSTOM_PINNED_VALUE) { openCustomPinned(); return; }
      state.customPinnedOpen = false;
      dom.customPinnedWrap.hidden = true;
      if (val || getComposerSession()) updateComposerConfig({ mode: val || null });
    });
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
    dom.roleChatBtn.addEventListener("click", function () { setComposerRole("chat"); });
    dom.roleCodingBtn.addEventListener("click", function () { setComposerRole("coding"); });
    dom.composerParentClear.addEventListener("click", function () { setFresh(true); });
    dom.resetChatBtn.addEventListener("click", resetChat);
    dom.chatSessionSelect.addEventListener("change", function () {
      const val = dom.chatSessionSelect.value;
      if (!val) {
        state.selectedSessionId = null;
        leaveRoom();
        closeCustomPinned();
        syncSelectors();
        syncCodingWorkspaceDefault();
        markDirty({ chat: true, forceScrollThread: true });
        flushRender();
      } else if (val.indexOf("room:") === 0) {
        openRoomInChat(val.slice(5));
      } else {
        openSessionInChat(val);
      }
    });
  }

