  /* Modal / Drawer Focus Management */
  let lastDrawerTrigger = null;
  let lastInspectorTrigger = null;
  let lastInspectorTriggerMeta = null;

  function syncModalInert() {
    const authOpen = !dom.authOverlay.hidden;
    const isMobile = window.innerWidth < 1024;
    if (dom.appShell) dom.appShell.inert = authOpen;
    if (authOpen) return;
    if (state.inspectorOpen) {
      dom.navSidebar.inert = true;
      if (dom.mainColumn) dom.mainColumn.inert = true;
      dom.inspectorDrawer.inert = false;
    } else if (isMobile && state.drawerOpen) {
      dom.navSidebar.inert = false;
      if (dom.mainColumn) dom.mainColumn.inert = true;
      dom.inspectorDrawer.inert = true;
    } else {
      dom.navSidebar.inert = isMobile;
      if (dom.mainColumn) dom.mainColumn.inert = false;
      dom.inspectorDrawer.inert = true;
    }
  }

  function getFocusableElements(container) {
    if (!container) return [];
    const nodes = container.querySelectorAll(
      "button, [href], input, select, textarea, [tabindex]:not([tabindex=\"-1\"])"
    );
    const out = [];
    for (let i = 0; i < nodes.length; i += 1) {
      const node = nodes[i];
      if (node.disabled || node.hidden || node.closest("[hidden]")) continue;
      if (node.offsetParent !== null || node.getClientRects().length > 0) out.push(node);
    }
    return out;
  }

  function trapModalTab(e, container) {
    const items = getFocusableElements(container);
    if (items.length === 0) { e.preventDefault(); return; }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (!container.contains(active)) {
      e.preventDefault();
      (e.shiftKey ? last : first).focus();
      return;
    }
    if (e.shiftKey && active === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && active === last) { e.preventDefault(); first.focus(); }
  }

  function findInspectorTriggerFallback(meta) {
    if (!meta || meta.taskId === null || meta.taskId === undefined) return null;
    const idStr = String(meta.taskId);
    const exactBtns = document.querySelectorAll("[data-inspect-task]");
    let fallbackBtn = null;
    for (let i = 0; i < exactBtns.length; i += 1) {
      const btn = exactBtns[i];
      if (btn.getAttribute("data-inspect-task") !== idStr) continue;
      if (btn.closest("[hidden]")) continue;
      if (meta.source && btn.getAttribute("data-inspect-source") === meta.source) return btn;
      if (!fallbackBtn) fallbackBtn = btn;
    }
    return fallbackBtn;
  }

  function openDrawer() {
    lastDrawerTrigger = document.activeElement;
    state.drawerOpen = true;
    dom.navSidebar.classList.add("is-open");
    dom.sidebarBackdrop.hidden = false;
    dom.mobileMenuBtn.setAttribute("aria-expanded", "true");
    if (dom.mobNavMore) dom.mobNavMore.setAttribute("aria-expanded", "true");
    syncModalInert();
    dom.sidebarCloseBtn.focus();
  }

  function closeDrawer() {
    const wasOpen = state.drawerOpen;
    state.drawerOpen = false;
    dom.navSidebar.classList.remove("is-open");
    dom.sidebarBackdrop.hidden = true;
    dom.mobileMenuBtn.setAttribute("aria-expanded", "false");
    if (dom.mobNavMore) dom.mobNavMore.setAttribute("aria-expanded", "false");
    syncModalInert();
    if (wasOpen && lastDrawerTrigger && lastDrawerTrigger.isConnected && typeof lastDrawerTrigger.focus === "function") {
      lastDrawerTrigger.focus();
      lastDrawerTrigger = null;
    }
  }

  function openInspector(taskId, triggerEl) {
    if (!state.inspectorOpen) {
      const activeEl = triggerEl || document.activeElement;
      lastInspectorTrigger = activeEl;
      lastInspectorTriggerMeta = {
        taskId: (taskId !== undefined && taskId !== null) ? taskId : null,
        source: activeEl && activeEl.getAttribute ? activeEl.getAttribute("data-inspect-source") : "",
        view: state.activeView
      };
    }
    state.inspectorOpen = true;
    dom.inspectorDrawer.hidden = false;
    dom.inspectorBackdrop.hidden = false;
    syncModalInert();
    if (taskId !== undefined && taskId !== null) selectTask(taskId);
    else renderDetail();
    dom.inspectorCloseBtn.focus();
  }

  function closeInspector() {
    const wasOpen = state.inspectorOpen;
    const savedTrigger = lastInspectorTrigger;
    const savedMeta = lastInspectorTriggerMeta;
    lastInspectorTrigger = null;
    lastInspectorTriggerMeta = null;
    state.inspectorOpen = false;
    dom.inspectorDrawer.hidden = true;
    dom.inspectorBackdrop.hidden = true;
    syncModalInert();
    if (!wasOpen) return;
    if (savedTrigger && savedTrigger.isConnected && !savedTrigger.closest("[hidden]") && typeof savedTrigger.focus === "function") {
      savedTrigger.focus();
      return;
    }
    const fallback = findInspectorTriggerFallback(savedMeta);
    if (fallback && typeof fallback.focus === "function") fallback.focus();
  }

  function setActiveView(view) {
    const next = VIEWS.indexOf(view) >= 0 ? view : "sessions";
    state.activeView = next;
    renderTopbar();

    const paneMap = {
      sessions: dom.viewSessions,
      channels: dom.viewChannels,
      chat: dom.viewChat,
      tasks: dom.viewTasks,
      jev: dom.viewJev,
      skills: dom.viewSkills,
      ontology: dom.viewOntology,
      cua: dom.viewCua,
      team: dom.viewTeam
    };
    const navMap = {
      sessions: dom.navSessions,
      channels: dom.navChannels,
      chat: dom.navChat,
      tasks: dom.navTasks,
      jev: dom.navJev,
      skills: dom.navSkills,
      ontology: dom.navOntology,
      cua: dom.navCua,
      team: dom.navTeam
    };

    for (let i = 0; i < VIEWS.length; i += 1) {
      const k = VIEWS[i];
      const active = k === next;
      paneMap[k].hidden = !active;
      navMap[k].classList.toggle("is-active", active);
      if (active) navMap[k].setAttribute("aria-current", "page");
      else navMap[k].removeAttribute("aria-current");
    }

    const mobBtns = [dom.mobNavSessions, dom.mobNavChannels, dom.mobNavChat, dom.mobNavTasks];
    for (let i = 0; i < mobBtns.length; i += 1) {
      const mv = mobBtns[i].getAttribute("data-mob-view");
      mobBtns[i].classList.toggle("is-active", mv === next);
    }

    if (window.innerWidth < 1024) closeDrawer();
    if (next === "chat") {
      if (state.authenticated) reloadActiveRoom();
      state.dirty.chat = true;
      state.dirty.forceScrollThread = true;
    }
    if (next === "team") state.dirty.team = true;
    flushRender();
    if (!state.authenticated) return;
    if (next === "team") loadTeam();
    if (next === "sessions" || next === "channels") loadOrch();
    if (next === "skills" || next === "ontology" || next === "jev" || next === "cua") loadEvolveOverview();
    if (next === "jev" || next === "chat") loadProviders(false);
    if (next === "jev" || next === "channels") loadHosting();
  }

