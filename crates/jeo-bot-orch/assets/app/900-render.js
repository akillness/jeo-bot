  function markDirty(flags) {
    if (!flags || typeof flags !== "object") return;
    const d = state.dirty;
    if (flags.sidebar) d.sidebar = true;
    if (flags.topbar) d.topbar = true;
    if (flags.sessions) d.sessions = true;
    if (flags.channels) d.channels = true;
    if (flags.chat) d.chat = true;
    if (flags.tasks) d.tasks = true;
    if (flags.detail) d.detail = true;
    if (flags.jev) d.jev = true;
    if (flags.skills) d.skills = true;
    if (flags.ontology) d.ontology = true;
    if (flags.cua) d.cua = true;
    if (flags.team) d.team = true;
    if (flags.forceScrollThread) d.forceScrollThread = true;
  }

  function flushRender() {
    if (state.renderRafId !== null && typeof window.cancelAnimationFrame === "function") {
      window.cancelAnimationFrame(state.renderRafId);
      state.renderRafId = null;
    }
    const d = state.dirty;
    const active = state.activeView;
    const isComposingInside = function (container) {
      return Boolean(state.isComposing && container && document.activeElement && container.contains(document.activeElement));
    };
    const topbarEl = dom.topbarTitle && typeof dom.topbarTitle.closest === "function" ? dom.topbarTitle.closest("header") : null;
    if (d.sidebar && !isComposingInside(dom.navSidebar)) { d.sidebar = false; renderSidebar(); }
    if (d.topbar && !isComposingInside(topbarEl)) { d.topbar = false; renderTopbar(); }
    if (d.sessions && active === "sessions" && !isComposingInside(dom.viewSessions)) { d.sessions = false; renderSessionsView(); }
    if (d.channels && active === "channels" && !isComposingInside(dom.viewChannels)) { d.channels = false; renderChannelsView(); }
    if (d.chat && active === "chat" && !isComposingInside(dom.viewChat)) {
      const forceScroll = d.forceScrollThread;
      d.chat = false;
      d.forceScrollThread = false;
      renderThread(forceScroll);
      renderCodingPlanCard();
    }
    if (d.tasks && active === "tasks" && !isComposingInside(dom.viewTasks)) { d.tasks = false; renderTaskList(); }
    if (d.detail && state.inspectorOpen && !isComposingInside(dom.inspectorDrawer)) { d.detail = false; renderDetail(); }
    if (d.jev && active === "jev" && !isComposingInside(dom.viewJev)) {
      d.jev = false;
      const replayProviders = state.providersRenderDeferred;
      state.providersRenderDeferred = false;
      if (state.authenticated && state.providersStale && !state.providersInFlight) {
        state.providersStale = false;
        loadProviders(false, { force: true });
      }
      renderAgentsSection(replayProviders ? { forceAll: true } : undefined);
      renderJevView(state.evolve);
    }
    if (d.skills && active === "skills" && !isComposingInside(dom.viewSkills)) { d.skills = false; renderSkillsView(state.evolve); }
    if (d.ontology && active === "ontology" && !isComposingInside(dom.viewOntology)) { d.ontology = false; renderOntologyView(state.evolve); }
    if (d.cua && active === "cua" && !isComposingInside(dom.viewCua)) { d.cua = false; renderCuaView(state.evolve); }
    if (d.team && active === "team" && !isComposingInside(dom.viewTeam)) { d.team = false; renderTeamView(); }
  }

  function scheduleRender(flags) {
    markDirty(flags);
    if (state.renderRafId !== null) return;
    if (typeof window.requestAnimationFrame === "function") {
      state.renderRafId = window.requestAnimationFrame(function () {
        state.renderRafId = null;
        flushRender();
      });
    } else {
      state.renderRafId = window.setTimeout(function () {
        state.renderRafId = null;
        flushRender();
      }, 16);
    }
  }

  function renderOrchDependentViews() {
    markDirty({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true });
    flushRender();
  }

  function renderEvolveViews() {
    markDirty({ jev: true, skills: true, ontology: true, cua: true });
    flushRender();
  }

  function renderAll(forceScrollThread) {
    markDirty({
      sidebar: true,
      topbar: true,
      sessions: true,
      channels: true,
      chat: true,
      tasks: true,
      detail: state.inspectorOpen,
      jev: true,
      skills: true,
      ontology: true,
      cua: true,
      team: true,
      forceScrollThread: forceScrollThread === true
    });
    flushRender();
  }

