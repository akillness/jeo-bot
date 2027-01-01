  /* --- Stage 2 Superagent UI: Connectors v2, Skills v2, Milestones, Workspaces --- */
  const SA_I18N = {
    en: {
      saConnectorsTitle: "Integrations",
      saConnectorsTip: "Catalog of external services. Metadata and env-var refs only; raw keys are never stored.",
      saOfferBtn: "Connect",
      saOffered: "Offered",
      saAccepted: "Connected",
      saBotAssign: "Bots",
      saSkillsV2Title: "Installed skills",
      saInstallBtn: "Install skill",
      saInstallFolder: "Folder",
      saInstallUrl: "URL",
      saInstallDoc: "Install doc",
      saInstallTip: "Install from a folder, link, or markdown doc. Scripts and secrets are scanned before saving.",
      saInstallSourceFolder: "Local folder path",
      saInstallSourceUrl: "HTTPS or loopback link",
      saInstallSourceDoc: "Markdown install doc",
      saInstallTitlePh: "Skill title (optional)",
      saInstallSubmit: "Install",
      saSkillOn: "On",
      saSkillOff: "Off",
      saSkillRm: "Remove",
      saSkillEmpty: "No v2 skills installed for this bot yet.",
      saSkillInstalled: "Skill installed.",
      saMsTitle: "Milestones",
      saMsNew: "+ Milestone",
      saMsTitlePh: "Milestone title",
      saMsCreate: "Save",
      saMsEmpty: "No milestones yet.",
      saMsTip: "Tracks linked todos, tasks, and runs with automatic progress rollup.",
      saMs_planned: "Planned",
      saMs_active: "Active",
      saMs_at_risk: "At risk",
      saMs_blocked: "Blocked",
      saMs_done: "Done",
      saMs_archived: "Archived",
      saWsTitle: "Workspaces",
      saWsTip: "Registered git repos with safe status inspection (fsmonitor and filters stay off).",
      saWsAddBtn: "Add repo",
      saWsPathPh: "Absolute repo path",
      saWsEmpty: "No repos registered yet.",
      saWsDirty: "dirty",
      saWsClean: "clean",
      saWsAssignBtn: "Assign",
      saDriverOn: "Driver ready",
      saDriverOff: "No browser binary found",
      saDriverGuards: "Guardrails"
    },
    ko: {
      saConnectorsTitle: "연동 카탈로그",
      saConnectorsTip: "외부 서비스 목록입니다. 메타데이터와 환경변수 참조만 저장하며 원본 키는 저장하지 않습니다.",
      saOfferBtn: "연결 제안",
      saOffered: "제안됨",
      saAccepted: "연결됨",
      saBotAssign: "봇 할당",
      saSkillsV2Title: "설치된 스킬",
      saInstallBtn: "스킬 설치",
      saInstallFolder: "폴더",
      saInstallUrl: "URL",
      saInstallDoc: "설치 문서",
      saInstallTip: "폴더, 링크, 또는 마크다운 문서로 설치합니다. 저장 전 스크립트와 비밀값을 검사합니다.",
      saInstallSourceFolder: "로컬 폴더 경로",
      saInstallSourceUrl: "HTTPS 또는 로컬 링크",
      saInstallSourceDoc: "마크다운 설치 문서",
      saInstallTitlePh: "스킬 제목 (선택)",
      saInstallSubmit: "설치",
      saSkillOn: "활성",
      saSkillOff: "비활성",
      saSkillRm: "삭제",
      saSkillEmpty: "이 봇에 설치된 v2 스킬이 아직 없습니다.",
      saSkillInstalled: "스킬을 설치했습니다.",
      saMsTitle: "마일스톤",
      saMsNew: "+ 마일스톤",
      saMsTitlePh: "마일스톤 제목",
      saMsCreate: "저장",
      saMsEmpty: "아직 마일스톤이 없습니다.",
      saMsTip: "연결된 할 일, 작업, 실행의 진행률을 자동으로 집계합니다.",
      saMs_planned: "계획",
      saMs_active: "진행 중",
      saMs_at_risk: "위험",
      saMs_blocked: "차단됨",
      saMs_done: "완료",
      saMs_archived: "보관됨",
      saWsTitle: "워크스페이스",
      saWsTip: "등록된 git 저장소를 안전하게 조회합니다 (fsmonitor 및 필터 비활성).",
      saWsAddBtn: "저장소 추가",
      saWsPathPh: "저장소 절대 경로",
      saWsEmpty: "등록된 저장소가 없습니다.",
      saWsDirty: "변경됨",
      saWsClean: "깨끗함",
      saWsAssignBtn: "할당",
      saDriverOn: "드라이버 준비됨",
      saDriverOff: "브라우저 바이너리 없음",
      saDriverGuards: "보호 규칙"
    }
  };
  Object.assign(I18N.en, SA_I18N.en);
  Object.assign(I18N.ko, SA_I18N.ko);

  const saUi = {
    connectors: [],
    connAssignments: [],
    skillsV2: [],
    milestones: [],
    repos: [],
    worktrees: [],
    installOpen: false,
    installMode: "doc",
    installSource: "",
    installTitle: "",
    msOpen: false,
    msDraft: "",
    wsPath: "",
    wsOpen: false
  };

  async function loadSuperagentData() {
    if (!state.authenticated) return;
    const bot = evolveBot();
    const q = bot ? "?bot=" + encodeURIComponent(bot) : "";
    const [cRes, sRes, mRes, wRes] = await Promise.all([
      apiFetch("/api/ui/connectors" + q),
      apiFetch("/api/ui/skills/v2" + q),
      apiFetch("/api/ui/milestones"),
      state.isOwner ? apiFetch("/api/ui/workspaces") : Promise.resolve({ ok: false, data: null })
    ]);
    if (cRes.ok && cRes.data) {
      saUi.connectors = Array.isArray(cRes.data.connectors) ? cRes.data.connectors : [];
      saUi.connAssignments = Array.isArray(cRes.data.assignments) ? cRes.data.assignments : [];
    }
    if (sRes.ok && sRes.data) {
      saUi.skillsV2 = Array.isArray(sRes.data.skills) ? sRes.data.skills : [];
    }
    if (mRes.ok && mRes.data) {
      saUi.milestones = Array.isArray(mRes.data.milestones) ? mRes.data.milestones : [];
    }
    if (wRes.ok && wRes.data) {
      saUi.repos = Array.isArray(wRes.data.repos) ? wRes.data.repos : [];
      saUi.worktrees = Array.isArray(wRes.data.worktrees) ? wRes.data.worktrees : [];
    }
    renderConnectorsCatalog();
    if (isPage("skills")) renderSkillsView();
    else renderSkillsV2Panel();
    renderMilestonesStrip();
    renderWorkspacesDrawer();
    loadStage3Data();
    loadS4aData();
    loadS4bData();
  }

  function saHeaderWithTip(titleText, tipKey) {
    const head = el("div", "sa-head");
    head.appendChild(el("h3", "section-label", titleText));
    head.appendChild(infoDot(titleText, tipKey));
    return head;
  }

  function renderConnectorsCatalog() {
    const box = dom.connectorsCatalog;
    if (!box) return;
    clearNode(box);
    box.appendChild(saHeaderWithTip(t("saConnectorsTitle"), "saConnectorsTip"));
    const grid = el("div", "sa-conn-grid");
    const bot = state.selectedBot || (state.bots[0] && state.bots[0].slug) || "";
    saUi.connectors.forEach(function (c) {
      const card = el("div", "sa-conn-card");
      const top = el("div", "sa-conn-top");
      top.appendChild(el("strong", "", safeStr(c.display_name)));
      const offer = safeStr(c.offer_status);
      const pillCls = offer === "accepted" ? "badge badge-live" : (offer === "offered" ? "badge badge-confirm" : "badge badge-neutral");
      const pillTxt = offer === "accepted" ? t("saAccepted") : (offer === "offered" ? t("saOffered") : safeStr(c.category));
      top.appendChild(el("span", pillCls, pillTxt));
      card.appendChild(top);
      const acts = el("div", "sa-conn-acts");
      if (state.isOwner) {
        acts.appendChild(makeButton("sa-offer:" + c.slug, "btn-ghost btn-xs", t("saOfferBtn"), async function () {
          const res = await apiFetch("/api/ui/connectors/offer", { method: "POST", body: { slug: c.slug, offer_status: "offered" } });
          if (res.ok) await loadSuperagentData();
          else showToast(extractErrMsg(res.data, res.status), "error");
        }));
      }
      if (bot) {
        const assigned = saUi.connAssignments.some(function (a) { return a.connector_slug === c.slug && a.bot_slug === bot && a.enabled; });
        const abtn = makeButton("sa-assign:" + c.slug, assigned ? "btn-primary btn-xs" : "btn-ghost btn-xs", t("saBotAssign") + ": " + botName(bot), async function () {
          if (!state.isOwner) return;
          const res = await apiFetch("/api/ui/connectors/assign", { method: "POST", body: { bot: bot, connector: c.slug, enabled: !assigned, scopes: [] } });
          if (res.ok) await loadSuperagentData();
          else showToast(extractErrMsg(res.data, res.status), "error");
        }, !state.isOwner);
        abtn.setAttribute("aria-pressed", assigned ? "true" : "false");
        acts.appendChild(abtn);
      }
      card.appendChild(acts);
      grid.appendChild(card);
    });
    box.appendChild(grid);
  }

  function renderSkillsV2Panel() {
    const box = dom.skillsV2Panel;
    if (!box) return;
    clearNode(box);
    const bar = el("div", "sa-bar");
    bar.appendChild(saHeaderWithTip(t("saSkillsV2Title"), "saInstallTip"));
    if (state.isOwner) {
      bar.appendChild(makeButton("sa-skill-install-toggle", "btn-primary btn-sm", t("saInstallBtn"), function () {
        saUi.installOpen = !saUi.installOpen;
        renderSkillsV2Panel();
      }));
    }
    box.appendChild(bar);

    if (saUi.installOpen && state.isOwner) {
      const pop = el("div", "glass-card sa-popover");
      const tabs = el("div", "sa-tabs");
      [["folder", "saInstallFolder"], ["url", "saInstallUrl"], ["doc", "saInstallDoc"]].forEach(function (spec) {
        const active = saUi.installMode === spec[0];
        const btn = makeButton("sa-mode:" + spec[0], active ? "btn-primary btn-xs" : "btn-ghost btn-xs", t(spec[1]), function () {
          saUi.installMode = spec[0];
          renderSkillsV2Panel();
        });
        btn.setAttribute("aria-pressed", active ? "true" : "false");
        tabs.appendChild(btn);
      });
      pop.appendChild(tabs);

      const titleIn = el("input", "text-input");
      titleIn.type = "text";
      titleIn.value = saUi.installTitle;
      titleIn.placeholder = t("saInstallTitlePh");
      titleIn.addEventListener("input", function () { saUi.installTitle = titleIn.value; });
      pop.appendChild(titleIn);

      const phKey = saUi.installMode === "folder" ? "saInstallSourceFolder" : (saUi.installMode === "url" ? "saInstallSourceUrl" : "saInstallSourceDoc");
      const srcEl = saUi.installMode === "doc" ? el("textarea", "text-input sa-textarea") : el("input", "text-input");
      if (saUi.installMode !== "doc") srcEl.type = "text";
      srcEl.value = saUi.installSource;
      srcEl.placeholder = t(phKey);
      srcEl.addEventListener("input", function () { saUi.installSource = srcEl.value; });
      pop.appendChild(srcEl);

      const foot = el("div", "sa-foot");
      foot.appendChild(makeButton("sa-install-submit", "btn-primary btn-sm", t("saInstallSubmit"), async function () {
        const bot = evolveBot() || (state.bots[0] && state.bots[0].slug) || "";
        const res = await apiFetch("/api/ui/skills/v2/install", {
          method: "POST",
          body: {
            bot: bot,
            source_kind: saUi.installMode,
            source: saUi.installSource,
            title: saUi.installTitle || null
          }
        });
        if (!res.ok) {
          showToast(extractErrMsg(res.data, res.status), "error");
          return;
        }
        saUi.installOpen = false;
        saUi.installSource = "";
        saUi.installTitle = "";
        showToast(t("saSkillInstalled"), "success");
        await loadSuperagentData();
      }));
      pop.appendChild(foot);
      box.appendChild(pop);
    }

    if (saUi.skillsV2.length === 0) {
      box.appendChild(el("p", "form-hint", t("saSkillEmpty")));
      return;
    }
    const list = el("ul", "ev-list");
    saUi.skillsV2.forEach(function (sk) {
      const row = el("li", "ev-row sa-skill-row");
      const top = el("div", "ev-row-top");
      top.appendChild(el("strong", "", safeStr(sk.title || sk.slug)));
      top.appendChild(el("span", sk.lint_status === "clean" ? "badge badge-live" : "badge badge-confirm", safeStr(sk.lint_status)));
      top.appendChild(el("span", "badge badge-neutral", safeStr(sk.source_kind)));
      row.appendChild(top);
      const acts = el("div", "sa-conn-acts");
      if (state.isOwner) {
        acts.appendChild(makeButton("sa-sk-tog:" + sk.slug, sk.enabled ? "btn-primary btn-xs" : "btn-ghost btn-xs", t(sk.enabled ? "saSkillOn" : "saSkillOff"), async function () {
          const res = await apiFetch("/api/ui/skills/v2/toggle", { method: "POST", body: { bot: sk.bot_slug, slug: sk.slug, enabled: !sk.enabled } });
          if (res.ok) await loadSuperagentData();
          else showToast(extractErrMsg(res.data, res.status), "error");
        }));
        acts.appendChild(makeButton("sa-sk-rm:" + sk.slug, "btn-ghost btn-xs", t("saSkillRm"), async function () {
          const res = await apiFetch("/api/ui/skills/v2/rm", { method: "POST", body: { bot: sk.bot_slug, slug: sk.slug } });
          if (res.ok) await loadSuperagentData();
          else showToast(extractErrMsg(res.data, res.status), "error");
        }));
      }
      row.appendChild(acts);
      list.appendChild(row);
    });
    box.appendChild(list);
  }

  function renderMilestonesStrip() {
    const box = dom.milestonesStrip;
    if (!box) return;
    clearNode(box);
    const bar = el("div", "sa-bar");
    bar.appendChild(saHeaderWithTip(t("saMsTitle"), "saMsTip"));
    if (state.isOwner) {
      bar.appendChild(makeButton("sa-ms-toggle", "btn-ghost btn-xs", t("saMsNew"), function () {
        saUi.msOpen = !saUi.msOpen;
        renderMilestonesStrip();
      }));
    }
    box.appendChild(bar);
    if (saUi.msOpen && state.isOwner) {
      const form = el("form", "sa-inline-form");
      const inp = el("input", "text-input");
      inp.type = "text";
      inp.value = saUi.msDraft;
      inp.placeholder = t("saMsTitlePh");
      inp.addEventListener("input", function () { saUi.msDraft = inp.value; });
      const btn = el("button", "btn btn-primary btn-xs", t("saMsCreate"));
      btn.type = "submit";
      form.appendChild(inp);
      form.appendChild(btn);
      form.addEventListener("submit", async function (e) {
        e.preventDefault();
        if (!saUi.msDraft.trim()) return;
        const res = await apiFetch("/api/ui/milestones", {
          method: "POST",
          body: { title: saUi.msDraft.trim(), status: "active", owner_bot: state.selectedBot || null }
        });
        if (res.ok) {
          saUi.msDraft = "";
          saUi.msOpen = false;
          await loadSuperagentData();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      });
      box.appendChild(form);
    }
    if (saUi.milestones.length === 0) {
      box.appendChild(el("p", "form-hint", t("saMsEmpty")));
      return;
    }
    const row = el("div", "sa-ms-grid");
    saUi.milestones.slice(0, 6).forEach(function (entry) {
      const ms = entry.milestone || {};
      const card = el("div", "sa-ms-card");
      const top = el("div", "sa-conn-top");
      top.appendChild(el("strong", "", safeStr(ms.title)));
      top.appendChild(el("span", "badge badge-neutral", t("saMs_" + safeStr(ms.status || "planned"))));
      card.appendChild(top);
      const prog = el("progress", "sa-progress");
      prog.max = 100;
      prog.value = Number(entry.progress_pct || 0);
      card.appendChild(prog);
      card.appendChild(el("span", "ev-quiet", String(Number(entry.progress_pct || 0)) + "% · " + Number(entry.done_links || 0) + "/" + Number(entry.total_links || 0)));
      row.appendChild(card);
    });
    box.appendChild(row);
  }

  function renderWorkspacesDrawer() {
    const box = dom.workspacesDrawer;
    if (!box) return;
    clearNode(box);
    const fold = el("details", "page-fold sa-ws-fold");
    fold.open = saUi.wsOpen;
    fold.addEventListener("toggle", function () { saUi.wsOpen = fold.open; });
    const sum = el("summary", "page-fold-head", t("saWsTitle") + " (" + saUi.repos.length + ")");
    fold.appendChild(sum);
    const body = el("div", "sa-ws-body");
    body.appendChild(saHeaderWithTip(t("saWsTitle"), "saWsTip"));
    if (state.isOwner) {
      const form = el("form", "sa-inline-form");
      const inp = el("input", "text-input");
      inp.type = "text";
      inp.value = saUi.wsPath;
      inp.placeholder = t("saWsPathPh");
      inp.addEventListener("input", function () { saUi.wsPath = inp.value; });
      const btn = el("button", "btn btn-primary btn-xs", t("saWsAddBtn"));
      btn.type = "submit";
      form.appendChild(inp);
      form.appendChild(btn);
      form.addEventListener("submit", async function (e) {
        e.preventDefault();
        if (!saUi.wsPath.trim()) return;
        const res = await apiFetch("/api/ui/workspaces/repos", { method: "POST", body: { repo_path: saUi.wsPath.trim() } });
        if (res.ok) {
          saUi.wsPath = "";
          await loadSuperagentData();
        } else {
          showToast(extractErrMsg(res.data, res.status), "error");
        }
      });
      body.appendChild(form);
    }
    if (saUi.worktrees.length === 0) {
      body.appendChild(el("p", "form-hint", t("saWsEmpty")));
    } else {
      const list = el("ul", "ev-list");
      saUi.worktrees.forEach(function (wt) {
        const row = el("li", "ev-row");
        const top = el("div", "ev-row-top");
        top.appendChild(el("strong", "", safeStr(wt.repo_name) + " · " + safeStr(wt.branch || "HEAD")));
        top.appendChild(el("span", wt.dirty ? "badge badge-confirm" : "badge badge-live", t(wt.dirty ? "saWsDirty" : "saWsClean")));
        row.appendChild(top);
        const acts = el("div", "sa-conn-acts");
        if (wt.assigned_bot) acts.appendChild(el("span", "ev-quiet", "@" + safeStr(wt.assigned_bot)));
        if (state.isOwner && state.bots.length > 0) {
          const botSlug = state.selectedBot || state.bots[0].slug;
          acts.appendChild(makeButton("sa-wt-assign:" + wt.repo_id, "btn-ghost btn-xs", t("saWsAssignBtn") + " @" + botSlug, async function () {
            const res = await apiFetch("/api/ui/workspaces/assign", {
              method: "POST",
              body: { repo: wt.repo_id, worktree_path: wt.worktree_path, bot: botSlug, mode: "readonly" }
            });
            if (res.ok) await loadSuperagentData();
            else showToast(extractErrMsg(res.data, res.status), "error");
          }));
        }
        row.appendChild(acts);
        list.appendChild(row);
      });
      body.appendChild(list);
    }
    fold.appendChild(body);
    box.appendChild(fold);
  }
