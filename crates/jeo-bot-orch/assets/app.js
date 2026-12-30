// JeoBts Foundry ADE — Main Native ESM Controller
// Strict CSP ('self') · Cookie + X-Jeo-Csrf-Token · Pure safe DOM · Zero inline style mutations

import { initLang, getLang, setLang, t } from "./i18n.js";
import {
  el,
  clearEl,
  createIcon,
  createStateChip,
  createProvenanceBadge,
  buildThemedSrcdoc,
  createVisualIframe,
  showToast,
  copyToClipboard,
} from "./components.js";
import {
  renderApprovalsDomain,
  renderStudioDomain,
  renderOrchestratorDomain,
  renderAutomationsDomain,
  renderKnowledgeDomain,
  renderProvidersDomain,
  renderConnectorsDomain,
  renderGovernanceDomain,
} from "./views.js";

const DOMAINS = [
  { id: "approvals", key: "1", icon: "sentinel", labelKey: "domApprovals", microKey: "microApprovals", defaultSub: "queue", subs: [["queue", "subQueue"], ["activity", "subActivity"], ["upcoming", "subUpcoming"], ["spaces", "subSpaces"]] },
  { id: "studio", key: "2", icon: "studio", labelKey: "domStudio", microKey: "microStudio", defaultSub: "chat", subs: [["chat", "subChat"], ["sessions", "subSessions"], ["rooms", "subRooms"], ["visuals", "subVisuals"]] },
  { id: "orchestrator", key: "3", icon: "orchestrator", labelKey: "domOrchestrator", microKey: "microOrch", defaultSub: "runs", subs: [["runs", "subRuns"], ["mail", "subMail"], ["worktrees", "subWorktrees"], ["tasks", "subTasks"]] },
  { id: "automations", key: "4", icon: "automations", labelKey: "domAutomations", microKey: "microAuto", defaultSub: "schedules", subs: [["schedules", "subSchedules"], ["lookaround", "subLookAround"]] },
  { id: "knowledge", key: "5", icon: "knowledge", labelKey: "domKnowledge", microKey: "microKnowledge", defaultSub: "memory", subs: [["memory", "subMemory"], ["kg", "subKg"], ["skills", "subSkills"]] },
  { id: "providers", key: "6", icon: "foundry", labelKey: "domProviders", microKey: "microProviders", defaultSub: "cli", subs: [["cli", "subCliAgents"], ["api", "subApiProviders"], ["router", "subRouter"], ["jev", "subJev"], ["proxy", "subProxy"]] },
  { id: "connectors", key: "7", icon: "connectors", labelKey: "domConnectors", microKey: "microConnectors", defaultSub: "connectors", subs: [["connectors", "subConnectors"], ["webhooks", "subWebhooks"], ["plugins", "subPlugins"], ["mcp-client", "subMcpClient"], ["mcp-server", "subMcpServer"]] },
  { id: "governance", key: "8", icon: "governance", labelKey: "domGovernance", microKey: "microGovernance", defaultSub: "security", subs: [["security", "subSecurity"], ["vault", "subVault"], ["cua", "subCua"], ["cloud", "subCloud"]] },
];

const state = {
  domain: "approvals",
  subView: "queue",
  studioRole: "chat",
  theme: "light-paper",
  csrfToken: "",
  bots: [],
  tasks: [],
  selectedBot: null,
  selectedSpace: "main",
  pendingApprovalsCount: 0,
  schemaVersion: 9,
  executor: { enabled: false, dry_run: true },
  jevModeLabel: "off",
  kgBytesLabel: "—",
  sseState: "connecting",
  sseSource: null,
  hiddenGuides: {},
  lastFocus: null,
};

function initTheme() {
  let chosen = "light-paper";
  try {
    const saved = localStorage.getItem("jeo_ade_theme");
    if (saved === "light-paper" || saved === "brown-foundry") chosen = saved;
    else if (window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches) chosen = "brown-foundry";
  } catch {}
  applyTheme(chosen, false);
}

function applyTheme(theme, persist = true) {
  state.theme = theme === "brown-foundry" ? "brown-foundry" : "light-paper";
  document.documentElement.dataset.theme = state.theme;
  if (persist) {
    try { localStorage.setItem("jeo_ade_theme", state.theme); } catch {}
  }
  const icoUse = document.querySelector("#util-theme-ico use");
  if (icoUse) icoUse.setAttribute("href", state.theme === "brown-foundry" ? "#ico-theme-paper" : "#ico-theme-foundry");
  const mobIco = document.querySelector("#mobile-theme-btn use");
  if (mobIco) mobIco.setAttribute("href", state.theme === "brown-foundry" ? "#ico-theme-paper" : "#ico-theme-foundry");
  // Live-sync active theme CSS tokens into all rendered sandboxed ::jeo-visual iframes
  for (const frame of document.querySelectorAll("iframe.visual-frame")) {
    const raw = frame.dataset.rawSrcdoc || "";
    frame.setAttribute("srcdoc", buildThemedSrcdoc(raw, state.theme));
  }
}

