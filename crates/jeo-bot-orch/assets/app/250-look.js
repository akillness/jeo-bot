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
    dom.designToggleLabel.textContent = t(next === "compact" ? "lookTight" : "lookWide");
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

  /* Names for screen readers in the markup: element id and text. */
  const ARIA_LABELS = [
    ["list-search", "listSearch"], ["theme-segmented", "ariaTheme"],
    ["global-refresh-btn", "loadAgain"], ["sessions-filter-bar", "ariaSessionFilter"], ["cc-kind-tabs", "ariaChannelKind"],
    ["chat-session-select", "ariaOpenChat"], ["composer-role-switch", "roleSwitchAria"], ["composer-parent-clear", "parentClearAria"],
    ["custom-pinned-input", "ariaCustomPinned"],
    ["bot-create-name", "botNamePlaceholder"], ["bot-create-slug", "botSlugPlaceholder"], ["bot-create-desc", "botDescPlaceholder"],
    ["bot-create-provider", "botProviderPlaceholder"], ["bot-create-model", "botModelPlaceholder"],
    ["tasks-kpi-bar", "ariaTaskFilter"], ["tasks-confirm-section", "needsConfirmTitle"], ["send-btn", "send"]
  ];
  /* Buttons that are only a picture: the name is shown to the mouse too. */
  const ICON_LABELS = [
    ["list-add-btn", "pageAdd"], ["sidebar-close-btn", "popupClose"], ["mobile-menu-btn", "openList"], ["chat-new-session-btn", "newChat"],
    ["plus-btn", "pagePlus"], ["popup-back", "popupBack"], ["popup-close", "popupClose"]
  ];
  /* Buttons with a word that lead to a page. Some have a key. */
  const NAV_LABELS = [
    ["nav-tasks", "navActivity"], ["nav-phone", "navPhone"], ["nav-settings", "navSettings"], ["nav-jev", "pageAi"], ["nav-team", "pageTeam"],
    ["nav-channels", "pageChannels"], ["nav-look", "pageLook"], ["nav-status", "pageStatus"], ["nav-skills", "pageSkills"],
    ["nav-ontology", "pageMemory"], ["nav-cua", "pageScreen"], ["nav-jev-mode", "pageJev"]
  ];

  function applyAriaLabels() {
    ARIA_LABELS.concat(ICON_LABELS).forEach(function (item) { byId(item[0]).setAttribute("aria-label", t(item[1])); });
    ICON_LABELS.forEach(function (item) { byId(item[0]).setAttribute("title", t(item[1])); });
    byId("chat-session-select-label").textContent = t("ariaOpenChat");
    byId("task-search-label").textContent = t("ariaSearchTasks");
    NAV_LABELS.forEach(function (item) {
      const btn = byId(item[0]);
      const name = t(item[0] === "nav-phone" && !state.isOwner ? "navThisPhone" : item[1]);
      const key = btn.getAttribute("aria-keyshortcuts");
      byId(item[0] + "-label").textContent = name;
      if (key || btn.getAttribute("title")) btn.setAttribute("title", key ? name + " (" + key + ")" : name);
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
    dom.listTitle.textContent = t("listTitle");
    dom.listSearch.setAttribute("placeholder", t("listSearch"));
    document.querySelectorAll(".info-slot[data-tip]").forEach(function (slot) {
      clearNode(slot);
      slot.appendChild(explain(byId(slot.getAttribute("data-for")), t(slot.getAttribute("data-name")), slot.getAttribute("data-tip")));
    });
    dom.olderBtn.textContent = t("older");
    dom.waitingLook.textContent = t("look");
    dom.popupAskText.textContent = t("askClose");
    dom.popupAskKeep.textContent = t("askKeep");
    dom.popupAskDrop.textContent = t("askDrop");
    dom.settingsExpertsTitle.textContent = t("setExperts");
    dom.lookThemeLabel.textContent = t("lookTheme");
    dom.lookDensityLabel.textContent = t("lookLayout");
    dom.lookLangLabel.textContent = t("lookLang");
    dom.plusStayTitle.textContent = t("plusStay");
    dom.plusNextTitle.textContent = t("plusNext");
    dom.themeOptLight.textContent = t("themeLight");
    dom.themeOptDark.textContent = t("themeDark");
    dom.themeOptSystem.textContent = t("themeAuto");
    dom.designToggleLabel.textContent = t(state.designMode === "compact" ? "lookTight" : "lookWide");
    dom.langToggle.textContent = t("langToggle");
    dom.logoutLabel.textContent = t("signOut");
    dom.detailEmpty.textContent = t("detailEmpty");
    dom.globalRefreshLabel.textContent = t("loadAgain");
    dom.scTitleLabel.textContent = t("scTitle");
    dom.scThreadLabel.textContent = t("scThread");
    dom.scModeLabel.textContent = t("scMode");
    dom.scThinkingLabel.textContent = t("scThinking");
    dom.sessionCreateSubmit.textContent = t("createSessionSubmit");
    dom.rcNameLabel.textContent = t("rcName");
    dom.rcMaxHopsLabel.textContent = t("scMaxHops");
    dom.rcMaxTurnsLabel.textContent = t("scMaxTurns");
    dom.rcMembersLabel.textContent = t("rcMembers");
    dom.roomCreateSubmit.textContent = t("roomCreateSubmit");
    dom.channelCreateToggle.textContent = t("connectChannelBtn");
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
    dom.labelModeSelect.textContent = t("plusModel");
    dom.labelThinkingSelect.textContent = t("plusThink");
    dom.customPinnedInput.setAttribute("placeholder", t("customPinnedPlaceholder"));
    dom.customPinnedApply.textContent = t("apply");
    dom.customPinnedCancel.textContent = t("cancel");
    dom.roleChatBtn.textContent = t("roleChat");
    dom.roleCodingBtn.textContent = t("roleCoding");
    dom.labelCodingWorkspace.textContent = t("plusFolder");
    dom.codingWorkspaceInput.setAttribute("placeholder", t("codingWorkspacePlaceholder"));
    dom.codingModeHint.textContent = t("codingModeHint");
    dom.requireConfirmLabel.textContent = t("plusAsk");
    dom.composerHint.textContent = t("composerHint");
    dom.resetChatBtn.textContent = t("resetChat");
    dom.composerOptionsToggle.textContent = state.composerOptionsOpen ? t("chatOptionsHide") : t("chatOptionsToggle");
    dom.taskSearchInput.setAttribute("placeholder", t("searchPlaceholder"));
    dom.confirmSectionTitle.textContent = t("needsConfirmTitle");
    updateSseBadge(state.sseStatus);
    updateExecutorUi();
    syncComposerRoleUi();
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    state.sessionsBarSig = "";
    resetFormSigs();
    syncSelectors();
  }

  /* What the live connection is doing. Only a loss that lasts is worth a line. */
  function updateSseBadge(status) {
    state.sseStatus = status;
    setConnection(status === "reconnecting" || status === "disconnected" ? "lost" : "");
  }

  function updateExecutorUi() {
    const ex = state.executor || { enabled: false, dry_run: false, in_flight: 0 };
    const kind = !ex.enabled ? "neutral" : (ex.dry_run ? "dry" : "live");
    dom.executorBadge.className = "badge badge-" + kind;
    dom.executorBadge.textContent = t({ neutral: "setWatching", dry: "setTest", live: "setRunning" }[kind]);
    const flight = typeof ex.in_flight === "number" ? ex.in_flight : 0;
    dom.executorBadge.setAttribute("title", flight > 0 ? flight + " " + t("execInFlight") : "");
    if (ex.dry_run) dom.dryRunCheckbox.checked = true;
    dom.dryRunCheckbox.disabled = Boolean(ex.dry_run);
    dom.dryRunWrap.classList.toggle("is-forced", Boolean(ex.dry_run));
    dom.dryRunLabel.textContent = t(ex.dry_run ? "plusTestFixed" : "plusTest");
    setConnection();
  }

