  function isEditableElement(target) {
    if (!target || !target.tagName) return false;
    const tag = target.tagName.toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
  }

  function bindSignIn() {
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
  }

  /* The forms that make something new. What was typed in them stays when their page is closed. */
  function bindForms() {
    dom.botCreateForm.addEventListener("submit", createBot);
    dom.sessionCreateForm.addEventListener("submit", createSession);
    dom.roomCreateForm.addEventListener("submit", createRoom);
    dom.channelCreateForm.addEventListener("submit", saveChannel);
    dom.channelCreateToggle.addEventListener("click", function () { openChannelCreateForm(null); });
    dom.ccKindDiscord.addEventListener("click", function () { state.channelCreateKind = "discord"; syncChannelCreateKindFields(); });
    dom.ccKindSlack.addEventListener("click", function () { state.channelCreateKind = "slack"; syncChannelCreateKindFields(); });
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

  function bindTaskSearch() {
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
  }

  /* The arrow keys choose in a row of filters. */
  function bindRovingTablist(container) {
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
  }

  /* Cards skipped by isCardHeld stay dirty; render them once the user is done with them. */
  function flushHeldCards() {
    window.setTimeout(function () {
      const d = state.dirty;
      if (!state.pressedTarget && (d.sidebar || d.sessions || d.channels || d.team || d.page)) scheduleRender({});
    }, 0);
  }

  function bindWindow() {
    let resizeRafId = null;
    window.addEventListener("resize", function () {
      if (resizeRafId !== null) return;
      const runResize = function () {
        resizeRafId = null;
        if (!isNarrow() && state.drawerOpen) closeDrawer();
        syncModalInert();
        if (maxChatCards() !== state.lastMaxChatCards) {
          state.lastMaxChatCards = maxChatCards();
          renderThread(false);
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
  }

  /* --- Keys --- */
  const PAGE_KEYS = { 2: "channels", 4: "activity", 5: "ai", 6: "skills", 7: "memory", 8: "screen", 9: "team", 0: "phone" };

  /* The keys 1 to 0. With an open popup they turn it to the other page. */
  function openByKey(key) {
    const page = PAGES[state.page];
    // A key pressed by mistake must not take unsaved edits off the screen.
    if (page && page.dirty && page.dirty()) return;
    popup.clicked = null;
    if (key === "1") closePopup(function () { openDrawer(); focusOpenRow(); });
    else if (key === "3") showChat(function () { dom.promptInput.focus(); });
    else openPopup(PAGE_KEYS[key], undefined, { swap: true });
  }

  /* One step back, the smallest thing first. */
  function onEscape(e) {
    // Korean input uses Escape itself, and a held key must not close everything.
    if (e.defaultPrevented || e.repeat || e.isComposing || e.keyCode === 229) return;
    // Only the bubble. Most browsers do that without our help.
    if (isBubbleOpen()) {
      if (!hasPopover()) closeBubble();
      return;
    }
    const field = e.target;
    if (field && field.type === "search" && field.value) {
      e.preventDefault();
      field.value = "";
      field.dispatchEvent(new Event("input", { bubbles: true }));
    } else if (state.customPinnedOpen && isPage("plus")) closeCustomPinned();
    else if (state.pendingRollbackConfirmKey) { state.pendingRollbackConfirmKey = null; renderOntologyView(state.evolve); }
    else if (state.pendingConfirmKey) { state.pendingConfirmKey = null; redrawCards(); }
    else if (popup.layers.length > 0) { e.preventDefault(); stepBack(); }
    // From here Tab and the keys 1 to 0 work again.
    else if (field === dom.promptInput && !isNarrow()) dom.chatNameBtn.focus();
  }

  function onPageKey(e) {
    // Who goes on with the keyboard has read it.
    if (e.key === "Tab") closeBubble();
    if (!dom.authOverlay.hidden) {
      if (e.key === "Tab") trapModalTab(e, dom.authOverlay.querySelector(".auth-card") || dom.authOverlay);
      return;
    }
    if (e.key === "Tab") {
      if (state.page) trapModalTab(e, dom.popup);
      else if (state.drawerOpen && isNarrow()) trapModalTab(e, dom.navSidebar);
      return;
    }
    if (e.key === "Escape") { onEscape(e); return; }
    if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || e.repeat || isEditableElement(e.target)) return;
    if (!/^[0-9]$/.test(e.key)) return;
    e.preventDefault();
    openByKey(e.key);
  }

  function bindEvents() {
    bindSignIn();
    bindPopup();
    bindBubbles();
    bindHistory();
    bindRows();
    bindChatHead();
    bindComposer();
    bindPlus();
    bindAbout();
    bindForms();
    bindTaskSearch();
    bindSettings();
    bindTeam();
    bindPhone();
    bindRovingTablist(dom.sessionsFilterBar);
    bindRovingTablist(dom.tasksKpiBar);
    bindWindow();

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
    document.addEventListener("compositionstart", function () {
      state.isComposing = true;
    }, true);
    document.addEventListener("compositionend", function () {
      state.isComposing = false;
      const flushAfterCompose = function () {
        if (state.isComposing) return;
        if (state.providersRenderDeferred) state.dirty.jev = true;
        if (Object.keys(state.dirty).some(function (name) { return state.dirty[name]; })) flushRender();
      };
      if (typeof window.requestAnimationFrame === "function") {
        window.requestAnimationFrame(flushAfterCompose);
      } else {
        window.setTimeout(flushAfterCompose, 0);
      }
    }, true);
    document.addEventListener("keydown", onPageKey);
    syncModalInert();
  }

