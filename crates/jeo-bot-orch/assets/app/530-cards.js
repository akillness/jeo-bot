  /* Page "status": what runs, in numbers. */
  function renderKpiTiles() {
    const orch = state.orch || {};
    const backendName = safeStr(orch.resolved || orch.configured || "headless");
    const backendAvail = orch.tmux_available ? t("kpiAvailable") : (backendName === "headless" ? t("kpiAvailable") : t("kpiUnavailable"));
    const listenerCount = state.channels.filter(function (ch) { return ch.listener && ch.listener.running; }).length;
    const ex = state.executor || { enabled: false, dry_run: false };
    const exLabel = !ex.enabled ? t("execObserver") : (ex.dry_run ? t("execDryRun") : t("execLive"));

    clearNode(dom.sessionsKpiBar);
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiBackend"), backendName, backendAvail, orch.tmux_available ? "is-ok" : "is-accent", true));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiBots"), state.bots.length, "", ""));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiListeners"), listenerCount, tf("kpiChannels", { n: state.channels.length }), listenerCount > 0 ? "is-ok" : ""));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiRooms"), state.rooms.length, "", state.rooms.length > 0 ? "is-accent" : ""));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiExecutor"), exLabel, "", ex.enabled && !ex.dry_run ? "is-ok" : "", true));
  }

  /* The row in the list of chats that a stored conversation belongs to. When its group or channel was
     removed it is found at the bot, which cannot be removed before it is deleted. */
  function rowOfSession(s) {
    if (s.kind === "room" && getRoomById(s.room_id)) return chatKey("room", s.room_id);
    return s.channel_name && findChannel(s.channel_name) ? chatKey("channel", s.channel_name) : chatKey("bot", s.bot_slug);
  }

  /* Page "earlier": all conversations, also the archived ones. With a row of the list as its arg, only
     the conversations of that row. */
  function renderSessionsView() {
    const own = isPage("earlier") ? safeStr(topLayer().arg) : "";
    const isShown = function (s) { return !own || rowOfSession(s) === own; };
    const active = state.sessions.filter(function (s) { return isShown(s) && s.status !== "archived"; });
    const archived = (state.archivedSessionsLoaded ? state.archivedSessions : state.sessions.filter(function (s) { return s.status === "archived"; })).filter(isShown);
    // Filter Tabs
    const restoreTabFocus = captureActionFocus(dom.sessionsFilterBar);
    clearNode(dom.sessionsFilterBar);
    const filters = own ? ["all", "archived"] : SESSION_FILTERS;
    for (let i = 0; i < filters.length; i += 1) {
      const f = filters[i];
      const count = f === "archived" ? archived.length : active.filter(function (s) { return f === "all" || s.kind === f; }).length;
      const lbl = f === "all" ? t("filterAll") : (f === "archived" ? t("filterArchived") : kindLabel(f));
      const btn = el("button", "filter-tab-btn" + (state.sessionFilter === f ? " is-active" : ""));
      btn.type = "button";
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", state.sessionFilter === f ? "true" : "false");
      btn.setAttribute("data-action", "session-filter:" + f);
      btn.appendChild(el("span", "", lbl));
      // Until the archived sessions are loaded, nobody knows how many there are.
      if (f !== "archived" || state.archivedSessionsLoaded) btn.appendChild(el("span", "filter-tab-count", String(count)));
      btn.addEventListener("click", (function (fk) {
        return function () {
          state.sessionFilter = fk;
          renderSessionsView();
          if (fk === "archived") loadArchivedSessions({ force: true });
        };
      })(f));
      dom.sessionsFilterBar.appendChild(btn);
    }
    restoreTabFocus();

    // Sessions Grid (skip replacing a held card to preserve active typing)
    const filtered = state.sessionFilter === "archived"
      ? archived
      : active.filter(function (s) { return state.sessionFilter === "all" || s.kind === state.sessionFilter; });
    const restoreFocus = captureActionFocus(dom.sessionsGrid);

    if (filtered.length === 0) {
      clearNode(dom.sessionsGrid);
      const none = state.sessionFilter === "all" && state.sessions.length === 0;
      const empty = el("div", "empty-state", t(none ? "sessionsNone" : "sessionsEmpty"));
      if (state.selectedBot) empty.appendChild(makeButton("sessions-new", "btn-primary btn-sm", t("newChat"), function () { startNewChat(state.selectedBot); }));
      dom.sessionsGrid.appendChild(empty);
    } else {
      const existingById = Object.create(null);
      const oldNodes = Array.prototype.slice.call(dom.sessionsGrid.children);
      for (let i = 0; i < oldNodes.length; i += 1) {
        const sid = oldNodes[i].getAttribute("data-session-card");
        if (sid) existingById[sid] = oldNodes[i];
        else dom.sessionsGrid.removeChild(oldNodes[i]);
      }
      const desiredIds = new Set();
      const inOrder = [];
      let held = false;
      for (let i = 0; i < filtered.length; i += 1) {
        const s = filtered[i];
        const sid = String(s.id);
        desiredIds.add(sid);
        const existing = existingById[sid] || null;
        if (existing && isCardHeld(existing)) { held = true; state.dirty.sessions = true; continue; }
        const card = buildSessionCard(s);
        if (existing) dom.sessionsGrid.replaceChild(card, existing);
        else dom.sessionsGrid.appendChild(card);
        inOrder.push(card);
      }
      Object.keys(existingById).forEach(function (sid) {
        if (!desiredIds.has(sid) && existingById[sid].parentNode === dom.sessionsGrid) {
          dom.sessionsGrid.removeChild(existingById[sid]);
        }
      });
      // New cards were added at the end. A held card stays where it is, and so do the others.
      if (!held) inOrder.forEach(function (card) { dom.sessionsGrid.appendChild(card); });
      restoreFocus();
    }
  }

  PAGES.earlier = {
    size: "page", node: "view-sessions", marks: ["sessions"],
    title: function (row) {
      const chat = row ? chatInfo(row) : null;
      return (chat ? chat.name + ": " : "") + t("pageEarlier");
    },
    open: function (row) {
      if (row) state.sessionFilter = "all";
      loadOrch();
      if (row || state.sessionFilter === "archived") loadArchivedSessions();
    },
    draw: renderSessionsView
  };

  /* The same card stands on page "earlier" and under the name of the chat. */
  function redrawCards() {
    markDirty({ sessions: true, channels: true });
    flushRender();
  }

  function buildSessionCard(s) {
    const sid = String(s.id);
    const draft = state.sessionDrafts[sid] || {};
    const card = el("div", "session-card is-active-kind-" + safeStr(s.kind || "direct"));
    card.setAttribute("data-session-card", sid);

    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(makeKindBadge(s.kind));
    left.appendChild(el("span", "status-pill status-" + safeStr(s.status || "active"), knownText("sessionStatus_", s.status || "active")));
    if (s.listener && s.listener.running) {
      left.appendChild(el("span", "badge badge-live", t("pollRunning")));
    }
    if (s.pending_confirm_count > 0) {
      left.appendChild(el("span", "badge badge-confirm", s.pending_confirm_count + " " + t("needsYou")));
    }
    head.appendChild(left);
    head.appendChild(el("span", "task-time", formatTimestamp(s.updated_at || s.created_at, true)));
    card.appendChild(head);

    card.appendChild(el(isPage("about") ? "h4" : "h3", "session-title", safeStr(s.title)));

    const meta = el("div", "session-meta-row");
    if (s.bot_slug) meta.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(s.bot_slug)));
    if (s.channel_name) meta.appendChild(el("span", "meta-pill", "#" + safeStr(s.channel_name)));
    if (s.room && s.room.name) meta.appendChild(el("span", "meta-pill", t("kindRoom") + ": " + safeStr(s.room.name)));
    if (s.task_count > 0) meta.appendChild(el("span", "meta-pill", tf("sessionTasks", { n: s.task_count })));
    if (s.room && s.room.active_handoff_count > 0) {
      meta.appendChild(el("span", "meta-pill is-warn", s.room.active_handoff_count + " " + t("roomActiveLabel")));
    }
    card.appendChild(meta);

    // Inline Bot / Mode / Thinking controls
    const cfg = el("div", "session-config-grid");
    const botSel = el("select", "select-input input-sm");
    botSel.setAttribute("aria-label", safeStr(s.title) + " " + t("ccBot"));
    for (let i = 0; i < state.bots.length; i += 1) {
      const opt = el("option", "", "@" + state.bots[i].slug);
      opt.value = state.bots[i].slug;
      if (state.bots[i].slug === (draft.bot_slug || s.bot_slug)) opt.selected = true;
      botSel.appendChild(opt);
    }
    const modeInp = el("input", "text-input input-sm mono-input");
    modeInp.type = "text";
    modeInp.placeholder = t("labelMode");
    modeInp.setAttribute("aria-label", safeStr(s.title) + " " + t("labelMode"));
    modeInp.value = draft.mode !== undefined ? draft.mode : safeStr(s.mode);
    const thinkSel = el("select", "select-input input-sm");
    thinkSel.setAttribute("aria-label", safeStr(s.title) + " " + t("labelThinking"));
    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const defOpt = el("option", "", t("defaultOption"));
    defOpt.value = "";
    thinkSel.appendChild(defOpt);
    for (let i = 0; i < levels.length; i += 1) {
      const opt = el("option", "", levels[i]);
      opt.value = levels[i];
      if (levels[i] === (draft.thinking !== undefined ? draft.thinking : safeStr(s.thinking))) opt.selected = true;
      thinkSel.appendChild(opt);
    }
    const saveDraft = function () {
      const prev = state.sessionDrafts[sid] || {};
      state.sessionDrafts[sid] = Object.assign({}, prev, {
        bot_slug: botSel.value,
        mode: modeInp.value,
        thinking: thinkSel.value
      });
    };
    botSel.addEventListener("change", saveDraft);
    modeInp.addEventListener("input", saveDraft);
    thinkSel.addEventListener("change", saveDraft);
    if (s.kind !== "room") cfg.appendChild(botSel);
    cfg.appendChild(modeInp);
    cfg.appendChild(thinkSel);
    card.appendChild(cfg);

    // Write to the bot or the room, or post in the channel
    const isChannel = s.kind === "discord" || s.kind === "slack";
    const writeLabel = tf("sessionWrite_" + (isChannel ? "channel" : (s.kind === "room" ? "room" : "direct")), { bot: roomCallExample(getRoomById(s.room_id)) });
    const dispRow = el("div", "session-dispatch-row" + (isChannel ? " is-channel" : ""));
    const dispInp = el("input", "text-input input-sm");
    dispInp.type = "text";
    dispInp.placeholder = writeLabel;
    dispInp.setAttribute("aria-label", safeStr(s.title) + " " + writeLabel);
    dispInp.value = typeof draft.dispatch === "string" ? draft.dispatch : "";
    dispInp.addEventListener("input", function () {
      const prev = state.sessionDrafts[sid] || {};
      state.sessionDrafts[sid] = Object.assign({}, prev, { dispatch: dispInp.value });
    });
    const dispBtn = el("button", "btn " + (isChannel ? "btn-ghost" : "btn-primary") + " btn-xs", t(isChannel ? "sessionPostBtn" : "sessionDispatchBtn"));
    dispBtn.type = "button";
    dispBtn.setAttribute("data-action", "session-dispatch:" + sid);
    const submitDispatch = async function () {
      if (dispBtn.disabled) return;
      const prompt = dispInp.value.trim();
      if (!prompt) { showToast(t("toastEmptyPrompt"), "warn"); return; }
      dispBtn.disabled = true;
      card.setAttribute("data-busy", "1");
      let ok = false;
      try {
        ok = await dispatchSession(s.id, prompt, "send");
      } finally {
        dispBtn.disabled = false;
        card.removeAttribute("data-busy");
        scheduleRender({ sessions: true });
      }
      if (ok) {
        dispInp.value = "";
        if (state.sessionDrafts[sid]) {
          delete state.sessionDrafts[sid].dispatch;
          if (Object.keys(state.sessionDrafts[sid]).length === 0) delete state.sessionDrafts[sid];
        }
      }
    };
    const ask = function () { askInSession(s.id, dispInp.value.trim()); };
    dispBtn.addEventListener("click", submitDispatch);
    dispInp.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key !== "Enter") return;
      e.preventDefault();
      // In a channel, Enter must not publish a question that was meant for the bot.
      if (isChannel && dispInp.value.trim()) ask();
      else submitDispatch();
    });
    dispRow.appendChild(dispInp);
    // What a button does stands below, because a touch screen shows no tooltip.
    const hints = el("div", "session-hints");
    const addButton = function (btn, hint) {
      dispRow.appendChild(btn);
      if (!hint) return;
      const line = el("p", "form-hint");
      line.id = "hint-" + hint + "-" + sid;
      line.appendChild(el("strong", "", btn.textContent + ": "));
      line.appendChild(el("span", "", t(hint)));
      hints.appendChild(line);
      btn.setAttribute("aria-describedby", line.id);
    };
    if (isChannel) addButton(makeButton("session-ask:" + sid, "btn-primary btn-xs", t("sessionAskBtn"), ask), "sessionAskHint");
    // Only the owner speaks and listens in a channel.
    if (!isChannel || state.isOwner) addButton(dispBtn, isChannel ? "sessionPostHint" : "");
    if (isChannel && state.isOwner) {
      addButton(makeButton("session-poll:" + sid, "btn-ghost btn-xs", t("sessionPollOnceBtn"), function () {
        dispatchSession(s.id, "", "poll_once");
      }), "sessionPollOnceHint");
    }
    card.appendChild(dispRow);
    if (isChannel) card.appendChild(hints);

    // Actions Row
    const actions = el("div", "session-actions");
    const leftActs = el("div", "session-actions-group");
    const openBtn = el("button", "btn btn-accent btn-xs", t("sessionOpen"));
    openBtn.type = "button";
    openBtn.setAttribute("data-action", "session-open:" + sid);
    openBtn.addEventListener("click", function () { openSessionInChat(s.id); });
    leftActs.appendChild(openBtn);

    const saveBtn = el("button", "btn btn-ghost btn-xs", t("sessionSave"));
    saveBtn.type = "button";
    saveBtn.setAttribute("data-action", "session-save:" + sid);
    saveBtn.addEventListener("click", function () {
      const patch = { mode: modeInp.value.trim() || null, thinking: thinkSel.value || null };
      if (s.kind !== "room" && botSel.value) patch.bot_slug = botSel.value;
      updateSession(s.id, patch);
    });
    leftActs.appendChild(saveBtn);
    actions.appendChild(leftActs);

    const rightActs = el("div", "session-actions-group");
    if (s.status === "archived") {
      const resBtn = el("button", "btn btn-ghost btn-xs", t("sessionRestore"));
      resBtn.type = "button";
      resBtn.setAttribute("data-action", "session-restore:" + sid);
      resBtn.addEventListener("click", function () { updateSession(s.id, { status: "active" }); });
      rightActs.appendChild(resBtn);
    } else {
      const pBtn = el("button", "btn btn-ghost btn-xs", s.status === "paused" ? t("sessionResume") : t("sessionPause"));
      pBtn.type = "button";
      pBtn.setAttribute("data-action", "session-pause:" + sid);
      pBtn.addEventListener("click", function () {
        updateSession(s.id, { status: s.status === "paused" ? "active" : "paused" });
      });
      rightActs.appendChild(pBtn);
      const archBtn = el("button", "btn btn-ghost btn-xs", t("sessionArchive"));
      archBtn.type = "button";
      archBtn.setAttribute("data-action", "session-archive:" + sid);
      archBtn.addEventListener("click", function () { updateSession(s.id, { status: "archived" }); });
      rightActs.appendChild(archBtn);
    }
    const delKey = "del_session:" + sid;
    const isConfirmDel = state.pendingConfirmKey === delKey;
    const delBtn = el("button", "btn btn-danger btn-xs", isConfirmDel ? t("sessionConfirmDelete") : t("sessionDelete"));
    delBtn.type = "button";
    delBtn.setAttribute("data-action", "session-delete:" + sid);
    delBtn.addEventListener("click", function () {
      if (isConfirmDel) deleteSession(s.id);
      else { state.pendingConfirmKey = delKey; redrawCards(); }
    });
    // A paired phone may not delete.
    if (state.isOwner) rightActs.appendChild(delBtn);
    actions.appendChild(rightActs);
    card.appendChild(actions);
    return card;
  }

  /* What a bot is set to, and what can be done with it. */
  function buildFleetBotCard(b) {
    const card = el("div", "glass-card");
    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(makeBotAvatar(b, ""));
    const titles = el("div");
    titles.appendChild(el("div", "agent-name", safeStr(b.name || b.slug)));
    titles.appendChild(el("div", "mono-cell agent-slug", "@" + safeStr(b.slug)));
    left.appendChild(titles);
    head.appendChild(left);
    if (b.paused) head.appendChild(el("span", "badge badge-danger", t("botPaused")));
    card.appendChild(head);

    const meta = el("div", "session-meta-row");
    if (b.access_mode) meta.appendChild(el("span", "meta-pill", safeStr(b.access_mode)));
    const rt = [b.provider, b.model].filter(Boolean).join("/") || "auto";
    meta.appendChild(el("span", "meta-pill", truncate(rt, 28)));
    if (b.effective_thinking) meta.appendChild(el("span", "meta-pill is-thinking", safeStr(b.effective_thinking)));
    card.appendChild(meta);
    if (b.description) card.appendChild(el("div", "confirm-context", truncate(botDescription(b), 100)));

    const acts = el("div", "session-actions-group");
    if (state.isOwner) acts.appendChild(makeButton("bot-pause:" + b.slug, "btn-ghost btn-sm", b.paused ? t("botResume") : t("botPause"), function () { toggleBotPause(b.slug, !b.paused); }));
    acts.appendChild(makeButton("bot-edit-open:" + b.slug, "btn-ghost btn-sm", t("botEdit") + (hasBotEdits(b.slug) ? " · " + t("notSaved") : ""), function () { openBotEditor(b.slug); }));

    const key = "del_bot:" + b.slug;
    const confirming = state.pendingConfirmKey === key;
    const remove = makeButton("bot-remove:" + b.slug, "btn-danger btn-sm", confirming ? t("botConfirmRemove") : t("botRemove"), function () {
      if (confirming) removeBot(b.slug);
      else { state.pendingConfirmKey = key; redrawCards(); }
    });
    if (state.isOwner) acts.appendChild(remove);
    const loss = confirming ? teamLossText(b.slug) : "";
    if (loss) {
      const warning = el("div", "alert-banner is-warn", loss);
      warning.id = "bot-remove-loss";
      remove.setAttribute("aria-describedby", warning.id);
      card.appendChild(warning);
    }
    card.appendChild(acts);
    return card;
  }

  /* The members and the limits of a group, and what can be done with it. */
  function buildFleetRoomCard(rm) {
    const card = el("div", "glass-card");
    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(makeKindBadge("room"));
    left.appendChild(el("h4", "card-title", safeStr(rm.name)));
    head.appendChild(left);
    if (rm.active_handoff_count > 0) {
      head.appendChild(el("span", "badge badge-confirm", rm.active_handoff_count + " " + t("roomActiveLabel")));
    }
    card.appendChild(head);

    const meta = el("div", "session-meta-row");
    (Array.isArray(rm.members) ? rm.members : []).forEach(function (slug) { meta.appendChild(el("span", "meta-pill is-bot", "@" + slug)); });
    meta.appendChild(el("span", "meta-pill", Number(rm.message_count || 0) + " " + t("roomMessagesLabel")));
    meta.appendChild(el("span", "meta-pill", Number(rm.handoff_count || 0) + " " + t("roomHandoffsLabel")));
    meta.appendChild(el("span", "meta-pill", tf("roomLimits", { hops: Number(rm.max_hops || 4), turns: Number(rm.max_turns || 8) })));
    card.appendChild(meta);

    const acts = el("div", "session-actions-group");
    acts.appendChild(makeButton("room-stop:" + rm.id, "btn-confirm btn-sm", t("roomStop"), function () { stopRoom(rm.id); }));
    const key = "del_room:" + rm.id;
    const confirming = state.pendingConfirmKey === key;
    const remove = makeButton("room-remove:" + rm.id, "btn-danger btn-sm", confirming ? t("roomConfirmRemove") : t("roomRemove"), function () {
      if (confirming) removeRoom(rm.id);
      else { state.pendingConfirmKey = key; redrawCards(); }
    });
    if (state.isOwner) acts.appendChild(remove);
    card.appendChild(acts);
    return card;
  }
