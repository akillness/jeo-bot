  /* Evolve API Actions */
  async function loadEvolveOverview(opts) {
    const force = Boolean(opts && opts.force);
    const targetBot = state.selectedBot;
    if (!force) {
      if (state.evolveInFlight && state.evolveInFlightBot === targetBot) return state.evolveInFlight;
      if (state.evolve && (!targetBot || state.evolve.bot === targetBot) && state.lastEvolveAt > 0 && Date.now() - state.lastEvolveAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.evolveFetchSeq;
    const query = targetBot ? "?bot=" + encodeURIComponent(targetBot) : "";
    const p = (async function () {
      const res = await apiFetch("/api/ui/evolve/overview" + query);
      if (seq !== state.evolveFetchSeq || targetBot !== state.selectedBot) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) {
        state.evolve = null;
        scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
        showToast(extractErrMsg(res.data, res.status), "error");
        return;
      }
      if (targetBot && res.data && res.data.bot && res.data.bot !== targetBot) return;
      state.evolve = res.data;
      state.lastEvolveAt = Date.now();
      scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
    })();
    state.evolveInFlight = p;
    state.evolveInFlightBot = targetBot;
    try {
      await p;
    } finally {
      if (seq === state.evolveFetchSeq) {
        state.evolveInFlight = null;
        state.evolveInFlightBot = "";
      }
    }
  }

  async function submitSkillDecision(botSlug, skillName, expectedSha, action, key) {
    if (!state.evolveOwnerChecks.get(key)) { showToast(t("evolveOwnerConfirmRequired"), "warn"); return; }
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderSkillsView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/decision", {
        method: "POST",
        body: { bot: botSlug, skill: skillName, action: action, owner_confirmed: true, expected_content_sha256: expectedSha }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderSkillsView(state.evolve); return; }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastSkillDone") + skillName + " (" + action + ")", "success");
    await loadEvolveOverview({ force: true });
  }

  async function submitSkillRestore(botSlug, batchId, expectedSha, key) {
    if (!state.evolveOwnerChecks.get(key)) { showToast(t("evolveOwnerConfirmRequired"), "warn"); return; }
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderSkillsView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/restore", {
        method: "POST",
        body: { bot: botSlug, batch_id: batchId, owner_confirmed: true, expected_content_sha256: expectedSha }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderSkillsView(state.evolve); return; }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastRestored") + batchId, "success");
    await loadEvolveOverview({ force: true });
  }

  async function submitOntologyRollback(botSlug, version, key) {
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderOntologyView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/ontology/rollback", { method: "POST", body: { bot: botSlug, version: version } });
    } finally {
      state.evolveBusy.delete(key);
      state.pendingRollbackConfirmKey = null;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderOntologyView(state.evolve); return; }
    showToast(t("evolveToastRollback") + version, "success");
    await loadEvolveOverview({ force: true });
  }

