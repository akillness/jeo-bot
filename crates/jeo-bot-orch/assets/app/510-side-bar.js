  /* Renderers */
  function renderSidebar() {
    dom.botsCountPill.textContent = String(state.bots.length);
    clearNode(dom.botSwitcher);

    const pendingByBot = new Map();
    state.tasksById.forEach(function (task) {
      if (task && task.state === "needs_confirm") {
        pendingByBot.set(task.bot_slug, (pendingByBot.get(task.bot_slug) || 0) + 1);
      }
    });
    const channelsByBot = new Map();
    for (let i = 0; i < state.channels.length; i += 1) {
      const ch = state.channels[i];
      if (!ch.bot_slug) continue;
      let set = channelsByBot.get(ch.bot_slug);
      if (!set) { set = new Set(); channelsByBot.set(ch.bot_slug, set); }
      set.add(ch.kind);
    }

    // The bot that leads the team comes first.
    const host = teamHostSlug();
    const bots = state.bots.filter(function (b) { return b.slug === host; })
      .concat(state.bots.filter(function (b) { return b.slug !== host; }));
    for (let i = 0; i < bots.length; i += 1) {
      const bot = bots[i];
      const selected = bot.slug === state.selectedBot;
      const btn = el("button", "bot-card" + (selected ? " is-selected" : ""));
      btn.type = "button";
      btn.setAttribute("role", "option");
      btn.setAttribute("data-bot-slug", bot.slug);
      btn.setAttribute("aria-selected", selected ? "true" : "false");

      btn.appendChild(makeBotAvatar(bot, ""));

      const body = el("div", "bot-card-body");
      const top = el("div", "bot-card-top");
      top.appendChild(el("span", "bot-card-name", bot.name || bot.slug));
      if (bot.slug === host) top.appendChild(el("span", "meta-pill", t("teamHost")));
      if (bot.paused) top.appendChild(el("span", "meta-pill is-paused", t("botPaused")));
      body.appendChild(top);
      body.appendChild(el("span", "bot-card-slug", "@" + bot.slug));
      btn.appendChild(body);

      const tags = el("div", "bot-card-tags");
      const chSet = channelsByBot.get(bot.slug);
      if (chSet && chSet.has("discord")) tags.appendChild(el("span", "channel-tag is-discord", "D"));
      if (chSet && chSet.has("slack")) tags.appendChild(el("span", "channel-tag is-slack", "S"));
      if ((pendingByBot.get(bot.slug) || 0) > 0) {
        const dot = el("span", "bot-pending-dot");
        dot.setAttribute("aria-label", t("statusNeedsConfirm"));
        tags.appendChild(dot);
      }
      if (tags.childNodes.length > 0) btn.appendChild(tags);

      btn.addEventListener("click", (function (slug) {
        return function () { switchBot(slug, false); };
      })(bot.slug));
      dom.botSwitcher.appendChild(btn);
    }

    // Active Sessions Quick-Jump
    const activeSessions = state.sessions.filter(function (s) { return s.status !== "archived"; });
    dom.sidebarSessionsCount.textContent = String(activeSessions.length);
    clearNode(dom.sidebarSessionList);
    if (activeSessions.length === 0) {
      dom.sidebarSessionList.appendChild(el("p", "sidebar-empty-hint", t("sidebarSessionsEmpty")));
    } else {
      for (let i = 0; i < Math.min(activeSessions.length, 6); i += 1) {
        const s = activeSessions[i];
        const isSel = String(state.selectedSessionId) === String(s.id) && state.activeView === "chat";
        const item = el("button", "sidebar-session-item" + (isSel ? " is-selected" : ""));
        item.type = "button";
        const dotCls = "sidebar-session-dot" + (s.status === "paused" ? " is-paused" : (" is-" + safeStr(s.kind)));
        item.appendChild(el("span", dotCls));
        item.appendChild(el("span", "sidebar-session-title", safeStr(s.title)));
        item.addEventListener("click", (function (sid) {
          return function () { openSessionInChat(sid); };
        })(s.id));
        dom.sidebarSessionList.appendChild(item);
      }
    }

    renderTeamBadge();

    // Nav Badges
    if (activeSessions.length > 0) {
      dom.navSessionsBadge.hidden = false;
      dom.navSessionsBadge.className = "nav-badge";
      dom.navSessionsBadge.textContent = String(activeSessions.length);
    } else {
      dom.navSessionsBadge.hidden = true;
    }

    const runningListeners = state.channels.filter(function (ch) { return ch.listener && ch.listener.running; }).length;
    if (runningListeners > 0) {
      dom.navChannelsBadge.hidden = false;
      dom.navChannelsBadge.className = "nav-badge is-ok";
      dom.navChannelsBadge.textContent = String(runningListeners);
    } else if (state.channels.length > 0) {
      dom.navChannelsBadge.hidden = false;
      dom.navChannelsBadge.className = "nav-badge";
      dom.navChannelsBadge.textContent = String(state.channels.length);
    } else {
      dom.navChannelsBadge.hidden = true;
    }

    const c = state.counts;
    const activeTasksCount = c.queued + c.running + c.needs_confirm;
    if (c.needs_confirm > 0) {
      dom.navTasksBadge.hidden = false;
      dom.navTasksBadge.className = "nav-badge is-confirm";
      dom.navTasksBadge.textContent = String(c.needs_confirm);
      dom.mobTasksBadge.hidden = false;
      dom.mobTasksBadge.textContent = String(c.needs_confirm);
    } else if (activeTasksCount > 0) {
      dom.navTasksBadge.hidden = false;
      dom.navTasksBadge.className = "nav-badge";
      dom.navTasksBadge.textContent = String(activeTasksCount);
      dom.mobTasksBadge.hidden = false;
      dom.mobTasksBadge.textContent = String(activeTasksCount);
    } else {
      dom.navTasksBadge.hidden = true;
      dom.mobTasksBadge.hidden = true;
    }

    const ev = state.evolve;
    const pendingSkills = (ev && ev.skills && Array.isArray(ev.skills.pending_confirm)) ? ev.skills.pending_confirm.length : 0;
    if (pendingSkills > 0) {
      dom.navSkillsBadge.hidden = false;
      dom.navSkillsBadge.className = "nav-badge is-confirm";
      dom.navSkillsBadge.textContent = String(pendingSkills);
    } else {
      dom.navSkillsBadge.hidden = true;
    }

    const onto = ev && ev.ontology ? ev.ontology : null;
    if (onto) {
      dom.navOntologyBadge.hidden = false;
      const halted = onto.drift && onto.drift.drift_halted;
      dom.navOntologyBadge.className = "nav-badge" + (halted ? " is-danger" : "");
      dom.navOntologyBadge.textContent = halted ? "HALT" : ("v" + Number((onto.drift && onto.drift.latest_version) || (onto.kg_storage && onto.kg_storage.schema_version) || 1));
    } else {
      dom.navOntologyBadge.hidden = true;
    }

    const jev = ev && ev.jev ? ev.jev : null;
    if (jev && jev.mode) {
      dom.navJevBadge.hidden = false;
      dom.navJevBadge.className = "nav-badge" + (jev.mode !== "off" ? " is-ok" : "");
      dom.navJevBadge.textContent = jev.mode;
    } else {
      dom.navJevBadge.hidden = true;
    }

    const cua = ev && ev.cua ? ev.cua : null;
    if (cua) {
      dom.navCuaBadge.hidden = false;
      dom.navCuaBadge.className = "nav-badge" + (cua.enabled ? " is-ok" : "");
      dom.navCuaBadge.textContent = cua.enabled ? "on" : "off";
    } else {
      dom.navCuaBadge.hidden = true;
    }

    clearNode(dom.sidebarBotSummary);
    const activeBot = getSelectedBotObj();
    if (!activeBot) { dom.sidebarBotSummary.hidden = true; return; }
    dom.sidebarBotSummary.hidden = false;
    const addRow = function (label, val) {
      const r = el("div", "summary-row");
      r.appendChild(el("span", "summary-key", label));
      r.appendChild(el("span", "summary-val", val));
      dom.sidebarBotSummary.appendChild(r);
    };
    if (activeBot.access_mode) addRow(t("summaryAccess"), activeBot.access_mode);
    addRow(t("summaryRoute"), truncate([activeBot.provider, activeBot.model].filter(Boolean).join("/") || "auto", 24));
    if (activeBot.effective_thinking) {
      addRow(t("summaryThinking"), activeBot.effective_thinking);
    }
    if (state.router && state.router.configured) {
      addRow(t("summaryRouter"), safeStr(state.router.strategy) + " · " + Number(state.router.route_count || 0));
    }
  }

