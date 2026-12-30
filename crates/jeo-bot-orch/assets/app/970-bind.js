  function isEditableElement(target) {
    if (!target || !target.tagName) return false;
    const tag = target.tagName.toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
  }

  function bindEvents() {
    dom.authForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      const token = dom.authTokenInput.value.trim();
      dom.authTokenInput.value = "";
      if (!token) {
        dom.authError.textContent = t("authErrEmpty");
        dom.authError.hidden = false;
        dom.authTokenInput.focus();
        return;
      }
      dom.authSubmitBtn.disabled = true;
      dom.authSubmitBtn.textContent = t("authSubmitting");
      dom.authError.hidden = true;
      try {
        const res = await apiFetch("/api/ui/auth", { method: "POST", body: { token: token } });
        if (res.ok) {
          if (res.data && typeof res.data.csrf_token === "string" && res.data.csrf_token) storeCsrfToken(res.data.csrf_token);
          hideAuthOverlay();
          await bootstrapSession();
        } else if (res.status === 401) {
          dom.authError.textContent = t("authErr401");
          dom.authError.hidden = false;
          dom.authTokenInput.focus();
        } else if (res.status === 429) {
          dom.authError.textContent = t("authErr429");
          dom.authError.hidden = false;
        } else {
          dom.authError.textContent = extractErrMsg(res.data, res.status);
          dom.authError.hidden = false;
        }
      } catch (_err) {
        dom.authError.textContent = t("authErrGeneric");
        dom.authError.hidden = false;
      } finally {
        dom.authSubmitBtn.disabled = false;
        dom.authSubmitBtn.textContent = t("authSubmit");
      }
    });

    dom.logoutBtn.addEventListener("click", async function () {
      dom.logoutBtn.disabled = true;
      try { await apiFetch("/api/ui/logout", { method: "POST", body: {} }); }
      finally { dom.logoutBtn.disabled = false; }
      clearSessionData();
      showAuthOverlay("");
      showToast(t("toastSignedOut"), "success");
    });

    // Primary Navigation
    const navButtons = [
      dom.navSessions, dom.navChannels, dom.navChat, dom.navTasks,
      dom.navJev, dom.navSkills, dom.navOntology, dom.navCua, dom.navTeam
    ];
    for (let i = 0; i < navButtons.length; i += 1) {
      navButtons[i].addEventListener("click", function () {
        setActiveView(this.getAttribute("data-view"));
      });
    }

    // Mobile Bottom Navigation
    [dom.mobNavSessions, dom.mobNavChannels, dom.mobNavChat, dom.mobNavTasks].forEach(function (btn) {
      btn.addEventListener("click", function () { setActiveView(this.getAttribute("data-mob-view")); });
    });
    dom.mobNavMore.addEventListener("click", openDrawer);

    // Topbar Bot Pill opens sidebar drawer on mobile / scrolls switcher on desktop
    dom.topbarBotPill.addEventListener("click", function () {
      if (window.innerWidth < 1024) openDrawer();
      else dom.botSwitcher.scrollIntoView({ behavior: "smooth", block: "nearest" });
    });

    dom.mobileMenuBtn.addEventListener("click", function () {
      if (state.drawerOpen) closeDrawer();
      else openDrawer();
    });
    dom.sidebarCloseBtn.addEventListener("click", closeDrawer);
    dom.sidebarBackdrop.addEventListener("click", closeDrawer);
    dom.inspectorCloseBtn.addEventListener("click", closeInspector);
    dom.inspectorBackdrop.addEventListener("click", closeInspector);

    // Theme 3-way segmented control
    [dom.themeOptLight, dom.themeOptDark, dom.themeOptSystem].forEach(function (btn) {
      btn.addEventListener("click", function () {
        applyThemeMode(this.getAttribute("data-theme-mode"), true);
      });
    });

    // Design mode toggle (framed | compact)
    dom.designToggle.addEventListener("click", function () {
      applyDesignMode(state.designMode === "compact" ? "framed" : "compact", true);
    });

    dom.langToggle.addEventListener("click", function () {
      state.lang = state.lang === "en" ? "ko" : "en";
      safeStorageSet(STORAGE_LANG_KEY, state.lang);
      applyStaticI18n();
      renderAll(false);
      renderAgentsSection({ forceAll: true });
    });

    // Bot Creator
    const toggleBotForm = function (open) {
      const next = open !== undefined ? open : dom.botCreateForm.hidden;
      dom.botCreateForm.hidden = !next;
      dom.botCreateToggle.setAttribute("aria-expanded", next ? "true" : "false");
      if (next) { clearMark(dom.botCreateSlug); syncFormOptions(); dom.botCreateName.focus(); }
    };
    dom.botCreateToggle.addEventListener("click", function () { toggleBotForm(); });
    dom.fleetBotAddBtn.addEventListener("click", function () {
      if (window.innerWidth < 1024) openDrawer();
      toggleBotForm(true);
    });
    dom.botCreateCancel.addEventListener("click", function () { toggleBotForm(false); });
    dom.botCreateCancelTop.addEventListener("click", function () { toggleBotForm(false); });
    dom.botCreateForm.addEventListener("submit", createBot);

    dom.sidebarSessionAdd.addEventListener("click", function () {
      setActiveView("sessions");
      dom.sessionCreateCard.hidden = false;
      dom.sessionCreateToggle.setAttribute("aria-expanded", "true");
      syncFormOptions();
      dom.scTitle.focus();
    });

    // Session Creator
    const toggleSessionForm = function (open) {
      const next = open !== undefined ? open : dom.sessionCreateCard.hidden;
      dom.sessionCreateCard.hidden = !next;
      dom.sessionCreateToggle.setAttribute("aria-expanded", next ? "true" : "false");
      if (next) { syncFormOptions(); dom.scTitle.focus(); }
    };
    dom.sessionCreateToggle.addEventListener("click", function () { toggleSessionForm(); });
    dom.sessionCreateClose.addEventListener("click", function () { toggleSessionForm(false); });
    dom.sessionCreateCancel.addEventListener("click", function () { toggleSessionForm(false); });
    dom.scKind.addEventListener("change", function () { syncFormOptions(); syncSessionCreateKindFields(); });
    dom.scRoomSelect.addEventListener("change", syncSessionCreateKindFields);
    dom.sessionCreateForm.addEventListener("submit", createSession);

    // Room Creator
    const toggleRoomForm = function (open) {
      const next = open !== undefined ? open : dom.roomCreateCard.hidden;
      dom.roomCreateCard.hidden = !next;
      dom.roomCreateToggle.setAttribute("aria-expanded", next ? "true" : "false");
      if (next) { syncFormOptions(); dom.rcName.focus(); }
    };
    dom.roomCreateToggle.addEventListener("click", function () { toggleRoomForm(); });
    dom.roomCreateClose.addEventListener("click", function () { toggleRoomForm(false); });
    dom.roomCreateCancel.addEventListener("click", function () { toggleRoomForm(false); });
    dom.roomCreateForm.addEventListener("submit", createRoom);

    // Channel Creator
    dom.channelCreateToggle.addEventListener("click", function () {
      if (dom.channelCreateCard.hidden || state.editingChannelName) openChannelCreateForm(null);
      else { dom.channelCreateCard.hidden = true; dom.channelCreateToggle.setAttribute("aria-expanded", "false"); }
    });
    const closeChannelForm = function () {
      state.editingChannelName = null;
      dom.ccName.disabled = false;
      dom.channelCreateCard.hidden = true;
      dom.channelCreateToggle.setAttribute("aria-expanded", "false");
    };
    dom.channelCreateClose.addEventListener("click", closeChannelForm);
    dom.channelCreateCancel.addEventListener("click", closeChannelForm);
    dom.ccKindDiscord.addEventListener("click", function () { state.channelCreateKind = "discord"; syncChannelCreateKindFields(); });
    dom.ccKindSlack.addEventListener("click", function () { state.channelCreateKind = "slack"; syncChannelCreateKindFields(); });
    dom.channelCreateForm.addEventListener("submit", saveChannel);

    // Chat Session Bar & Composer Options Toggle
    dom.chatSessionSelect.addEventListener("change", function () {
      const val = dom.chatSessionSelect.value;
      if (!val) {
        state.selectedSessionId = null;
        leaveRoom();
        closeCustomPinned();
        syncSelectors();
        syncCodingWorkspaceDefault();
        renderThread(true);
      } else if (val.indexOf("room:") === 0) {
        openRoomInChat(val.slice(5));
      } else {
        openSessionInChat(val);
      }
    });
    dom.chatNewSessionBtn.addEventListener("click", function () {
      setActiveView("sessions");
      toggleSessionForm(true);
    });
    dom.composerOptionsToggle.addEventListener("click", function () {
      state.composerOptionsOpen = !state.composerOptionsOpen;
      syncComposerRoleUi();
    });

    dom.needsYouBtn.addEventListener("click", function () {
      const pendingSkills = (state.evolve && state.evolve.skills && Array.isArray(state.evolve.skills.pending_confirm))
        ? state.evolve.skills.pending_confirm.length
        : 0;
      if (Number(state.counts.needs_confirm || 0) > 0) { state.filter = "needs_confirm"; setActiveView("tasks"); renderTaskList(); }
      else if (teamQuestions() > 0) setActiveView("team");
      else if (pendingSkills > 0) setActiveView("skills");
      else showToast(t("toastNoPending"), "warn");
    });

    dom.globalRefreshBtn.addEventListener("click", async function () {
      if (!state.authenticated) return;
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (res.ok && res.data) {
        applySnapshot(res.data, false);
        if (!state.sseSource) {
          state.sseForbidden = false;
          state.sseAttempt = 0;
          connectSse();
        }
      }
      const jobs = [loadTasksInitial(), loadOrch({ force: true }), loadEvolveOverview({ force: true })];
      if (state.activeView === "jev" || state.activeView === "chat") jobs.push(loadProviders(false, { force: true }));
      else state.providersStale = true;
      if (state.activeView === "chat") jobs.push(reloadActiveRoom());
      await Promise.all(jobs);
      if (state.inspectorOpen && state.selectedTaskId !== null) selectTask(state.selectedTaskId);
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

    const flushSearchQuery = function (val) {
      if (state.searchTimer !== null) {
        window.clearTimeout(state.searchTimer);
        state.searchTimer = null;
      }
      state.searchQuery = val;
      renderTaskRowsOnly();
    };
    const scheduleSearchQuery = function () {
      if (state.searchTimer !== null) window.clearTimeout(state.searchTimer);
      state.searchTimer = window.setTimeout(function () {
        state.searchTimer = null;
        const next = dom.taskSearchInput.value;
        if (next === state.searchQuery) return;
        state.searchQuery = next;
        renderTaskRowsOnly();
      }, SEARCH_DEBOUNCE_MS);
    };
    dom.taskSearchInput.addEventListener("compositionstart", function () {
      state.searchComposing = true;
    });
    dom.taskSearchInput.addEventListener("compositionend", function () {
      state.searchComposing = false;
      // Safari Korean IME may fire `input` before `compositionend` and commit `.value` after.
      scheduleSearchQuery();
    });
    dom.taskSearchInput.addEventListener("input", function (e) {
      const val = dom.taskSearchInput.value;
      if (val === "") {
        flushSearchQuery("");
        return;
      }
      if (e.isComposing || state.searchComposing) return;
      scheduleSearchQuery();
    });

    const bindRovingTablist = function (container) {
      if (!container) return;
      container.addEventListener("keydown", function (e) {
        const tabs = Array.prototype.slice.call(container.querySelectorAll("[role='tab']"));
        if (tabs.length === 0) return;
        const curIdx = tabs.indexOf(document.activeElement);
        let nextIdx = -1;
        if (e.key === "ArrowRight") nextIdx = curIdx < 0 ? 0 : (curIdx + 1) % tabs.length;
        else if (e.key === "ArrowLeft") nextIdx = curIdx < 0 ? tabs.length - 1 : (curIdx - 1 + tabs.length) % tabs.length;
        else if (e.key === "Home") nextIdx = 0;
        else if (e.key === "End") nextIdx = tabs.length - 1;
        if (nextIdx < 0) return;
        e.preventDefault();
        tabs[nextIdx].click();
        const rebuilt = container.querySelectorAll("[role='tab']");
        if (rebuilt[nextIdx] && typeof rebuilt[nextIdx].focus === "function") rebuilt[nextIdx].focus();
      });
    };
    bindRovingTablist(dom.sessionsFilterBar);
    bindRovingTablist(dom.tasksKpiBar);

    dom.botSwitcher.addEventListener("keydown", function (e) {
      const opts = Array.prototype.slice.call(dom.botSwitcher.querySelectorAll("[role='option']"));
      if (opts.length === 0) return;
      const curIdx = opts.indexOf(document.activeElement);
      let nextIdx = -1;
      if (e.key === "ArrowDown") nextIdx = curIdx < 0 ? 0 : (curIdx + 1) % opts.length;
      else if (e.key === "ArrowUp") nextIdx = curIdx < 0 ? opts.length - 1 : (curIdx - 1 + opts.length) % opts.length;
      else if (e.key === "Home") nextIdx = 0;
      else if (e.key === "End") nextIdx = opts.length - 1;
      if (nextIdx < 0) return;
      e.preventDefault();
      const targetSlug = opts[nextIdx].getAttribute("data-bot-slug") || "";
      opts[nextIdx].click();
      if (targetSlug) {
        const rebuilt = dom.botSwitcher.querySelectorAll("[role='option']");
        for (let i = 0; i < rebuilt.length; i += 1) {
          if (rebuilt[i].getAttribute("data-bot-slug") === targetSlug && typeof rebuilt[i].focus === "function") {
            rebuilt[i].focus();
            break;
          }
        }
      }
    });

    dom.roleChatBtn.addEventListener("click", function () {
      state.composerRole = "chat";
      state.modeSelectSig = "";
      syncSelectors();
      syncComposerRoleUi();
    });

    dom.roleCodingBtn.addEventListener("click", function () {
      state.composerRole = "coding";
      if (window.innerWidth <= 768) state.composerOptionsOpen = true;
      state.modeSelectSig = "";
      syncSelectors();
      syncComposerRoleUi();
    });

    dom.composerParentClear.addEventListener("click", function () {
      let maxId = 0;
      const bot = getSelectedBotObj();
      if (bot) {
        state.tasksById.forEach(function (task) {
          if (task && task.bot_slug === bot.slug) {
            const tid = Number(task.id || 0);
            if (tid > maxId) maxId = tid;
          }
        });
      }
      state.replyParentId = null;
      state.parentCleared = true;
      state.parentClearedAfterId = maxId;
      renderComposerParentBar();
    });

    dom.composerForm.addEventListener("submit", function (e) { e.preventDefault(); submitPrompt(); });
    dom.promptInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submitPrompt(); }
    });
    dom.resetChatBtn.addEventListener("click", resetChat);

    let resizeRafId = null;
    window.addEventListener("resize", function () {
      if (resizeRafId !== null) return;
      const runResize = function () {
        resizeRafId = null;
        if (window.innerWidth >= 1024 && state.drawerOpen) closeDrawer();
        else syncModalInert();
        if (maxChatCards() !== state.lastMaxChatCards) {
          state.lastMaxChatCards = maxChatCards();
          if (state.activeView === "chat") renderThread(false);
          else state.dirty.chat = true;
        }
      };
      if (typeof window.requestAnimationFrame === "function") {
        resizeRafId = window.requestAnimationFrame(runResize);
      } else {
        resizeRafId = window.setTimeout(runResize, 16);
      }
    });

    window.addEventListener("pagehide", closeSse);
    window.addEventListener("online", function () {
      if (state.authenticated && !state.sseForbidden && !state.sseSource) {
        state.sseAttempt = 0;
        connectSse();
      }
    });
    document.addEventListener("visibilitychange", function () {
      if (document.visibilityState === "visible" && state.authenticated && !state.sseForbidden) {
        if (!state.sseSource || Date.now() - state.lastSseActivityAt > SSE_WATCHDOG_MS) {
          state.sseAttempt = 0;
          connectSse();
        }
      }
    });
    // Cards skipped by isCardHeld stay dirty; render them once the user is done with them.
    const flushHeldCards = function () {
      window.setTimeout(function () {
        if (state.pressedTarget) return;
        if (state.dirty.sessions || state.dirty.channels || state.dirty.team) scheduleRender({});
      }, 0);
    };
    document.addEventListener("pointerdown", function (e) { state.pressedTarget = e.target; }, true);
    // Space presses a button from keydown to keyup. Any other key ends a press whose pointerup never came.
    document.addEventListener("keydown", function (e) { state.pressedTarget = e.key === " " ? e.target : null; }, true);
    // A context menu or a native select popup swallows pointerup.
    ["pointerup", "pointercancel", "keyup", "contextmenu", "change"].forEach(function (evtName) {
      document.addEventListener(evtName, function () {
        if (!state.pressedTarget) return;
        state.pressedTarget = null;
        flushHeldCards();
      }, true);
    });
    // Only an edited field holds a card. Rebuilding a card also takes focus from its buttons, and
    // reacting to that would render in a loop for as long as another card is held.
    [dom.sessionsGrid, dom.channelsGrid, dom.viewTeam].forEach(function (grid) {
      grid.addEventListener("focusout", function (e) { if (isEditableElement(e.target)) flushHeldCards(); });
    });
    bindTeam();
    document.addEventListener("compositionstart", function () {
      state.isComposing = true;
    }, true);
    document.addEventListener("compositionend", function () {
      state.isComposing = false;
      const flushAfterCompose = function () {
        if (state.isComposing) return;
        if (state.providersRenderDeferred) state.dirty.jev = true;
        const d = state.dirty;
        if (
          d.sidebar || d.topbar || d.sessions || d.channels || d.chat ||
          d.tasks || d.detail || d.jev || d.skills || d.ontology || d.cua || d.team
        ) {
          flushRender();
        }
      };
      if (typeof window.requestAnimationFrame === "function") {
        window.requestAnimationFrame(flushAfterCompose);
      } else {
        window.setTimeout(flushAfterCompose, 0);
      }
    }, true);

    document.addEventListener("keydown", function (e) {
      if (!dom.authOverlay.hidden) {
        if (e.key === "Tab") trapModalTab(e, dom.authOverlay.querySelector(".auth-card") || dom.authOverlay);
        return;
      }
      if (e.key === "Tab") {
        if (state.inspectorOpen) trapModalTab(e, dom.inspectorDrawer);
        else if (state.drawerOpen && window.innerWidth < 1024) trapModalTab(e, dom.navSidebar);
        return;
      }
      if (e.key === "Escape") {
        if (state.customPinnedOpen) closeCustomPinned();
        else if (state.pendingRollbackConfirmKey) { state.pendingRollbackConfirmKey = null; renderOntologyView(state.evolve); }
        else if (state.pendingConfirmKey) { state.pendingConfirmKey = null; renderOrchDependentViews(); }
        else if (state.inspectorOpen) closeInspector();
        else if (state.drawerOpen) closeDrawer();
        return;
      }
      if (state.inspectorOpen || state.drawerOpen || state.customPinnedOpen) return;
      if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || isEditableElement(e.target)) return;
      const idx = ["1", "2", "3", "4", "5", "6", "7", "8", "9"].indexOf(e.key);
      if (idx >= 0) {
        e.preventDefault();
        setActiveView(VIEWS[idx]);
      }
    });
    syncModalInert();
  }

