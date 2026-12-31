  function isEditableElement(target) {
    if (!target || !target.tagName) return false;
    const tag = target.tagName.toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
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
    bindActivity();
    bindSettings();
    bindTeam();
    bindPhone();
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

