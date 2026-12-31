  /* --- What waits for the owner ---
     Every number and the line above the message field come from here, oldest first. `key` is the
     conversation of the question, or "" when it is only in Activity. */
  function waitingItems() {
    const list = [];
    const runs = teamRunList().filter(isRunOpen);
    const runOf = function (task) {
      return runs.find(function (run) {
        return run.plan_task_id === task.id || run.synthesis_task_id === task.id || run.items.some(function (item) { return item.task_id === task.id; });
      });
    };
    state.tasksById.forEach(function (task) {
      if (task.state !== "needs_confirm") return;
      // The question about a part of the team's work stands in the chat with the host.
      const team = isTeamTask(task);
      const run = team ? runOf(task) : null;
      list.push({ key: team && !run ? "" : chatOf(run || task), title: taskTitle(task) || truncate(task.prompt, 80), face: safeStr(task.bot_slug), kind: "task", id: task.id, run: run ? run.id : "", at: safeStr(task.created_at) });
    });
    runs.forEach(function (run) {
      if (!isTeamQuestion(run)) return;
      list.push({ key: chatOf(run), title: truncate(run.request, 80), face: run.host_slug, kind: "team", id: run.id, run: run.id, at: safeStr(run.created_at) });
    });
    const skills = state.isOwner && state.evolve && state.evolve.skills ? state.evolve.skills.pending_confirm : null;
    list.sort(function (a, b) { return a.at === b.at ? 0 : (a.at < b.at ? -1 : 1); });
    (Array.isArray(skills) ? skills : []).forEach(function (skill) {
      const record = skill.record || {};
      list.push({ key: "", title: safeStr(record.name), face: safeStr(record.bot_slug), kind: "skill", id: safeStr(record.name), run: "", at: "" });
    });
    return list;
  }

  /* --- Drawing --- */
  function markDirty(flags) {
    if (!flags || typeof flags !== "object") return;
    Object.keys(state.dirty).forEach(function (name) { if (flags[name]) state.dirty[name] = true; });
  }

  /* While Korean text is being composed, the part with the field must stay as it is. */
  function isComposingInside(container) {
    return Boolean(state.isComposing && container && document.activeElement && container.contains(document.activeElement));
  }

  /* The list, the head and the conversation are always there. Then comes the open page. */
  function flushRender() {
    if (state.renderRafId !== null && typeof window.cancelAnimationFrame === "function") {
      window.cancelAnimationFrame(state.renderRafId);
      state.renderRafId = null;
    }
    const d = state.dirty;
    const was = Object.assign({}, d);
    if (d.sidebar && !isComposingInside(dom.navSidebar)) { d.sidebar = false; renderSidebar(); }
    if (d.topbar) { d.topbar = false; renderTopbar(); }
    if (d.chat) {
      const forceScroll = d.forceScrollThread;
      d.chat = false;
      d.forceScrollThread = false;
      if (!isComposingInside(dom.composerForm)) syncDraft();
      renderThread(forceScroll);
      syncStartSteps();
    }
    renderPage(was);
  }

  /* `was`: what was marked before the conversation took its marks away. */
  function renderPage(was) {
    const d = state.dirty;
    const page = PAGES[state.page];
    if (!page) { d.page = false; return; }
    renderPopupHead(false);
    renderPopupFoot();
    const marks = page.marks || [];
    if (!d.page && page.marks && !marks.some(function (name) { return was[name] || d[name]; })) return;
    if (isComposingInside(byId(page.node))) return;
    d.page = false;
    if (!page.draw) return;
    // A part that cannot be drawn now, because the owner uses it, sets its mark again.
    marks.forEach(function (name) { d[name] = false; });
    page.draw(topLayer().arg);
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

  function renderAll(forceScrollThread) {
    markDirty({
      sidebar: true,
      topbar: true,
      sessions: true,
      channels: true,
      chat: true,
      tasks: true,
      detail: isPage("details"),
      jev: true,
      skills: true,
      ontology: true,
      cua: true,
      team: true,
      forceScrollThread: forceScrollThread === true
    });
    flushRender();
  }

