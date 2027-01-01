  /* --- Phase S4-B UI: Verified Skill Contracts, Central Registry, 3-Registry Bridge --- */
  const S4B_I18N = {
    en: {
      s4bTitle: "Verified skills",
      s4bTip: "Shows contract checks, sandbox replay scores, failure counts, and owner controls for this bot.",
      s4bEmpty: "No verified skill contracts saved for this bot yet.",
      s4bDistill: "Distill draft",
      s4bReplay: "Replay",
      s4bConfirm: "Approve",
      s4bPromote: "Promote",
      s4bPrune: "Check debt",
      s4bCentralTitle: "Central skill registry",
      s4bCentralTip: "Read-only skills verified across bots and pinned by content hash.",
      s4bCentralEmpty: "No central verified skills yet.",
      s4bBridgeLabel: "Registry sync",
      s4bBridgeOk: "aligned",
      s4bBridgeDrift: "drift",
      s4bSaved: "Updated verified skill state."
    },
    ko: {
      s4bTitle: "검증된 스킬",
      s4bTip: "이 봇의 계약 검사, 격리 재실행 점수, 실패 횟수, 소유자 제어 버튼을 보여줍니다.",
      s4bEmpty: "이 봇에 저장된 검증 스킬 계약이 아직 없습니다.",
      s4bDistill: "초안 추출",
      s4bReplay: "재실행 검증",
      s4bConfirm: "승인",
      s4bPromote: "중앙 승격",
      s4bPrune: "부채 점검",
      s4bCentralTitle: "중앙 검증 스킬",
      s4bCentralTip: "다른 봇에서도 재실행 검증을 통과해 해시로 고정된 읽기 전용 스킬입니다.",
      s4bCentralEmpty: "아직 중앙에 승격된 검증 스킬이 없습니다.",
      s4bBridgeLabel: "저장소 동기화",
      s4bBridgeOk: "일치",
      s4bBridgeDrift: "불일치",
      s4bSaved: "검증 스킬 상태를 업데이트했습니다."
    }
  };
  Object.assign(I18N.en, S4B_I18N.en);
  Object.assign(I18N.ko, S4B_I18N.ko);

  const s4bUi = {
    bot: "",
    contracts: [],
    central: [],
    bridge: null
  };

  async function loadS4bData() {
    if (!state.authenticated) return;
    const bot = evolveBot();
    s4bUi.bot = bot;
    const reqs = [apiFetch("/api/ui/skills/central")];
    if (bot) {
      reqs.push(apiFetch("/api/ui/bots/" + encodeURIComponent(bot) + "/verified-skills"));
    }
    const results = await Promise.all(reqs);
    if (results[0].ok && results[0].data) {
      s4bUi.central = Array.isArray(results[0].data.skills) ? results[0].data.skills : [];
      if (!bot && results[0].data.bridge) s4bUi.bridge = results[0].data.bridge;
    }
    if (bot && results[1] && results[1].ok && results[1].data) {
      s4bUi.contracts = Array.isArray(results[1].data.contracts) ? results[1].data.contracts : [];
      s4bUi.bridge = results[1].data.bridge || null;
    } else if (!bot) {
      s4bUi.contracts = [];
    }
    renderS4bSkillsPanel();
  }

  function renderS4bSkillsPanel() {
    const box = dom.s4bSkillsPanel;
    if (!box) return;
    clearNode(box);

    const card = el("div", "glass-card s4b-card");
    const head = el("div", "s4b-head");
    head.appendChild(saHeaderWithTip(t("s4bTitle"), "s4bTip"));
    if (s4bUi.bridge) {
      const drift = Number(s4bUi.bridge.drift_count || 0);
      const badgeCls = drift === 0 ? "badge badge-live" : "badge badge-danger";
      const badgeTxt = t("s4bBridgeLabel") + ": " + (drift === 0 ? t("s4bBridgeOk") : (drift + " " + t("s4bBridgeDrift")));
      head.appendChild(el("span", badgeCls, badgeTxt));
    }
    card.appendChild(head);

    if (state.isOwner && s4bUi.bot) {
      const bar = el("div", "s4b-actions");
      bar.appendChild(makeButton("s4b-distill", "btn-primary btn-xs", t("s4bDistill"), async function () {
        const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(s4bUi.bot) + "/verified-skills/distill", {
          method: "POST",
          body: {}
        });
        if (res.ok) {
          showToast(t("s4bSaved"), "success");
          await loadS4bData();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      }));
      card.appendChild(bar);
    }

    if (s4bUi.contracts.length === 0) {
      card.appendChild(el("p", "form-hint", t("s4bEmpty")));
    } else {
      const list = el("ul", "ev-list");
      s4bUi.contracts.slice(0, 12).forEach(function (c) {
        const row = el("li", "ev-row s4b-row");
        const top = el("div", "s4b-row-top");
        top.appendChild(el("strong", "", safeStr(c.skill_slug)));
        const tone = c.state === "central_verified" || c.state === "active"
          ? "badge-live"
          : (c.state === "quarantined" || c.state === "retired" ? "badge-danger" : "badge-confirm");
        top.appendChild(el("span", "badge " + tone, safeStr(c.state)));
        top.appendChild(el("span", "badge badge-neutral", safeStr(c.sandbox_backend)));
        row.appendChild(top);
        const meta = "Q:" + Number(c.quality_failures || 0)
          + " I:" + Number(c.infra_failures || 0)
          + (c.last_replay_rubric_score_bps != null ? (" R:" + Number(c.last_replay_rubric_score_bps)) : "")
          + (c.last_replay_delta_bps != null ? (" D:" + Number(c.last_replay_delta_bps)) : "");
        row.appendChild(el("p", "s4b-meta", meta));

        if (state.isOwner && s4bUi.bot) {
          const acts = el("div", "s4b-actions");
          const basePath = "/api/ui/bots/" + encodeURIComponent(s4bUi.bot) + "/verified-skills/" + encodeURIComponent(c.contract_id);
          if (c.state === "drafted") {
            acts.appendChild(makeButton("s4b-replay:" + c.contract_id, "btn-ghost btn-xs", t("s4bReplay"), async function () {
              const res = await apiFetch(basePath + "/replay", { method: "POST", body: {} });
              showToast(res.ok ? t("s4bSaved") : extractErrMsg(res.data, res.status), res.ok ? "success" : "error");
              await loadS4bData();
            }));
          }
          if (c.state === "needs_confirm") {
            acts.appendChild(makeButton("s4b-confirm:" + c.contract_id, "btn-primary btn-xs", t("s4bConfirm"), async function () {
              const res = await apiFetch(basePath + "/confirm", { method: "POST", body: { owner_confirmed: true } });
              showToast(res.ok ? t("s4bSaved") : extractErrMsg(res.data, res.status), res.ok ? "success" : "error");
              await loadS4bData();
            }));
          }
          if (c.state === "active") {
            acts.appendChild(makeButton("s4b-promote:" + c.contract_id, "btn-primary btn-xs", t("s4bPromote"), async function () {
              const peer = (state.bots || []).find(function (b) { return b.slug !== s4bUi.bot; });
              const res = await apiFetch(basePath + "/promote-central", {
                method: "POST",
                body: { secondary_bot_slug: peer ? peer.slug : "", owner_confirmed: true }
              });
              showToast(res.ok ? t("s4bSaved") : extractErrMsg(res.data, res.status), res.ok ? "success" : "error");
              await loadS4bData();
            }));
          }
          if (c.state === "active" || c.state === "central_verified") {
            acts.appendChild(makeButton("s4b-prune:" + c.contract_id, "btn-ghost btn-xs", t("s4bPrune"), async function () {
              const res = await apiFetch(basePath + "/prune", { method: "POST", body: {} });
              showToast(res.ok ? t("s4bSaved") : extractErrMsg(res.data, res.status), res.ok ? "success" : "error");
              await loadS4bData();
            }));
          }
          if (acts.childNodes.length > 0) row.appendChild(acts);
        }
        list.appendChild(row);
      });
      card.appendChild(list);
    }
    box.appendChild(card);

    const cent = el("div", "glass-card s4b-card");
    cent.appendChild(saHeaderWithTip(t("s4bCentralTitle"), "s4bCentralTip"));
    if (s4bUi.central.length === 0) {
      cent.appendChild(el("p", "form-hint", t("s4bCentralEmpty")));
    } else {
      const cList = el("ul", "ev-list");
      s4bUi.central.slice(0, 12).forEach(function (s) {
        const row = el("li", "ev-row s4b-row");
        const top = el("div", "s4b-row-top");
        top.appendChild(el("strong", "", safeStr(s.skill_slug)));
        top.appendChild(el("span", "badge badge-live", safeStr(s.sandbox_backend)));
        top.appendChild(el("span", "badge badge-neutral", safeStr(s.content_sha256).slice(0, 10)));
        row.appendChild(top);
        cList.appendChild(row);
      });
      cent.appendChild(cList);
    }
    box.appendChild(cent);
  }
