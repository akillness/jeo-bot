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
      // Something newer was asked for meanwhile. Who waits for the list needs that answer.
      if (seq !== state.orchFetchSeq) return state.orchInFlight;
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
      access_mode: dom.botCreateAccess.value || "readonly",
      // The language of its first character text.
      lang: state.lang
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

    clearMarks(dom.botCreateForm);
    dom.botCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/bots", { method: "POST", body: payload });
    dom.botCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      const why = res.data && res.data.field === "slug" ? "botSlugErr_" + res.data.reason : "";
      if (I18N.en[why]) refuseField(dom.botCreateSlug, t(why));
      else showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    const created = res.data && res.data.bot ? res.data.bot : null;
    dom.botCreateForm.reset();
    if (created && created.slug) {
      // No session or room can belong to a bot that was just created.
      state.selectedSessionId = null;
      switchBot(created.slug, false);
      keepPlace();
      showToast(t("botToastCreated") + botName(created.slug), "success");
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
    showToast(t(paused ? "botToastPaused" : "botToastResumed") + botName(slug), "success");
    renderAll(false);
  }

  /* What the team loses with a bot: its host, and the runs the bot led, whoever is host now. */
  function teamLossText(slug) {
    const live = teamUi.live || {};
    const runs = (live.led_runs || {})[slug];
    const out = live.enabled && live.host_slug === slug ? [t("botRemoveHost")] : (isInTeam(slug) ? [t("botRemoveMember")] : []);
    if (runs > 0) out.push(tf(runs === 1 ? "botRemoveRun" : "botRemoveRuns", { n: runs }));
    return out.join(" ");
  }

  /* The server keeps a bot and a group as long as a channel needs them. Which one it is stands here. */
  function toastStillUsed(res, used, key, name) {
    const names = used.map(function (ch) { return channelTitle(ch.kind, ch.name); }).join(", ");
    showToast(res.status === 409 && names ? tf(key, { bot: name, channels: names }) : extractErrMsg(res.data, res.status), "error");
    // It does not work, so the row does not ask any longer.
    state.pendingConfirmKey = null;
    redrawCards();
  }

  async function removeBot(slug) {
    const name = botName(slug);
    goingRow = chatKey("bot", slug);
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/remove", { method: "POST", body: {} });
    if (!res.ok) goingRow = "";
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { toastStillUsed(res, state.channels.filter(function (ch) { return ch.bot_slug === slug; }), "botUsedErr", name); return; }
    // Before another bot takes its place in the chat.
    leaveAbout();
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    // One with the same name may come and go later.
    goingRow = "";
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
    showToast(t("botToastRemoved") + name, "success");
    syncFormOptions();
    syncSelectors();
    renderAll(false);
    loadOrch({ force: true });
  }

  /* Page "thread": a conversation for one thread of a channel. */
  async function createSession(e) {
    e.preventDefault();
    const title = dom.scTitle.value.trim();
    const channel = findChannel(state.threadForm.channel);
    if (!title || !channel) return;
    const payload = { title: title, kind: channel.kind, channel_name: channel.name, bot_slug: channel.bot_slug || state.selectedBot };
    const threadId = dom.scThread.value.trim();
    clearMarks(dom.sessionCreateForm);
    if (threadId && !(channel.kind === "slack" ? /^\d{1,16}\.\d{1,10}$/ : /^\d{5,32}$/).test(threadId)) {
      refuseField(dom.scThread, tf("scThreadErr", { name: dom.scThread.placeholder }));
      return;
    }
    if (threadId) payload.external_thread_id = threadId;
    if (state.threadForm.mode) payload.mode = state.threadForm.mode;
    if (dom.scThinking.value) payload.thinking = dom.scThinking.value;
    dom.sessionCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/sessions", { method: "POST", body: payload });
    dom.sessionCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    dom.sessionCreateForm.reset();
    state.threadForm.mode = "";
    const sess = res.data && res.data.session;
    await loadOrch({ force: true });
    keepNewSession(sess);
    if (sess) openChat(String(sess.id));
    else showChat();
  }

  function findChannel(name) {
    return state.channels.find(function (ch) { return ch.name === name; }) || null;
  }

  /* The conversation with the bot of a channel. It is made when it is needed first, and only once:
     the server does not refuse a second one. Returns its id, or null. */
  const channelSessionsAsked = new Map();

  /* Not the one of a single thread: that one stands among the earlier conversations. */
  function channelSession(name) {
    return state.sessions.find(function (s) { return s.channel_name === name && s.kind !== "room" && !s.external_thread_id; }) || null;
  }

  /* A conversation that was just made is known, also when the new list could not be loaded. Otherwise the
     first message would go somewhere else, and a second conversation would be made. */
  function keepNewSession(sess) {
    if (sess && !getSessionById(sess.id)) state.sessions = [sess].concat(state.sessions);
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
    keepNewSession(res.data.session);
    return String(res.data.session.id);
  }

  /* What a change of a conversation means, for the ones that are more than "Saved". */
  const SESSION_TOASTS = { active: "aboutResumed", paused: "aboutPaused", archived: "aboutArchived" };

  /* `quiet`: the chat shows the change itself, so only a failure is said. */
  async function updateSession(sessionId, patch, quiet) {
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/update", {
      method: "POST",
      body: patch
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    const was = getSessionById(sessionId);
    if (patch.title !== undefined) delete state.sessionDrafts[String(sessionId)];
    if (!quiet) showToast(t(was && was.status === "archived" && patch.status === "active" ? "aboutRestored" : (SESSION_TOASTS[patch.status] || "sessionToastUpdated")), "success");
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

  /* Looks for new messages of the channel once, and says what came of it. */
  async function pollChannelOnce(sessionId) {
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/dispatch", {
      method: "POST",
      body: { prompt: "", action: "poll_once", dry_run: Boolean(state.executor.dry_run) }
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    const report = (res.data && res.data.report) || {};
    const done = tf("sessionToastPolled", { done: Number(report.messages_processed || 0), skipped: Number(report.messages_skipped || 0) });
    // A test run does not keep the place where to start.
    if (report.dry_run) showToast(t("channelToastDry") + (report.first_poll ? "" : " " + done), "warn");
    else showToast(report.first_poll ? t("sessionToastFirstPoll") : done, "success");
    await loadOrch({ force: true });
    scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, tasks: true });
    return true;
  }

  function noBotText() {
    return t(state.bots.length > 0 ? "sessionRoomMembersErr" : "noBotErr");
  }

  /* A group without bots: said where they are chosen, until one is. */
  function refuseMembers() {
    const box = dom.rcMembersChecks;
    const old = byId("error-members");
    if (old) old.remove();
    const note = el("span", "msg-error", noBotText());
    note.id = "error-members";
    note.setAttribute("role", "alert");
    box.parentNode.insertBefore(note, box.nextSibling);
    box.addEventListener("change", function () { note.remove(); }, { once: true });
    (box.querySelector("input, button") || dom.roomCreateSubmit).focus();
  }

  async function createRoom(e) {
    e.preventDefault();
    const name = dom.rcName.value.trim();
    if (!name) return;
    const members = [];
    const boxes = dom.rcMembersChecks.querySelectorAll("input[type='checkbox']:checked");
    for (let i = 0; i < boxes.length; i += 1) members.push(boxes[i].value);
    if (members.length === 0) { refuseMembers(); return; }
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
    if (!res.ok && !state.activeRoomDetail) { groupNotLoaded(); return; }
    state.roomDetailLoadingId = null;
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.activeRoomDetail = res.data;
    markDirty({ topbar: true, chat: true });
    flushRender();
  }

  /* The message stands in the conversation. Only that a bot does not answer it cannot be seen there. */
  function warnIfNobodyCalled(roomId, data) {
    const room = getRoomById(roomId);
    // As they were written.
    const written = (data.shared || []).map(function (name) { return name.toLowerCase(); });
    const same = sharedNames((room && room.members) || []).filter(function (one) { return written.indexOf(one[0].toLowerCase()) >= 0; });
    if (same.length > 0) showToast(sharedNameText(same), "warn");
    else if (Array.isArray(data.called) && data.called.length === 0) showToast(tf("roomToastNobody", { bot: roomCallExample(room) }), "warn");
  }

  async function postRoomMessage(roomId, text, test) {
    const sess = getActiveSession();
    const body = { text: text, dry_run: test };
    if (sess && sess.thinking) body.thinking = sess.thinking;
    if (sess && sess.mode) body.mode = sess.mode;
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/post", {
      method: "POST",
      body: body
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) {
      if (!res.unsure) showToast(extractErrMsg(res.data, res.status), "error");
      return false;
    }
    warnIfNobodyCalled(roomId, res.data);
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
    goingRow = chatKey("room", roomId);
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/remove", {
      method: "POST",
      body: {}
    });
    if (!res.ok) goingRow = "";
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { toastStillUsed(res, state.channels.filter(function (ch) { return String(ch.room_id) === String(roomId); }), "roomUsedErr", ""); return; }
    state.pendingConfirmKey = null;
    if (state.activeRoomDetail && state.activeRoomDetail.room && String(state.activeRoomDetail.room.id) === String(roomId)) {
      leaveRoom();
      state.selectedSessionId = null;
    }
    leaveAbout();
    showToast(t("roomToastRemoved"), "success");
    await loadOrch({ force: true });
    goingRow = "";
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

  /* The first field that the server would refuse, and why: [field, text]. A token that was typed instead
     of the name of its variable must not even be sent. */
  function wrongChannelField(isSlack, isNew) {
    const name = dom.ccName.value.trim();
    const id = dom.ccChannelId.value.trim();
    if (isNew && !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(name)) return [dom.ccName, t("ccNameErr")];
    if (isNew && findChannel(name)) return [dom.ccName, t("ccNameTakenErr")];
    if (!dom.ccBot.value) return [dom.ccBot, noBotText()];
    if (id && !(isSlack ? /^[A-Z0-9]{4,32}$/ : /^\d{5,32}$/).test(id)) return [dom.ccChannelId, t(isSlack ? "ccIdErr_slack" : "ccIdErr_discord")];
    const secret = [dom.ccTokenEnv, dom.ccWebhookEnv, isSlack ? dom.ccSigningEnv : dom.ccPubkeyEnv].find(function (field) {
      const text = field.value.trim();
      return text && (!/^[A-Z][A-Z0-9_]{1,63}$/.test(text) || /^(?:[0-9A-F]{32}|[0-9A-F]{64})$/.test(text));
    });
    return secret ? [secret, tf("ccEnvErr", { name: secret.placeholder })] : null;
  }

  async function saveChannel(e) {
    e.preventDefault();
    const editingName = state.editingChannelName;
    const isSlack = state.channelCreateKind === "slack";
    clearMarks(dom.channelCreateForm);
    const wrong = wrongChannelField(isSlack, !editingName);
    if (wrong) { refuseField(wrong[0], wrong[1]); return; }
    const chIdVal = dom.ccChannelId.value.trim();
    const whVal = dom.ccWebhookEnv.value.trim();
    const tokVal = dom.ccTokenEnv.value.trim();
    const signVal = dom.ccSigningEnv.value.trim();
    const pubVal = dom.ccPubkeyEnv.value.trim();
    const payload = {
      kind: isSlack ? "slack" : "discord",
      bot_slug: dom.ccBot.value,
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
    await loadOrch({ force: true });
    const saved = findChannel(label);
    const works = !saved || isChannelConnected(saved);
    // Nobody is answered there before the owner turns that on.
    const isOff = !editingName && Boolean(saved) && !whyNotRead(saved) && !(saved.listener && saved.listener.running);
    if (works) showToast(isOff ? tf("channelToastNext", { name: label }) : t("channelToastSaved") + label, "success");
    // Like a new bot and a new group, a new channel opens.
    if (!editingName) openChat(chatKey("channel", label));
    // On its page stands the switch, and what is still missing, with the way out. That is the only message then.
    if ((!editingName || !works) && !isPage("about")) openPopup("about", editingName ? chatKey("channel", label) : undefined);
  }

  /* The bot itself has to be changed. Otherwise an AI has to be connected first. For a bot that is set to
     one AI the server does not say what else is connected. */
  function isFixedInBot(problem) {
    if (problem.ready.length > 0) return true;
    if (problem.code === "agent_not_allowed") return !state.agents || hasChannelAi();
    return ["no_provider", "routes_not_allowed"].indexOf(problem.code) < 0;
  }

  /* Is an AI connected that may answer other people? */
  function hasChannelAi() {
    return state.apiProviders.some(apiWorks) || agentList().some(function (ag) { return ag.logged_in && ["claude", "pi", "jeo"].indexOf(ag.agent) >= 0; });
  }

  /* The names of these AIs, as page "ai" has them. Before its list is loaded a good guess. */
  function aiNames(ids) {
    return ids.map(function (id) {
      const agent = agentList().find(function (ag) { return ag.agent === id; });
      const name = agent ? aiName(agent) : apiName(id);
      return name === id ? shortAiName(id) : name;
    }).join(", ");
  }

  /* Why bots of a channel cannot answer other people, and what they need for it. The first one is explained. */
  function channelProblemText(problems) {
    const first = problems[0];
    const out = [tf("channelProblem_" + first.code, {
      bot: botName(first.bot), agents: aiNames(first.agents), ais: aiNames(first.ready) || t("channelAllowedAis")
    })];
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
    await loadOrch({ force: true });
    return true;
  }

  async function removeChannel(name) {
    state.pendingConfirmKey = null;
    goingRow = chatKey("channel", name);
    if (await channelAction(name, "/remove", {}, t("channelToastRemoved") + name)) leaveAbout();
    goingRow = "";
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
    showToast(t("jevModeToastUpdated") + jevModeName(mode), "success");
    scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
  }

  /* --- Pages with a form --- */
  /* The starter bots stand above the form for an own bot. It waits for them, or it would jump down. */
  function renderNewBot() {
    dom.botCreateForm.hidden = !teamUi.page && !teamUi.loadError;
    renderStarterBots();
  }

  PAGES.newbot = {
    size: "page", node: "pg-newbot", owner: true, marks: ["team"],
    title: function () { return t("pageNewBot"); },
    open: function () {
      arrangeBotForm();
      syncFormOptions();
      loadTeam();
    },
    draw: renderNewBot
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
      state.threadForm.channel = name || "";
      arrangeThreadForm();
      syncFormOptions();
    }
  };

  /* The forms that make something new. What was typed in them stays when their page is closed. */
  function bindForms() {
    dom.botCreateForm.addEventListener("submit", createBot);
    dom.sessionCreateForm.addEventListener("submit", createSession);
    dom.roomCreateForm.addEventListener("submit", createRoom);
    dom.rcMembersChecks.addEventListener("change", renderSameNames);
    dom.channelCreateForm.addEventListener("submit", saveChannel);
    // The browser cannot show a problem in a field that is folded away.
    [dom.botCreateForm, dom.sessionCreateForm, dom.roomCreateForm, dom.channelCreateForm].forEach(function (form) {
      form.addEventListener("invalid", function (e) { showFormField(e.target, true); }, true);
    });
    dom.channelCreateToggle.addEventListener("click", function () { openChannelCreateForm(null); });
    dom.ccKindDiscord.addEventListener("click", function () { state.channelCreateKind = "discord"; syncChannelCreateKindFields(); });
    dom.ccKindSlack.addEventListener("click", function () { state.channelCreateKind = "slack"; syncChannelCreateKindFields(); });
  }