async function api(method, path, body) {
  const headers = { Accept: "application/json" };
  if (state.csrfToken && method !== "GET") {
    headers["X-Jeo-Csrf-Token"] = state.csrfToken;
  }
  const opts = { method, headers, credentials: "same-origin" };
  if (body !== undefined && method !== "GET") {
    headers["Content-Type"] = "application/json";
    opts.body = JSON.stringify(body);
  }
  let resp;
  try {
    resp = await fetch(path, opts);
  } catch {
    throw new Error(t("networkError"));
  }
  if (resp.status === 401) {
    showAuthModal();
    throw new Error(t("authFailed"));
  }
  let data = {};
  try { data = await resp.json(); } catch {}
  if (!resp.ok) {
    throw new Error(data.error || `HTTP ${resp.status}`);
  }
  return data;
}

function showAuthModal() {
  const d = document.getElementById("auth-dialog");
  if (d && !d.open) d.showModal();
}

function closeAuthModal() {
  const d = document.getElementById("auth-dialog");
  if (d && d.open) d.close();
}

async function reloadState() {
  const data = await api("GET", "/api/ui/state");
  state.csrfToken = data.csrf_token || state.csrfToken;
  state.bots = data.bots || [];
  state.schemaVersion = data.schema_version || 9;
  state.executor = data.executor || state.executor;
  if (!state.selectedBot) {
    state.selectedBot = data.active_bot || (state.bots[0] && state.bots[0].slug) || null;
  }
  const tRes = await api("GET", "/api/ui/tasks").catch(() => ({ tasks: [] }));
  state.tasks = tRes.tasks || [];
  const appRes = await api("GET", "/api/ui/approvals?status=pending").catch(() => ({ count: 0 }));
  state.pendingApprovalsCount = Number(appRes.count || (appRes.approvals || []).length || 0);
  renderBotSwitcher();
  updateHeaderBadges();
  updateStatusBar();
}

function renderBotSwitcher() {
  const sel = document.getElementById("bot-select");
  if (!sel) return;
  clearEl(sel);
  for (const b of state.bots) {
    const o = el("option", { value: b.slug, text: `@${b.slug} · ${b.name || b.slug}` });
    if (b.slug === state.selectedBot) o.selected = true;
    sel.appendChild(o);
  }
  const cur = state.bots.find((b) => b.slug === state.selectedBot);
  const modeChip = document.getElementById("rail-mode-chip");
  if (modeChip) {
    const am = (cur && cur.access_mode) || "readonly";
    modeChip.textContent = am === "full" ? "FULL" : am === "worktree-write" ? "WT" : "RO";
  }
  const meta = document.getElementById("rail-space-meta");
  if (meta) meta.textContent = cur ? `${cur.provider || "auto"} · ${cur.model || "default"}` : "—";
  const mobSp = document.getElementById("mobile-space-label");
  if (mobSp) mobSp.textContent = state.selectedBot || "main";
}

function renderActivityRail() {
  const nav = document.getElementById("activity-domains");
  if (!nav) return;
  clearEl(nav);
  for (const d of DOMAINS) {
    const isAct = state.domain === d.id;
    const badge = d.id === "approvals" && state.pendingApprovalsCount > 0
      ? el("span", { class: "rail-badge", text: String(state.pendingApprovalsCount) })
      : null;
    nav.appendChild(el("button", {
      class: isAct ? "rail-btn is-active" : "rail-btn",
      type: "button",
      "data-domain": d.id,
      "data-tip": `${t(d.labelKey)} (${d.key})`,
      "data-tip-pos": "right",
      "aria-label": t(d.labelKey),
      "aria-current": isAct ? "page" : undefined,
      onClick: () => setDomain(d.id),
    }, [createIcon(d.icon), badge]));
  }
}

function renderMobileDock() {
  const dock = document.getElementById("mobile-dock");
  if (!dock) return;
  clearEl(dock);
  const core = [
    ["approvals", "sentinel", "dockApprovals"],
    ["studio", "studio", "dockStudio"],
    ["orchestrator", "orchestrator", "dockOrch"],
    ["knowledge", "knowledge", "dockKnowledge"],
  ];
  for (const [id, ico, lk] of core) {
    dock.appendChild(el("button", {
      class: state.domain === id ? "dock-btn is-active" : "dock-btn",
      type: "button",
      onClick: () => setDomain(id),
    }, [createIcon(ico, "ico-sm"), el("span", { class: "dock-label", text: t(lk) })]));
  }
  dock.appendChild(el("button", {
    class: ["automations", "providers", "connectors", "governance"].includes(state.domain) ? "dock-btn is-active" : "dock-btn",
    type: "button",
    popovertarget: "mobile-more-popover",
  }, [createIcon("kebab", "ico-sm"), el("span", { class: "dock-label", text: t("dockMore") })]));

  const morePop = document.getElementById("mobile-more-popover");
  if (morePop) {
    clearEl(morePop);
    for (const id of ["automations", "providers", "connectors", "governance"]) {
      const dom = DOMAINS.find((d) => d.id === id);
      morePop.appendChild(el("button", {
        class: "menu-item",
        type: "button",
        role: "menuitem",
        text: t(dom.labelKey),
        onClick: () => { try { morePop.hidePopover(); } catch {} setDomain(id); },
      }));
    }
    morePop.appendChild(el("hr", { class: "menu-divider" }));
    morePop.appendChild(el("button", {
      class: "menu-item",
      type: "button",
      role: "menuitem",
      text: t("vaultCaptureBtn"),
      onClick: () => { try { morePop.hidePopover(); } catch {} openVaultModal(); },
    }));
  }
}

