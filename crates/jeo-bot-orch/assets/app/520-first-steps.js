  function renderTopbar() {
    dom.topbarTitle.textContent = t(viewTitleKey(state.activeView));
    const bot = getSelectedBotObj();
    if (bot && state.activeView !== "team") {
      dom.topbarBotPill.hidden = false;
      dom.topbarBotPill.textContent = "@" + bot.slug;
    } else {
      dom.topbarBotPill.hidden = true;
    }
    const pendingSkills = (state.evolve && state.evolve.skills && Array.isArray(state.evolve.skills.pending_confirm))
      ? state.evolve.skills.pending_confirm.length
      : 0;
    const totalNeedsYou = Number(state.counts.needs_confirm || 0) + pendingSkills + teamQuestions();
    dom.needsYouBtn.hidden = totalNeedsYou === 0;
    // On a narrow phone there is no room for both.
    dom.topbarBotPill.classList.toggle("is-beside-waiting", totalNeedsYou > 0);
    dom.needsYouCount.textContent = String(totalNeedsYou);
  }

  function makeStatCard(label, value, note, toneClass, smallValue) {
    const card = el("div", "stat-card" + (toneClass ? " " + toneClass : ""));
    card.appendChild(el("span", "stat-card-label", label));
    card.appendChild(el("span", "stat-card-value" + (smallValue ? " is-sm" : ""), safeStr(value)));
    if (note) card.appendChild(el("span", "stat-card-note", safeStr(note)));
    return card;
  }

  /* --- First steps, on top of the first page --- */
  function anAiIsConnected() {
    const agents = state.agents && Array.isArray(state.agents.agents) ? state.agents.agents : [];
    return agents.some(function (a) { return a && a.logged_in; }) ||
      state.apiProviders.some(function (p) { return p && p.available; });
  }

  /* An answer of a real AI. A dry run and the stand-in of a home without an AI do not count. */
  function hasRealAnswer() {
    return Array.from(state.tasksById.values()).some(function (task) {
      return task && task.state === "done" && !task.dry_run && task.provider !== "mock";
    });
  }

  function startSteps() {
    // The host is the bot to talk to, even before the team is switched on.
    const host = teamUi.live ? safeStr(teamUi.live.host_slug) : "";
    const bot = host && findBot(host) ? host : state.selectedBot;
    // Bots of one's own are as good as the starter bots. A chosen team still has to be switched on.
    const own = !host && state.bots.length > 0;
    return [
      { id: "ai", done: anAiIsConnected(), title: t("startAi"), hint: t("startAiHint"), button: t("startAiBtn"), open: openAiSetup },
      {
        id: "bots", done: own || Boolean(teamHostSlug()), title: t(own ? "startOwnBot" : "startBots"),
        hint: tf("startBotsHint", { team: t("teamOn") }), button: t("startBotsBtn"), open: openStarterBots
      },
      {
        id: "talk", done: hasRealAnswer(), blocked: !bot,
        title: tf("startTalk", { name: bot ? botName(bot) : t("startHostName") }),
        hint: t(bot ? "startTalkHint" : "toastNoBot"),
        button: t("startTalkBtn"),
        open: function () { openChatWith(bot); }
      }
    ];
  }

  function renderStartSteps() {
    const box = dom.startSteps;
    // Only the owner at this computer can do these steps. Hidden or done once, they stay away.
    const steps = state.isOwner && !safeStorageGet(STORAGE_START_KEY) ? startSteps() : [];
    if (steps.length > 0 && steps.every(function (s) { return s.done; })) safeStorageSet(STORAGE_START_KEY, "done");
    // The list of AIs comes a moment later: until then, step 1 alone does not open the block.
    const aiKnown = Boolean(state.agents);
    const open = steps.some(function (s) { return !s.done && (aiKnown || s.id !== "ai"); });
    const sig = open ? JSON.stringify([state.lang, aiKnown, steps]) : "";
    box.hidden = !open;
    if (box.getAttribute("data-sig") === sig) return;
    box.setAttribute("data-sig", sig);
    const restoreFocus = captureActionFocus(box);
    clearNode(box);
    if (!open) return;
    const head = el("div", "card-head");
    const copy = el("div", "");
    const title = el("h3", "card-title", t("startTitle"));
    title.id = "start-steps-title";
    copy.appendChild(title);
    copy.appendChild(el("p", "view-subtitle", t("startSubtitle")));
    head.appendChild(copy);
    head.appendChild(makeButton("start-hide", "btn-ghost btn-xs", t("startHide"), function () {
      safeStorageSet(STORAGE_START_KEY, "hidden");
      renderStartSteps();
      dom.sessionCreateToggle.focus();
    }));
    box.appendChild(head);
    const list = el("ol", "start-list");
    const next = aiKnown ? steps.find(function (s) { return !s.done; }) : null;
    steps.forEach(function (s, i) {
      const row = el("li", "start-step" + (s.done ? " is-done" : ""));
      const mark = el("span", "start-mark");
      mark.setAttribute("aria-hidden", "true");
      if (s.done) mark.appendChild(makeSvgIcon("check", "is-sm"));
      else mark.textContent = String(i + 1);
      row.appendChild(mark);
      const text = el("div", "start-text");
      text.appendChild(el("span", "sr-only", tf(s.done ? "startStepDone" : "startStep", { n: i + 1 }) + ": "));
      text.appendChild(el("strong", "", s.title));
      text.appendChild(el("span", "form-hint", s.hint));
      row.appendChild(text);
      row.appendChild(makeButton("start-" + s.id, (s === next ? "btn-primary" : "btn-ghost") + " btn-sm", s.button, s.open, s.blocked));
      list.appendChild(row);
    });
    box.appendChild(list);
    restoreFocus();
  }

  function openAiSetup() {
    setActiveView("jev");
    dom.agentsRouterSection.focus();
  }

  async function openStarterBots() {
    teamUi.open.add("starters");
    setActiveView("team");
    await loadTeam();
    if (state.activeView !== "team") return;
    renderTeamView(true);
    const cfg = teamConfig();
    focusAction(cfg.host_slug && cfg.workers.length > 0 ? "team-enabled" : "starters-add", true);
  }

  function openChatWith(slug) {
    if (slug) switchBot(slug, false);
    setActiveView("chat");
    dom.promptInput.focus();
  }

