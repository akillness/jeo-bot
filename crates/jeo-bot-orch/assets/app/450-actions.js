  function switchBot(slug, keepSession) {
    if (!slug) return;
    if (!keepSession) {
      state.newChat = null;
      const activeS = getActiveSession();
      if (activeS && activeS.kind !== "room" && activeS.bot_slug !== slug) {
        state.selectedSessionId = null;
        leaveRoom();
      } else if (!activeS) {
        leaveRoom();
      }
    }
    if (slug === state.selectedBot) {
      syncSelectors();
      syncCodingWorkspaceDefault();
      scheduleRender({ chat: true, forceScrollThread: true });
      return;
    }
    state.selectedBot = slug;
    state.evolveFetchSeq += 1;
    state.evolveInFlight = null;
    state.evolveInFlightBot = "";
    state.lastEvolveAt = 0;
    state.evolve = null;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    state.pendingRollbackConfirmKey = null;
    closeCustomPinned();
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    syncSelectors();
    syncCodingWorkspaceDefault();
    markDirty({
      sidebar: true,
      topbar: true,
      chat: true,
      forceScrollThread: true,
      tasks: true,
      jev: true,
      skills: true,
      ontology: true,
      cua: true
    });
    flushRender();
    if (state.authenticated) {
      connectSse();
    }
  }

  /* A room without a session. */
  function openRoomInChat(roomId) {
    state.newChat = null;
    state.selectedSessionId = null;
    leaveRoom();
    setActiveView("chat");
    loadRoomDetail(roomId);
  }

  function openSessionInChat(sessionId) {
    const sess = getSessionById(sessionId);
    if (!sess) return;
    state.newChat = null;
    state.selectedSessionId = sess.id;
    leaveRoom();
    closeCustomPinned();
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    if (sess.kind === "room") {
      state.composerRole = "chat";
      markDirty({
        sidebar: true,
        topbar: true,
        sessions: true,
        channels: true,
        chat: true,
        forceScrollThread: true,
        tasks: true,
        jev: true,
        skills: true,
        ontology: true,
        cua: true
      });
      setActiveView("chat");
    } else {
      if (sess.bot_slug && state.bots.some(function (b) { return b.slug === sess.bot_slug; })) {
        if (state.selectedBot !== sess.bot_slug) {
          state.selectedBot = sess.bot_slug;
          state.evolveFetchSeq += 1;
          state.evolveInFlight = null;
          state.evolveInFlightBot = "";
          state.lastEvolveAt = 0;
          state.evolve = null;
          connectSse();
        }
      }
      markDirty({
        sidebar: true,
        topbar: true,
        sessions: true,
        channels: true,
        chat: true,
        forceScrollThread: true,
        tasks: true,
        jev: true,
        skills: true,
        ontology: true,
        cua: true
      });
      setActiveView("chat");
      syncSelectors();
      syncCodingWorkspaceDefault();
    }
  }

  /* Orch API Calls */
  async function loadArchivedSessions(opts) {
    const force = Boolean(opts && opts.force);
    if (!force) {
      if (state.archivedInFlight) return state.archivedInFlight;
      if (state.archivedSessionsLoaded && state.lastArchivedAt > 0 && Date.now() - state.lastArchivedAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.archivedFetchSeq;
    const p = (async function () {
      const res = await apiFetch("/api/ui/sessions?include_archived=1");
      if (seq !== state.archivedFetchSeq) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
      const all = (res.data && Array.isArray(res.data.sessions)) ? res.data.sessions : [];
      state.archivedSessions = all.filter(function (s) { return s.status === "archived"; });
      state.archivedSessionsLoaded = true;
      state.lastArchivedAt = Date.now();
      scheduleRender({ sidebar: true, sessions: true });
    })();
    state.archivedInFlight = p;
    try {
      await p;
    } finally {
      if (seq === state.archivedFetchSeq) state.archivedInFlight = null;
    }
  }

  async function loadOrch(opts) {
    const force = Boolean(opts && opts.force);
    if (!force) {
      if (state.orchInFlight) return state.orchInFlight;
      if (state.lastOrchAt > 0 && Date.now() - state.lastOrchAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.orchFetchSeq;
    const p = (async function () {
      const res = await apiFetch("/api/ui/orch");
      if (seq !== state.orchFetchSeq) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
      state.lastOrchAt = Date.now();
      applyOrchPayload(res.data);
      syncSelectors();
      syncFormOptions();
      scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, team: true });
      if (state.sessionFilter === "archived") loadArchivedSessions(force ? { force: true } : undefined);
    })();
    state.orchInFlight = p;
    try {
      await p;
    } finally {
      if (seq === state.orchFetchSeq) state.orchInFlight = null;
    }
  }

  async function createBot(e) {
    e.preventDefault();
    const name = dom.botCreateName.value.trim();
    if (!name) return;
    const payload = {
      name: name,
      access_mode: dom.botCreateAccess.value || "readonly"
    };
    const slug = dom.botCreateSlug.value.trim();
    const desc = dom.botCreateDesc.value.trim();
    const prov = dom.botCreateProvider.value.trim();
    const model = dom.botCreateModel.value.trim();
    const thinking = dom.botCreateThinking.value;
    if (slug) payload.slug = slug;
    if (desc) payload.description = desc;
    if (prov) payload.provider = prov;
    if (model) payload.model = model;
    if (thinking) payload.thinking = thinking;

    dom.botCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/bots", { method: "POST", body: payload });
    dom.botCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      const why = res.data && res.data.field === "slug" ? "botSlugErr_" + res.data.reason : "";
      if (!I18N.en[why]) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
      clearMark(dom.botCreateSlug);
      markField(dom.botCreateSlug.parentNode, dom.botCreateSlug, t(why));
      showFormField(dom.botCreateSlug);
      return;
    }
    clearMark(dom.botCreateSlug);
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    const created = res.data && res.data.bot ? res.data.bot : null;
    dom.botCreateForm.reset();
    if (created && created.slug) {
      // No session or room can belong to a bot that was just created.
      state.selectedSessionId = null;
      switchBot(created.slug, false);
      keepPlace();
      showToast(t("botToastCreated") + created.slug, "success");
    }
    syncFormOptions();
    syncSelectors();
    renderAll(false);
    loadOrch({ force: true });
    showChat(function () {
      // It may change files, so show the owner in which folder.
      if (created && created.access_mode === "worktree-write") openBotEditor(created.slug, "coding_workspace", true);
    });
  }

  async function toggleBotPause(slug, paused) {
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/pause", {
      method: "POST",
      body: { paused: paused }
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    showToast(t(paused ? "botToastPaused" : "botToastResumed") + slug, "success");
    renderAll(false);
  }

  /* What the team loses with a bot: its host, and the runs the bot led, whoever is host now. */
  function teamLossText(slug) {
    const live = teamUi.live || {};
    const runs = (live.led_runs || {})[slug];
    const out = live.enabled && live.host_slug === slug ? [t("botRemoveHost")] : [];
    if (runs > 0) out.push(tf(runs === 1 ? "botRemoveRun" : "botRemoveRuns", { n: runs }));
    return out.join(" ");
  }

  async function removeBot(slug) {
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/remove", { method: "POST", body: {} });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    state.pendingConfirmKey = null;
    if (state.selectedBot === slug) {
      if (state.bots.length > 0) {
        switchBot(state.bots[0].slug, false);
      } else {
        state.selectedBot = "";
        state.selectedSessionId = null;
        leaveRoom();
        state.evolveFetchSeq += 1;
        state.evolve = null;
        connectSse();
      }
    }
    leaveAbout();
    showToast(t("botToastRemoved") + slug, "success");
    syncFormOptions();
    syncSelectors();
    renderAll(false);
    loadOrch({ force: true });
  }

  /* Page "thread": a conversation for one thread of a channel. */
  async function createSession(e) {
    e.preventDefault();
    const title = dom.scTitle.value.trim();
    const channel = findChannel(threadChannel);
    if (!title || !channel) return;
    const payload = { title: title, kind: channel.kind, channel_name: channel.name, bot_slug: channel.bot_slug || state.selectedBot };
    const threadId = dom.scThread.value.trim();
    if (threadId) payload.external_thread_id = threadId;
    if (dom.scMode.value.trim()) payload.mode = dom.scMode.value.trim();
    if (dom.scThinking.value) payload.thinking = dom.scThinking.value;
    dom.sessionCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/sessions", { method: "POST", body: payload });
    dom.sessionCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    dom.sessionCreateForm.reset();
    await loadOrch({ force: true });
    if (res.data && res.data.session) openChat(String(res.data.session.id));
    else showChat();
  }

  function findChannel(name) {
    return state.channels.find(function (ch) { return ch.name === name; }) || null;
  }

  /* The conversation with the bot of a channel. It is made when it is needed first, and only once:
     the server does not refuse a second one. Returns its id, or null. */
  const channelSessionsAsked = new Map();

  function channelSession(name) {
    const mine = state.sessions.filter(function (s) { return s.channel_name === name && s.kind !== "room"; });
    return mine.find(function (s) { return !s.external_thread_id; }) || mine[0] || null;
  }

  async function ensureChannelSession(name) {
    const known = channelSession(name);
    if (known) return String(known.id);
    if (!channelSessionsAsked.has(name)) channelSessionsAsked.set(name, makeChannelSession(name));
    try {
      return await channelSessionsAsked.get(name);
    } finally {
      channelSessionsAsked.delete(name);
    }
  }

  async function makeChannelSession(name) {
    const channel = findChannel(name);
    if (!channel) return null;
    const res = await apiFetch("/api/ui/sessions", {
      method: "POST",
      body: { title: name, kind: channel.kind, channel_name: name, bot_slug: channel.bot_slug || state.selectedBot }
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return null; }
    if (!res.ok || !res.data || !res.data.session) { showToast(extractErrMsg(res.data, res.status), "error"); return null; }
    await loadOrch({ force: true });
    return String(res.data.session.id);
  }

  /* What a change of a conversation means, for the ones that are more than "Saved". */
  const SESSION_TOASTS = { active: "aboutResumed", paused: "aboutPaused", archived: "aboutArchived" };

  async function updateSession(sessionId, patch) {
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/update", {
      method: "POST",
      body: patch
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    const was = getSessionById(sessionId);
    if (patch.title !== undefined) delete state.sessionDrafts[String(sessionId)];
    showToast(t(was && was.status === "archived" && patch.status === "active" ? "aboutRestored" : (SESSION_TOASTS[patch.status] || "sessionToastUpdated")), "success");
    // First the archive: an open conversation that moves there must not be gone in between.
    if (patch.status || (was && was.status === "archived")) await loadArchivedSessions({ force: true });
    await loadOrch({ force: true });
    return true;
  }

  /* On its page, and at once in the list. The chat goes to the main conversation of its row. */
  async function deleteSession(sessionId) {
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/delete", {
      method: "POST",
      body: {}
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.pendingConfirmKey = null;
    delete state.sessionDrafts[String(sessionId)];
    const sess = getSessionById(sessionId);
    const isOther = function (s) { return String(s.id) !== String(sessionId); };
    state.sessions = state.sessions.filter(isOther);
    state.archivedSessions = state.archivedSessions.filter(isOther);
    if (String(state.selectedSessionId) === String(sessionId)) {
      state.selectedSessionId = null;
      leaveRoom();
      if (sess && isPage("about")) openChat(rowOfSession(sess));
    }
    showToast(t("sessionToastDeleted"), "success");
    scheduleRender({ sidebar: true, topbar: true, sessions: true, chat: true });
    await loadOrch({ force: true });
  }

  async function dispatchSession(sessionId, prompt, action) {
    const body = {
      prompt: prompt,
      action: action || "send",
      dry_run: state.executor.dry_run ? true : false
    };
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/dispatch", {
      method: "POST",
      body: body
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    if (res.data && res.data.run) {
      keepRun(res.data.run);
    } else if (res.data && res.data.task) {
      upsertTask(res.data.task);
      applyCounts(null);
      if (res.data.notice) {
        state.notices.set(res.data.task.id, res.data.notice);
        // It was sent from a card, and the message itself is not in sight.
        showToast(res.data.notice, "warn");
      }
    } else if (action === "poll_once") {
      const report = (res.data && res.data.report) || {};
      const done = tf("sessionToastPolled", { done: Number(report.messages_processed || 0), skipped: Number(report.messages_skipped || 0) });
      // A test run does not keep the place where to start.
      if (report.dry_run) showToast(t("channelToastDry") + (report.first_poll ? "" : " " + done), "warn");
      else showToast(report.first_poll ? t("sessionToastFirstPoll") : done, "success");
    } else if (res.data && res.data.room_id) {
      toastRoomPosted(res.data.room_id, res.data);
    } else {
      const dry = Boolean(res.data && res.data.result && res.data.result.dry_run);
      showToast(t(dry ? "channelToastDry" : "sessionToastDispatched"), dry ? "warn" : "success");
    }
    await loadOrch({ force: true });
    scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, tasks: true });
    return true;
  }

  async function createRoom(e) {
    e.preventDefault();
    const name = dom.rcName.value.trim();
    if (!name) return;
    const members = [];
    const boxes = dom.rcMembersChecks.querySelectorAll("input[type='checkbox']:checked");
    for (let i = 0; i < boxes.length; i += 1) members.push(boxes[i].value);
    if (members.length === 0) {
      showToast(t("sessionRoomMembersErr"), "warn");
      return;
    }
    dom.roomCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/rooms", {
      method: "POST",
      body: {
        name: name,
        members: members,
        max_hops: Number(dom.rcMaxHops.value || 4),
        max_turns: Number(dom.rcMaxTurns.value || 12)
      }
    });
    dom.roomCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    dom.roomCreateForm.reset();
    showToast(t("roomToastCreated") + name, "success");
    await loadOrch({ force: true });
    if (res.data && res.data.room) openChat(chatKey("room", res.data.room.id));
    else showChat();
  }

  async function loadRoomDetail(roomId) {
    const seq = ++state.roomFetchSeq;
    state.roomDetailLoadingId = String(roomId);
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)));
    if (seq !== state.roomFetchSeq) return;
    if (res.status === 401) { state.roomDetailLoadingId = null; showAuthOverlay(t("authErr401")); return; }
    // The new list of groups does not have it either, and leads away from here.
    if (res.status === 404) await loadOrch({ force: true });
    if (seq !== state.roomFetchSeq) return;
    state.roomDetailLoadingId = null;
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.activeRoomDetail = res.data;
    markDirty({ chat: true });
    flushRender();
  }

  function toastRoomPosted(roomId, data) {
    const nobody = Array.isArray(data.called) && data.called.length === 0;
    if (nobody) showToast(tf("roomToastNobody", { bot: roomCallExample(getRoomById(roomId)) }), "warn");
    else showToast(t("roomToastPosted"), "success");
  }

  async function postRoomMessage(roomId, text) {
    const sess = getActiveSession();
    const body = { text: text, dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked) };
    if (sess && sess.thinking) body.thinking = sess.thinking;
    if (sess && sess.mode) body.mode = sess.mode;
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/post", {
      method: "POST",
      body: body
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    toastRoomPosted(roomId, res.data);
    await reloadActiveRoom();
    loadOrch({ force: true });
    return true;
  }

  async function stopRoom(roomId) {
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/stop", {
      method: "POST",
      body: {}
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    showToast(t("roomToastStopped"), "success");
    if (state.activeRoomDetail && state.activeRoomDetail.room && String(state.activeRoomDetail.room.id) === String(roomId)) {
      await loadRoomDetail(roomId);
    }
    await loadOrch({ force: true });
  }

  async function removeRoom(roomId) {
    // The live connection may tell it before the answer is here.
    state.removingRoomId = String(roomId);
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/remove", {
      method: "POST",
      body: {}
    });
    if (!res.ok) state.removingRoomId = "";
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.pendingConfirmKey = null;
    if (state.activeRoomDetail && state.activeRoomDetail.room && String(state.activeRoomDetail.room.id) === String(roomId)) {
      leaveRoom();
      state.selectedSessionId = null;
    }
    leaveAbout();
    showToast(t("roomToastRemoved"), "success");
    await loadOrch({ force: true });
  }

  function openChannelCreateForm(existingChannel) {
    openPopup("newchannel", existingChannel ? existingChannel.name : undefined);
  }

  /* `name`: the channel to change, or nothing for a new one. What was typed for a new one stays. */
  function fillChannelForm(name) {
    const existingChannel = name ? findChannel(name) : null;
    syncFormOptions();
    if (existingChannel) {
      state.editingChannelName = existingChannel.name;
      state.channelCreateKind = existingChannel.kind === "slack" ? "slack" : "discord";
      dom.ccName.value = existingChannel.name;
      dom.ccName.disabled = true;
      dom.ccBot.value = existingChannel.bot_slug || state.selectedBot;
      dom.ccRoom.value = existingChannel.room_id || "";
      dom.ccChannelId.value = safeStr(existingChannel.channel_id);
      dom.ccWebhookEnv.value = safeStr(existingChannel.webhook_env);
      dom.ccTokenEnv.value = safeStr(existingChannel.token_env);
      dom.ccPubkeyEnv.value = safeStr(existingChannel.public_key_env);
      dom.ccSigningEnv.value = safeStr(existingChannel.signing_secret_env);
      dom.ccAllowedChannels.value = toCsv(existingChannel.allowed_channels);
      dom.ccAllowedUsers.value = toCsv(existingChannel.allowed_users);
      dom.ccRequireMention.checked = Boolean(existingChannel.require_mention);
    } else if (state.editingChannelName) {
      state.editingChannelName = null;
      dom.channelCreateForm.reset();
      dom.ccName.disabled = false;
      if (state.selectedBot) dom.ccBot.value = state.selectedBot;
    }
    dom.channelCreateSubmit.textContent = t(state.editingChannelName ? "sessionSave" : "channelSaveBtn");
    syncChannelCreateKindFields();
    // What is set must be in sight.
    const folded = [dom.ccRoom, dom.ccWebhookEnv, dom.ccPubkeyEnv, dom.ccSigningEnv, dom.ccAllowedChannels];
    if (folded.some(function (field) { return Boolean(field.value); })) showFormField(dom.ccWebhookEnv, true);
  }

  async function saveChannel(e) {
    e.preventDefault();
    const editingName = state.editingChannelName;
    const isSlack = state.channelCreateKind === "slack";
    const chIdVal = dom.ccChannelId.value.trim();
    const whVal = dom.ccWebhookEnv.value.trim();
    const tokVal = dom.ccTokenEnv.value.trim();
    const signVal = dom.ccSigningEnv.value.trim();
    const pubVal = dom.ccPubkeyEnv.value.trim();
    const payload = {
      kind: isSlack ? "slack" : "discord",
      bot_slug: dom.ccBot.value || state.selectedBot,
      allowed_channels: parseCsv(dom.ccAllowedChannels.value),
      allowed_users: parseCsv(dom.ccAllowedUsers.value),
      require_mention: Boolean(dom.ccRequireMention.checked)
    };
    if (editingName) {
      payload.room_id = dom.ccRoom.value || null;
      payload.channel_id = chIdVal || null;
      payload.webhook_env = whVal || null;
      payload.token_env = tokVal || null;
      if (isSlack) payload.signing_secret_env = signVal || null;
      else payload.public_key_env = pubVal || null;
    } else {
      if (dom.ccRoom.value) payload.room_id = dom.ccRoom.value;
      if (chIdVal) payload.channel_id = chIdVal;
      if (whVal) payload.webhook_env = whVal;
      if (tokVal) payload.token_env = tokVal;
      if (isSlack && signVal) payload.signing_secret_env = signVal;
      if (!isSlack && pubVal) payload.public_key_env = pubVal;
    }
    let path = "/api/ui/channels";
    let label = dom.ccName.value.trim();
    if (editingName) {
      path = "/api/ui/channels/" + encodeURIComponent(editingName) + "/update";
      label = editingName;
    } else {
      if (!label) return;
      payload.name = label;
    }
    dom.channelCreateSubmit.disabled = true;
    const res = await apiFetch(path, { method: "POST", body: payload });
    dom.channelCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.editingChannelName = null;
    dom.ccName.disabled = false;
    dom.channelCreateForm.reset();
    if (editingName && isPage("newchannel")) backPopup();
    showToast(t(editingName ? "channelToastUpdated" : "channelToastSaved") + label, "success");
    warnAboutChannel(label, res.data && res.data.problems);
    await loadOrch({ force: true });
    // Like a new bot and a new group, a new channel opens.
    if (!editingName) openChat(chatKey("channel", label));
  }

  /* The bot itself has to be changed. Otherwise an AI has to be connected first. */
  function isFixedInBot(problem) {
    return problem.ready.length > 0 || ["no_provider", "routes_not_allowed"].indexOf(problem.code) < 0;
  }

  /* Why bots of a channel cannot answer strangers, and what to do. The first one is explained. */
  function channelProblemText(problems) {
    const first = problems[0];
    const out = [tf("channelProblem_" + first.code, { bot: botName(first.bot), agents: first.agents.join(", ") })];
    if (isFixedInBot(first)) out.push(tf("channelChoose", { ais: first.ready.join(", ") || t("channelAllowedAis") }));
    else out.push(t("channelConnect"));
    if (problems.length > 1) out.push(tf("channelProblemAlso", { bots: problems.slice(1).map(function (p) { return botName(p.bot); }).join(", ") }));
    return out.join(" ");
  }

  function warnAboutChannel(name, problems) {
    if (problems && problems.length > 0) showToast(name + ": " + channelProblemText(problems), "warn");
  }

  /* A bot got another model: the channels it answers in may have stopped or started working. */
  async function checkChannelsOf(slug) {
    const answers = function (ch) {
      const room = getRoomById(ch.room_id);
      return ch.bot_slug === slug || Boolean(room && room.members.indexOf(slug) >= 0);
    };
    if (!state.channels.some(answers)) return;
    await loadOrch({ force: true });
    state.channels.filter(answers).forEach(function (ch) {
      const own = ch.problems.filter(function (p) { return p.bot === slug; });
      warnAboutChannel(ch.name, own.concat(ch.problems.filter(function (p) { return p.bot !== slug; })));
    });
  }

  async function channelAction(name, suffix, body, okMsg) {
    const res = await apiFetch("/api/ui/channels/" + encodeURIComponent(name) + suffix, {
      method: "POST",
      body: body || {}
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    const dry = suffix === "/test" && Boolean(res.data && res.data.result && res.data.result.dry_run);
    if (dry || okMsg) showToast(dry ? t("channelToastDry") : okMsg, dry ? "warn" : "success");
    if (suffix === "/listen/start") warnAboutChannel(name, res.data && res.data.problems);
    await loadOrch({ force: true });
    return true;
  }

  async function removeChannel(name) {
    state.pendingConfirmKey = null;
    if (await channelAction(name, "/remove", {}, t("channelToastRemoved") + name)) leaveAbout();
  }

  async function setJevMode(mode) {
    if (state.jevModeBusy) return;
    state.jevModeBusy = true;
    renderJevView(state.evolve);
    const res = await apiFetch("/api/ui/evolve/jev/mode", {
      method: "POST",
      body: { mode: mode }
    });
    state.jevModeBusy = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderJevView(state.evolve);
      return;
    }
    if (!state.evolve) state.evolve = {};
    if (res.data && res.data.jev) state.evolve.jev = res.data.jev;
    else if (state.evolve.jev) state.evolve.jev.mode = mode;
    showToast(t("jevModeToastUpdated") + mode.toUpperCase(), "success");
    scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
  }

  /* --- Pages with a form --- */
  let threadChannel = "";

  PAGES.newbot = {
    size: "page", node: "pg-newbot", owner: true, marks: ["team"],
    title: function () { return t("pageNewBot"); },
    open: function () {
      clearMark(dom.botCreateSlug);
      arrangeBotForm();
      syncFormOptions();
      teamUi.open.add("starters");
      loadTeam();
    },
    draw: function () { renderStarterBots(); }
  };

  PAGES.newgroup = {
    size: "page", node: "pg-newgroup",
    title: function () { return t("pageNewGroup"); },
    open: function () {
      arrangeGroupForm();
      syncFormOptions();
    }
  };

  PAGES.newchannel = {
    size: "page", node: "pg-newchannel", owner: true,
    title: function (name) { return name ? t("channelEditTitle") + ": " + name : t("pageNewChannel"); },
    open: fillChannelForm
  };

  PAGES.thread = {
    size: "page", node: "pg-thread", owner: true,
    title: function () { return t("pageThread"); },
    open: function (name) {
      threadChannel = name || "";
      arrangeThreadForm();
      syncFormOptions();
    }
  };

  /* The forms that make something new. What was typed in them stays when their page is closed. */
  function bindForms() {
    dom.botCreateForm.addEventListener("submit", createBot);
    dom.sessionCreateForm.addEventListener("submit", createSession);
    dom.roomCreateForm.addEventListener("submit", createRoom);
    dom.channelCreateForm.addEventListener("submit", saveChannel);
    // The browser cannot show a problem in a field that is folded away.
    [dom.botCreateForm, dom.sessionCreateForm, dom.roomCreateForm, dom.channelCreateForm].forEach(function (form) {
      form.addEventListener("invalid", function (e) { showFormField(e.target, true); }, true);
    });
    dom.channelCreateToggle.addEventListener("click", function () { openChannelCreateForm(null); });
    dom.ccKindDiscord.addEventListener("click", function () { state.channelCreateKind = "discord"; syncChannelCreateKindFields(); });
    dom.ccKindSlack.addEventListener("click", function () { state.channelCreateKind = "slack"; syncChannelCreateKindFields(); });
  }