function renderContextRail() {
  const scroll = document.getElementById("context-scroll");
  const dom = DOMAINS.find((d) => d.id === state.domain) || DOMAINS[0];
  if (scroll) {
    clearEl(scroll);
    scroll.appendChild(el("div", { class: "rail-section-head" }, [
      el("span", { text: `0${dom.key} // ${t(dom.labelKey)}` }),
    ]));
    for (const [sid, slabelKey] of dom.subs) {
      const count = sid === "queue" && state.pendingApprovalsCount > 0 ? state.pendingApprovalsCount : null;
      scroll.appendChild(el("button", {
        class: state.subView === sid ? "context-item is-active" : "context-item",
        type: "button",
        onClick: () => setSubView(sid),
      }, [
        el("span", { class: "context-item-label", text: t(slabelKey) }),
        count !== null ? el("span", { class: "context-item-count is-alert", text: String(count) }) : null,
      ]));
    }
  }
  const mg = document.getElementById("context-micro-guide");
  if (mg) {
    if (state.hiddenGuides[dom.id]) {
      mg.hidden = true;
    } else {
      mg.hidden = false;
      clearEl(mg);
      mg.appendChild(el("div", { class: "micro-guide-head" }, [
        el("span", { text: t("microGuideLabel") }),
        el("button", {
          class: "btn btn-sm btn-ghost",
          type: "button",
          text: t("hide"),
          onClick: () => {
            state.hiddenGuides[dom.id] = true;
            try { localStorage.setItem("jeo_ade_hidden_guides", JSON.stringify(state.hiddenGuides)); } catch {}
            renderContextRail();
          },
        }),
      ]));
      mg.appendChild(el("div", { text: t(dom.microKey) }));
    }
  }
}

function updateGuidePopover() {
  const gp = document.getElementById("guide-popover");
  if (!gp) return;
  const dom = DOMAINS.find((d) => d.id === state.domain) || DOMAINS[0];
  clearEl(gp);
  gp.appendChild(el("div", { class: "view-stack" }, [
    el("strong", { class: "editorial", text: t(dom.labelKey) }),
    el("div", {}, [el("div", { class: "field-label", text: t("guidePurpose") }), el("p", { class: "field-hint", text: t(dom.microKey) })]),
    el("div", {}, [el("div", { class: "field-label", text: t("guideShortcuts") }), el("p", { class: "mono field-hint", text: "1-8 Domains · [ Rail · ] Inspector · A Approvals · C Vault · T Theme · L EN/KO · ⌘K Palette" })]),
  ]));
}

function updateHeaderBadges() {
  const pill = document.getElementById("header-approvals-pill");
  const txt = document.getElementById("header-approvals-text");
  if (pill) pill.dataset.hasPending = state.pendingApprovalsCount > 0 ? "true" : "false";
  if (txt) txt.textContent = String(state.pendingApprovalsCount);
  renderActivityRail();
}

function updateStatusBar() {
  const dot = document.getElementById("status-sse-dot");
  const mobDot = document.getElementById("mobile-sse-dot");
  const sTxt = document.getElementById("status-sse-text");
  if (dot) dot.dataset.sse = state.sseState;
  if (mobDot) mobDot.dataset.sse = state.sseState;
  if (sTxt) sTxt.textContent = state.sseState === "open" ? t("sseLive") : state.sseState === "error" ? t("sseError") : t("sseConnecting");
  const sp = document.getElementById("status-space-text");
  if (sp) sp.textContent = `space:${state.selectedBot || "main"}`;
  const rb = document.getElementById("status-rattle-text");
  if (rb) rb.textContent = t("rattleStaticBar");
  const rBtn = document.getElementById("status-rattle-btn");
  if (rBtn) rBtn.setAttribute("data-tip", t("rattleStaticTip"));
  const jv = document.getElementById("status-jev-text");
  if (jv) jv.textContent = `JEV: ${state.jevModeLabel}`;
  const kg = document.getElementById("status-kg-text");
  if (kg) kg.textContent = `KG: ${state.kgBytesLabel}`;
  const ex = document.getElementById("status-exec-text");
  if (ex) ex.textContent = `mode: ${state.executor.dry_run ? "dry-run" : state.executor.enabled ? "live" : "observer"}`;
  const ml = document.getElementById("mobile-lang-btn");
  if (ml) ml.textContent = getLang() === "ko" ? "EN" : "KO";
}

