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

  /* --- Page "earlier": all conversations, also the archived ones. With a row of the list as its arg, only
     the conversations of that row. --- */
  // Whose name and buttons stand open below their row.
  const openEarlier = new Set();

  function renderSessionsView() {
    const own = isPage("earlier") ? safeStr(topLayer().arg) : "";
    const isShown = function (s) { return !own || rowOfSession(s) === own; };
    const active = state.sessions.filter(function (s) { return isShown(s) && s.status !== "archived"; });
    const archived = storedArchive().filter(isShown);
    reconcileChildren(dom.sessionsFilterBar, [["all", "listAll", active], ["archived", "listArchived", archived]], function (item) { return item[0]; }, function (item) {
      return JSON.stringify([state.lang, state.sessionFilter === item[0], item[2].length, state.archivedSessionsLoaded]);
    }, function (item) {
      const name = item[0];
      const btn = makeButton("session-filter:" + name, "", "", function () {
        state.sessionFilter = name;
        renderSessionsView();
        if (name === "archived") loadArchivedSessions({ force: true });
      });
      btn.className = "filter-tab-btn" + (state.sessionFilter === name ? " is-active" : "");
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", state.sessionFilter === name ? "true" : "false");
      btn.appendChild(el("span", "", t(item[1])));
      // Until the archived sessions are loaded, nobody knows how many there are.
      if (name !== "archived" || state.archivedSessionsLoaded) btn.appendChild(el("span", "filter-tab-count", String(item[2].length)));
      return btn;
    });

    // The newest first. A card in which something is being typed or pressed stays as it is, and all keep
    // their places while one of them is used.
    const cards = Array.from(dom.sessionsGrid.children);
    const places = new Map(cards.map(function (card, i) { return [card.getAttribute("data-node-key"), i]; }));
    const heldCard = function (id) {
      const existing = cards[places.get(id)];
      return existing && isCardHeld(existing) ? existing : null;
    };
    const items = (state.sessionFilter === "archived" ? archived : active).slice().sort(lastUsedFirst).map(function (s) {
      return { id: String(s.id), session: s, row: earlierRow(s), held: heldCard(String(s.id)) };
    });
    const isHeld = items.some(function (item) { return item.held; });
    if (isHeld) state.dirty.sessions = true;
    if (isHeld || isInUse(dom.sessionsGrid)) {
      const place = function (item) { return places.has(item.id) ? places.get(item.id) : cards.length; };
      items.sort(function (a, b) { return place(a) - place(b); });
    }
    if (items.length === 0) items.push({ id: "none" });
    const words = state.sessionFilter === "archived" ? (state.archivedSessionsLoaded ? "listNoArchived" : "listLoading") : "aboutNoEarlier";
    reconcileChildren(dom.sessionsGrid, items, function (item) { return item.id; }, function (item) {
      if (item.held) return renderedSigs.get(item.held);
      const isOpen = openEarlier.has(item.id);
      return JSON.stringify(item.session ? [
        state.lang, state.isOwner, item.session, item.row, item.row.faces.map(function (slug) { return (findBot(slug) || {}).avatar; }),
        isOpen && [state.pendingConfirmKey === "del_session:" + item.id, state.modeSelectSig]
      ] : [state.lang, words]);
    }, function (item) { return item.session ? buildEarlierRow(item.session, item.row) : el("div", "empty-state", t(words)); });
  }

  PAGES.earlier = {
    size: "page", node: "view-sessions", marks: ["sessions"],
    title: function (row) {
      const chat = row ? chatInfo(row) : null;
      return (chat ? chat.name + ": " : "") + t("pageEarlier");
    },
    open: function (row) {
      if (row) state.sessionFilter = "all";
      openEarlier.clear();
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

  /* What the row of a stored conversation says. */
  function earlierRow(s) {
    const count = s.task_count > 0 ? tf("aboutTasks", { n: s.task_count }) : "";
    const row = sessionRow(s, "");
    // On the page of one bot its name stands in the title.
    if (count) row.text = (topLayer() || {}).arg ? count : row.text + " · " + count;
    row.key = "earlier:" + s.id;
    row.clock = rowTime(s.updated_at);
    row.paused = s.status === "paused";
    return row;
  }

  /* One conversation: a tap opens it, and "..." unfolds its name and what can be done with it. The messages
     of a group that was removed are gone, so there is nothing to open. */
  function buildEarlierRow(s, row) {
    const sid = String(s.id);
    const box = el("div", "earlier-item");
    box.setAttribute("data-session-card", sid);
    const line = el("div", "earlier-line");
    const isOpen = openEarlier.has(sid);
    const unfold = function () {
      if (isOpen) openEarlier.delete(sid);
      else openEarlier.add(sid);
      redrawCards();
    };
    line.appendChild(makeChatButton(row, s.kind === "room" && !getRoomById(s.room_id) ? unfold : function () { openChat(sid); }));
    const more = makeButton("session-more:" + sid, "", "", unfold);
    more.className = "icon-btn earlier-more";
    more.setAttribute("aria-label", tf("rowMore", { name: safeStr(s.title) }));
    more.setAttribute("aria-expanded", isOpen ? "true" : "false");
    more.appendChild(makeSvgIcon("more", ""));
    line.appendChild(more);
    box.appendChild(line);
    if (isOpen) box.appendChild(buildSessionCard(s));
    return box;
  }

  /* The name of a conversation. It is saved with the button or with Enter. */
  function buildSessionName(s) {
    const sid = String(s.id);
    // While the field has the focus the card stays, also after the name was saved.
    const stored = function () { return safeStr((getSessionById(sid) || s).title); };
    const typed = (state.sessionDrafts[sid] || {}).title;
    const canSave = function () { return Boolean(input.value.trim()) && input.value.trim() !== stored(); };
    const save = async function () {
      if (!canSave()) return;
      saveBtn.disabled = true;
      const isSaved = await updateSession(s.id, { title: input.value.trim() });
      saveBtn.disabled = !canSave();
      // The button is off now and has lost the focus.
      if (isSaved) goOnAt((s.status === "archived" ? "session-restore:" : "session-pause:") + sid);
    };
    const input = makeText("session-name:" + sid, typed === undefined ? stored() : typed, 120, "", function (text) {
      if (text === stored()) delete state.sessionDrafts[sid];
      else state.sessionDrafts[sid] = { title: text };
      saveBtn.disabled = !canSave();
    });
    const saveBtn = makeButton("session-save:" + sid, "btn-ghost btn-sm", t("sessionSave"), save, !canSave());
    // The page "about" keeps its card while page "earlier" shows another one of the same conversation.
    input.id = safeStr(state.page) + "-name-" + sid;
    input.addEventListener("keydown", function (e) {
      if (isImeKey(e) || e.key !== "Enter") return;
      e.preventDefault();
      save();
    });
    const field = makeField(t("aboutName"), input);
    field.classList.add("card-field");
    const line = el("div", "name-line");
    line.appendChild(input);
    line.appendChild(saveBtn);
    field.appendChild(line);
    return field;
  }

  /* What answers in a group: the same for all its bots, or as each of them is set. Saved at once. */
  function buildGroupChoices(s) {
    const sid = String(s.id);
    const box = el("div", "card-field card-choices");
    const mode = makeModeChoice("session-mode:" + sid, t("aboutAsSet"), safeStr(s.mode), function (value) { updateSession(s.id, { mode: value || null }); });
    const thinking = makeSelect("session-thinking:" + sid, [["", t("aboutAsSet")]].concat(thinkingChoices()), safeStr(s.thinking), function (value) {
      updateSession(s.id, { thinking: value || null });
    });
    mode.id = safeStr(state.page) + "-mode-" + sid;
    thinking.id = safeStr(state.page) + "-thinking-" + sid;
    box.appendChild(makeField(t("formModel"), mode));
    box.appendChild(makeField(t("formThink"), thinking));
    return box;
  }

  /* What can be done with a conversation. A paired phone may not delete. */
  function buildSessionCard(s) {
    const sid = String(s.id);
    const card = el("div", "link-list");
    card.setAttribute("data-session-card", sid);
    const change = function (action, label, status, next) {
      card.appendChild(makeActRow(action + ":" + sid, t(label), async function () {
        if (await updateSession(s.id, { status: status })) goOnAt((next || action) + ":" + sid);
      }));
    };
    card.appendChild(buildSessionName(s));
    if (s.kind === "room" && getRoomById(s.room_id)) card.appendChild(buildGroupChoices(s));
    if (s.status === "archived") change("session-restore", "sessionRestore", "active", "session-archive");
    else {
      if (s.status === "paused") change("session-pause", "sessionResume", "active");
      else change("session-pause", "sessionPause", "paused");
      change("session-archive", "sessionArchive", "archived", "session-restore");
    }
    if (state.isOwner) {
      const remove = makeLossRow("session-delete:" + sid, "del_session:" + sid, "sessionDelete", "sessionConfirmDelete", async function () {
        await deleteSession(s.id);
        goOnAt("session-filter:" + state.sessionFilter);
      });
      card.appendChild(remove);
      card.appendChild(explain(remove, t("sessionDelete"), "aboutDeleteNote"));
    }
    return card;
  }

  /* The name of the AI that answers for a bot, with the words of the list of models. */
  function botAiName(bot) {
    const mode = safeStr(bot.execution_mode);
    const fixed = [bot.provider, bot.model].filter(Boolean).join("/");
    if (!mode || mode === "auto" || mode === "router:default") return fixed || t("modelAuto");
    const known = Array.from(dom.modeSelect.options).find(function (option) { return option.value === mode; });
    return known ? known.textContent : mode.slice(mode.indexOf(":") + 1);
  }

  /* What a bot is set to, and what can be done with it. */
  function buildFleetBotCard(b) {
    const card = el("div", "link-list");
    card.appendChild(el("p", "card-facts", [
      "@" + safeStr(b.slug), b.access_mode ? t("aboutAccess_" + safeStr(b.access_mode).replace(/-/g, "_")) : "",
      tf("aboutAi", { model: botAiName(b) }), tf("aboutThink", { level: thinkingWord(b.effective_thinking || "auto") })
    ].filter(Boolean).join(" · ")));
    // A paired phone may change nothing here.
    if (!state.isOwner) return card;
    card.appendChild(makeLinkRow("bot-edit-open:" + b.slug, tf("aboutEdit", { bot: safeStr(b.name || b.slug) }), hasBotEdits(b.slug) ? t("notSaved") : "", function () { openBotEditor(b.slug); }));
    card.appendChild(makeActRow("bot-pause:" + b.slug, t(b.paused ? "botResume" : "botPause"), function () { toggleBotPause(b.slug, !b.paused); }));
    const key = "del_bot:" + b.slug;
    const remove = makeLossRow("bot-remove:" + b.slug, key, "botRemove", "botConfirmRemove", function () { removeBot(b.slug); });
    const loss = state.pendingConfirmKey === key ? teamLossText(b.slug) : "";
    if (loss) {
      const warning = el("div", "alert-banner is-warn card-banner", loss);
      warning.id = "bot-remove-loss";
      remove.setAttribute("aria-describedby", warning.id);
      card.appendChild(warning);
    }
    card.appendChild(remove);
    return card;
  }

  /* What the bots of a group did since your last message, counted as the server does it: a pass that was
     stopped does not count. Null while the group is not loaded. */
  function groupWork(room) {
    const detail = state.activeRoomDetail;
    if (!detail || String(detail.room.id) !== String(room.id)) return null;
    const asked = detail.messages.filter(function (m) { return m.root_human_seq === m.sequence; }).pop();
    const passes = asked ? detail.handoffs.filter(function (h) { return h.root_human_seq === asked.sequence; }) : [];
    const counted = passes.filter(function (h) { return h.status !== "capped" && h.status !== "cancelled_by_stop"; });
    return {
      hops: counted.reduce(function (most, h) { return Math.max(most, Number(h.hop || 0)); }, 0),
      turns: counted.length,
      passes: passes.map(function (h) { return [safeStr(h.to_bot), safeStr(h.status)]; })
    };
  }

  function buildMemberChip(slug) {
    const chip = makeButton("group-member:" + slug, "", "", function () { openChat(chatKey("bot", slug)); });
    chip.className = "member-chip";
    chip.disabled = !findBot(slug);
    chip.appendChild(makeBotAvatar(slug, ""));
    chip.appendChild(el("span", "", botName(slug)));
    return chip;
  }

  /* The members of a group, how far they went, and what can be done with it. */
  function buildFleetRoomCard(rm) {
    const box = el("div", "about-parts");
    const members = el("div", "member-chips");
    rm.members.forEach(function (slug) { members.appendChild(buildMemberChip(slug)); });
    box.appendChild(aboutSection(t("aboutMembers"), [members]));

    const work = groupWork(rm);
    const card = el("div", "link-list");
    if (work) {
      const facts = el("div", "card-facts");
      facts.appendChild(el("p", "", tf("aboutHops", { a: work.hops, b: Number(rm.max_hops || 4) })));
      facts.appendChild(el("p", "", tf("aboutTurns", { a: work.turns, b: Number(rm.max_turns || 8) })));
      const pills = el("div", "session-meta-row");
      work.passes.slice(-8).forEach(function (pass) {
        pills.appendChild(el("span", "status-pill status-" + pass[1].replace(/[^a-z0-9_]/gi, ""), botName(pass[0]) + ": " + knownText("pass_", pass[1])));
      });
      if (work.passes.length > 0) facts.appendChild(pills);
      card.appendChild(facts);
    }
    card.appendChild(makeActRow("room-stop:" + rm.id, t("aboutStopGroup"), function () { stopRoom(rm.id); }));
    if (state.isOwner) {
      card.appendChild(makeLossRow("room-remove:" + rm.id, "del_room:" + rm.id, "roomRemove", "roomConfirmRemove", function () { removeRoom(rm.id); }));
    }
    const part = aboutSection("", [card]);
    const name = el("div", "field-name");
    const title = el("h3", "menu-group-title", t("aboutLimits"));
    name.appendChild(title);
    name.appendChild(explain(title, t("aboutLimits"), "aboutLimitsTip"));
    part.insertBefore(name, card);
    box.appendChild(part);
    return box;
  }
