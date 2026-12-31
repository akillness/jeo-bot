  /* --- The popup --- */
  /* One popup at a time, and it turns its pages. Every part of the page registers its own pages here:

       size   "page" or "menu"                 title  (arg) => text
       tip    key of the bubble at the title   node   id of the container
       open   (arg) => load what it needs      draw   (arg) => called by flushRender()
       marks  what makes it draw again: names in state.dirty; without them it draws every time
       dirty  (arg) => are there unsaved edits, without arg on the open page
       drop   () => throw them away
       foot   id of its bar in the foot
       looks  a paired device may only look here, and a line at the top says so. true, or a RegExp for
              the `data-action` of what works there as well
       owner  true: a page only for the owner. On a paired device it does not open */
  const PAGES = Object.create(null);

  // `layers` is what lies on top of the conversation: the list (only on a phone) and the pages. Each
  // of them is one entry in the history, numbered {jbs: 1}, {jbs: 2}, so that Back takes one away.
  const popup = { layers: [], target: null, after: [], timer: null, asked: null, clicked: null, anchor: null, edited: null };
  const LIST_LAYER = "list:";

  function isNarrow() {
    return window.innerWidth < 1024;
  }

  function topLayer() {
    return popup.layers[popup.layers.length - 1] || null;
  }

  function isPage(name) {
    return state.page === name;
  }

  /* How many layers belong to the list: the popup closes down to here. */
  function listLayers() {
    return popup.layers.length > 0 && popup.layers[0].name === LIST_LAYER ? 1 : 0;
  }

  /* --- History: one travel at a time ---
     history.go() answers later. A second click on X, a held Escape key or a double tap must not ask
     again, or the browser walks out of JeoBts. So a travel under way only gets a lower target. */
  function goTo(depth, then) {
    if (then) popup.after.push(then);
    if (popup.target !== null) { popup.target = Math.min(popup.target, depth); return; }
    if (depth >= popup.layers.length) { runAfter(); return; }
    travel(depth, depth - popup.layers.length);
  }

  function travel(target, steps) {
    popup.target = target;
    // The answer is an event. If a browser never sends it, the popup must not stay stuck.
    popup.timer = window.setTimeout(function () { arriveAt(popup.target); }, 1500);
    window.history.go(steps);
  }

  function runAfter() {
    while (popup.target === null && popup.after.length > 0) popup.after.shift()();
  }

  function arriveAt(depth) {
    if (popup.timer !== null) window.clearTimeout(popup.timer);
    popup.timer = null;
    popup.target = null;
    const gone = popup.layers.splice(depth);
    if (gone.length > 0) {
      popup.asked = null;
      paintLayers();
      state.dirty.page = true;
      flushRender();
      focusAfterClosing(gone[0]);
      // The window grew while the list was open below the page. A list beside the chat is no layer.
      if (popup.layers.length > 0 && popup.layers.length === listLayers() && !isNarrow()) goTo(0);
    }
    runAfter();
  }

  function onPopState(e) {
    const depth = e.state && e.state.jbs ? e.state.jbs : 0;
    // Forward, after something was closed: nothing opens by itself, the page goes back.
    if (depth > popup.layers.length) { window.history.go(popup.layers.length - depth); return; }
    if (popup.target !== null && depth > popup.target) {
      popup.layers.length = depth;
      window.history.go(popup.target - depth);
      return;
    }
    arriveAt(depth);
  }

  function pushLayer(layer) {
    popup.layers.push(layer);
    window.history.pushState({ jbs: popup.layers.length }, "");
  }

  /* --- Open and close --- */
  /* `opts.from`: the button that opened it. `opts.swap`: take the place of the open page. */
  function openPopup(name, arg, opts) {
    const page = PAGES[name];
    if (!page || !dom.authOverlay.hidden || (page.owner && !state.isOwner)) return;
    if (popup.target !== null) { popup.after.push(function () { openPopup(name, arg, opts); }); return; }
    const top = topLayer();
    if (top && top.name === name && top.arg === arg) return;
    const layer = { name: name, arg: arg, from: openerOf(opts && opts.from), scroll: 0 };
    const open = top && top.name !== LIST_LAYER ? top : null;
    if (open) open.scroll = dom.popupBody.scrollTop;
    // A menu makes room for the page it leads to.
    if (open && ((opts && opts.swap) || PAGES[open.name].size === "menu")) {
      layer.from = open.from;
      popup.layers[popup.layers.length - 1] = layer;
      window.history.replaceState({ jbs: popup.layers.length }, "");
    } else pushLayer(layer);
    popup.asked = null;
    paintLayers();
    if (page.open) page.open(arg);
    state.dirty.page = true;
    flushRender();
    focusOpened();
  }

  /* One step back: the page before, or the conversation. */
  function backPopup() {
    const depth = Math.max(0, (popup.target === null ? popup.layers.length : popup.target) - 1);
    goTo(depth === listLayers() ? lowestLayer() : depth);
  }

  /* The list lies under the pages only while the window is narrow. It may have grown meanwhile. */
  function lowestLayer() {
    return isNarrow() && popup.layers.length > listLayers() ? listLayers() : 0;
  }

  /* Close the popup with all its pages. On a phone the list is there again if it was open before. */
  function closePopup(then) {
    goTo(isNarrow() ? listLayers() : 0, typeof then === "function" ? then : null);
  }

  /* Close the popup and the list, so that the conversation is seen. */
  function showChat(then) {
    goTo(0, typeof then === "function" ? then : null);
  }

  /* What the owner does to leave a page. With unsaved edits the foot asks first. */
  function leavePage(leave) {
    const page = PAGES[state.page];
    if (popup.target !== null || !page || !page.dirty || !page.dirty()) { leave(); return; }
    const active = document.activeElement;
    popup.edited = !isNarrow() && isEditableElement(active) && dom.popupBody.contains(active) ? active : null;
    popup.asked = leave;
    renderPopupFoot();
    dom.popupAskKeep.focus();
  }

  /* Back to the field that was left with Escape. On a phone that would open the keyboard. */
  function keepEditing() {
    popup.asked = null;
    renderPopupFoot();
    (popup.edited && popup.edited.isConnected ? popup.edited : dom.popupTitle).focus();
  }

  function dropEdits() {
    const leave = popup.asked;
    const page = PAGES[state.page];
    popup.asked = null;
    if (page && page.drop) page.drop();
    renderPopupFoot();
    if (leave) leave();
  }

  /* --- Drawing the frame --- */
  function paintLayers() {
    closeBubble();
    // A last question before removing belongs to the page it was asked on.
    state.pendingConfirmKey = null;
    state.pendingRollbackConfirmKey = null;
    const top = topLayer();
    const open = top && top.name !== LIST_LAYER ? top : null;
    state.page = open ? open.name : "";
    const wasOpen = state.drawerOpen;
    state.drawerOpen = listLayers() === 1;
    // Whoever opens the list again looks for a chat, not for what was filtered last time.
    if (wasOpen && !state.drawerOpen && isNarrow()) chooseListFilter("all");
    dom.navSidebar.classList.toggle("is-open", state.drawerOpen);
    dom.mobileMenuBtn.setAttribute("aria-expanded", state.drawerOpen ? "true" : "false");
    dom.popup.hidden = !open;
    dom.popupBackdrop.hidden = !open;
    const shown = open ? PAGES[open.name].node : "";
    Object.keys(PAGES).forEach(function (name) { byId(PAGES[name].node).hidden = PAGES[name].node !== shown; });
    if (popup.anchor) popup.anchor.classList.remove("is-popup-anchor");
    popup.anchor = null;
    if (open) {
      const size = PAGES[open.name].size;
      dom.popup.setAttribute("data-size", size);
      dom.popup.setAttribute("data-page", open.name);
      if (size === "menu") {
        popup.anchor = findOpener(open.from);
        if (popup.anchor) {
          popup.anchor.classList.add("is-popup-anchor");
          // It may be scrolled out of sight, and the menu stands beside it.
          popup.anchor.scrollIntoView({ block: "nearest" });
        }
      }
      dom.popupBack.hidden = popup.layers.length - listLayers() < 2;
      renderPopupHead(true);
      dom.popupBody.scrollTop = open.scroll;
    }
    placeConnectionLine();
    renderPopupFoot();
    onPageDrawn();
    syncModalInert();
  }

  /* The title follows the language and the name of a bot. */
  function renderPopupHead(fresh) {
    const top = topLayer();
    if (!state.page || !top) return;
    const page = PAGES[state.page];
    const title = page.title(top.arg);
    if (dom.popupTitle.textContent !== title) dom.popupTitle.textContent = title;
    const sig = state.lang + (page.tip || "") + title;
    if (fresh || renderedSigs.get(dom.popupInfo) !== sig) {
      renderedSigs.set(dom.popupInfo, sig);
      clearNode(dom.popupInfo);
      dom.popupTitle.removeAttribute("aria-describedby");
      if (page.tip) dom.popupInfo.appendChild(explain(dom.popupTitle, title, page.tip));
    }
    dom.popupLook.hidden = state.isOwner || !page.looks;
    dom.popupLook.textContent = t("lookOnly");
    const waiting = waitingItems().length;
    dom.popupWaiting.hidden = waiting === 0 || page.size === "menu" || state.page === "activity";
    dom.popupWaiting.textContent = String(waiting);
    dom.popupWaiting.setAttribute("aria-label", tf("rowWaits", { n: waiting }));
    dom.popupWaiting.title = tf("rowWaits", { n: waiting });
  }

  function renderPopupFoot() {
    const page = PAGES[state.page];
    const asking = Boolean(popup.asked) && Boolean(page);
    dom.popupAsk.hidden = !asking;
    let bar = false;
    Object.keys(PAGES).forEach(function (name) {
      const foot = PAGES[name].foot;
      if (!foot) return;
      const mine = Boolean(page) && page.foot === foot && page.dirty() && !asking;
      byId(foot).hidden = !mine;
      bar = bar || mine;
    });
    dom.popupFoot.hidden = !asking && !bar;
  }

  /* --- A paired device on a page with `looks` ---
     It sees everything and changes nothing, because the server would refuse it. The page draws itself as
     for the owner. After each drawing this takes away the buttons that change something, and turns off
     the fields and what only shows a choice. */
  const LOOKS_ANYWHERE = /^(info|copy|hash):/;

  function lockPage() {
    const page = PAGES[state.page];
    if (!page) return;
    const node = byId(page.node);
    if (state.isOwner) {
      node.querySelectorAll(".is-locked").forEach(function (control) { control.classList.remove("is-locked"); control.disabled = false; });
      return;
    }
    if (!page.looks) return;
    node.querySelectorAll("button, input, select, textarea").forEach(function (control) {
      const action = control.getAttribute("data-action") || "";
      if (LOOKS_ANYWHERE.test(action) || (page.looks !== true && page.looks.test(action))) return;
      control.classList.add("is-locked");
      // Only when it is new: every change calls this again.
      if (!control.disabled) control.disabled = true;
    });
  }

  /* The arrow keys scroll what has the focus. A page without any control takes it itself. */
  function letPageScroll() {
    if (state.page && getFocusableElements(byId(PAGES[state.page].node)).length === 0) dom.popupBody.tabIndex = 0;
    else dom.popupBody.removeAttribute("tabindex");
  }

  function onPageDrawn() {
    lockPage();
    letPageScroll();
  }

  /* --- Focus --- */
  function syncModalInert() {
    const signIn = !dom.authOverlay.hidden;
    dom.popup.inert = signIn;
    dom.appShell.inert = signIn || Boolean(state.page);
    dom.navSidebar.inert = isNarrow() && !state.drawerOpen;
    dom.mainColumn.inert = isNarrow() && state.drawerOpen;
    // A short message in a part that is switched off is neither seen nor heard.
    placeToasts();
  }

  /* Safari gives no focus to a button that was clicked, so the last click is remembered too. */
  function openerOf(button) {
    const active = document.activeElement;
    const node = button || (active && active !== document.body ? active : popup.clicked);
    if (!node || !node.getAttribute) return null;
    return { node: node, id: node.id || "", action: node.getAttribute("data-action") || "" };
  }

  /* The button that opened a page. A list that was drawn again has a new one with the same name. */
  function findOpener(from) {
    if (!from) return null;
    const usable = function (node) {
      return node && node.isConnected && !node.closest("[hidden]") && !node.closest("[inert]:not(#app-shell):not(#main-column)");
    };
    if (usable(from.node)) return from.node;
    if (from.id && usable(byId(from.id))) return byId(from.id);
    if (!from.action) return null;
    return Array.from(document.querySelectorAll("[data-action]")).find(function (node) {
      return node.getAttribute("data-action") === from.action && usable(node);
    }) || null;
  }

  function isNoInfoDot(node) {
    return !node.classList.contains("info");
  }

  function focusOpened() {
    const page = PAGES[state.page];
    if (!page) return;
    const first = page.size === "menu" ? getFocusableElements(byId(page.node)).find(isNoInfoDot) : null;
    (first || dom.popupTitle).focus({ preventScroll: true });
  }

  function focusAfterClosing(layer) {
    if (state.page) {
      const row = findOpener(layer.from);
      if (row && dom.popupBody.contains(row)) row.focus({ preventScroll: true });
      if (!row || document.activeElement !== row) focusOpened();
      return;
    }
    if (layer.name === LIST_LAYER && !isNarrow()) return;
    if (layer.name === "plus") { (isNarrow() ? dom.plusBtn : dom.promptInput).focus(); return; }
    const back = layer.name === LIST_LAYER ? dom.mobileMenuBtn : findOpener(layer.from);
    if (back) back.focus({ preventScroll: true });
    if (!back || document.activeElement !== back) (isNarrow() ? dom.chatNameBtn : dom.promptInput).focus({ preventScroll: true });
  }

  /* What Tab stops at. A <summary> is one of them; what is inside a closed <details> is not. */
  function getFocusableElements(container) {
    if (!container) return [];
    const nodes = container.querySelectorAll(
      "button, [href], input, select, textarea, summary, [tabindex]:not([tabindex=\"-1\"])"
    );
    return Array.from(nodes).filter(function (node) {
      if (node.disabled || node.closest("[hidden]")) return false;
      const fold = node.closest("details:not([open])");
      if (fold && !(node.localName === "summary" && node.parentElement === fold)) return false;
      return node.checkVisibility ? node.checkVisibility() : node.getClientRects().length > 0;
    });
  }

  function trapModalTab(e, container) {
    const items = getFocusableElements(container);
    if (items.length === 0) { e.preventDefault(); return; }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    // The title has the focus after opening, but Tab never comes back to it.
    const before = active === dom.popupTitle || active === dom.listTitle;
    if (!container.contains(active) || (e.shiftKey ? active === first || before : active === last)) {
      e.preventDefault();
      (e.shiftKey ? last : first).focus();
    }
  }

  /* --- The list on a phone --- */
  function openDrawer() {
    if (!isNarrow() || popup.layers.length > 0 || popup.target !== null) return;
    pushLayer({ name: LIST_LAYER, arg: "", from: openerOf(dom.mobileMenuBtn), scroll: 0 });
    paintLayers();
    dom.listTitle.focus({ preventScroll: true });
  }

  function closeDrawer() {
    if (popup.layers.length === listLayers()) goTo(0);
  }

  /* --- The names of the old pages --- */
  const PAGE_OF_VIEW = {
    sessions: "earlier", channels: "channels", tasks: "activity", jev: "ai",
    skills: "skills", ontology: "memory", cua: "screen", team: "team"
  };

  function setActiveView(view) {
    if (view !== "chat") { openPopup(PAGE_OF_VIEW[view] || "earlier"); return; }
    markDirty({ sidebar: true, topbar: true, chat: true, forceScrollThread: true });
    flushRender();
    if (state.authenticated) reloadActiveRoom();
    showChat();
  }

  function openInspector(taskId, triggerEl) {
    openPopup("details", taskId === undefined || taskId === null ? state.selectedTaskId : taskId, { from: triggerEl });
  }

  function closeInspector() {
    if (isPage("details")) backPopup();
  }

  /* --- The second click of a double click ---
     It often lands on something that is there only because of the first one: a question of a bot,
     "Sign out", the X. Such a click does nothing. A second click on the same control counts, unless
     its words are others now, as when "Remove" turns into the last question before removing. */
  let lastClick = null;

  function controlOf(node) {
    const found = node && node.closest ? node.closest("button, a, input, select, textarea, summary, label") : null;
    // A click on the name of a switch is one on the switch.
    const control = found && found.control ? found.control : found;
    if (!control) return { node: node, key: "", words: "" };
    return { node: control, key: control.id || control.getAttribute("data-action") || "", words: control.textContent };
  }

  function isSameControl(a, b) {
    return (a.node === b.node || (a.key !== "" && a.key === b.key)) && a.words === b.words;
  }

  /* Keys, screen readers and scripts click with `detail` 0. An iPhone calls every tap the first one,
     so the time counts as well. */
  function isStrayClick(e) {
    const last = lastClick;
    if (!last || e.detail === 0 || (e.detail === 1 && Date.now() - last.at > 500)) return false;
    if (Math.abs(e.clientX - last.x) > 24 || Math.abs(e.clientY - last.y) > 24) return false;
    return !isSameControl(controlOf(e.target), last.control)
      && !isSameControl(controlOf(document.elementFromPoint(last.x, last.y)), last.control);
  }

  function onAnyClick(e) {
    if (isStrayClick(e)) { e.preventDefault(); e.stopImmediatePropagation(); return; }
    if (e.detail > 0) lastClick = { control: controlOf(e.target), x: e.clientX, y: e.clientY, at: Date.now() };
    popup.clicked = e.target && e.target.closest ? e.target.closest("button, summary, a, [tabindex]") : null;
  }

  /* --- Clicks and keys --- */
  function stepBack() {
    if (popup.asked) keepEditing();
    else leavePage(backPopup);
  }

  /* Which layer below the open page has unsaved edits, counted from 1. */
  function unsavedBelow() {
    for (let at = popup.layers.length - 1; at > 0; at -= 1) {
      const layer = popup.layers[at - 1];
      const page = PAGES[layer.name];
      if (page && page.dirty && page.dirty(layer.arg)) return at;
    }
    return 0;
  }

  /* X and a click beside the popup leave all its pages. One of them that has unsaved edits comes back
     and asks. */
  function closeByOwner() {
    leavePage(function () {
      const depth = unsavedBelow();
      if (depth > 0) goTo(depth, closeByOwner);
      else closePopup();
    });
  }

  function bindPopup() {
    window.addEventListener("popstate", onPopState);
    // Entries that are left over from before a reload.
    if (window.history.state && window.history.state.jbs) travel(0, -window.history.state.jbs);
    // Many parts of a page are drawn again on their own.
    new MutationObserver(onPageDrawn).observe(dom.popupBody, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled"] });
    document.addEventListener("click", onAnyClick, true);
    // The keyboard of a phone and the list of a select come up before the click.
    document.addEventListener("mousedown", function (e) { if (isStrayClick(e)) e.preventDefault(); }, true);
    dom.popupBack.addEventListener("click", stepBack);
    dom.popupClose.addEventListener("click", closeByOwner);
    dom.popupBackdrop.addEventListener("click", closeByOwner);
    dom.popupWaiting.addEventListener("click", function () { openPopup("activity"); });
    dom.popupAskKeep.addEventListener("click", keepEditing);
    dom.popupAskDrop.addEventListener("click", dropEdits);
    dom.mobileMenuBtn.addEventListener("click", openDrawer);
    dom.sidebarCloseBtn.addEventListener("click", closeDrawer);
    dom.sidebarBackdrop.addEventListener("click", closeDrawer);
    document.querySelectorAll("[data-page]").forEach(function (button) {
      if (button.localName === "button") button.addEventListener("click", function () { openPopup(button.getAttribute("data-page"), undefined, { from: button }); });
    });
  }