function syncStaticLabels() {
  document.title = t("appTitle");
  const setTxt = (id, k) => { const n = document.getElementById(id); if (n) n.textContent = t(k); };
  setTxt("rail-space-heading", "spaceLabel");
  setTxt("auth-title", "unlockTitle");
  setTxt("auth-subtitle", "unlockSubtitle");
  setTxt("auth-token-label", "accessToken");
  setTxt("auth-submit-btn", "unlockBtn");
  setTxt("vault-modal-title", "vaultTitle");
  setTxt("vault-security-note", "vaultSecurityNote");
  setTxt("vault-peek-btn", "vaultHoldPeek");
  setTxt("vault-kind-label", "vaultKindLabel");
  setTxt("vault-scope-label", "vaultScopeLabel");
  setTxt("vault-space-label", "vaultSpaceLabel");
  setTxt("vault-label-label", "vaultLabelLabel");
  setTxt("vault-origin-label", "vaultOriginLabel");
  setTxt("vault-secret-label", "vaultSecretLabel");
  setTxt("vault-relay-label", "vaultRelayLabel");
  setTxt("vault-cancel-btn", "cancel");
  setTxt("vault-submit-btn", "vaultSealBtn");
  setTxt("rattle-modal-title", "rattleModalTitle");
  setTxt("rattle-done-btn", "close");
  setTxt("reveal-done-btn", "revealDoneBtn");
  setTxt("reveal-copy-btn", "copy");
  setTxt("confirm-cancel-btn", "cancel");
  setTxt("confirm-ok-btn", "confirm");
  const pi = document.getElementById("palette-input");
  if (pi) pi.setAttribute("placeholder", t("palettePlaceholder"));
}

function openInspector(title, bodyNodes, footNodes = []) {
  const shell = document.getElementById("ade-shell");
  if (shell) shell.dataset.inspector = shell.dataset.inspector === "wide" ? "wide" : "open";
  const tEl = document.getElementById("inspector-title");
  if (tEl) tEl.textContent = title;
  const b = document.getElementById("inspector-body");
  if (b) { clearEl(b); for (const n of bodyNodes) if (n) b.appendChild(n); }
  const f = document.getElementById("inspector-footer");
  if (f) {
    clearEl(f);
    if (footNodes.length) {
      f.hidden = false;
      for (const n of footNodes) if (n) f.appendChild(n);
    } else {
      f.hidden = true;
    }
  }
}

function closeInspector() {
  const shell = document.getElementById("ade-shell");
  if (shell) shell.dataset.inspector = "closed";
}

function openApprovalModal(rec) {
  const d = document.getElementById("approval-dialog");
  const body = document.getElementById("approval-modal-body");
  const foot = document.getElementById("approval-modal-foot");
  clearEl(body);
  clearEl(foot);
  const scopeSel = el("select", { class: "select" }, [
    el("option", { value: "once", text: t("scopeOnce") }),
    el("option", { value: "15m", text: t("scope15m") }),
    el("option", { value: "session", text: t("scopeSession") }),
    el("option", { value: "space", text: t("scopeSpace") }),
  ]);
  const noteIn = el("input", { class: "input", placeholder: "Optional decision note" });
  if (rec.tainted) body.appendChild(el("div", { class: "alert-banner", dataset: { tone: "deny" }, text: t("taintWarning") }));
  body.appendChild(el("div", { class: "form-row" }, [createStateChip(rec.status || "pending"), createProvenanceBadge(rec.provenance_tier || rec.source_kind, Boolean(rec.tainted))]));
  body.appendChild(el("pre", { class: "code-block", text: `${rec.category || "gate"} (${rec.source_kind || "sentinel"}) · risk ${rec.risk_bps ?? 0} bps\n${rec.title || rec.summary || ""}` }));
  body.appendChild(el("div", { class: "field" }, [el("label", { class: "field-label", text: t("approvalsScope") }), scopeSel]));
  body.appendChild(noteIn);
  const decide = async (decision) => {
    try {
      await api("POST", "/api/ui/approvals/decide", { id: rec.id, decision, scope: scopeSel.value, note: noteIn.value });
      showToast(t("actionOk"), "verified");
      d.close();
      await reloadState();
      refreshView();
    } catch (e) { showToast(e.message, "deny"); }
  };
  foot.appendChild(el("button", { class: "btn", type: "button", text: t("cancel"), onClick: () => d.close() }));
  foot.appendChild(el("button", { class: "btn btn-danger", type: "button", text: t("approvalsDeny"), onClick: () => decide("deny") }));
  foot.appendChild(el("button", { class: "btn btn-primary", type: "button", text: t("approvalsApprove"), onClick: () => decide("approve") }));
  d.showModal();
}

async function revokeApproval(id) {
  try {
    await api("POST", "/api/ui/approvals/revoke", { id, note: "revoked from UI" });
    showToast(t("actionOk"), "verified");
    await reloadState();
    refreshView();
  } catch (e) { showToast(e.message, "deny"); }
}

function openVaultModal(preset = {}) {
  const d = document.getElementById("vault-dialog");
  if (preset.kind) document.getElementById("vault-kind").value = preset.kind;
  if (preset.scope) document.getElementById("vault-scope").value = preset.scope;
  document.getElementById("vault-space").value = state.selectedSpace || "main";
  document.getElementById("vault-secret").value = "";
  const res = document.getElementById("vault-result");
  if (res) res.hidden = true;
  d.showModal();
}

