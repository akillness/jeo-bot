  /* --- What the pages for experts know: of the bot of the chat, or of the one chosen on such a page --- */
  /* Choosing a bot there does not open its chat. The choice ends when the page is opened again
     or when another chat is opened. */
  const evolvePick = { bot: "", base: "", data: null, error: "", loading: false, at: 0, seq: 0 };
  let evolveError = "";

  function isPicked() {
    return evolvePick.bot !== "" && evolvePick.base === state.selectedBot && evolvePick.bot !== state.selectedBot;
  }

  function evolveBot() {
    return isPicked() ? evolvePick.bot : (state.selectedBot || safeStr(state.evolve && state.evolve.bot));
  }

  function evolveShown() {
    return isPicked() ? evolvePick.data : state.evolve;
  }

  function isEvolveLoading() {
    return isPicked() ? evolvePick.loading : Boolean(state.evolveInFlight);
  }

  function evolveTrouble() {
    if (isPicked()) return evolvePick.error;
    return state.evolve && state.evolve.error ? safeStr(state.evolve.error) : evolveError;
  }

  /* The skills of all bots that wait for the owner. The rest of the state is only about one bot. */
  function waitingSkills() {
    const skills = state.evolve && state.evolve.skills;
    return skills && Array.isArray(skills.waiting) ? skills.waiting : [];
  }

  /* Page "skills" begins with `bot`, or where something waits when that is not so for the bot of the chat. */
  function openSkills(bot) {
    openEvolve();
    const waits = waitingSkills();
    const isMine = waits.some(function (skill) { return skill.bot_slug === state.selectedBot; });
    const slug = safeStr(bot) || (waits.length > 0 && !isMine ? waits[0].bot_slug : "");
    if (slug && slug !== state.selectedBot) showEvolveOf(slug);
  }

  function openEvolve() {
    evolvePick.bot = "";
    loadEvolveOverview();
  }

  function showEvolveOf(slug) {
    Object.assign(evolvePick, { bot: slug, base: state.selectedBot, data: null, error: "", at: 0 });
    state.pendingRollbackConfirmKey = null;
    scheduleRender({ skills: true, ontology: true, cua: true });
    if (isPicked()) loadPick();
    else loadEvolveOverview();
    loadS4aData();
    loadS4bData();
  }

  async function loadPick() {
    const seq = evolvePick.seq += 1;
    evolvePick.loading = true;
    const res = await apiFetch("/api/ui/evolve/overview?bot=" + encodeURIComponent(evolvePick.bot));
    if (seq !== evolvePick.seq) return;
    evolvePick.loading = false;
    evolvePick.at = Date.now();
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    evolvePick.error = res.ok ? "" : extractErrMsg(res.data, res.status);
    if (res.ok) evolvePick.data = res.data;
    scheduleRender({ skills: true, ontology: true, cua: true });
  }

  /* The live data is only about the bot of the chat, so the other one is asked again when something happens. */
  function keepPickFresh() {
    if (isPicked() && !evolvePick.loading && Date.now() - evolvePick.at > STALE_AFTER_MS) loadPick();
  }

  function loadEvolveAgain() {
    return isPicked() ? loadPick() : loadEvolveOverview({ force: true });
  }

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
        evolveError = extractErrMsg(res.data, res.status);
        scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
        showToast(extractErrMsg(res.data, res.status), "error");
        return;
      }
      if (targetBot && res.data && res.data.bot && res.data.bot !== targetBot) return;
      state.evolve = res.data;
      evolveError = "";
      state.lastEvolveAt = Date.now();
      scheduleRender({ sidebar: true, topbar: true, chat: true, team: true, jev: true, skills: true, ontology: true, cua: true });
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
    renderSkillsView();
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
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderSkillsView(); return; }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastSkillDone") + skillName + " (" + t(action === "approve" ? "evolveApprove" : "evolveReject") + ")", "success");
    await loadEvolveAgain();
  }

  async function submitSkillRestore(botSlug, batchId, expectedSha, key, name) {
    if (!state.evolveOwnerChecks.get(key)) { showToast(t("evolveOwnerConfirmRequired"), "warn"); return; }
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderSkillsView();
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
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderSkillsView(); return; }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastRestored") + name, "success");
    await loadEvolveAgain();
  }

  async function submitOntologyRollback(botSlug, version, key, name) {
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderOntologyView();
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/ontology/rollback", { method: "POST", body: { bot: botSlug, version: version } });
    } finally {
      state.evolveBusy.delete(key);
      state.pendingRollbackConfirmKey = null;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderOntologyView(); return; }
    showToast(tf("evolveToastRollback", { name: name }), "success");
    await loadEvolveAgain();
  }

