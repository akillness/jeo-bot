  /* --- The pages for experts: skills, memory, screen, JEV --- */
  /* The parts of a page: `[{ key, sig, build }]`. A part is built again only when it shows something else,
     so the focus and the place stay while live data arrives. */
  function drawParts(box, parts) {
    const open = Array.from(state.expandedHashes);
    reconcileChildren(box, parts, function (part) { return part.key; }, function (part) {
      return JSON.stringify([state.lang, open, part.sig]);
    }, function (part) { return part.build(); });
  }

  /* Nothing to show yet, or what went wrong instead. */
  function nothingPart() {
    const text = evolveTrouble() || t(isEvolveLoading() ? "detLoading" : "evolveEmpty");
    return { key: "none", sig: text, build: function () { return el("div", "empty-state", text); } };
  }

  /* While the server works, the focus is on the card, because its buttons cannot take it. */
  function holdFocus(card, action) {
    card.tabIndex = -1;
    card.setAttribute("data-action", action);
    return card;
  }

  /* Which bot the page is about. It stands on top, because the chat behind it can be another one. */
  function renderBotChoice(pill, action) {
    const page = pill.parentNode;
    let box = page.querySelector(".ev-bot");
    if (!box) {
      box = el("div", "ev-bot");
      page.insertBefore(box, page.firstChild);
    }
    pill.hidden = true;
    const options = botOptions(state.bots.map(function (bot) { return bot.slug; }));
    const chosen = evolveBot();
    reconcileChildren(box, options.length > 0 ? [options] : [], function () { return "bot"; }, function (list) { return JSON.stringify([state.lang, list, chosen]); }, function (list) {
      return makeField(t("evBot"), makeSelect(action, list, chosen, showEvolveOf), "");
    });
  }

  function makeOwnerCheck(key) {
    const label = el("label", "checkbox-label");
    const box = el("input");
    box.type = "checkbox";
    nameControl(box, "owner-check:" + key);
    box.checked = Boolean(state.evolveOwnerChecks.get(key));
    box.addEventListener("change", function () { state.evolveOwnerChecks.set(key, box.checked); });
    label.appendChild(box);
    label.appendChild(el("span", "", t("evolveOwnerConfirm")));
    return label;
  }

  /* Another version of the same skill needs a new look, so its old tick is gone. */
  function dropOldChecks(prefix, key) {
    state.evolveOwnerChecks.forEach(function (_value, k) {
      if (k.indexOf(prefix) === 0 && k !== key) state.evolveOwnerChecks.delete(k);
    });
  }

  function buildPendingSkill(cardData) {
    const rec = cardData.record || {};
    const insp = cardData.inspection || {};
    const evalRun = cardData.eval || null;
    const checkPrefix = "decision:" + safeStr(rec.bot_slug) + ":" + safeStr(rec.name) + ":";
    const checkKey = checkPrefix + safeStr(rec.content_sha256);
    dropOldChecks(checkPrefix, checkKey);

    const card = holdFocus(el("div", "glass-card is-confirm"), "skill-card:" + rec.name);
    const head = el("div", "card-head");
    const titleWrap = el("div", "confirm-card-idline");
    titleWrap.appendChild(el("h4", "card-title", safeStr(rec.name)));
    const wanted = safeStr(rec.confirm_intent);
    titleWrap.appendChild(el("span", "meta-pill", { promote_to_active: t("evWantsUse"), permanent_retire: t("evWantsOut") }[wanted] || wanted || t("evolvePending")));
    if (wanted === "permanent_retire") {
      titleWrap.appendChild(el("span", "meta-pill", tf("evGrace", { n: Number(cardData.quarantine_grace_days_elapsed || 0), max: Number(cardData.quarantine_grace_min_days || 14) })));
    }
    head.appendChild(titleWrap);
    if (evalRun && typeof evalRun.passed === "boolean") {
      head.appendChild(el("span", "badge " + (evalRun.passed ? "badge-live" : "badge-danger"), evalRun.passed ? t("evolveEvalPass") : t("evolveEvalFail")));
    }
    card.appendChild(head);
    if (rec.description) card.appendChild(el("div", "confirm-context", safeStr(rec.description)));

    if (evalRun) {
      const bars = el("div", "metric-bars");
      const d3Bps = Number(evalRun.d3_stage2_preserved_bps || 0);
      const rubricBps = Number(evalRun.rubric_score_bps || 0);
      const deltaBps = Number(evalRun.comparative_delta_bps || 0);
      const makeMetric = function (lbl, valText, pctVal, tone) {
        const item = el("div", "metric-bar-item");
        const mHead = el("div", "metric-bar-head");
        mHead.appendChild(el("span", "metric-bar-label", lbl));
        mHead.appendChild(el("span", "metric-bar-val", valText));
        item.appendChild(mHead);
        item.appendChild(makeMeter(pctVal, 100, tone, lbl));
        return item;
      };
      bars.appendChild(makeMetric(t("evolveEvalD3"), (d3Bps / 100).toFixed(1) + "%", d3Bps / 100, "is-ok"));
      bars.appendChild(makeMetric(t("evolveEvalRubric"), (rubricBps / 100).toFixed(1) + "%", rubricBps / 100, rubricBps >= 8000 ? "is-ok" : "is-warn"));
      bars.appendChild(makeMetric(t("evolveEvalDelta"), (deltaBps >= 0 ? "+" : "") + (deltaBps / 100).toFixed(1) + "%", Math.max(0, Math.min(100, 50 + deltaBps / 20)), deltaBps >= 0 ? "" : "is-danger"));
      card.appendChild(bars);
    }

    if (rec.content_sha256) card.appendChild(makeHashPill(rec.content_sha256, t("evolveHashSha")));
    if (evalRun && evalRun.jev_receipt_sha256) card.appendChild(makeHashPill(evalRun.jev_receipt_sha256, t("evolveHashReceipt")));
    if (insp.on_disk_sha256 && insp.on_disk_sha256 !== rec.content_sha256) {
      card.appendChild(el("span", "badge badge-danger", t("evolveHashMismatch")));
    }

    const findings = Array.isArray(insp.lint_findings) ? insp.lint_findings : [];
    if (findings.length > 0) {
      card.appendChild(el("div", "hash-label", t("evolveLintFindings") + " (" + findings.length + ")"));
      const ul = el("ul", "lint-list");
      for (let f = 0; f < findings.length; f += 1) ul.appendChild(el("li", "", safeStr(findings[f])));
      card.appendChild(ul);
    }

    card.appendChild(makeOwnerCheck(checkKey));

    const actions = el("div", "skill-actions");
    const busy = state.evolveBusy.has(checkKey);
    const approveAllowed = wanted === "permanent_retire"
      ? cardData.can_approve_retire !== false
      : cardData.can_approve_promote !== false;
    [["approve", "evolveApprove", "btn-primary"], ["reject", "evolveReject", "btn-danger"], ["defer", "evolveDefer", "btn-ghost"]].forEach(function (spec) {
      actions.appendChild(makeButton("skill-" + spec[0] + ":" + rec.name, spec[2] + " btn-sm", t(spec[1]), function () {
        submitSkillDecision(safeStr(rec.bot_slug), safeStr(rec.name), safeStr(rec.content_sha256), spec[0], checkKey);
      }, busy || (spec[0] === "approve" && !approveAllowed)));
    });
    card.appendChild(actions);
    return card;
  }

  function buildSetAsideSkill(q) {
    const rec = q.record || {};
    const batchId = safeStr(rec.quarantine_batch_id);
    const checkPrefix = "restore:" + safeStr(rec.bot_slug) + ":" + batchId + ":";
    const checkKey = checkPrefix + safeStr(rec.content_sha256);
    dropOldChecks(checkPrefix, checkKey);
    const card = holdFocus(el("div", "glass-card"), "skill-aside:" + batchId + ":" + rec.name);
    const head = el("div", "card-head");
    head.appendChild(el("h4", "card-title", safeStr(rec.name)));
    head.appendChild(el("span", "meta-pill", batchId || t("evolveQuarantined")));
    card.appendChild(head);
    if (rec.content_sha256) card.appendChild(makeHashPill(rec.content_sha256, t("evolveHashSha")));

    card.appendChild(makeOwnerCheck(checkKey));

    const actions = el("div", "skill-actions");
    actions.appendChild(makeButton("skill-restore:" + batchId + ":" + rec.name, "btn-primary btn-sm", t("evolveRestore"), function () {
      submitSkillRestore(safeStr(rec.bot_slug), batchId, safeStr(rec.content_sha256), checkKey);
    }, !batchId || state.evolveBusy.has(checkKey)));
    card.appendChild(actions);
    return card;
  }

  function skillStateName(word) {
    return { active: t("evolveActiveSuffix"), needs_confirm: t("evolvePending"), quarantined: t("evolveQuarantined") }[word] || word;
  }

  function buildSkillTable(allSkills) {
    const invCard = el("div", "glass-card");
    invCard.appendChild(el("h3", "card-title", t("evolveAllSkills")));
    const wrap = el("div", "table-wrap");
    const table = el("table", "data-table");
    const thead = el("thead");
    const hRow = el("tr");
    [t("evolveColSkill"), t("evolveColState"), t("evolveColOrigin"), t("evolveColRev"), t("evolveColScore"), t("evolveHashSha")].forEach(function (h) {
      hRow.appendChild(el("th", "", h));
    });
    thead.appendChild(hRow);
    table.appendChild(thead);
    const tbody = el("tbody");
    for (let i = 0; i < allSkills.length; i += 1) {
      const s = allSkills[i];
      const tr = el("tr");
      tr.appendChild(el("td", "mono-cell", safeStr(s.name)));
      const stTd = el("td");
      stTd.appendChild(el("span", "badge " + (s.state === "active" ? "badge-live" : (s.state === "needs_confirm" ? "badge-confirm" : "badge-neutral")), skillStateName(safeStr(s.state))));
      tr.appendChild(stTd);
      tr.appendChild(el("td", "", safeStr(s.origin)));
      tr.appendChild(el("td", "mono-cell", "r" + Number(s.revision || 1)));
      tr.appendChild(el("td", "mono-cell", (Number(s.decayed_score_milli || 0) / 1000).toFixed(2)));
      const shaTd = el("td");
      if (s.content_sha256) shaTd.appendChild(makeHashPill(s.content_sha256, ""));
      tr.appendChild(shaTd);
      tbody.appendChild(tr);
    }
    table.appendChild(tbody);
    wrap.appendChild(table);
    invCard.appendChild(wrap);
    return invCard;
  }

  function skillBusy(card) {
    const hash = safeStr((card.record || {}).content_sha256);
    return Array.from(state.evolveBusy).some(function (key) { return hash !== "" && key.endsWith(":" + hash); });
  }

  function renderSkillsView() {
    keepFocusIn(byId("view-skills"), drawSkills);
  }

  function drawSkills() {
    const ev = evolveShown();
    renderBotChoice(dom.skillsBotPill, "evolve-bot:skills");
    if (!ev || ev.error) {
      clearNode(dom.skillsKpiBar);
      drawParts(dom.skillsContent, [nothingPart()]);
      return;
    }
    const skills = ev.skills || {};
    const pending = Array.isArray(skills.pending_confirm) ? skills.pending_confirm : [];
    const quarantined = Array.isArray(skills.quarantined) ? skills.quarantined : [];
    const allSkills = Array.isArray(skills.all_skills) ? skills.all_skills : [];
    const activeCount = allSkills.filter(function (s) { return s.state === "active"; }).length;
    drawParts(dom.skillsKpiBar, [
      ["evolvePending", pending.length, "", pending.length > 0 ? "is-confirm" : ""],
      ["evolveQuarantined", quarantined.length, "", ""],
      ["evolveAllSkills", allSkills.length, tf("evInUse", { n: activeCount }), ""]
    ].map(function (card) {
      return { key: card[0], sig: card, build: function () { return makeStatCard(t(card[0]), card[1], card[2], card[3]); } };
    }));

    const heading = function (key) {
      return { key: key, sig: key, build: function () { return el("h3", "section-label", t(key)); } };
    };
    const parts = [];
    if (pending.length === 0 && quarantined.length === 0) {
      parts.push({ key: "none", sig: "", build: function () { return el("div", "empty-state", t("evolveNoSkills")); } });
    }
    if (pending.length > 0) parts.push(heading("evolvePending"));
    pending.forEach(function (card) {
      const rec = card.record || {};
      parts.push({ key: "waits:" + rec.bot_slug + ":" + rec.name, sig: [card, skillBusy(card)], build: function () { return buildPendingSkill(card); } });
    });
    if (quarantined.length > 0) parts.push(heading("evolveQuarantined"));
    quarantined.forEach(function (card) {
      const rec = card.record || {};
      parts.push({ key: "aside:" + rec.quarantine_batch_id + ":" + rec.name, sig: [card, skillBusy(card)], build: function () { return buildSetAsideSkill(card); } });
    });
    if (allSkills.length > 0) parts.push({ key: "all", sig: allSkills, build: function () { return buildSkillTable(allSkills); } });
    drawParts(dom.skillsContent, parts);
  }

  function buildSnapshotRow(s, targetBot) {
    const ver = Number(s.version);
    const rKey = "rollback:" + targetBot + ":" + ver;
    const confirming = state.pendingRollbackConfirmKey === rKey;

    const row = el("div", "snapshot-row");
    const top = el("div", "snapshot-row-top");
    const tGroup = el("div", "snapshot-title-group");
    tGroup.appendChild(el("span", "snapshot-version", "v" + ver));
    tGroup.appendChild(el("strong", "", safeStr(s.label)));
    tGroup.appendChild(el("span", "meta-pill", t("evolveDrift") + ": " + Number(s.drift_score || 0).toFixed(3)));
    if (s.type_count !== undefined && s.predicate_count !== undefined) {
      tGroup.appendChild(el("span", "meta-pill", Number(s.type_count) + "T / " + Number(s.predicate_count) + "P"));
    }
    if (s.conservative_verdict) tGroup.appendChild(el("span", "badge badge-neutral", safeStr(s.conservative_verdict)));
    top.appendChild(tGroup);

    top.appendChild(makeButton("rollback:" + rKey, "btn-ghost btn-sm", t("evolveRollback"), function () {
      state.pendingRollbackConfirmKey = rKey;
      renderOntologyView();
      focusAction("rollback-keep:" + rKey, true);
    }, state.evolveBusy.has(rKey) || confirming));
    row.appendChild(top);
    if (s.schema_hash) row.appendChild(makeHashPill(s.schema_hash, t("evolveHashSha")));

    if (confirming) {
      const confirmBox = el("div", "rollback-confirm-box");
      confirmBox.appendChild(el("span", "", t("evolveRollbackPromptPrefix") + ver + t("evolveRollbackPromptSuffix")));
      const cActions = el("div", "rollback-confirm-actions");
      cActions.appendChild(makeButton("rollback-do:" + rKey, "btn-danger btn-sm", t("confirmAction"), function () {
        submitOntologyRollback(targetBot, ver, rKey);
      }, state.evolveBusy.has(rKey)));
      cActions.appendChild(makeButton("rollback-keep:" + rKey, "btn-ghost btn-sm", t("cancel"), function () {
        state.pendingRollbackConfirmKey = null;
        renderOntologyView();
      }));
      confirmBox.appendChild(cActions);
      row.appendChild(confirmBox);
    }
    return row;
  }

  function buildViolations(violations) {
    const vCard = el("div", "glass-card is-deny");
    vCard.appendChild(el("h3", "card-title", t("evolveViolations") + " (" + violations.length + ")"));
    const vList = el("div", "audit-list");
    violations.forEach(function (violation) {
      const row = el("div", "audit-row is-deny");
      row.appendChild(el("div", "audit-row-reason", safeStr(violation.kind) + ": " + safeStr(violation.detail)));
      vList.appendChild(row);
    });
    vCard.appendChild(vList);
    return vCard;
  }

  function buildMemoryNumbers(drift) {
    const kpi = el("div", "kpi-grid");
    kpi.appendChild(makeStatCard(t("evolveTypes"), Number(drift.active_types || 0), drift.candidate_types > 0 ? tf("evolveCandidates", { n: Number(drift.candidate_types) }) : "", ""));
    kpi.appendChild(makeStatCard(t("evolvePredicates"), Number(drift.active_predicates || 0), "", ""));
    kpi.appendChild(makeStatCard(t("evolveEntities"), Number(drift.entities || 0), "", ""));
    kpi.appendChild(makeStatCard(t("evolveEdges"), Number(drift.relations || 0), "", ""));
    const score = Number(drift.drift_score || 0);
    const limit = Number(drift.drift_threshold || 0.25);
    kpi.appendChild(makeStatCard(t("evolveDrift"), score.toFixed(3), t("evolveDriftThreshold") + " " + limit.toFixed(2), drift.drift_halted ? "is-danger" : (score >= limit * 0.7 ? "is-confirm" : "")));
    return kpi;
  }

  function buildMemorySize(storage) {
    const card = el("div", "glass-card");
    const head = el("div", "card-head");
    head.appendChild(el("h3", "card-title", t("evolveKgSize")));
    const pct = Math.max(0, Math.min(100, Number(storage.usage_percent || 0)));
    head.appendChild(el("span", "meta-pill", formatBytes(storage.total_bytes) + " / " + formatBytes(storage.max_bytes || 268435456) + " (" + pct.toFixed(2) + "%)"));
    card.appendChild(head);
    card.appendChild(makeMeter(pct, 100, pct >= 90 ? "is-danger" : (pct >= 80 ? "is-warn" : "is-ok"), t("evolveKgSize")));
    return card;
  }

  function buildSnapshots(snaps, targetBot) {
    const card = holdFocus(el("div", "glass-card"), "snapshots");
    card.appendChild(el("h3", "card-title", t("evolveSnapshots")));
    if (snaps.length === 0) {
      card.appendChild(el("div", "empty-state", t("evolveNoSnapshots")));
      return card;
    }
    const list = el("div", "snapshot-timeline");
    snaps.forEach(function (snap) { list.appendChild(buildSnapshotRow(snap, targetBot)); });
    card.appendChild(list);
    return card;
  }

  function renderOntologyView() {
    // Taking the question back leads to the button that asked it.
    const action = safeStr(document.activeElement && document.activeElement.getAttribute("data-action")).replace(/^rollback-(keep|do):/, "rollback:");
    keepFocusIn(byId("view-ontology"), function () {
      drawMemory();
      if (/^rollback:/.test(action)) focusAction(action);
    });
  }

  function drawMemory() {
    const ev = evolveShown();
    renderBotChoice(dom.ontologyBotPill, "evolve-bot:memory");
    const drift = (ev && !ev.error && ev.ontology && ev.ontology.drift) || {};
    const halted = drift.drift_halted ? t("evolveDriftHalted") + " (" + Number(drift.drift_score || 0).toFixed(3) + ")" : "";
    dom.ontologyDriftBanner.hidden = halted === "";
    if (dom.ontologyDriftBanner.textContent !== halted) dom.ontologyDriftBanner.textContent = halted;
    if (!ev || ev.error) {
      drawParts(dom.ontologyContent, [nothingPart()]);
      return;
    }
    const storage = (ev.ontology && ev.ontology.kg_storage) || {};
    const violations = Array.isArray(drift.violations) ? drift.violations : [];
    const snaps = Array.isArray(drift.snapshots) ? drift.snapshots : [];
    const targetBot = safeStr(ev.bot || state.selectedBot);
    const parts = [
      { key: "numbers", sig: Object.assign({}, drift, { snapshots: 0, violations: 0 }), build: function () { return buildMemoryNumbers(drift); } },
      { key: "size", sig: storage, build: function () { return buildMemorySize(storage); } }
    ];
    if (violations.length > 0) parts.push({ key: "problems", sig: violations, build: function () { return buildViolations(violations); } });
    parts.push({ key: "snapshots", sig: [snaps, targetBot, state.pendingRollbackConfirmKey, Array.from(state.evolveBusy)], build: function () { return buildSnapshots(snaps, targetBot); } });
    drawParts(dom.ontologyContent, parts);
  }

  function jevModeName(mode) {
    return { off: t("setOff"), shadow: t("setShadow"), advisory: t("setAdvisory"), enforce: t("setEnforce") }[mode] || mode;
  }

  /* What JEV is asked can have a mode of its own in the settings file: [what, mode], where it differs. */
  function jevExceptions(jev) {
    const own = jev.op_modes && typeof jev.op_modes === "object" ? jev.op_modes : {};
    return Object.keys(own).filter(function (name) { return own[name] !== jev.mode; }).map(function (name) { return [name, own[name]]; });
  }

  /* The words of the settings file for what JEV is asked. One the page does not know stays as it is. */
  function jevAskName(name) {
    const key = "jevAsk_" + name.replace(/-/g, "_");
    return I18N.en[key] ? t(key) : name;
  }

  /* `mode` is empty as long as nobody knows it, also when the settings file cannot be read (`trouble`). */
  function buildJevMode(mode, exceptions, trouble) {
    const card = holdFocus(el("div", "glass-card jev-mode-card"), "jev-mode");
    const seg = el("div", "jev-mode-segmented");
    seg.setAttribute("role", "group");
    seg.setAttribute("aria-label", t("jevModeCardTitle"));
    JEV_MODES.forEach(function (name) {
      const active = mode === name;
      const btn = makeButton("jev-mode:" + name, "", jevModeName(name), function () { setJevMode(name); }, state.jevModeBusy);
      btn.className = "jev-mode-btn" + (active ? " is-active" : "");
      btn.setAttribute("data-jev-mode", name);
      btn.setAttribute("aria-pressed", active ? "true" : "false");
      seg.appendChild(btn);
    });
    const head = el("div", "field-name");
    head.appendChild(el("h3", "card-title", t("jevModeCardTitle")));
    head.appendChild(explain(seg, t("jevModeCardTitle"), "jevModeCardSubtitle"));
    card.appendChild(head);
    card.appendChild(seg);
    const means = { off: "jevIsOff", shadow: "jevIsShadow", advisory: "jevIsAdvisory", enforce: "jevIsEnforce" }[mode];
    if (means) card.appendChild(el("p", "jev-mode-means", t(means)));
    if (trouble) {
      card.appendChild(el("p", "jev-mode-means", t("jevUnread")));
      card.appendChild(el("p", "form-hint", trouble));
    }
    if (exceptions.length > 0) {
      card.appendChild(el("p", "jev-mode-means", t("jevExcept")));
      card.appendChild(makeFacts(exceptions.map(function (own) { return [jevAskName(own[0]), jevModeName(own[1])]; })));
    }
    return card;
  }

  function buildJevHeroes(jev, mode) {
    const rtk = jev.rtk || {};
    const p2 = jev.p2_eval || {};
    const heroes = el("div", "hero-grid");
    heroes.appendChild(makeStatCard(t("evolveMode"), jevModeName(mode), safeStr(jev.qev_gateway_url || ""), mode !== "off" ? "is-ok" : "", true));
    heroes.appendChild(makeStatCard(
      t("evolveRtkSaved"),
      formatBytes(rtk.total_omitted_bytes),
      tf("evSaved", { k: Number(rtk.estimated_tokens_saved || 0).toLocaleString(), p: Number(rtk.savings_percent || 0), n: Number(rtk.total_runs || 0) }),
      ""
    ));
    heroes.appendChild(makeStatCard(
      t("evolveBulkhead"),
      jev.bulkhead_in_flight ? t("evolveBulkheadBusy") : t("evolveBulkheadIdle"),
      t("evolveBulkheadQueue") + ": " + Number(jev.bulkhead_high_waiters || 0) + " · " + t("evolveCache") + ": " + Number(jev.cache_entries || 0),
      "",
      true
    ));
    heroes.appendChild(makeStatCard(
      t("evolveP2Eval"),
      Number(p2.completed || 0) + " " + t("evolveP2Ok"),
      t("evolveP2Yield") + ": " + Number(p2.yielded_busy || 0) + " · " + t("evolveP2Def") + ": " + Number(p2.deferred || 0),
      "",
      true
    ));
    return heroes;
  }

  function buildBreakers(breakers) {
    const brCard = el("div", "glass-card");
    brCard.appendChild(el("h3", "card-title", t("evolveBreakers")));
    if (breakers.length === 0) {
      brCard.appendChild(el("div", "empty-state", t("evolveNoBreakers")));
    } else {
      const brRow = el("div", "breaker-row");
      for (let i = 0; i < breakers.length; i += 1) {
        const b = breakers[i];
        const st = safeStr(b.state || "closed").replace(/[^a-z_]/gi, "");
        const pill = el("div", "breaker-pill is-" + st);
        const dot = el("span", "breaker-dot");
        dot.setAttribute("aria-hidden", "true");
        pill.appendChild(dot);
        pill.appendChild(el("span", "", safeStr(b.backend) + ":"));
        pill.appendChild(el("span", "breaker-state", st));
        pill.appendChild(el("span", "breaker-fails", Number(b.consecutive_failures || 0) + " " + t("evolveBreakerErrs")));
        brRow.appendChild(pill);
      }
      brCard.appendChild(brRow);
    }
    return brCard;
  }

  function buildDecisions(decisions) {
    const decCard = el("div", "glass-card");
    decCard.appendChild(el("h3", "card-title", t("evolveRecentDecisions") + " (" + decisions.length + ")"));
    if (decisions.length === 0) {
      decCard.appendChild(el("div", "empty-state", t("evolveNoDecisions")));
    } else {
      const wrap = el("div", "table-wrap");
      const table = el("table", "data-table");
      const thead = el("thead");
      const hRow = el("tr");
      [t("evolveColOp"), t("evolveColLane"), t("evolveColBackend"), t("evolveColVerdict"), t("evolveColLatency"), t("evolveColReceipt")].forEach(function (h) {
        hRow.appendChild(el("th", "", h));
      });
      thead.appendChild(hRow);
      table.appendChild(thead);
      const tbody = el("tbody");
      for (let i = 0; i < Math.min(decisions.length, 20); i += 1) {
        const d = decisions[i];
        const tr = el("tr");
        tr.appendChild(el("td", "mono-cell", safeStr(d.op || "jev")));
        const laneTd = el("td");
        laneTd.appendChild(el("span", "meta-pill", safeStr(d.lane || "P1")));
        tr.appendChild(laneTd);
        tr.appendChild(el("td", "mono-cell", safeStr(d.backend || "offline_fallback")));
        const vText = safeStr(d.verdict || "—");
        const vTd = el("td");
        const vBadgeCls = vText === "permit" ? "badge-live" : (vText === "needs_confirm" ? "badge-confirm" : (vText === "reject" ? "badge-danger" : "badge-neutral"));
        vTd.appendChild(el("span", "badge " + vBadgeCls, vText));
        tr.appendChild(vTd);
        tr.appendChild(el("td", "mono-cell", Number(d.latency_ms || 0) + "ms"));
        const rcTd = el("td");
        if (d.receipt_sha256) rcTd.appendChild(makeHashPill(d.receipt_sha256, ""));
        tr.appendChild(rcTd);
        tbody.appendChild(tr);
      }
      table.appendChild(tbody);
      wrap.appendChild(table);
      decCard.appendChild(wrap);
    }
    return decCard;
  }

  function buildReceipts(receipts) {
    const recCard = el("div", "glass-card");
    recCard.appendChild(el("h3", "card-title", t("evolveReceipts") + " (" + receipts.length + ")"));
    if (receipts.length === 0) {
      recCard.appendChild(el("div", "empty-state", t("evolveNoReceipts")));
    } else {
      const list = el("div", "audit-list");
      for (let i = 0; i < Math.min(receipts.length, 10); i += 1) {
        const r = receipts[i];
        const detail = r.detail || {};
        const row = el("div", "audit-row");
        const top = el("div", "audit-row-top");
        const left = el("div", "confirm-card-idline");
        left.appendChild(el("span", "mono-cell", safeStr(r.action)));
        if (detail.lane) left.appendChild(el("span", "meta-pill", safeStr(detail.lane)));
        if (detail.backend) left.appendChild(el("span", "meta-pill", safeStr(detail.backend)));
        if (detail.verdict) left.appendChild(el("span", "badge badge-neutral", safeStr(detail.verdict)));
        top.appendChild(left);
        top.appendChild(el("span", "task-time", formatTimestamp(r.created_at, false)));
        row.appendChild(top);
        if (detail.receipt_sha256) row.appendChild(makeHashPill(detail.receipt_sha256, t("evolveHashReceipt")));
        list.appendChild(row);
      }
      recCard.appendChild(list);
    }
    recCard.appendChild(el("div", "rattle-note", t("evolveRattleNote")));
    return recCard;
  }

  /* The mode on top. Everything that is measured is in one fold below it. */
  function renderJevView(ev) {
    const jev = (ev && ev.jev) ? ev.jev : {};
    const trouble = safeStr(jev.config_error);
    const mode = trouble ? "" : safeStr(jev.mode);
    const exceptions = trouble ? [] : jevExceptions(jev);
    const usable = Boolean(ev) && !ev.error;
    dom.jevModeBadge.hidden = true;
    const parts = [{ key: "mode", sig: [mode, exceptions, trouble, state.jevModeBusy], build: function () { return buildJevMode(mode, exceptions, trouble); } }];
    if (usable) {
      parts.push({ key: "numbers", sig: "", build: function () {
        const fold = makeFold("jev-numbers", el("summary", "page-fold-head", t("numbers")), "page-fold");
        fold.appendChild(el("div", "stack-lg jev-numbers"));
        return fold;
      } });
    } else {
      parts.push(nothingPart());
    }
    drawParts(dom.jevContent, parts);
    if (!usable) return;
    const listOf = function (name) { return Array.isArray(jev[name]) ? jev[name] : []; };
    drawParts(dom.jevContent.querySelector(".jev-numbers"), [
      { key: "heroes", sig: [mode, jev.qev_gateway_url, jev.rtk, jev.p2_eval, jev.bulkhead_in_flight, jev.bulkhead_high_waiters, jev.cache_entries], build: function () { return buildJevHeroes(jev, mode); } },
      { key: "breakers", sig: listOf("breakers"), build: function () { return buildBreakers(listOf("breakers")); } },
      { key: "decisions", sig: listOf("recent_decisions"), build: function () { return buildDecisions(listOf("recent_decisions")); } },
      { key: "receipts", sig: listOf("receipt_entries"), build: function () { return buildReceipts(listOf("receipt_entries")); } }
    ]);
  }

  function buildScreenState(cua, enabled) {
    const heroCard = el("div", "glass-card" + (enabled ? " is-hero-ok" : ""));
    const hero = el("div", "cua-hero");
    const left = el("div", "cua-hero-left");
    const shieldBox = el("div", "cua-shield-box" + (enabled ? " is-enabled" : ""));
    shieldBox.appendChild(makeSvgIcon("shield", ""));
    left.appendChild(shieldBox);
    left.appendChild(el("p", "cua-hero-desc", t(enabled ? "evolveCuaEnabledDesc" : "evolveCuaDisabledDesc")));
    hero.appendChild(left);
    hero.appendChild(el("span", "meta-pill", t("evolveCuaLimits") + ": " + tf("evCuaLimits", { a: Number(cua.max_actions_per_min || 0), s: Number(cua.max_steps || 0), r: Number(cua.max_repeats || 0) })));
    heroCard.appendChild(hero);
    return heroCard;
  }

  function buildScreenNumbers(cua) {
    const kpi = el("div", "kpi-grid");
    const count = Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0);
    const measured = cua.receipt_coverage_pct !== null && cua.receipt_coverage_pct !== undefined;
    kpi.appendChild(makeStatCard(t("evolveCuaCoverage"), measured ? Number(cua.receipt_coverage_pct) + "%" : count, measured ? count : "", ""));
    kpi.appendChild(makeStatCard(t("evolveCuaAllowed"), Number(cua.allowed_count || 0), "", ""));
    kpi.appendChild(makeStatCard(t("evolveCuaDenied"), Number(cua.denied_count || 0), "", ""));
    kpi.appendChild(makeStatCard(t("evolveCuaConfirm"), Number(cua.needs_confirm_count || 0), "", ""));
    return kpi;
  }

  function buildDenials(denials) {
    const denCard = el("div", "glass-card");
    denCard.appendChild(el("h3", "card-title", t("evolveDenials") + " (" + denials.length + ")"));
    if (denials.length === 0) {
      denCard.appendChild(el("div", "empty-state", t("evolveNoDenials")));
    } else {
      const list = el("div", "audit-list");
      for (let i = 0; i < Math.min(denials.length, 15); i += 1) {
        const d = denials[i];
        const row = el("div", "audit-row is-deny");
        const top = el("div", "audit-row-top");
        const tags = el("div", "confirm-card-idline");
        tags.appendChild(el("span", "mono-cell", safeStr(d.action || "action")));
        tags.appendChild(el("span", "meta-pill", safeStr(d.stage || "opt_in")));
        if (d.tier) tags.appendChild(el("span", "badge badge-danger", safeStr(d.tier)));
        top.appendChild(tags);
        top.appendChild(el("span", "task-time", formatTimestamp(d.created_at, false)));
        row.appendChild(top);
        row.appendChild(el("div", "audit-row-reason", safeStr(d.reason || "")));
        if (d.receipt_sha256) row.appendChild(makeHashPill(d.receipt_sha256, t("evolveHashReceipt")));
        list.appendChild(row);
      }
      denCard.appendChild(list);
    }
    return denCard;
  }

  function renderCuaView() {
    const ev = evolveShown();
    renderBotChoice(dom.cuaStatusBadge, "evolve-bot:screen");
    if (!ev || ev.error) {
      drawParts(dom.cuaContent, [nothingPart()]);
      return;
    }
    const cua = ev.cua || {};
    const denials = Array.isArray(cua.recent_denials) ? cua.recent_denials : [];
    drawParts(dom.cuaContent, [
      { key: "state", sig: [cua.enabled, cua.max_actions_per_min, cua.max_steps, cua.max_repeats], build: function () { return buildScreenState(cua, Boolean(cua.enabled)); } },
      { key: "numbers", sig: [cua.receipt_coverage_pct, cua.receipt_count, cua.evaluated_count, cua.allowed_count, cua.denied_count, cua.needs_confirm_count], build: function () { return buildScreenNumbers(cua); } },
      { key: "denials", sig: denials, build: function () { return buildDenials(denials); } }
    ]);
  }

  PAGES.skills = {
    size: "page", node: "view-skills", tip: "tipSkills", marks: ["skills", "sidebar"], looks: /^evolve-bot:/,
    title: function () { return t("pageSkills"); },
    open: openEvolve,
    draw: function () { renderSkillsView(); keepPickFresh(); }
  };

  PAGES.memory = {
    size: "page", node: "view-ontology", tip: "tipMemory", marks: ["ontology", "sidebar"], looks: /^evolve-bot:/,
    title: function () { return t("pageMemory"); },
    open: openEvolve,
    draw: function () { renderOntologyView(); keepPickFresh(); }
  };

  PAGES.screen = {
    size: "page", node: "view-cua", tip: "tipScreen", marks: ["cua", "sidebar"], looks: /^evolve-bot:/,
    title: function () { return t("pageScreen"); },
    open: openEvolve,
    draw: function () { renderCuaView(); keepPickFresh(); }
  };

  PAGES.jev = {
    size: "page", node: "view-jev", tip: "tipJev", marks: ["jev"], looks: true,
    title: function () { return t("pageJev"); },
    open: function () { loadEvolveOverview(); },
    draw: function () { renderJevView(state.evolve); }
  };