function openConfirmModal(title, message, requireReason, onConfirm) {
  const d = document.getElementById("confirm-dialog");
  document.getElementById("confirm-modal-title").textContent = title;
  const body = document.getElementById("confirm-modal-body");
  clearEl(body);
  body.appendChild(el("p", { text: message }));
  const reasonIn = el("input", { class: "input", placeholder: t("confirmReasonLabel") });
  if (requireReason) body.appendChild(reasonIn);
  const okBtn = document.getElementById("confirm-ok-btn");
  okBtn.onclick = async () => {
    try {
      await onConfirm(reasonIn.value);
      d.close();
    } catch (e) { showToast(e.message, "deny"); }
  };
  d.showModal();
}

async function revealWebhookOnce(hookId) {
  const d = document.getElementById("reveal-dialog");
  const body = document.getElementById("reveal-modal-body");
  clearEl(body);
  try {
    const res = await api("POST", `/api/ui/webhooks/${encodeURIComponent(hookId)}/reveal`, { hook_id: hookId });
    const sec = res.secret || res.signing_secret || "(unavailable)";
    body.appendChild(el("div", { class: "alert-banner", dataset: { tone: "warn" }, text: t("revealWarning") }));
    const pre = el("pre", { class: "code-block mono", text: sec });
    body.appendChild(pre);
    document.getElementById("reveal-copy-btn").onclick = () => copyToClipboard(sec);
    const clearAndClose = () => { clearEl(body); d.close(); };
    document.getElementById("reveal-done-btn").onclick = clearAndClose;
    document.getElementById("reveal-close-btn").onclick = clearAndClose;
    d.showModal();
  } catch (e) { showToast(e.message, "deny"); }
}

async function openRattleModal() {
  const d = document.getElementById("rattle-dialog");
  const body = document.getElementById("rattle-modal-body");
  clearEl(body);
  const data = await api("GET", "/api/ui/security/rattle").catch(() => ({ fsms: [] }));
  body.appendChild(el("div", { class: "alert-banner" }, [el("span", { text: data.rattle_note || t("rattleHonestNote") })]));
  body.appendChild(el("div", { class: "rattle-grid" }, (data.fsms || []).map((f) =>
    el("div", { class: "posture-item" }, [
      el("div", { class: "form-row" }, [el("strong", { class: "mono", text: f.name }), el("span", { class: "tag mono", text: `${f.states} states` })]),
      el("span", { class: "field-hint", text: f.invariant }),
    ])
  )));
  d.showModal();
}

function expandVisual(vis) {
  const d = document.getElementById("visual-expand-dialog");
  document.getElementById("visual-expand-title").textContent = vis.title || vis.file || "Visual";
  const body = document.getElementById("visual-expand-body");
  clearEl(body);
  body.appendChild(createVisualIframe(vis, state.theme, true));
  d.showModal();
}

async function openBotConfigDrawer() {
  const slug = state.selectedBot;
  const data = await api("GET", `/api/ui/bots/config?bot=${encodeURIComponent(slug || "")}`).catch(() => ({}));
  const bot = data.bot || {};
  const soulIn = el("textarea", { class: "textarea textarea-editorial", value: data.soul || "" });
  const amSel = el("select", { class: "select" }, ["readonly", "worktree-write", "full"].map((m) => {
    const o = el("option", { value: m, text: m });
    if (bot.access_mode === m) o.selected = true;
    return o;
  }));
  const provIn = el("input", { class: "input mono", value: bot.provider || "", placeholder: "openai / anthropic / auto" });
  const modelIn = el("input", { class: "input mono", value: bot.model || "", placeholder: "model id" });
  openInspector(`${t("studioBotConfig")} · @${bot.slug || slug}`, [
    el("div", { class: "alert-banner" }, [createEnforcementBadge(false), el("span", { text: t("soulPromptNotice") })]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: "access_mode" }), amSel]),
    el("div", { class: "form-grid" }, [
      el("div", { class: "field" }, [el("label", { class: "field-label", text: "provider" }), provIn]),
      el("div", { class: "field" }, [el("label", { class: "field-label", text: "model" }), modelIn]),
    ]),
    el("div", { class: "form-row" }, [
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("setProviderBtn"),
        onClick: async () => {
          try {
            await api("POST", "/api/ui/bots/set-provider", {
              bot: bot.slug || slug,
              provider: provIn.value.trim(),
              model: modelIn.value.trim() || undefined,
            });
            showToast(t("saveOk"), "verified");
            await reloadState();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: "SOUL.md" }), soulIn]),
  ], [
    el("button", { class: "btn btn-sm", type: "button", text: bot.paused ? t("resume") : t("pause"), onClick: async () => { try { await api("POST", "/api/ui/bots/config", { action: bot.paused ? "resume" : "pause", bot_slug: bot.slug }); await reloadState(); closeInspector(); } catch (e) { showToast(e.message, "deny"); } } }),
    el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("save"), onClick: async () => { try { await api("POST", "/api/ui/bots/config", { action: "edit", bot_slug: bot.slug, access_mode: amSel.value, soul: soulIn.value }); showToast(t("saveOk"), "verified"); await reloadState(); closeInspector(); } catch (e) { showToast(e.message, "deny"); } } }),
  ]);
}

