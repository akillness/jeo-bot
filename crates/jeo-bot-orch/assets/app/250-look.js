  /* Theme (3-way: light | dark | system) & Design Mode (2-way: framed | compact) */
  function resolveTheme(mode) {
    if (mode === "dark") return "dark";
    if (mode === "light") return "light";
    const prefersDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
    return prefersDark ? "dark" : "light";
  }

  function applyThemeMode(mode, persist) {
    const next = (mode === "dark" || mode === "system") ? mode : "light";
    state.themeMode = next;
    state.resolvedTheme = resolveTheme(next);
    document.documentElement.setAttribute("data-theme", state.resolvedTheme);
    byId("meta-theme-color").setAttribute("content", state.resolvedTheme === "dark" ? "#171717" : "#ffffff");
    if (persist) safeStorageSet(STORAGE_THEME_KEY, next);
    const buttons = [
      [dom.themeOptLight, "light"],
      [dom.themeOptDark, "dark"],
      [dom.themeOptSystem, "system"]
    ];
    for (let i = 0; i < buttons.length; i += 1) {
      const active = buttons[i][1] === next;
      buttons[i][0].classList.toggle("is-active", active);
      buttons[i][0].setAttribute("aria-pressed", active ? "true" : "false");
    }
  }

  function initTheme() {
    const saved = safeStorageGet(STORAGE_THEME_KEY);
    if (saved === "light" || saved === "dark" || saved === "system") {
      applyThemeMode(saved, false);
    } else {
      applyThemeMode("light", false);
    }
    if (window.matchMedia) {
      const mq = window.matchMedia("(prefers-color-scheme: dark)");
      const handler = function () {
        if (state.themeMode === "system") {
          applyThemeMode("system", false);
        }
      };
      if (typeof mq.addEventListener === "function") mq.addEventListener("change", handler);
    }
  }

  function applyDesignMode(mode, persist) {
    const next = mode === "compact" ? "compact" : "framed";
    state.designMode = next;
    document.documentElement.setAttribute("data-design", next);
    if (persist) safeStorageSet(STORAGE_DESIGN_KEY, next);
    dom.designToggleLabel.textContent = next === "compact" ? t("designCompact") : t("designFramed");
  }

  function initDesignMode() {
    const saved = safeStorageGet(STORAGE_DESIGN_KEY);
    applyDesignMode(saved === "compact" ? "compact" : "framed", false);
  }

  function initLang() {
    const saved = safeStorageGet(STORAGE_LANG_KEY);
    const own = String(window.navigator.language || "").toLowerCase().indexOf("ko") === 0 ? "ko" : "en";
    state.lang = saved === "ko" || saved === "en" ? saved : own;
    applyStaticI18n();
  }

  function viewTitleKey(view) {
    if (view === "channels") return "navChannels";
    if (view === "chat") return "navChat";
    if (view === "tasks") return "navTasks";
    if (view === "jev") return "navJev";
    if (view === "skills") return "navSkills";
    if (view === "ontology") return "navOntology";
    if (view === "cua") return "navCua";
    if (view === "team") return "navTeam";
    return "navSessions";
  }

  /* Names for screen readers in the markup: element id and text. */
  const ARIA_LABELS = [
    ["nav-sidebar", "ariaMainNav"], ["sidebar-close-btn", "closeNav"], ["bot-create-cancel-top", "cancel"],
    ["bot-switcher", "ariaPickBot"], ["sidebar-session-add", "ariaNewSession"], ["feature-nav", "ariaPages"],
    ["sidebar-bot-summary", "ariaBotSummary"], ["theme-segmented", "ariaTheme"], ["design-toggle", "ariaDensity"],
    ["lang-toggle", "ariaLang"], ["logout-btn", "signOut"], ["mobile-menu-btn", "openNav"],
    ["topbar-bot-pill", "ariaSwitchBot"], ["global-refresh-btn", "refresh"], ["sessions-filter-bar", "ariaSessionFilter"],
    ["cc-kind-tabs", "ariaChannelKind"], ["chat-session-select", "ariaOpenChat"], ["composer-role-switch", "roleSwitchAria"],
    ["composer-parent-clear", "parentClearAria"], ["mode-select", "ariaMode"], ["custom-pinned-input", "ariaCustomPinned"],
    ["thinking-select", "ariaThinking"], ["tasks-kpi-bar", "ariaTaskFilter"], ["tasks-confirm-section", "needsConfirmTitle"],
    ["mobile-bottom-nav", "ariaMobileNav"], ["mob-nav-more", "ariaMoreNav"], ["inspector-drawer", "inspectorTitle"],
    ["inspector-close-btn", "closeInspector"]
  ];

  function applyAriaLabels() {
    ARIA_LABELS.forEach(function (item) { byId(item[0]).setAttribute("aria-label", t(item[1])); });
    byId("chat-session-select-label").textContent = t("ariaOpenChat");
    byId("prompt-input-label").textContent = t("secPrompt");
    byId("task-search-label").textContent = t("ariaSearchTasks");
    ["sessions", "channels", "chat", "tasks", "team", "jev", "skills", "ontology", "cua"].forEach(function (view) {
      const btn = byId("nav-" + view);
      btn.setAttribute("title", t(viewTitleKey(view)) + " (" + btn.getAttribute("aria-keyshortcuts") + ")");
    });
  }

  function applyStaticI18n() {
    document.documentElement.lang = state.lang;
    document.title = t("title");
    applyAriaLabels();
    applyPairingScreen();
    renderHosting();
    dom.authTokenLabel.textContent = t("authTokenLabel");
    dom.authTokenInput.setAttribute("placeholder", t("authTokenPlaceholder"));
    dom.authSubmitBtn.textContent = t("authSubmit");
    dom.labelBotsGroup.textContent = t("groupBots");
    dom.botCreateToggle.textContent = t("botAddBtn");
    dom.botCreateTitle.textContent = t("botCreateTitle");
    dom.botCreateName.setAttribute("placeholder", t("botNamePlaceholder"));
    dom.botCreateSlug.setAttribute("placeholder", t("botSlugPlaceholder"));
    dom.botCreateDesc.setAttribute("placeholder", t("botDescPlaceholder"));
    dom.botCreateAccessLabel.textContent = t("botAccessLabel");
    dom.botCreateAccessHint.textContent = t("botAccessHint");
    dom.botCreateProvider.setAttribute("placeholder", t("botProviderPlaceholder"));
    dom.botCreateModel.setAttribute("placeholder", t("botModelPlaceholder"));
    dom.botCreateThinkingLabel.textContent = t("labelThinking");
    dom.botCreateSubmit.textContent = t("botCreateSubmit");
    dom.botCreateCancel.textContent = t("cancel");
    dom.labelSessionsQuick.textContent = t("groupActiveSessions");
    dom.navGroupOrchestratorLabel.textContent = t("groupOrchestrator");
    dom.navGroupEvolveLabel.textContent = t("groupEvolve");
    dom.navSessionsLabel.textContent = t("navSessions");
    dom.navChannelsLabel.textContent = t("navChannels");
    dom.navChatLabel.textContent = t("navChat");
    dom.navTasksLabel.textContent = t("navTasks");
    dom.navJevLabel.textContent = t("navJev");
    dom.navSkillsLabel.textContent = t("navSkills");
    dom.navOntologyLabel.textContent = t("navOntology");
    dom.navCuaLabel.textContent = t("navCua");
    dom.mobNavSessionsLabel.textContent = t("mobSessions");
    dom.mobNavChannelsLabel.textContent = t("mobChannels");
    dom.mobNavChatLabel.textContent = t("mobChat");
    dom.mobNavTasksLabel.textContent = t("mobTasks");
    dom.mobNavMoreLabel.textContent = t("mobMore");
    dom.themeOptLight.textContent = t("themeLight");
    dom.themeOptDark.textContent = t("themeDark");
    dom.themeOptSystem.textContent = t("themeAuto");
    dom.designToggleLabel.textContent = state.designMode === "compact" ? t("designCompact") : t("designFramed");
    dom.langToggle.textContent = t("langToggle");
    dom.logoutLabel.textContent = t("signOut");
    dom.inspectorTitle.textContent = t("inspectorTitle");
    dom.detailEmpty.textContent = t("detailEmpty");
    dom.needsYouLabel.textContent = t("needsYou");
    dom.globalRefreshLabel.textContent = t("refresh");
    dom.sessionsViewTitle.textContent = t("navSessions");
    dom.sessionsViewSubtitle.textContent = t("viewSessionsSubtitle");
    dom.sessionCreateToggle.textContent = t("newSessionBtn");
    dom.sessionCreateTitle.textContent = t("createSessionTitle");
    dom.sessionCreateClose.textContent = t("cancel");
    dom.scTitleLabel.textContent = t("scTitle");
    dom.scKindLabel.textContent = t("scKind");
    byId("sc-kind-direct").textContent = t("scKind_direct");
    byId("sc-kind-room").textContent = t("scKind_room");
    dom.scBotLabel.textContent = t("scBot");
    dom.scChannelLabel.textContent = t("scChannel");
    dom.scThreadLabel.textContent = t("scThread");
    dom.scModeLabel.textContent = t("scMode");
    dom.scThinkingLabel.textContent = t("scThinking");
    dom.scWorkspaceLabel.textContent = t("scWorkspace");
    dom.scRoomSelectLabel.textContent = t("scRoom");
    dom.scMembersLabel.textContent = t("scMembers");
    dom.scMaxHopsLabel.textContent = t("scMaxHops");
    dom.scMaxTurnsLabel.textContent = t("scMaxTurns");
    dom.sessionCreateSubmit.textContent = t("createSessionSubmit");
    dom.sessionCreateCancel.textContent = t("cancel");
    dom.fleetBotsTitle.textContent = t("fleetBotsTitle");
    dom.fleetBotsSubtitle.textContent = t("fleetBotsSubtitle");
    dom.fleetBotAddBtn.textContent = t("botAddBtn");
    dom.fleetRoomsTitle.textContent = t("fleetRoomsTitle");
    dom.fleetRoomsSubtitle.textContent = t("fleetRoomsSubtitle");
    dom.roomCreateToggle.textContent = t("roomCreateBtn");
    dom.roomCreateTitle.textContent = t("roomCreateTitle");
    dom.roomCreateClose.textContent = t("cancel");
    dom.rcNameLabel.textContent = t("rcName");
    dom.rcMaxHopsLabel.textContent = t("scMaxHops");
    dom.rcMaxTurnsLabel.textContent = t("scMaxTurns");
    dom.rcMembersLabel.textContent = t("rcMembers");
    dom.roomCreateSubmit.textContent = t("roomCreateSubmit");
    dom.roomCreateCancel.textContent = t("cancel");
    dom.channelsViewTitle.textContent = t("navChannels");
    dom.channelsViewSubtitle.textContent = t("viewChannelsSubtitle");
    dom.channelCreateToggle.textContent = t("connectChannelBtn");
    dom.channelCreateClose.textContent = t("cancel");
    dom.ccSecurityNote.textContent = t("channelSecurityNote");
    dom.ccNameLabel.textContent = t("ccName");
    dom.ccBotLabel.textContent = t("ccBot");
    dom.ccRoomLabel.textContent = t("ccRoom");
    dom.ccChannelIdLabel.textContent = t("ccChannelId");
    dom.ccWebhookEnvLabel.textContent = t("ccWebhookEnv");
    dom.ccTokenEnvLabel.textContent = t("ccTokenEnv");
    dom.ccPubkeyEnvLabel.textContent = t("ccPubkeyEnv");
    dom.ccSigningEnvLabel.textContent = t("ccSigningEnv");
    dom.ccAllowedChannelsLabel.textContent = t("ccAllowedChannels");
    dom.ccAllowedChannels.placeholder = t("ccAllowedChannelsPlaceholder");
    dom.ccAllowedUsersLabel.textContent = t("ccAllowedUsers");
    dom.ccAllowedUsers.placeholder = t("ccAllowedUsersPlaceholder");
    dom.ccRequireMentionLabel.textContent = t("ccRequireMention");
    dom.channelCreateSubmit.textContent = t("channelSaveBtn");
    dom.channelCreateCancel.textContent = t("cancel");
    dom.chatNewSessionBtn.textContent = t("chatSessionNewBtn");
    dom.labelModeSelect.textContent = t("labelMode");
    dom.labelThinkingSelect.textContent = t("labelThinking");
    dom.customPinnedInput.setAttribute("placeholder", t("customPinnedPlaceholder"));
    dom.customPinnedApply.textContent = t("apply");
    dom.customPinnedCancel.textContent = t("cancel");
    dom.roleChatBtn.textContent = t("roleChat");
    dom.roleCodingBtn.textContent = t("roleCoding");
    dom.labelCodingWorkspace.textContent = t("codingWorkspaceLabel");
    dom.codingWorkspaceInput.setAttribute("placeholder", t("codingWorkspacePlaceholder"));
    dom.codingModeHint.textContent = t("codingModeHint");
    dom.requireConfirmLabel.textContent = t("requireConfirmLabel");
    dom.composerHint.textContent = t("composerHint");
    dom.resetChatBtn.textContent = t("resetChat");
    dom.composerOptionsToggle.textContent = state.composerOptionsOpen ? t("chatOptionsHide") : t("chatOptionsToggle");
    dom.tasksViewTitle.textContent = t("navTasks");
    dom.tasksViewSubtitle.textContent = t("viewTasksSubtitle");
    dom.taskSearchInput.setAttribute("placeholder", t("searchPlaceholder"));
    dom.confirmSectionTitle.textContent = t("needsConfirmTitle");
    dom.jevViewTitle.textContent = t("navJev");
    dom.jevViewSubtitle.textContent = t("viewJevSubtitle");
    dom.skillsViewTitle.textContent = t("navSkills");
    dom.skillsViewSubtitle.textContent = t("viewSkillsSubtitle");
    dom.ontologyViewTitle.textContent = t("navOntology");
    dom.ontologyViewSubtitle.textContent = t("viewOntologySubtitle");
    dom.cuaViewTitle.textContent = t("navCua");
    dom.cuaViewSubtitle.textContent = t("viewCuaSubtitle");
    dom.topbarTitle.textContent = t(viewTitleKey(state.activeView));
    updateSseBadge(state.sseStatus);
    updateExecutorUi();
    syncComposerRoleUi();
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    state.sessionsBarSig = "";
    resetFormSigs();
    syncSelectors();
  }

  function updateSseBadge(status) {
    state.sseStatus = status;
    dom.sseBadge.className = "sse-badge";
    if (status === "live") {
      dom.sseBadge.classList.add("is-live");
      dom.sseBadgeText.textContent = t("sseLive");
    } else if (status === "connecting") {
      dom.sseBadge.classList.add("is-connecting");
      dom.sseBadgeText.textContent = t("sseConnecting");
    } else if (status === "reconnecting") {
      dom.sseBadge.classList.add("is-reconnecting");
      dom.sseBadgeText.textContent = t("sseReconnecting");
    } else if (status === "auth") {
      dom.sseBadge.classList.add("is-auth");
      dom.sseBadgeText.textContent = t("sseAuth");
    } else {
      dom.sseBadge.classList.add("is-disconnected");
      dom.sseBadgeText.textContent = t("sseDisconnected");
    }
  }

  function updateExecutorUi() {
    const ex = state.executor || { enabled: false, dry_run: false, in_flight: 0 };
    dom.executorBadge.className = "badge";
    if (!ex.enabled) {
      dom.executorBadge.classList.add("badge-neutral");
      dom.executorBadge.textContent = t("execObserver");
    } else if (ex.dry_run) {
      dom.executorBadge.classList.add("badge-dry");
      dom.executorBadge.textContent = t("execDryRun");
    } else {
      dom.executorBadge.classList.add("badge-live");
      dom.executorBadge.textContent = t("execLive");
    }
    const flight = typeof ex.in_flight === "number" ? ex.in_flight : 0;
    dom.executorBadge.setAttribute("title", flight > 0 ? flight + " " + t("execInFlight") : "");

    if (ex.dry_run) {
      dom.dryRunCheckbox.checked = true;
      dom.dryRunCheckbox.disabled = true;
      dom.dryRunWrap.classList.add("is-forced");
      dom.dryRunLabel.textContent = t("dryRunForced");
    } else {
      dom.dryRunCheckbox.disabled = false;
      dom.dryRunWrap.classList.remove("is-forced");
      dom.dryRunLabel.textContent = t("dryRunLabel");
    }
  }

