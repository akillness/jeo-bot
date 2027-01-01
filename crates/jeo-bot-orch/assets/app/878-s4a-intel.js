  /* --- Phase S4-A UI: Sub-agent Tree, Tier 2 Core Blocks, Tier 3 Central Knowledge --- */
  const S4A_I18N = {
    en: {
      s4aSubTitle: "Sub-agent runs",
      s4aSubTip: "Shows delegated helper steps, status, step count, and redacted summary for this bot.",
      s4aSubEmpty: "No sub-agent runs recorded for this bot yet.",
      s4aBlocksTitle: "Core memory blocks",
      s4aBlocksTip: "Self-edited Tier 2 notes kept strictly for this bot; owner prefs stay private.",
      s4aBlocksEmpty: "No core memory blocks saved yet.",
      s4aBlockLocked: "locked private",
      s4aBlockSave: "Save block",
      s4aBlockPh: "Write bounded note for this block",
      s4aBlockSaved: "Memory block updated.",
      s4aCentralTitle: "Shared knowledge",
      s4aCentralTip: "Verified domain facts in the central read-only layer with optional time travel.",
      s4aCentralAsOfPh: "Optional ISO time (as of)",
      s4aCentralFilter: "Apply",
      s4aCentralClear: "Latest",
      s4aCentralEmpty: "No shared facts match this view.",
      s4aPromoTitle: "Promotion log",
      s4aPromoEmpty: "No promotion records yet."
    },
    ko: {
      s4aSubTitle: "서브에이전트 실행",
      s4aSubTip: "이 봇이 위임한 하위 작업의 역할, 상태, 단계 수, 가려진 요약을 보여줍니다.",
      s4aSubEmpty: "이 봇에 기록된 서브에이전트 실행이 아직 없습니다.",
      s4aBlocksTitle: "핵심 메모리 블록",
      s4aBlocksTip: "이 봇 전용으로 분리된 2계층 메모이며 소유자 선호는 항상 비공개로 잠깁니다.",
      s4aBlocksEmpty: "저장된 핵심 메모리 블록이 아직 없습니다.",
      s4aBlockLocked: "비공개 잠금",
      s4aBlockSave: "블록 저장",
      s4aBlockPh: "이 블록에 저장할 짧은 내용을 입력하세요",
      s4aBlockSaved: "메모리 블록을 저장했습니다.",
      s4aCentralTitle: "중앙 공유 지식",
      s4aCentralTip: "검증된 공용 사실만 모인 읽기 전용 3계층이며 시점 필터를 지원합니다.",
      s4aCentralAsOfPh: "선택 시점 ISO 시간",
      s4aCentralFilter: "조회",
      s4aCentralClear: "최신",
      s4aCentralEmpty: "이 조건에 맞는 공유 사실이 없습니다.",
      s4aPromoTitle: "승격 기록",
      s4aPromoEmpty: "아직 승격 기록이 없습니다."
    }
  };
  Object.assign(I18N.en, S4A_I18N.en);
  Object.assign(I18N.ko, S4A_I18N.ko);

  const S4A_BLOCK_KEYS = ["persona_rules", "domain_glossary", "active_projects", "owner_prefs_local"];

  const s4aUi = {
    bot: "",
    subagents: [],
    blocks: [],
    blockKey: "persona_rules",
    blockDraft: "",
    central: [],
    promotions: [],
    asOfDraft: "",
    asOfActive: ""
  };

  async function loadS4aData() {
    if (!state.authenticated) return;
    const bot = evolveBot();
    s4aUi.bot = bot;
    const asOfQ = s4aUi.asOfActive ? "?as_of=" + encodeURIComponent(s4aUi.asOfActive) : "";
    const reqs = [
      apiFetch("/api/ui/ontology/central" + asOfQ),
      apiFetch("/api/ui/ontology/promotions")
    ];
    if (bot) {
      reqs.push(apiFetch("/api/ui/bots/" + encodeURIComponent(bot) + "/subagents"));
      reqs.push(apiFetch("/api/ui/bots/" + encodeURIComponent(bot) + "/memory-blocks"));
    }
    const results = await Promise.all(reqs);
    if (results[0].ok && results[0].data) {
      s4aUi.central = Array.isArray(results[0].data.entries) ? results[0].data.entries : [];
    }
    if (results[1].ok && results[1].data) {
      s4aUi.promotions = Array.isArray(results[1].data.promotions) ? results[1].data.promotions : [];
    }
    if (bot && results[2] && results[2].ok && results[2].data) {
      s4aUi.subagents = Array.isArray(results[2].data.subagents) ? results[2].data.subagents : [];
    } else if (!bot) {
      s4aUi.subagents = [];
    }
    if (bot && results[3] && results[3].ok && results[3].data) {
      s4aUi.blocks = Array.isArray(results[3].data.blocks) ? results[3].data.blocks : [];
    } else if (!bot) {
      s4aUi.blocks = [];
    }
    renderS4aIntelPanel();
  }

  function renderS4aIntelPanel() {
    const box = dom.s4aIntelPanel;
    if (!box) return;
    clearNode(box);

    // 1. Sub-agent execution tree
    const subCard = el("div", "glass-card s4a-card");
    subCard.appendChild(saHeaderWithTip(t("s4aSubTitle"), "s4aSubTip"));
    if (s4aUi.subagents.length === 0) {
      subCard.appendChild(el("p", "form-hint", t("s4aSubEmpty")));
    } else {
      const list = el("ul", "ev-list");
      s4aUi.subagents.slice(0, 12).forEach(function (run) {
        const row = el("li", "ev-row s4a-row");
        const top = el("div", "s4a-row-top");
        top.appendChild(el("strong", "", safeStr(run.role)));
        const tone = run.state === "done" ? "badge-live" : (run.state === "failed" || run.state === "killed" ? "badge-danger" : "badge-confirm");
        top.appendChild(el("span", "badge " + tone, safeStr(run.state)));
        top.appendChild(el("span", "badge badge-neutral", Number(run.steps_used || 0) + "/" + Number(run.step_budget || 0)));
        row.appendChild(top);
        if (run.summary_text) {
          row.appendChild(el("p", "s4a-summary", safeStr(run.summary_text)));
        }
        list.appendChild(row);
      });
      subCard.appendChild(list);
    }
    box.appendChild(subCard);

    // 2. Tier 2 Core memory blocks
    const blkCard = el("div", "glass-card s4a-card");
    blkCard.appendChild(saHeaderWithTip(t("s4aBlocksTitle"), "s4aBlocksTip"));
    if (s4aUi.blocks.length === 0) {
      blkCard.appendChild(el("p", "form-hint", t("s4aBlocksEmpty")));
    } else {
      const grid = el("div", "s4a-grid");
      s4aUi.blocks.forEach(function (blk) {
        const item = el("div", "s4a-block-item");
        const top = el("div", "s4a-row-top");
        top.appendChild(el("strong", "", safeStr(blk.block_key)));
        const locked = blk.block_key === "owner_prefs_local";
        top.appendChild(el("span", locked ? "badge badge-confirm" : "badge badge-neutral", locked ? t("s4aBlockLocked") : safeStr(blk.sensitivity)));
        item.appendChild(top);
        item.appendChild(el("p", "s4a-summary", safeStr(blk.content)));
        grid.appendChild(item);
      });
      blkCard.appendChild(grid);
    }
    if (state.isOwner && s4aUi.bot) {
      const form = el("div", "s4a-editor");
      const keyRow = el("div", "sa-tabs");
      S4A_BLOCK_KEYS.forEach(function (k) {
        const active = s4aUi.blockKey === k;
        const kbtn = makeButton("s4a-blk-key:" + k, active ? "btn-primary btn-xs" : "btn-ghost btn-xs", k, function () {
          s4aUi.blockKey = k;
          renderS4aIntelPanel();
        });
        kbtn.setAttribute("aria-pressed", active ? "true" : "false");
        keyRow.appendChild(kbtn);
      });
      form.appendChild(keyRow);
      const input = el("textarea", "text-input s4a-input");
      input.value = s4aUi.blockDraft;
      input.placeholder = t("s4aBlockPh");
      input.addEventListener("input", function () { s4aUi.blockDraft = input.value; });
      form.appendChild(input);
      const acts = el("div", "sa-foot");
      acts.appendChild(makeButton("s4a-blk-save", "btn-primary btn-xs", t("s4aBlockSave"), async function () {
        const sens = s4aUi.blockKey === "owner_prefs_local" ? "private_only" : "bot_local";
        const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(s4aUi.bot) + "/memory-blocks", {
          method: "POST",
          body: { block_key: s4aUi.blockKey, content: s4aUi.blockDraft, sensitivity: sens }
        });
        if (res.ok) {
          s4aUi.blockDraft = "";
          showToast(t("s4aBlockSaved"), "success");
          await loadS4aData();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      }));
      form.appendChild(acts);
      blkCard.appendChild(form);
    }
    box.appendChild(blkCard);

    // 3. Tier 3 Shared central knowledge + time-travel filter + promotion log
    const centCard = el("div", "glass-card s4a-card");
    centCard.appendChild(saHeaderWithTip(t("s4aCentralTitle"), "s4aCentralTip"));
    const bar = el("div", "s4a-filter");
    const asOfInput = el("input", "text-input");
    asOfInput.type = "text";
    asOfInput.value = s4aUi.asOfDraft;
    asOfInput.placeholder = t("s4aCentralAsOfPh");
    asOfInput.addEventListener("input", function () { s4aUi.asOfDraft = asOfInput.value; });
    bar.appendChild(asOfInput);
    bar.appendChild(makeButton("s4a-central-apply", "btn-primary btn-xs", t("s4aCentralFilter"), async function () {
      s4aUi.asOfActive = s4aUi.asOfDraft.trim();
      await loadS4aData();
    }));
    bar.appendChild(makeButton("s4a-central-clear", "btn-ghost btn-xs", t("s4aCentralClear"), async function () {
      s4aUi.asOfDraft = "";
      s4aUi.asOfActive = "";
      await loadS4aData();
    }));
    centCard.appendChild(bar);
    if (s4aUi.central.length === 0) {
      centCard.appendChild(el("p", "form-hint", t("s4aCentralEmpty")));
    } else {
      const cList = el("ul", "ev-list");
      s4aUi.central.slice(0, 12).forEach(function (ent) {
        const row = el("li", "ev-row s4a-row");
        const top = el("div", "s4a-row-top");
        top.appendChild(el("strong", "", safeStr(ent.canonical_name)));
        top.appendChild(el("span", "badge badge-live", safeStr(ent.provenance_tier)));
        row.appendChild(top);
        row.appendChild(el("p", "s4a-summary", safeStr(ent.summary)));
        cList.appendChild(row);
      });
      centCard.appendChild(cList);
    }
    centCard.appendChild(el("h4", "s4a-subhead", t("s4aPromoTitle")));
    if (s4aUi.promotions.length === 0) {
      centCard.appendChild(el("p", "form-hint", t("s4aPromoEmpty")));
    } else {
      const pList = el("ul", "ev-list");
      s4aUi.promotions.slice(0, 8).forEach(function (p) {
        const row = el("li", "ev-row s4a-row");
        const top = el("div", "s4a-row-top");
        const ok = p.schema_check_verdict === "conservative_ok";
        top.appendChild(el("span", ok ? "badge badge-live" : "badge badge-danger", safeStr(p.schema_check_verdict)));
        top.appendChild(el("span", "ev-quiet", (Array.isArray(p.source_bot_slugs) ? p.source_bot_slugs.join(", ") : "")));
        row.appendChild(top);
        pList.appendChild(row);
      });
      centCard.appendChild(pList);
    }
    box.appendChild(centCard);
  }