function openCreateBotDrawer() {
  const nameIn = el("input", { class: "input", placeholder: "Architect" });
  const wsIn = el("input", { class: "input mono", placeholder: "/abs/workspace" });
  const tplSel = el("select", { class: "select" }, ["secretary", "coding-reviewer", "release-ops", "research-analyst", "security-auditor"].map((x) => el("option", { value: x, text: x })));
  const importPathIn = el("input", { class: "input mono", placeholder: "/abs/path/to/legacy-bots" });
  const importDryChk = el("input", { type: "checkbox", checked: true });
  openInspector(t("studioCreateBot"), [
    el("div", { class: "field" }, [el("label", { class: "field-label", text: "Name" }), nameIn]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: "Workspace" }), wsIn]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: "Template" }), tplSel]),
    el("hr", { class: "menu-divider" }),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("studioImportBot") }), importPathIn]),
    el("div", { class: "section-bar" }, [
      el("label", { class: "form-row" }, [importDryChk, el("span", { class: "field-hint", text: t("dryRun") })]),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("studioImportBot"),
        onClick: async () => {
          try {
            await api("POST", "/api/ui/bots/config", {
              action: "import",
              source: importPathIn.value.trim() || undefined,
              dry_run: importDryChk.checked,
            });
            showToast(t("actionOk"), "verified");
            await reloadState();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
  ], [el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("create"),
    onClick: async () => {
      try {
        await api("POST", "/api/ui/bots/config", { action: "create", name: nameIn.value, workspace: wsIn.value, template_id: tplSel.value });
        showToast(t("saveOk"), "verified");
        await reloadState();
        closeInspector();
      } catch (e) { showToast(e.message, "deny"); }
    },
  })]);
}

function openPalette() {
  const d = document.getElementById("palette-dialog");
  const input = document.getElementById("palette-input");
  const list = document.getElementById("palette-list");
  input.value = "";
  const buildEntries = (q) => {
    const query = String(q || "").trim().toLowerCase();
    const entries = [];
    for (const dom of DOMAINS) {
      entries.push({ label: `${dom.key} · ${t(dom.labelKey)}`, kbd: dom.key, run: () => setDomain(dom.id) });
      for (const [sid, slk] of dom.subs) {
        entries.push({ label: `/ ${t(dom.labelKey)} › ${t(slk)}`, kbd: "", run: () => { state.domain = dom.id; setSubView(sid); } });
      }
    }
    for (const b of state.bots) {
      entries.push({ label: `@${b.slug} · ${b.name || b.slug}`, kbd: "", run: () => { state.selectedBot = b.slug; renderBotSwitcher(); refreshView(); } });
    }
    entries.push({ label: `> ${t("vaultCaptureBtn")}`, kbd: "C", run: () => openVaultModal() });
    entries.push({ label: `> ${t("themePaper")} ↔ ${t("themeFoundry")}`, kbd: "T", run: () => applyTheme(state.theme === "light-paper" ? "brown-foundry" : "light-paper") });
    entries.push({ label: `> EN ↔ KO`, kbd: "L", run: () => toggleLang() });
    entries.push({ label: `> ${t("rattleModalTitle")}`, kbd: "", run: () => openRattleModal() });
    return query ? entries.filter((e) => e.label.toLowerCase().includes(query)) : entries.slice(0, 14);
  };
  const renderList = () => {
    clearEl(list);
    for (const ent of buildEntries(input.value)) {
      list.appendChild(el("button", {
        class: "palette-item",
        type: "button",
        role: "option",
        onClick: () => { d.close(); ent.run(); },
      }, [el("span", { text: ent.label }), ent.kbd ? el("kbd", { class: "kbd", text: ent.kbd }) : null]));
    }
  };
  input.oninput = renderList;
  renderList();
  d.showModal();
  input.focus();
}

function toggleLang() {
  setLang(getLang() === "en" ? "ko" : "en");
  syncStaticLabels();
  renderActivityRail();
  renderContextRail();
  renderMobileDock();
  updateGuidePopover();
  updateStatusBar();
  refreshView();
}

function setDomain(domainId) {
  const dom = DOMAINS.find((d) => d.id === domainId) || DOMAINS[0];
  state.domain = dom.id;
  state.subView = dom.defaultSub;
  const shell = document.getElementById("ade-shell");
  if (shell) shell.dataset.railOverlay = "closed";
  renderActivityRail();
  renderContextRail();
  renderMobileDock();
  updateGuidePopover();
  refreshView();
}

function setSubView(subId) {
  state.subView = subId;
  const shell = document.getElementById("ade-shell");
  if (shell) shell.dataset.railOverlay = "closed";
  renderContextRail();
  refreshView();
}

