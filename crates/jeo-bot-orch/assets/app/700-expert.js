  /* Self-Evolving Views */
  function renderSkillsView(ev) {
    clearNode(dom.skillsKpiBar);
    clearNode(dom.skillsContent);
    if (!ev || ev.error) {
      dom.skillsBotPill.hidden = true;
      dom.skillsContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }
    dom.skillsBotPill.hidden = !ev.bot;
    dom.skillsBotPill.textContent = ev.bot ? "@" + safeStr(ev.bot) : "";

    const skills = ev.skills || { pending_confirm: [], quarantined: [], all_skills: [] };
    const pending = Array.isArray(skills.pending_confirm) ? skills.pending_confirm : [];
    const quarantined = Array.isArray(skills.quarantined) ? skills.quarantined : [];
    const allSkills = Array.isArray(skills.all_skills) ? skills.all_skills : [];
    const activeCount = allSkills.filter(function (s) { return s.state === "active"; }).length;

    dom.skillsKpiBar.appendChild(makeStatCard(t("evolvePending"), pending.length, "", pending.length > 0 ? "is-confirm" : ""));
    dom.skillsKpiBar.appendChild(makeStatCard(t("evolveQuarantined"), quarantined.length, "", ""));
    dom.skillsKpiBar.appendChild(makeStatCard(t("evolveAllSkills"), allSkills.length, activeCount + " " + t("evolveActiveSuffix"), "is-accent"));

    if (pending.length === 0 && quarantined.length === 0) {
      dom.skillsContent.appendChild(el("div", "empty-state", t("evolveNoSkills")));
    } else {
      if (pending.length > 0) {
        dom.skillsContent.appendChild(el("h3", "section-label", t("evolvePending")));
        for (let i = 0; i < pending.length; i += 1) {
          const cardData = pending[i];
          const rec = cardData.record || {};
          const insp = cardData.inspection || {};
          const evalRun = cardData.eval || null;
          const checkPrefix = "decision:" + safeStr(rec.bot_slug) + ":" + safeStr(rec.name) + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) state.evolveOwnerChecks.delete(k);
          });

          const card = el("div", "glass-card is-confirm");
          const head = el("div", "card-head");
          const titleWrap = el("div", "confirm-card-idline");
          titleWrap.appendChild(el("h4", "card-title", safeStr(rec.name)));
          titleWrap.appendChild(el("span", "meta-pill", safeStr(rec.confirm_intent || "needs_confirm")));
          titleWrap.appendChild(el("span", "meta-pill", t("evolveGrace") + ": " + Number(cardData.quarantine_grace_days_elapsed || 0) + "/" + Number(cardData.quarantine_grace_min_days || 14) + "d"));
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
            bars.appendChild(makeMetric(t("evolveEvalD3"), (d3Bps / 100).toFixed(1) + "% (" + d3Bps + " bps)", d3Bps / 100, "is-ok"));
            bars.appendChild(makeMetric(t("evolveEvalRubric"), (rubricBps / 100).toFixed(1) + "% (" + rubricBps + " bps)", rubricBps / 100, rubricBps >= 8000 ? "is-ok" : "is-warn"));
            bars.appendChild(makeMetric(t("evolveEvalDelta"), (deltaBps >= 0 ? "+" : "") + deltaBps + " bps", Math.max(0, Math.min(100, 50 + deltaBps / 20)), deltaBps >= 0 ? "" : "is-danger"));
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

          const cbLabel = el("label", "checkbox-label");
          const cb = el("input");
          cb.type = "checkbox";
          cb.checked = Boolean(state.evolveOwnerChecks.get(checkKey));
          cb.addEventListener("change", (function (k, box) {
            return function () { state.evolveOwnerChecks.set(k, box.checked); };
          })(checkKey, cb));
          cbLabel.appendChild(cb);
          cbLabel.appendChild(el("span", "", t("evolveOwnerConfirm")));
          card.appendChild(cbLabel);

          const actions = el("div", "skill-actions");
          const busy = state.evolveBusy.has(checkKey);
          const intent = safeStr(rec.confirm_intent);
          const approveAllowed = intent === "permanent_retire"
            ? cardData.can_approve_retire !== false
            : cardData.can_approve_promote !== false;
          [["approve", "evolveApprove", "btn-primary"], ["reject", "evolveReject", "btn-danger"], ["defer", "evolveDefer", "btn-ghost"]].forEach(function (spec) {
            const btn = el("button", "btn " + spec[2] + " btn-sm", t(spec[1]));
            btn.type = "button";
            btn.disabled = busy || (spec[0] === "approve" && !approveAllowed);
            btn.addEventListener("click", (function (bSlug, sName, sha, act, k) {
              return function () { submitSkillDecision(bSlug, sName, sha, act, k); };
            })(safeStr(rec.bot_slug), safeStr(rec.name), safeStr(rec.content_sha256), spec[0], checkKey));
            actions.appendChild(btn);
          });
          card.appendChild(actions);
          dom.skillsContent.appendChild(card);
        }
      }

      if (quarantined.length > 0) {
        dom.skillsContent.appendChild(el("h3", "section-label", t("evolveQuarantined")));
        for (let i = 0; i < quarantined.length; i += 1) {
          const q = quarantined[i];
          const rec = q.record || {};
          const batchId = safeStr(rec.quarantine_batch_id);
          const checkPrefix = "restore:" + safeStr(rec.bot_slug) + ":" + batchId + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) state.evolveOwnerChecks.delete(k);
          });
          const card = el("div", "glass-card");
          const head = el("div", "card-head");
          head.appendChild(el("h4", "card-title", safeStr(rec.name)));
          head.appendChild(el("span", "meta-pill", batchId || "quarantined"));
          card.appendChild(head);
          if (rec.content_sha256) card.appendChild(makeHashPill(rec.content_sha256, t("evolveHashSha")));

          const cbLabel = el("label", "checkbox-label");
          const cb = el("input");
          cb.type = "checkbox";
          cb.checked = Boolean(state.evolveOwnerChecks.get(checkKey));
          cb.addEventListener("change", (function (k, box) {
            return function () { state.evolveOwnerChecks.set(k, box.checked); };
          })(checkKey, cb));
          cbLabel.appendChild(cb);
          cbLabel.appendChild(el("span", "", t("evolveOwnerConfirm")));
          card.appendChild(cbLabel);

          const actions = el("div", "skill-actions");
          const btn = el("button", "btn btn-primary btn-sm", t("evolveRestore"));
          btn.type = "button";
          btn.disabled = !batchId || state.evolveBusy.has(checkKey);
          btn.addEventListener("click", (function (bSlug, bId, sha, k) {
            return function () { submitSkillRestore(bSlug, bId, sha, k); };
          })(safeStr(rec.bot_slug), batchId, safeStr(rec.content_sha256), checkKey));
          actions.appendChild(btn);
          card.appendChild(actions);
          dom.skillsContent.appendChild(card);
        }
      }
    }

    if (allSkills.length > 0) {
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
        stTd.appendChild(el("span", "badge " + (s.state === "active" ? "badge-live" : (s.state === "needs_confirm" ? "badge-confirm" : "badge-neutral")), safeStr(s.state)));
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
      dom.skillsContent.appendChild(invCard);
    }
  }

  function renderOntologyView(ev) {
    clearNode(dom.ontologyContent);
    dom.ontologyDriftBanner.hidden = true;
    if (!ev || ev.error) {
      dom.ontologyBotPill.hidden = true;
      dom.ontologyContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }
    dom.ontologyBotPill.hidden = !ev.bot;
    dom.ontologyBotPill.textContent = ev.bot ? "@" + safeStr(ev.bot) : "";

    const onto = ev.ontology || {};
    const drift = onto.drift || {};
    const storage = onto.kg_storage || {};
    if (drift.drift_halted) {
      dom.ontologyDriftBanner.hidden = false;
      dom.ontologyDriftBanner.textContent = t("evolveDriftHalted") + " (" + Number(drift.drift_score || 0).toFixed(3) + ")";
    }

    const kpi = el("div", "kpi-grid");
    kpi.appendChild(makeStatCard(t("evolveTypes"), Number(drift.active_types || 0), tf("evolveCandidates", { n: Number(drift.candidate_types || 0) }), ""));
    kpi.appendChild(makeStatCard(t("evolvePredicates"), Number(drift.active_predicates || 0), "", ""));
    kpi.appendChild(makeStatCard(t("evolveEntities"), Number(drift.entities || 0), "", "is-accent"));
    kpi.appendChild(makeStatCard(t("evolveEdges"), Number(drift.relations || 0), "", ""));
    const driftScore = Number(drift.drift_score || 0);
    const driftThresh = Number(drift.drift_threshold || 0.25);
    kpi.appendChild(makeStatCard(t("evolveDrift"), driftScore.toFixed(3), t("evolveDriftThreshold") + " " + driftThresh.toFixed(2), drift.drift_halted ? "is-danger" : (driftScore >= driftThresh * 0.7 ? "is-confirm" : "is-ok")));
    dom.ontologyContent.appendChild(kpi);

    const capCard = el("div", "glass-card");
    const capHead = el("div", "card-head");
    capHead.appendChild(el("h3", "card-title", t("evolveKgSize")));
    const pct = Math.max(0, Math.min(100, Number(storage.usage_percent || 0)));
    capHead.appendChild(el("span", "meta-pill", formatBytes(storage.total_bytes) + " / " + formatBytes(storage.max_bytes || 268435456) + " (" + pct.toFixed(2) + "%)"));
    capCard.appendChild(capHead);
    capCard.appendChild(makeMeter(pct, 100, pct >= 90 ? "is-danger" : (pct >= 80 ? "is-warn" : "is-ok"), t("evolveKgSize")));
    dom.ontologyContent.appendChild(capCard);

    const violations = Array.isArray(drift.violations) ? drift.violations : [];
    if (violations.length > 0) {
      const vCard = el("div", "glass-card is-deny");
      vCard.appendChild(el("h3", "card-title", t("evolveViolations") + " (" + violations.length + ")"));
      const vList = el("div", "audit-list");
      for (let i = 0; i < violations.length; i += 1) {
        const row = el("div", "audit-row is-deny");
        row.appendChild(el("div", "audit-row-reason", safeStr(violations[i].kind) + ": " + safeStr(violations[i].detail)));
        vList.appendChild(row);
      }
      vCard.appendChild(vList);
      dom.ontologyContent.appendChild(vCard);
    }

    const snapCard = el("div", "glass-card");
    snapCard.appendChild(el("h3", "card-title", t("evolveSnapshots")));
    const snaps = Array.isArray(drift.snapshots) ? drift.snapshots : [];
    if (snaps.length === 0) {
      snapCard.appendChild(el("div", "empty-state", t("evolveNoSnapshots")));
    } else {
      const list = el("div", "snapshot-timeline");
      const targetBot = safeStr(ev.bot || state.selectedBot);
      for (let i = 0; i < snaps.length; i += 1) {
        const s = snaps[i];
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

        const rbBtn = el("button", "btn btn-confirm btn-xs", t("evolveRollback"));
        rbBtn.type = "button";
        rbBtn.disabled = state.evolveBusy.has(rKey) || confirming;
        rbBtn.addEventListener("click", (function (k) {
          return function () { state.pendingRollbackConfirmKey = k; renderOntologyView(state.evolve); };
        })(rKey));
        top.appendChild(rbBtn);
        row.appendChild(top);
        if (s.schema_hash) row.appendChild(makeHashPill(s.schema_hash, t("evolveHashSha")));

        if (confirming) {
          const confirmBox = el("div", "rollback-confirm-box");
          confirmBox.appendChild(el("span", "", t("evolveRollbackPromptPrefix") + ver + t("evolveRollbackPromptSuffix")));
          const cActions = el("div", "rollback-confirm-actions");
          const doBtn = el("button", "btn btn-danger btn-xs", t("confirmAction"));
          doBtn.type = "button";
          doBtn.disabled = state.evolveBusy.has(rKey);
          doBtn.addEventListener("click", (function (bSlug, vNum, k) {
            return function () { submitOntologyRollback(bSlug, vNum, k); };
          })(targetBot, ver, rKey));
          const cancelBtn = el("button", "btn btn-ghost btn-xs", t("cancel"));
          cancelBtn.type = "button";
          cancelBtn.addEventListener("click", function () {
            state.pendingRollbackConfirmKey = null;
            renderOntologyView(state.evolve);
          });
          cActions.appendChild(doBtn);
          cActions.appendChild(cancelBtn);
          confirmBox.appendChild(cActions);
          row.appendChild(confirmBox);
        }
        list.appendChild(row);
      }
      snapCard.appendChild(list);
    }
    dom.ontologyContent.appendChild(snapCard);
  }

  function renderJevView(ev) {
    clearNode(dom.jevContent);
    const jev = (ev && ev.jev) ? ev.jev : {};
    const mode = safeStr(jev.mode || "off");
    dom.jevModeBadge.textContent = mode;
    dom.jevModeBadge.className = "badge " + (mode !== "off" ? "badge-live" : "badge-neutral");

    // Live JEV Mode Switcher card (always interactive)
    const modeCard = el("div", "glass-card jev-mode-card");
    const modeCopy = el("div");
    modeCopy.appendChild(el("h3", "card-title", t("jevModeCardTitle")));
    modeCopy.appendChild(el("p", "sub-section-subtitle", t("jevModeCardSubtitle")));
    modeCard.appendChild(modeCopy);

    const seg = el("div", "jev-mode-segmented");
    seg.setAttribute("role", "group");
    seg.setAttribute("aria-label", t("jevModeCardTitle"));
    for (let i = 0; i < JEV_MODES.length; i += 1) {
      const m = JEV_MODES[i];
      const active = mode === m;
      const btn = el("button", "jev-mode-btn" + (active ? " is-active" : ""), m);
      btn.type = "button";
      btn.setAttribute("data-jev-mode", m);
      btn.setAttribute("aria-pressed", active ? "true" : "false");
      btn.disabled = state.jevModeBusy;
      btn.addEventListener("click", (function (targetMode) {
        return function () { setJevMode(targetMode); };
      })(m));
      seg.appendChild(btn);
    }
    modeCard.appendChild(seg);
    dom.jevContent.appendChild(modeCard);

    if (!ev || ev.error) {
      dom.jevContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }

    const rtk = jev.rtk || {};
    const p2 = jev.p2_eval || {};
    const heroes = el("div", "hero-grid");
    heroes.appendChild(makeStatCard(t("evolveMode"), mode.toUpperCase(), safeStr(jev.qev_gateway_url || ""), mode !== "off" ? "is-ok" : "", true));
    heroes.appendChild(makeStatCard(
      t("evolveRtkSaved"),
      formatBytes(rtk.total_omitted_bytes),
      "~" + Number(rtk.estimated_tokens_saved || 0).toLocaleString() + " " + t("evolveRtkTokens") + " · " + Number(rtk.savings_percent || 0) + "% (" + Number(rtk.total_runs || 0) + " " + t("evolveRtkRuns") + ")",
      "is-accent"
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
    dom.jevContent.appendChild(heroes);

    const brCard = el("div", "glass-card");
    brCard.appendChild(el("h3", "card-title", t("evolveBreakers")));
    const breakers = Array.isArray(jev.breakers) ? jev.breakers : [];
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
    dom.jevContent.appendChild(brCard);

    const decCard = el("div", "glass-card");
    const decisions = Array.isArray(jev.recent_decisions) ? jev.recent_decisions : [];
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
    dom.jevContent.appendChild(decCard);

    const receipts = Array.isArray(jev.receipt_entries) ? jev.receipt_entries : [];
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
    dom.jevContent.appendChild(recCard);
  }

  function renderCuaView(ev) {
    clearNode(dom.cuaContent);
    if (!ev || ev.error) {
      dom.cuaStatusBadge.textContent = t("evolveCuaDisabled");
      dom.cuaStatusBadge.className = "badge badge-neutral";
      dom.cuaContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }
    const cua = ev.cua || {};
    const enabled = Boolean(cua.enabled);
    dom.cuaStatusBadge.textContent = enabled ? t("evolveCuaEnabledBadge") : t("evolveCuaDisabled");
    dom.cuaStatusBadge.className = "badge " + (enabled ? "badge-live" : "badge-confirm");

    const heroCard = el("div", "glass-card " + (enabled ? "is-hero-ok" : "is-hero-warn"));
    const hero = el("div", "cua-hero");
    const left = el("div", "cua-hero-left");
    const shieldBox = el("div", "cua-shield-box" + (enabled ? " is-enabled" : ""));
    shieldBox.appendChild(makeSvgIcon("shield", ""));
    left.appendChild(shieldBox);
    const copy = el("div");
    copy.appendChild(el("h3", "cua-hero-title", enabled ? t("evolveCuaEnabledHero") : t("evolveCuaDisabledHero")));
    copy.appendChild(el("p", "cua-hero-desc", enabled ? t("evolveCuaEnabledDesc") : t("evolveCuaDisabledDesc")));
    left.appendChild(copy);
    hero.appendChild(left);
    hero.appendChild(el("span", "meta-pill", t("evolveCuaLimits") + ": " + Number(cua.max_actions_per_min || 0) + "/min · steps " + Number(cua.max_steps || 0) + " · repeat " + Number(cua.max_repeats || 0)));
    heroCard.appendChild(hero);
    dom.cuaContent.appendChild(heroCard);

    const kpi = el("div", "kpi-grid");
    const covVal = (cua.receipt_coverage_pct === null || cua.receipt_coverage_pct === undefined)
      ? (Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0))
      : (Number(cua.receipt_coverage_pct) + "%");
    kpi.appendChild(makeStatCard(t("evolveCuaCoverage"), covVal, Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0), "is-accent"));
    kpi.appendChild(makeStatCard(t("evolveCuaAllowed"), Number(cua.allowed_count || 0), "", Number(cua.allowed_count || 0) > 0 ? "is-ok" : ""));
    kpi.appendChild(makeStatCard(t("evolveCuaDenied"), Number(cua.denied_count || 0), "", Number(cua.denied_count || 0) > 0 ? "is-danger" : ""));
    kpi.appendChild(makeStatCard(t("evolveCuaConfirm"), Number(cua.needs_confirm_count || 0), "", Number(cua.needs_confirm_count || 0) > 0 ? "is-confirm" : ""));
    dom.cuaContent.appendChild(kpi);

    if (cua.receipt_coverage_pct !== null && cua.receipt_coverage_pct !== undefined) {
      const covBarCard = el("div", "glass-card");
      const covHead = el("div", "card-head");
      covHead.appendChild(el("span", "card-title", t("evolveCuaCoverage")));
      covHead.appendChild(el("span", "meta-pill", Number(cua.receipt_coverage_pct) + "%"));
      covBarCard.appendChild(covHead);
      covBarCard.appendChild(makeMeter(Number(cua.receipt_coverage_pct), 100, Number(cua.receipt_coverage_pct) >= 100 ? "is-ok" : "is-warn", t("evolveCuaCoverage")));
      dom.cuaContent.appendChild(covBarCard);
    }

    const denials = Array.isArray(cua.recent_denials) ? cua.recent_denials : [];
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
    dom.cuaContent.appendChild(denCard);
  }

  /* --- The pages for experts --- */
  PAGES.skills = {
    size: "page", node: "view-skills", tip: "tipSkills", marks: ["skills"], looks: true,
    title: function () { return t("pageSkills"); },
    open: function () { loadEvolveOverview(); },
    draw: function () { renderSkillsView(state.evolve); }
  };

  PAGES.memory = {
    size: "page", node: "view-ontology", tip: "tipMemory", marks: ["ontology"], looks: true,
    title: function () { return t("pageMemory"); },
    open: function () { loadEvolveOverview(); },
    draw: function () { renderOntologyView(state.evolve); }
  };

  PAGES.screen = {
    size: "page", node: "view-cua", tip: "tipScreen", marks: ["cua"], looks: true,
    title: function () { return t("pageScreen"); },
    open: function () { loadEvolveOverview(); },
    draw: function () { renderCuaView(state.evolve); }
  };

  PAGES.jev = {
    size: "page", node: "view-jev", tip: "tipJev", marks: ["jev"], looks: true,
    title: function () { return t("pageJev"); },
    open: function () { loadEvolveOverview(); },
    draw: function () { renderJevView(state.evolve); }
  };
