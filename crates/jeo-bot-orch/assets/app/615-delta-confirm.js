  /* --- Phase S4-D UI: Delta & Intent Approval Cards, Trust Ladder (L0-L3) & Companion Preferences --- */
  const S4D_I18N = {
    en: {
      s4dTitle: "Companion & trust",
      s4dTip: "Tune your tone preferences, review reversible trust levels, and undo autonomous actions.",
      s4dCallsign: "Preferred name",
      s4dCallsignPh: "e.g. Jang",
      s4dTone: "Tone",
      s4dToneWarm: "Warm polite (haeyo)",
      s4dToneConcise: "Concise Korean",
      s4dToneEn: "Plain English",
      s4dQuiet: "Quiet hours (JSON)",
      s4dTipsToggle: "Proactive mascot tips",
      s4dSavePrefs: "Save preferences",
      s4dResetPrefs: "Forget preferences",
      s4dPrefsSaved: "Saved private companion preferences.",
      s4dPrefsReset: "Cleared companion preferences.",
      s4dPrivateBadge: "private_only",
      s4dPreviewTitle: "Delta approval preview",
      s4dPreviewIntent: "Update 2 test files in repo:demo to keep checks green.",
      s4dPreviewWhy: "Keeps helper contract tests aligned with your latest edit.",
      s4dPreviewHint: "Approve {n} more times and similar reversible updates can run automatically with 1-click Undo.",
      s4dPreviewHintReady: "Already eligible for autonomous mode with 1-click Undo.",
      s4dWhyLabel: "Why needed",
      s4dTechDetails: "Technical details",
      s4dBlastLow: "Low impact",
      s4dBlastMed: "Medium impact",
      s4dBlastHigh: "High impact (locked)",
      s4dSteerProceed: "Proceed as asked",
      s4dSteerNarrow: "Narrow scope",
      s4dSteerDryRun: "Dry run only",
      s4dSteerCancel: "Cancel",
      s4dGuardWait: "Hold a moment before confirming…",
      s4dSteerDone: "Recorded approval choice.",
      s4dTrustTitle: "Trust ladder (L0–L3)",
      s4dTrustEmpty: "No trust profiles yet. Actions start safely at L0 preview approval.",
      s4dLockedBadge: "L3 locked",
      s4dReceiptsTitle: "Recent receipts",
      s4dReceiptsEmpty: "No trust receipts recorded yet.",
      s4dUndoBtn: "Undo",
      s4dUndoneBadge: "Undone",
      s4dUndoDone: "Undone and reset trust back to L0.",
      s4dBriefSubTitle: "Helper steps",
      s4dBriefTodosTitle: "Open todos",
      s4dBriefEmpty: "Quiet right now."
    },
    ko: {
      s4dTitle: "컴패니언과 신뢰",
      s4dTip: "말투 선호를 조정하고, 가역 작업의 신뢰 단계와 되돌리기를 한곳에서 관리해요.",
      s4dCallsign: "부르고 싶은 호칭",
      s4dCallsignPh: "예: 장영님",
      s4dTone: "말투",
      s4dToneWarm: "따뜻한 해요체",
      s4dToneConcise: "간결한 한국어",
      s4dToneEn: "Plain English",
      s4dQuiet: "조용한 시간 (JSON)",
      s4dTipsToggle: "선제 마스코트 팁",
      s4dSavePrefs: "선호 저장",
      s4dResetPrefs: "선호 잊기",
      s4dPrefsSaved: "비공개 컴패니언 선호를 저장했어요.",
      s4dPrefsReset: "컴패니언 선호를 깨끗하게 비웠어요.",
      s4dPrivateBadge: "비공개 전용",
      s4dPreviewTitle: "델타·의도 승인 카드",
      s4dPreviewIntent: "테스트 2개 파일을 정리해서 검증을 통과시키려고 해요.",
      s4dPreviewWhy: "최근 수정 사항과 테스트 계약을 맞추기 위해 필요해요.",
      s4dPreviewHint: "{n}번 더 승인하면 비슷한 정리 작업은 자동 진행 후 알려드릴 수 있어요.",
      s4dPreviewHintReady: "이미 자동 진행 후 1클릭 되돌리기가 가능한 단계예요.",
      s4dWhyLabel: "왜 필요한가요?",
      s4dTechDetails: "기술 상세 펼치기",
      s4dBlastLow: "낮음 · 가역",
      s4dBlastMed: "보통 · 워크트리",
      s4dBlastHigh: "높음 · 영구 잠금",
      s4dSteerProceed: "요청대로 진행",
      s4dSteerNarrow: "범위 줄여서 진행",
      s4dSteerDryRun: "시험만 하기",
      s4dSteerCancel: "취소",
      s4dGuardWait: "실수 방지를 위해 잠시 확인해 주세요…",
      s4dSteerDone: "승인 선택을 기록했어요.",
      s4dTrustTitle: "신뢰 사다리 (L0–L3)",
      s4dTrustEmpty: "아직 신뢰 기록이 없어요. 모든 변경은 안전하게 L0에서 시작해요.",
      s4dLockedBadge: "L3 영구 잠금",
      s4dReceiptsTitle: "최근 실행 영수증",
      s4dReceiptsEmpty: "아직 기록된 실행 영수증이 없어요.",
      s4dUndoBtn: "되돌리기 (Undo)",
      s4dUndoneBadge: "되돌림 완료",
      s4dUndoDone: "작업을 되돌리고 신뢰 등급을 L0으로 안전하게 내렸어요.",
      s4dBriefSubTitle: "진행 중인 보조 작업",
      s4dBriefTodosTitle: "열린 할 일",
      s4dBriefEmpty: "지금은 조용해요."
    }
  };
  Object.assign(I18N.en, S4D_I18N.en);
  Object.assign(I18N.ko, S4D_I18N.ko);

  const s4dUi = {
    profiles: [],
    receipts: [],
    prefs: null,
    brief: null,
    callsignDraft: "",
    quietDraft: "{}",
    toneDraft: "warm_ko_haeyo",
    tipsDraft: true,
    briefOpen: false
  };

  async function loadS4dData() {
    if (!state.authenticated) return;
    const bot = state.selectedBot || "";
    const profUrl = bot ? "/api/ui/trust/profiles?bot=" + encodeURIComponent(bot) : "/api/ui/trust/profiles";
    const [profRes, prefRes] = await Promise.all([
      apiFetch(profUrl),
      apiFetch("/api/ui/companion/preferences")
    ]);
    if (profRes.ok && profRes.data) {
      s4dUi.profiles = Array.isArray(profRes.data.profiles) ? profRes.data.profiles : [];
      s4dUi.receipts = Array.isArray(profRes.data.receipts) ? profRes.data.receipts : [];
    }
    if (prefRes.ok && prefRes.data && prefRes.data.preferences) {
      const p = prefRes.data.preferences;
      s4dUi.prefs = p;
      s4dUi.callsignDraft = safeStr(p.display_callsign || "");
      s4dUi.quietDraft = safeStr(p.quiet_hours_json || "{}");
      s4dUi.toneDraft = safeStr(p.tone_style || "warm_ko_haeyo");
      s4dUi.tipsDraft = Boolean(p.mascot_proactive_tips);
    }
    renderS4dCompanionPanel();
  }

  function syncMascotBriefUi() {
    const b = s4dUi.brief;
    if (b && (mascotUi.mode === "idle" || mascotUi.mode === "listening" || mascotUi.mode === "tip" || mascotUi.mode === "celebrating")) {
      const line = state.lang === "ko" ? safeStr(b.headline_ko) : safeStr(b.headline_en);
      setMascot(safeStr(b.mood) || "listening", line, null);
      mascotUi.fromBrief = true;
    } else {
      renderMascot();
    }
    renderMascotBriefPopover();
  }

  async function loadMascotBrief() {
    if (!state.authenticated) return null;
    const bot = state.selectedBot || "";
    const url = "/api/ui/companion/mascot-brief?lang=" + encodeURIComponent(state.lang) + (bot ? "&bot=" + encodeURIComponent(bot) : "");
    const res = await apiFetch(url);
    if (res.ok && res.data) {
      s4dUi.brief = res.data;
      syncMascotBriefUi();
      return res.data;
    }
    return null;
  }

  function renderMascotBriefPopover() {
    const pop = dom.mascotBriefPopover;
    if (!pop) return;
    pop.hidden = !s4dUi.briefOpen;
    if (dom.mascotBubble) {
      dom.mascotBubble.setAttribute("aria-expanded", s4dUi.briefOpen ? "true" : "false");
    }
    if (!s4dUi.briefOpen) return;
    clearNode(pop);
    const b = s4dUi.brief;
    if (!b) {
      pop.appendChild(el("p", "s4d-meta", t("s4dBriefEmpty")));
      return;
    }
    const headline = state.lang === "ko" ? safeStr(b.headline_ko) : safeStr(b.headline_en);
    const hint = state.lang === "ko" ? safeStr(b.trust_hint_ko) : safeStr(b.trust_hint_en);
    pop.appendChild(el("p", "s4d-brief-head", headline));
    pop.appendChild(el("p", "s4d-meta", hint));

    const subs = Array.isArray(b.subagents) ? b.subagents : [];
    const todos = Array.isArray(b.open_todos) ? b.open_todos : [];
    const statsRow = el("div", "s4d-row-top");
    statsRow.appendChild(el("span", "badge badge-neutral", t("s4dBriefSubTitle") + ": " + subs.length));
    statsRow.appendChild(el("span", "badge badge-neutral", t("s4dBriefTodosTitle") + ": " + Number(b.open_todos_count || 0)));
    pop.appendChild(statsRow);

    if (todos.length > 0) {
      todos.slice(0, 3).forEach(function (td) {
        pop.appendChild(el("p", "s4d-meta", "· " + safeStr(td.title)));
      });
    }
  }

  function s4dBlastMeta(blast) {
    if (blast === "high") return { dot: "🔴", cls: "s4d-blast-high", label: t("s4dBlastHigh"), guardMs: 1200 };
    if (blast === "medium") return { dot: "🟡", cls: "s4d-blast-med", label: t("s4dBlastMed"), guardMs: 400 };
    return { dot: "🟢", cls: "s4d-blast-low", label: t("s4dBlastLow"), guardMs: 400 };
  }

  function buildDeltaApprovalCard(spec, onSteer) {
    const renderedAt = Date.now();
    const blast = s4dBlastMeta(safeStr(spec.blast_radius || "medium"));
    const guardMs = Number(spec.guard_ms || blast.guardMs);
    const card = el("div", "delta-card");

    const top = el("div", "s4d-row-top");
    top.appendChild(el("span", "s4d-blast-badge " + blast.cls, blast.dot + " " + blast.label));
    top.appendChild(el("span", "badge badge-neutral", safeStr(spec.level_label || "L0")));
    card.appendChild(top);

    card.appendChild(el("p", "delta-intent", safeStr(spec.intent_summary)));

    if (spec.delta_summary) {
      card.appendChild(el("pre", "delta-preview", safeStr(spec.delta_summary)));
    }

    const whyBox = el("div", "delta-why");
    const whyLbl = t("s4dWhyLabel");
    whyBox.appendChild(el("strong", "", whyLbl + (whyLbl.endsWith("?") ? " " : ": ")));
    whyBox.appendChild(el("span", "", safeStr(spec.rationale)));
    card.appendChild(whyBox);

    if (spec.progress_hint) {
      card.appendChild(el("p", "s4d-meta", safeStr(spec.progress_hint)));
    }

    if (spec.technical_json) {
      const det = document.createElement("details");
      det.className = "delta-tech";
      det.appendChild(el("summary", "s4d-meta", t("s4dTechDetails")));
      det.appendChild(el("pre", "delta-preview", safeStr(spec.technical_json)));
      card.appendChild(det);
    }

    const btns = el("div", "s4d-actions");
    const steerDefs = [
      ["proceed_as_requested", "s4dSteerProceed", spec.blast_radius === "high" ? "btn-danger btn-xs" : "btn-primary btn-xs"],
      ["narrow_scope", "s4dSteerNarrow", "btn-ghost btn-xs"],
      ["dry_run_only", "s4dSteerDryRun", "btn-ghost btn-xs"],
      ["cancel", "s4dSteerCancel", "btn-danger btn-xs"]
    ];
    steerDefs.forEach(function (def) {
      btns.appendChild(makeButton("delta-steer:" + def[0], def[2], t(def[1]), function (ev) {
        const isPointer = ev && ev.detail > 0;
        if (isPointer && Date.now() - renderedAt < guardMs) {
          showToast(t("s4dGuardWait"), "warn");
          return;
        }
        onSteer(def[0]);
      }));
    });
    card.appendChild(btns);
    return card;
  }

  function appendDeltaCardDetails(container, task) {
    const cc = task && task.confirm_card;
    if (!cc || typeof cc !== "object") return;
    if (!cc.blast_radius && !cc.delta_summary && !cc.rationale) return;
    const blast = s4dBlastMeta(safeStr(cc.blast_radius || "medium"));
    const wrap = el("div", "delta-inline");
    wrap.appendChild(el("span", "s4d-blast-badge " + blast.cls, blast.dot + " " + blast.label));
    if (cc.delta_summary) {
      wrap.appendChild(el("pre", "delta-preview", safeStr(cc.delta_summary)));
    }
    if (cc.rationale) {
      wrap.appendChild(el("p", "s4d-meta", t("s4dWhyLabel") + ": " + safeStr(cc.rationale)));
    }
    container.appendChild(wrap);
  }

  function s4dTrustBadgeLabel(prof) {
    if (prof.hard_gate_locked || prof.trust_level === 3) return t("s4dLockedBadge");
    return "L" + Number(prof.trust_level || 0);
  }

  function renderS4dCompanionPanel() {
    const box = dom.s4dCompanionPanel;
    if (!box) return;
    clearNode(box);

    // 1. Companion preferences card (always private_only)
    const prefCard = el("div", "glass-card s4d-card");
    const prefHead = el("div", "s4d-head");
    prefHead.appendChild(saHeaderWithTip(t("s4dTitle"), "s4dTip"));
    prefHead.appendChild(el("span", "badge badge-neutral", t("s4dPrivateBadge")));
    prefCard.appendChild(prefHead);

    const formGrid = el("div", "s4d-form");
    const csWrap = el("label", "s4d-field");
    csWrap.appendChild(el("span", "s4d-field-lbl", t("s4dCallsign")));
    const csInput = document.createElement("input");
    csInput.type = "text";
    csInput.className = "input s4d-input";
    csInput.placeholder = t("s4dCallsignPh");
    csInput.value = s4dUi.callsignDraft;
    csInput.disabled = !state.isOwner;
    csInput.addEventListener("input", function () { s4dUi.callsignDraft = csInput.value; });
    csWrap.appendChild(csInput);
    formGrid.appendChild(csWrap);

    const toneWrap = el("label", "s4d-field");
    toneWrap.appendChild(el("span", "s4d-field-lbl", t("s4dTone")));
    const toneSel = document.createElement("select");
    toneSel.className = "input s4d-select";
    toneSel.disabled = !state.isOwner;
    [
      ["warm_ko_haeyo", "s4dToneWarm"],
      ["concise_ko", "s4dToneConcise"],
      ["en_plain", "s4dToneEn"]
    ].forEach(function (pair) {
      const opt = document.createElement("option");
      opt.value = pair[0];
      opt.textContent = t(pair[1]);
      if (pair[0] === s4dUi.toneDraft) opt.selected = true;
      toneSel.appendChild(opt);
    });
    toneSel.addEventListener("change", function () { s4dUi.toneDraft = toneSel.value; });
    toneWrap.appendChild(toneSel);
    formGrid.appendChild(toneWrap);

    const quietWrap = el("label", "s4d-field");
    quietWrap.appendChild(el("span", "s4d-field-lbl", t("s4dQuiet")));
    const quietInput = document.createElement("input");
    quietInput.type = "text";
    quietInput.className = "input s4d-input";
    quietInput.value = s4dUi.quietDraft;
    quietInput.disabled = !state.isOwner;
    quietInput.addEventListener("input", function () { s4dUi.quietDraft = quietInput.value; });
    quietWrap.appendChild(quietInput);
    formGrid.appendChild(quietWrap);

    const tipsWrap = el("label", "s4d-check");
    const tipsChk = document.createElement("input");
    tipsChk.type = "checkbox";
    tipsChk.checked = s4dUi.tipsDraft;
    tipsChk.disabled = !state.isOwner;
    tipsChk.addEventListener("change", function () { s4dUi.tipsDraft = tipsChk.checked; });
    tipsWrap.appendChild(tipsChk);
    tipsWrap.appendChild(el("span", "", t("s4dTipsToggle")));
    formGrid.appendChild(tipsWrap);
    prefCard.appendChild(formGrid);

    if (state.isOwner) {
      const pActions = el("div", "s4d-actions");
      pActions.appendChild(makeButton("s4d-save-prefs", "btn-primary btn-xs", t("s4dSavePrefs"), async function () {
        const res = await apiFetch("/api/ui/companion/preferences", {
          method: "POST",
          body: {
            display_callsign: s4dUi.callsignDraft.trim() || null,
            tone_style: s4dUi.toneDraft,
            quiet_hours_json: s4dUi.quietDraft.trim() || "{}",
            briefing_cadence_json: (s4dUi.prefs && s4dUi.prefs.briefing_cadence_json) || "{}",
            mascot_proactive_tips: Boolean(s4dUi.tipsDraft)
          }
        });
        if (res.ok) {
          showToast(t("s4dPrefsSaved"), "success");
          await loadS4dData();
          await loadMascotBrief();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      }));
      pActions.appendChild(makeButton("s4d-reset-prefs", "btn-danger btn-xs", t("s4dResetPrefs"), async function () {
        const res = await apiFetch("/api/ui/companion/preferences/reset", { method: "POST", body: {} });
        if (res.ok) {
          showToast(t("s4dPrefsReset"), "success");
          await loadS4dData();
          await loadMascotBrief();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      }));
      prefCard.appendChild(pActions);
    }
    box.appendChild(prefCard);

    // 2. Delta & Intent Approval Preview card
    const previewCard = el("div", "glass-card s4d-card");
    previewCard.appendChild(el("h3", "card-title", t("s4dPreviewTitle")));
    const editProf = s4dUi.profiles.find(function (p) { return p.action_class === "file_edit"; });
    const remCount = editProf ? Math.max(0, 5 - Number(editProf.consecutive_clean_approvals || 0)) : 5;
    previewCard.appendChild(buildDeltaApprovalCard({
      blast_radius: "medium",
      guard_ms: 400,
      level_label: editProf ? s4dTrustBadgeLabel(editProf) : "L0",
      intent_summary: t("s4dPreviewIntent"),
      delta_summary: "tests/trust_flow.rs  +18 / -4",
      rationale: t("s4dPreviewWhy"),
      progress_hint: remCount > 0 ? tf("s4dPreviewHint", { n: remCount }) : t("s4dPreviewHintReady"),
      technical_json: JSON.stringify({ action_class: "file_edit", target_scope: "repo:demo", reversible: true }, null, 2)
    }, async function (choice) {
      if (!state.isOwner) return;
      const res = await apiFetch("/api/ui/trust/record-approval", {
        method: "POST",
        body: {
          bot_slug: state.selectedBot || "coder",
          action_class: "file_edit",
          target_scope: "repo:demo",
          intent_summary: t("s4dPreviewIntent"),
          rationale: t("s4dPreviewWhy"),
          reversible: true,
          blast_radius: "medium",
          delta_preview: { added: 18, removed: 4, files: 2 },
          steering_choice: choice
        }
      });
      if (res.ok) {
        showToast(t("s4dSteerDone"), "success");
        await loadS4dData();
        await loadMascotBrief();
      } else {
        showToast(extractErrMsg(res.data, res.status), "error");
      }
    }));
    box.appendChild(previewCard);

    // 3. Trust ladder profiles + recent receipts with 1-click Undo
    const trustCard = el("div", "glass-card s4d-card");
    trustCard.appendChild(el("h3", "card-title", t("s4dTrustTitle")));
    if (s4dUi.profiles.length === 0) {
      trustCard.appendChild(el("p", "form-hint", t("s4dTrustEmpty")));
    } else {
      s4dUi.profiles.forEach(function (prof) {
        const row = el("div", "s4d-row-top");
        const isLocked = Boolean(prof.hard_gate_locked || prof.trust_level === 3);
        const cls = isLocked ? "badge badge-danger" : (prof.trust_level === 2 ? "badge badge-live" : "badge badge-neutral");
        row.appendChild(el("span", cls, s4dTrustBadgeLabel(prof)));
        row.appendChild(el("strong", "", safeStr(prof.action_class)));
        row.appendChild(el("span", "s4d-meta", safeStr(prof.bot_slug) + " · " + safeStr(prof.target_scope) + " · " + Number(prof.consecutive_clean_approvals || 0) + "/5"));
        trustCard.appendChild(row);
      });
    }

    trustCard.appendChild(el("h4", "s4d-subhead", t("s4dReceiptsTitle")));
    if (s4dUi.receipts.length === 0) {
      trustCard.appendChild(el("p", "form-hint", t("s4dReceiptsEmpty")));
    } else {
      s4dUi.receipts.slice(0, 8).forEach(function (rcp) {
        const row = el("div", "s4d-receipt-row");
        const top = el("div", "s4d-row-top");
        const bMeta = s4dBlastMeta(safeStr(rcp.blast_radius || "low"));
        top.appendChild(el("span", "s4d-blast-badge " + bMeta.cls, bMeta.dot));
        top.appendChild(el("strong", "", safeStr(rcp.action_class)));
        top.appendChild(el("span", "badge badge-neutral", "L" + Number(rcp.trust_level_at_exec || 0)));
        if (rcp.undone_at) {
          top.appendChild(el("span", "badge badge-neutral", t("s4dUndoneBadge")));
        } else if (state.isOwner && rcp.reversible && rcp.execution_mode !== "hard_gate_locked") {
          top.appendChild(makeButton("s4d-undo-" + rcp.receipt_id, "btn-danger btn-xs", t("s4dUndoBtn"), async function () {
            const res = await apiFetch("/api/ui/trust/undo/" + encodeURIComponent(rcp.receipt_id), { method: "POST", body: {} });
            if (res.ok) {
              showToast(t("s4dUndoDone"), "success");
              await loadS4dData();
              await loadMascotBrief();
            } else {
              showToast(extractErrMsg(res.data, res.status), "error");
            }
          }));
        }
        row.appendChild(top);
        row.appendChild(el("p", "s4d-meta", safeStr(rcp.intent_summary)));
        trustCard.appendChild(row);
      });
    }
    box.appendChild(trustCard);
  }