async function refreshView() {
  const dom = DOMAINS.find((d) => d.id === state.domain) || DOMAINS[0];
  const subPair = dom.subs.find((p) => p[0] === state.subView) || dom.subs[0];
  const titleEl = document.getElementById("canvas-title");
  const subEl = document.getElementById("canvas-sub");
  if (titleEl) titleEl.textContent = t(dom.labelKey);
  if (subEl) subEl.textContent = `/ ${t(subPair[1])}`;
  const root = document.getElementById("view-root");
  if (!root) return;
  clearEl(root);
  const ctx = {
    state,
    api,
    reloadState,
    refreshView,
    setSubView,
    openInspector,
    closeInspector,
    openApprovalModal,
    revokeApproval,
    openVaultModal,
    openConfirmModal,
    revealWebhookOnce,
    expandVisual,
    openBotConfigDrawer,
    openCreateBotDrawer,
    updateHeaderBadges,
    showAuthModal,
  };
  try {
    if (state.domain === "approvals") await renderApprovalsDomain(root, ctx);
    else if (state.domain === "studio") await renderStudioDomain(root, ctx);
    else if (state.domain === "orchestrator") await renderOrchestratorDomain(root, ctx);
    else if (state.domain === "automations") await renderAutomationsDomain(root, ctx);
    else if (state.domain === "knowledge") await renderKnowledgeDomain(root, ctx);
    else if (state.domain === "providers") await renderProvidersDomain(root, ctx);
    else if (state.domain === "connectors") await renderConnectorsDomain(root, ctx);
    else if (state.domain === "governance") await renderGovernanceDomain(root, ctx);
  } catch (err) {
    root.appendChild(el("div", { class: "alert-banner", dataset: { tone: "deny" }, text: `${t("actionFailed")}: ${err.message}` }));
  } finally {
    updateStatusBar();
  }
}

function connectSse() {
  if (state.sseSource) { try { state.sseSource.close(); } catch {} }
  const src = new EventSource(`/api/ui/events${state.selectedBot ? `?bot=${encodeURIComponent(state.selectedBot)}` : ""}`);
  state.sseSource = src;
  state.sseState = "connecting";
  updateStatusBar();
  src.onopen = () => { state.sseState = "open"; updateStatusBar(); };
  src.onerror = () => { state.sseState = "error"; updateStatusBar(); };
  const refreshEvents = [
    "task_update", "needs_confirm", "bot_update", "item_updated", "worker_updated",
    "automation_fired", "mail_received", "approval_updated", "connector_updated",
    "webhook_event", "suggestion_created", "memory_updated", "room_updated",
  ];
  for (const ev of refreshEvents) {
    src.addEventListener(ev, () => {
      if (ev === "needs_confirm" || ev === "approval_updated") reloadState().catch(() => {});
    });
  }
  src.addEventListener("evolve_update", (e) => {
    try {
      const payload = JSON.parse(e.data || "{}");
      if (payload.bot && payload.bot !== state.selectedBot) return;
      if (state.domain === "knowledge" || state.domain === "providers") refreshView();
    } catch {}
  });
}

function bindEvents() {
  const on = (id, evt, fn) => { const n = document.getElementById(id); if (n) n.addEventListener(evt, fn); };
  on("brand-home-btn", "click", () => setDomain("approvals"));
  on("util-vault-btn", "click", () => openVaultModal());
  on("status-vault-btn", "click", () => openVaultModal());
  on("util-palette-btn", "click", () => openPalette());
  on("status-palette-btn", "click", () => openPalette());
  on("mobile-palette-btn", "click", () => openPalette());
  on("util-theme-btn", "click", () => applyTheme(state.theme === "light-paper" ? "brown-foundry" : "light-paper"));
  on("mobile-theme-btn", "click", () => applyTheme(state.theme === "light-paper" ? "brown-foundry" : "light-paper"));
  on("util-lang-btn", "click", () => toggleLang());
  on("mobile-lang-btn", "click", () => toggleLang());
  on("header-approvals-pill", "click", () => { state.domain = "approvals"; setSubView("queue"); });
  on("status-rattle-btn", "click", () => openRattleModal());
  on("mobile-telemetry-btn", "click", () => openRattleModal());
  on("bot-config-btn", "click", () => openBotConfigDrawer());
  on("bot-select", "change", (e) => { state.selectedBot = e.target.value; renderBotSwitcher(); connectSse(); refreshView(); });
  on("toggle-rail-btn", "click", () => {
    const shell = document.getElementById("ade-shell");
    shell.dataset.rail = shell.dataset.rail === "collapsed" ? "open" : "collapsed";
  });
  on("mobile-rail-btn", "click", () => {
    const shell = document.getElementById("ade-shell");
    shell.dataset.railOverlay = shell.dataset.railOverlay === "open" ? "closed" : "open";
  });
  on("rail-scrim", "click", () => {
    const shell = document.getElementById("ade-shell");
    shell.dataset.railOverlay = "closed";
    shell.dataset.inspector = "closed";
  });
  on("toggle-inspector-btn", "click", () => {
    const shell = document.getElementById("ade-shell");
    shell.dataset.inspector = shell.dataset.inspector === "closed" ? "open" : "closed";
  });
  on("inspector-wide-btn", "click", () => {
    const shell = document.getElementById("ade-shell");
    shell.dataset.inspector = shell.dataset.inspector === "wide" ? "open" : "wide";
  });
  on("inspector-close-btn", "click", closeInspector);
  on("approval-close-btn", "click", () => document.getElementById("approval-dialog").close());
  on("vault-close-btn", "click", () => document.getElementById("vault-dialog").close());
  on("vault-cancel-btn", "click", () => document.getElementById("vault-dialog").close());
  on("confirm-close-btn", "click", () => document.getElementById("confirm-dialog").close());
  on("confirm-cancel-btn", "click", () => document.getElementById("confirm-dialog").close());
  on("rattle-close-btn", "click", () => document.getElementById("rattle-dialog").close());
  on("rattle-done-btn", "click", () => document.getElementById("rattle-dialog").close());
  on("visual-expand-close-btn", "click", () => document.getElementById("visual-expand-dialog").close());

  const peek = document.getElementById("vault-peek-btn");
  const secIn = document.getElementById("vault-secret");
  if (peek && secIn) {
    const show = () => { secIn.type = "text"; };
    const hide = () => { secIn.type = "password"; };
    peek.addEventListener("pointerdown", show);
    peek.addEventListener("pointerup", hide);
    peek.addEventListener("pointerleave", hide);
    peek.addEventListener("blur", hide);
  }

  on("auth-form", "submit", async (e) => {
    e.preventDefault();
    const errEl = document.getElementById("auth-error");
    const btn = document.getElementById("auth-submit-btn");
    btn.disabled = true;
    errEl.hidden = true;
    try {
      const token = document.getElementById("auth-token-input").value.trim();
      const resp = await fetch("/api/ui/auth", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        credentials: "same-origin",
        body: JSON.stringify({ token }),
      });
      const data = await resp.json().catch(() => ({}));
      if (!resp.ok) throw new Error(data.error || t("authFailed"));
      state.csrfToken = data.csrf_token || "";
      document.getElementById("auth-token-input").value = "";
      closeAuthModal();
      await reloadState();
      connectSse();
      refreshView();
    } catch (err) {
      errEl.textContent = err.message;
      errEl.hidden = false;
    } finally {
      btn.disabled = false;
    }
  });

  on("vault-form", "submit", async (e) => {
    e.preventDefault();
    const btn = document.getElementById("vault-submit-btn");
    const resEl = document.getElementById("vault-result");
    btn.disabled = true;
    try {
      const data = await api("POST", "/api/ui/credentials/capture", {
        kind: document.getElementById("vault-kind").value,
        scope: document.getElementById("vault-scope").value,
        space_slug: document.getElementById("vault-space").value,
        label: document.getElementById("vault-label").value,
        origin_pin: document.getElementById("vault-origin").value || undefined,
        secret: document.getElementById("vault-secret").value,
        relay_handle: document.getElementById("vault-relay-check").checked,
      });
      document.getElementById("vault-secret").value = "";
      resEl.textContent = `${t("noSecretsEchoed")} (${data.handle || "vault"})`;
      resEl.hidden = false;
      showToast(t("noSecretsEchoed"), "verified");
    } catch (err) {
      showToast(err.message, "deny");
    } finally {
      btn.disabled = false;
    }
  });

  document.addEventListener("keydown", (e) => {
    const tag = (e.target && e.target.tagName) || "";
    const typing = ["INPUT", "TEXTAREA", "SELECT"].includes(tag) || (e.target && e.target.isContentEditable);
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      openPalette();
      return;
    }
    if (e.key === "Escape") {
      closeInspector();
      const shell = document.getElementById("ade-shell");
      if (shell) shell.dataset.railOverlay = "closed";
      return;
    }
    if (typing || e.metaKey || e.ctrlKey || e.altKey) return;
    if (/^[1-8]$/.test(e.key)) setDomain(DOMAINS[Number(e.key) - 1].id);
    else if (e.key === "[") document.getElementById("toggle-rail-btn").click();
    else if (e.key === "]") document.getElementById("toggle-inspector-btn").click();
    else if (e.key.toLowerCase() === "a") setDomain("approvals");
    else if (e.key.toLowerCase() === "c") openVaultModal();
    else if (e.key.toLowerCase() === "t") applyTheme(state.theme === "light-paper" ? "brown-foundry" : "light-paper");
    else if (e.key.toLowerCase() === "l") toggleLang();
    else if (e.key === "?") { try { document.getElementById("guide-popover").togglePopover(); } catch {} }
  });
}

async function boot() {
  initLang();
  initTheme();
  try { state.hiddenGuides = JSON.parse(localStorage.getItem("jeo_ade_hidden_guides") || "{}"); } catch {}
  syncStaticLabels();
  renderActivityRail();
  renderContextRail();
  renderMobileDock();
  updateGuidePopover();
  bindEvents();
  try {
    await reloadState();
    connectSse();
    await refreshView();
  } catch {
    showAuthModal();
  }
}

boot();
