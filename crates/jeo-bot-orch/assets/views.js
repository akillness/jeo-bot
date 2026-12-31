// JeoBts Foundry ADE — Complete Interactive Views Across All 8 ADE Domains
// Pure safe DOM nodes · Zero inline style mutations · Zero raw HTML sinks · Full EN/KO i18n

import { t } from "./i18n.js";
import {
  el,
  clearEl,
  createIcon,
  createStateChip,
  createLivenessBadge,
  createEnforcementBadge,
  createProvenanceBadge,
  createMeter,
  createQuickStartCard,
  createDataTable,
  createErrorBanner,
  createVisualIframe,
  openContextMenu,
  showToast,
  copyToClipboard,
  formatShortTime,
  shortDigest,
} from "./components.js";

const JEV_BACKENDS = [
  "api",
  "local_qev_gateway",
  "local_direct_llama",
  "gemini_decision",
  "ollama",
  "lm_studio",
  "harness_subprocess",
  "offline_fallback",
];

function localizeSecurityControl(c) {
  const name = String((c && c.control) || "");
  const layerRaw = String((c && c.layer) || "");
  const layerMap = {
    compiler: t("secLayerCompiler"),
    "policy + sqlite": t("secLayerPolicySqlite"),
    "vault.enc 0600": t("secLayerVaultFile"),
    "sqlite v10 + activity-head.json": t("secLayerSqliteHead"),
    "sqlite v11 + activity-head.json": t("secLayerSqliteHead"),
    "process env": t("secLayerProcessEnv"),
    "policy + proxy": t("secLayerPolicyProxy"),
    "system prompt": t("secLayerSystemPrompt"),
    "skill/prompt": t("secLayerSkillPrompt"),
    "ci script": t("secLayerCiScript"),
    none: t("secLayerSandboxNone"),
  };
  const layer = layerMap[layerRaw] || layerRaw;
  if (name === "Rust memory safety") return { title: t("secCtrlRustTitle"), detail: t("secCtrlRustDetail"), layer };
  if (name === "OS child sandbox") {
    const det = layerRaw === "seatbelt"
      ? t("secCtrlSandboxSeatbelt")
      : layerRaw === "bubblewrap"
        ? t("secCtrlSandboxBwrap")
        : t("secCtrlSandboxNone");
    return { title: t("secCtrlSandboxTitle"), detail: det, layer };
  }
  if (name === "hatch-safety Layer 1 + Sentinel Approvals") return { title: t("secCtrlSafetyTitle"), detail: t("secCtrlSafetyDetail"), layer };
  if (name === "Encrypted credential vault") return { title: t("secCtrlVaultTitle"), detail: t("secCtrlVaultDetail"), layer };
  if (name === "HMAC-chained activity log + external head") return { title: t("secCtrlActivityTitle"), detail: t("secCtrlActivityDetail"), layer };
  if (name === "Look-Around read-only git isolation") return { title: t("secCtrlLookAroundTitle"), detail: t("secCtrlLookAroundDetail"), layer };
  if (name === "Browser SSRF proxy & credential handoff") return { title: t("secCtrlBrowserTitle"), detail: t("secCtrlBrowserDetail"), layer };
  if (name === "SOUL.md ## Never rules") return { title: t("secCtrlSoulTitle"), detail: t("secCtrlSoulDetail"), layer };
  if (name === "Google draft-first etiquette") return { title: t("secCtrlGoogleTitle"), detail: t("secCtrlGoogleDetail"), layer };
  if (name === "Formal Rattle proofs") return { title: t("secCtrlRattleTitle"), detail: t("secCtrlRattleDetail"), layer };
  return { title: name, detail: (c && c.detail) || "", layer };
}

export function localizeFsmInvariant(f) {
  const name = String((f && f.name) || "");
  if (name === "policy_gate") return t("fsmInvPolicyGate");
  if (name === "room_fsm") return t("fsmInvRoom");
  if (name === "env_filter") return t("fsmInvEnvFilter");
  if (name === "scheduler_fsm") return t("fsmInvScheduler");
  if (name === "task_fsm") return t("fsmInvTask");
  if (name === "items_fsm") return t("fsmInvItems");
  if (name === "skill_lifecycle_fsm") return t("fsmInvSkillLifecycle");
  if (name === "plugin_lifecycle_fsm") return t("fsmInvPluginLifecycle");
  if (name === "webhook_ledger_fsm") return t("fsmInvWebhookLedger");
  if (name === "peer_acl_fsm") return t("fsmInvPeerAcl");
  return (f && f.invariant) || "";
}

function localizeMcpToolDesc(r) {
  const name = String((r && r.name) || "");
  if (name === "jeo_items_list") return t("mcpToolItemsList");
  if (name === "jeo_item_show") return t("mcpToolItemShow");
  if (name === "jeo_item_comment") return t("mcpToolItemComment");
  if (name === "jeo_kg_search") return t("mcpToolKgSearch");
  if (name === "jeo_kg_timeline") return t("mcpToolKgTimeline");
  if (name === "jeo_memory_search") return t("mcpToolMemorySearch");
  if (name === "jeo_skills_list") return t("mcpToolSkillsList");
  if (name === "jeo_skill_get") return t("mcpToolSkillGet");
  if (name === "jeo_orch_status") return t("mcpToolOrchStatus");
  if (name === "jeo_sessions_list") return t("mcpToolSessionsList");
  return (r && r.description) || "";
}

function kv(pairs) {
  const dl = el("dl", { class: "kv-list" });
  for (const [k, v] of pairs) {
    dl.appendChild(el("dt", { text: k }));
    dl.appendChild(el("dd", {}, typeof v === "string" || typeof v === "number" ? el("span", { class: "mono", text: String(v) }) : v));
  }
  return dl;
}

function kpiStrip(cells) {
  return el("div", { class: "kpi-strip" }, cells.map((c) =>
    el("div", { class: "kpi-cell" }, [
      el("span", { class: "kpi-label", text: c.label }),
      el("span", { class: "kpi-val", dataset: c.tone ? { tone: c.tone } : undefined, text: String(c.value) }),
    ])
  ));
}

function subtabs(items, active, onSelect) {
  return el("div", { class: "subtab-bar", role: "tablist" }, items.map((it) =>
    el("button", {
      class: it.id === active ? "subtab-btn is-active" : "subtab-btn",
      type: "button",
      role: "tab",
      "aria-selected": it.id === active ? "true" : "false",
      text: it.label,
      onClick: () => onSelect(it.id),
    })
  ));
}

function dryRunControl(defaultChecked = false, onChange = null, labelText = null) {
  const chk = el("input", { type: "checkbox", checked: defaultChecked });
  if (typeof onChange === "function") {
    chk.addEventListener("change", () => onChange(chk.checked));
  }
  const label = el("label", { class: "form-row" }, [chk, el("span", { class: "field-hint", text: labelText || t("dryRun") })]);
  return { chk, label };
}

function makeKeyboardCardAttrs(onClick) {
  return {
    tabindex: "0",
    role: "button",
    onClick,
    onKeydown: (e) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        onClick();
      }
    },
  };
}

async function fetchOrBanner(ctx, path, target) {
  try {
    return await ctx.api("GET", path);
  } catch (err) {
    if (err && err.aborted) throw err;
    target.appendChild(createErrorBanner(err.message, () => ctx.refreshView()));
    return null;
  }
}

// ---------- Domain 1: Command & Approvals ----------
export async function renderApprovalsDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "queue", label: t("subQueue") },
    { id: "activity", label: t("subActivity") },
    { id: "upcoming", label: t("subUpcoming") },
    { id: "spaces", label: t("subSpaces") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "activity") return renderActivitySub(root, ctx);
  if (sub === "upcoming") return renderUpcomingSub(root, ctx);
  if (sub === "spaces") return renderSpacesGoalsSub(root, ctx);

  const data = await fetchOrBanner(ctx, "/api/ui/approvals", root);
  const all = (data && data.approvals) || [];
  const pending = all.filter((a) => String(a.status || "").toLowerCase() === "pending");
  const taintedCount = pending.filter((a) => a.tainted).length;
  const decided = all.filter((a) => String(a.status || "").toLowerCase() !== "pending");
  ctx.state.pendingApprovalsCount = pending.length;
  ctx.updateHeaderBadges();

  root.appendChild(kpiStrip([
    { label: t("approvalsPending"), value: pending.length, tone: pending.length ? "rust" : "verified" },
    { label: t("taintedBadge"), value: taintedCount, tone: taintedCount ? "deny" : "neutral" },
    { label: t("approvalsDecided"), value: decided.length },
    { label: t("schemaKpi"), value: `v${ctx.state.schemaVersion || 10}` },
  ]));

  const cols = [
    { label: t("idLabel"), render: (r) => el("span", { class: "mono nowrap", text: shortDigest(r.id) }) },
    { label: t("stateLabel"), render: (r) => createStateChip(r.status || "pending", r.scope || "") },
    { label: t("originLabel"), render: (r) => createProvenanceBadge(r.provenance_tier || r.source_kind || "unknown", Boolean(r.tainted)) },
    { label: t("categoryLabel"), render: (r) => el("span", { class: "mono", text: `${r.category || "gate"} · ${r.risk_bps ?? 0} bps` }) },
    { label: `${t("botLabel")} / ${t("spaceFieldLabel")}`, render: (r) => el("span", { class: "mono", text: `${r.bot_slug || "—"} / ${r.space_slug || "—"}` }) },
    {
      label: t("opsLabel"),
      render: (r) => el("div", { class: "cell-actions" }, [
        String(r.status || "").toLowerCase() === "pending"
          ? el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("approvalsApprove"),
            onClick: (e) => { e.stopPropagation(); ctx.openApprovalModal(r); },
          })
          : null,
        String(r.status || "").toLowerCase() === "approved"
          ? el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("revoke"),
            onClick: (e) => { e.stopPropagation(); ctx.revokeApproval(r.id); },
          })
          : null,
      ]),
    },
  ];

  const rows = all.map((r) => ({ ...r, _key: r.id }));
  root.appendChild(createDataTable(
    cols,
    rows,
    (r) => ctx.openInspector(r.id, [
      createStateChip(r.status || "pending", r.scope || "once"),
      r.tainted ? el("div", { class: "alert-banner", dataset: { tone: "deny" }, text: t("taintWarning") }) : null,
      kv([
        ["id", r.id],
        ["source", r.source_kind || "sentinel"],
        ["category", r.category || "—"],
        ["risk", `${r.risk_bps ?? 0} bps`],
        ["enforced", r.enforced ? "true" : "false"],
        ["provenance", r.provenance_tier || "—"],
        ["bot", r.bot_slug || "—"],
        ["space", r.space_slug || "—"],
        ["expires", r.expires_at ? formatShortTime(r.expires_at) : "—"],
        ["created", formatShortTime(r.created_at)],
      ]),
      el("pre", { class: "code-block", text: r.title || r.summary || "—" }),
    ], String(r.status || "").toLowerCase() === "pending" ? [
      el("button", { class: "btn btn-danger btn-sm", type: "button", text: t("approvalsDeny"), onClick: () => ctx.openApprovalModal(r) }),
      el("button", { class: "btn btn-primary btn-sm", type: "button", text: t("approvalsApprove"), onClick: () => ctx.openApprovalModal(r) }),
    ] : []),
    createQuickStartCard({
      icon: "sentinel",
      title: t("qsApprovalsTitle"),
      desc: t("qsApprovalsDesc"),
      steps: [t("qsApprovalsStep1"), t("qsApprovalsStep2"), t("qsApprovalsStep3")],
      ctaLabel: t("subSpaces"),
      onCta: () => ctx.setSubView("spaces"),
      cliCmd: "jeo-bot approvals list",
    }),
  ));

  const screenText = el("textarea", { class: "textarea", placeholder: t("screenTextPlaceholder") });
  const screenSrc = el("select", { class: "select select-sm" }, ["webhook", "connector", "mcp", "browser", "user"].map((s) => el("option", { value: s, text: s })));
  const screenOut = el("div");
  root.appendChild(el("section", { class: "bracket-card" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("screenTesterTitle") }),
      el("div", { class: "form-row" }, [
        screenSrc,
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("clearTaint"),
          onClick: async () => {
            try {
              await ctx.api("POST", "/api/ui/safety/clear-taint", { bot_slug: ctx.state.selectedBot });
              showToast(t("actionOk"), "verified");
            } catch (e) { showToast(e.message, "deny"); }
          },
        }),
        el("button", {
          class: "btn btn-sm btn-primary",
          type: "button",
          text: t("screenRun"),
          onClick: async () => {
            try {
              const res = await ctx.api("POST", "/api/ui/safety/screen", {
                text: screenText.value,
                source: screenSrc.value,
                bot_slug: ctx.state.selectedBot,
              });
              const r = res.result || {};
              clearEl(screenOut);
              screenOut.appendChild(el("div", { class: "form-row" }, [
                createStateChip(r.verdict || "allow", `${r.risk_bps || 0} bps`),
                createProvenanceBadge(r.provenance_tier || screenSrc.value, Boolean(r.tainted)),
              ]));
              screenOut.appendChild(el("pre", { class: "code-block", text: r.fenced_text || r.sanitized_text || "" }));
            } catch (e) { showToast(e.message, "deny"); }
          },
        }),
      ]),
    ]),
    screenText,
    screenOut,
  ]));
}

async function renderActivitySub(root, ctx) {
  const data = await fetchOrBanner(ctx, "/api/ui/activity?limit=100", root);
  if (!data) return;
  const chain = data.chain || {};
  const entries = data.entries || [];
  // H-1: Read real API fields (`ok`, `entries_checked`, `tip_hash`, `first_bad_seq`, `reason`)
  const ok = chain.ok === true;
  const detailParts = [
    `${t("chainEntriesLabel")}=${chain.entries_checked ?? entries.length}`,
    `${t("chainTipLabel")}=${shortDigest(chain.tip_hash)}`,
  ];
  if (!ok && chain.first_bad_seq !== undefined && chain.first_bad_seq !== null) {
    detailParts.push(`${t("chainBadSeqLabel")}=${chain.first_bad_seq}`);
  }
  const chipExtra = ok
    ? t("chainValid")
    : (chain.first_bad_seq !== undefined && chain.first_bad_seq !== null ? `seq ${chain.first_bad_seq}` : "");
  root.appendChild(el("div", { class: "alert-banner", dataset: { tone: ok ? "verified" : "deny" } }, [
    el("div", { class: "view-stack" }, [
      el("div", { class: "form-row-wrap" }, [
        createStateChip(ok ? "valid" : "tampered", chipExtra),
        el("span", { class: "mono", text: detailParts.join(" · ") }),
      ]),
      !ok && chain.reason ? el("span", { class: "mono", text: chain.reason }) : null,
    ]),
    el("button", {
      class: "btn btn-sm btn-danger",
      type: "button",
      text: t("resetLatch"),
      // L-11: Require explicit non-empty reason (no silent "owner-reviewed" fallback)
      onClick: () => ctx.openConfirmModal(t("resetLatch"), t("resetLatchWarn"), true, async (reason) => {
        await ctx.api("POST", "/api/ui/activity/reset-latch", { ack: reason });
        showToast(t("actionOk"), "verified");
        ctx.refreshView();
      }),
    }),
  ]));
  const cols = [
    { label: t("chainSeqCol"), render: (r) => el("span", { class: "mono", text: String(r.seq ?? "—") }) },
    { label: t("categoryLabel"), render: (r) => el("span", { class: "tag mono", text: r.category || "event" }) },
    { label: t("actionLabel"), key: "action" },
    { label: `${t("botLabel")} / ${t("spaceFieldLabel")}`, render: (r) => el("span", { class: "mono", text: `${r.bot_slug || "—"} / ${r.space_slug || "—"}` }) },
    { label: t("chainReceiptCol"), render: (r) => el("span", { class: "mono", text: shortDigest(r.entry_hash || r.receipt_hash) }) },
    { label: t("atLabel"), render: (r) => el("span", { class: "mono muted", text: formatShortTime(r.created_at) }) },
  ];
  root.appendChild(createDataTable(cols, entries, (r) => ctx.openInspector(`#${r.seq}`, [
    kv([
      ["category", r.category || "—"],
      ["action", r.action || "—"],
      ["actor", r.actor || "—"],
      ["provenance_tier", r.provenance_tier || "—"],
      ["safety_verdict", r.safety_verdict || "—"],
      ["entry_hash", r.entry_hash || "—"],
      ["prev_hash", r.prev_hash || "—"],
      ["receipt_hash", r.receipt_hash || "—"],
      ["created_at", r.created_at || "—"],
    ]),
    el("pre", { class: "code-block", text: r.summary || "—" }),
  ])));
}

async function renderUpcomingSub(root, ctx) {
  const data = await fetchOrBanner(ctx, "/api/ui/upcoming", root);
  if (!data) return;
  const rows = data.upcoming || [];
  // M-6: Read `scheduled_for` and `status`
  const cols = [
    { label: t("kindLabel"), render: (r) => el("span", { class: "tag mono", text: r.kind || "job" }) },
    { label: t("titleLabel"), render: (r) => el("span", { text: r.title || r.id || "—" }) },
    { label: t("upcomingNextRun"), render: (r) => el("span", { class: "mono", text: formatShortTime(r.scheduled_for) }) },
    { label: t("stateLabel"), render: (r) => createStateChip(r.status || "waiting") },
  ];
  root.appendChild(el("section", { class: "panel-card" }, [
    el("div", { class: "panel-head" }, [el("h3", { class: "panel-title", text: t("upcomingTitle") })]),
    createDataTable(cols, rows),
  ]));
}

async function renderSpacesGoalsSub(root, ctx) {
  const [spData, glData, itData] = await Promise.all([
    fetchOrBanner(ctx, "/api/ui/spaces?all=1", root),
    fetchOrBanner(ctx, "/api/ui/goals", root),
    fetchOrBanner(ctx, "/v1/items", root),
  ]);
  const spaces = (spData && spData.spaces) || [];
  const goals = (glData && glData.goals) || [];
  const items = (itData && itData.items) || [];
  root.appendChild(el("section", { class: "panel-card" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("spacesTitle") }),
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("newSpace"),
        onClick: () => openNewSpaceDrawer(ctx),
      }),
    ]),
    createDataTable([
      { label: t("slugLabel"), render: (r) => el("span", { class: "mono", text: r.slug }) },
      { label: t("modeLabel"), render: (r) => createStateChip(r.access_mode || "readonly") },
      { label: t("sandboxLabel"), render: (r) => el("span", { class: "tag mono", text: r.sandbox_mode || "auto" }) },
      { label: t("botLabel"), render: (r) => el("span", { class: "mono", text: r.default_bot || "—" }) },
      { label: t("workspaceLabel"), render: (r) => el("span", { class: "mono muted", text: r.workspace_path || "—" }) },
    ], spaces),
  ]));

  const cols = ["planned", "working", "waiting", "needs_you", "done", "canceled"];
  root.appendChild(el("section", { class: "panel-card" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("goalsTitle") }),
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("newGoal"),
        onClick: () => openNewGoalDrawer(ctx),
      }),
    ]),
    el("div", { class: "goals-board" }, cols.map((st) => {
      const subset = goals.filter((g) => {
        const norm = String(g.status || g.state || "planned").toLowerCase().replaceAll("-", "_");
        return norm === st || (st === "planned" && !cols.includes(norm));
      });
      return el("div", { class: "goal-col" }, [
        el("div", { class: "form-row" }, [createStateChip(st), el("span", { class: "muted mono", text: String(subset.length) })]),
        ...subset.map((g) => el("div", {
          class: "goal-card",
          // L-9: Keyboard-accessible goal cards
          ...makeKeyboardCardAttrs(() => ctx.openInspector(g.slug, [
            kv([["slug", g.slug], ["space", g.space_slug || "—"], ["title", g.title || "—"], ["objective", g.objective || "—"]]),
          ], [
            el("button", {
              class: "btn btn-sm btn-primary",
              type: "button",
              text: t("syncGoal"),
              onClick: async () => {
                try {
                  await ctx.api("POST", `/api/ui/goals/${encodeURIComponent(g.slug)}/sync`, { space_slug: g.space_slug });
                  showToast(t("actionOk"), "verified");
                  ctx.refreshView();
                } catch (e) { showToast(e.message, "deny"); }
              },
            }),
          ])),
        }, [
          el("strong", { text: g.title || g.slug }),
          el("span", { class: "mono muted", text: `${g.space_slug || "main"} · ${g.slug}` }),
        ])),
      ]);
    })),
  ]));

  root.appendChild(el("section", { class: "panel-card" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("itemsTitle") }),
      el("span", { class: "muted mono", text: String(items.length) }),
    ]),
    createDataTable([
      { label: t("idLabel"), render: (r) => el("span", { class: "mono", text: `#${r.id}` }) },
      { label: t("stateLabel"), render: (r) => createStateChip(r.status || "planned", `v${r.version ?? 0}`) },
      { label: t("titleLabel"), render: (r) => el("span", { text: r.title || r.id }) },
      { label: t("botLabel"), render: (r) => el("span", { class: "mono", text: r.bot_slug || "—" }) },
      {
        label: t("opsLabel"),
        render: (r) => el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("itemTransition"),
          onClick: (e) => {
            e.stopPropagation();
            const nextSel = el("select", { class: "select" }, cols.map((c) => el("option", { value: c, text: c })));
            const reasonIn = el("input", { class: "input", placeholder: t("confirmReasonLabel") });
            const forceChk = el("input", { type: "checkbox" });
            ctx.openInspector(`${t("itemTransition")} #${r.id}`, [
              el("div", { class: "alert-banner" }, [el("span", { text: t("closeGuardWarn") })]),
              el("div", { class: "field" }, [el("label", { class: "field-label", text: t("stateLabel") }), nextSel]),
              el("div", { class: "field" }, [el("label", { class: "field-label", text: t("confirmReasonLabel") }), reasonIn]),
              el("label", { class: "form-row" }, [forceChk, el("span", { class: "field-hint", text: t("forceLabel") })]),
            ], [el("button", {
              class: "btn btn-sm btn-primary",
              type: "button",
              text: t("apply"),
              onClick: async () => {
                try {
                  await ctx.api("POST", `/v1/items/${encodeURIComponent(r.id)}/set`, {
                    status: nextSel.value,
                    expected_version: r.version,
                    reason: reasonIn.value || undefined,
                    force: forceChk.checked,
                  });
                  showToast(t("actionOk"), "verified");
                  ctx.closeInspector();
                  ctx.refreshView();
                } catch (err) { showToast(err.message, "deny"); }
              },
            })]);
          },
        }),
      },
    ], items),
  ]));
}

function openNewSpaceDrawer(ctx) {
  const slug = el("input", { class: "input mono", placeholder: "ops" });
  const ws = el("input", { class: "input mono", placeholder: "/abs/path/to/workspace" });
  const mode = el("select", { class: "select" }, ["readonly", "worktree-write", "full"].map((m) => el("option", { value: m, text: m })));
  ctx.openInspector(t("newSpace"), [
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("slugLabel") }), slug]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("workspaceLabel") }), ws]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("accessModeLabel") }), mode]),
  ], [
    el("button", {
      class: "btn btn-primary btn-sm",
      type: "button",
      text: t("create"),
      onClick: async () => {
        try {
          await ctx.api("POST", "/api/ui/spaces", { slug: slug.value, workspace_path: ws.value, access_mode: mode.value, default_bot: ctx.state.selectedBot });
          showToast(t("saveOk"), "verified");
          ctx.closeInspector();
          ctx.refreshView();
        } catch (e) { showToast(e.message, "deny"); }
      },
    }),
  ]);
}

function openNewGoalDrawer(ctx) {
  const slug = el("input", { class: "input mono", placeholder: "ship-ade" });
  const title = el("input", { class: "input", placeholder: "Ship Foundry ADE" });
  const obj = el("textarea", { class: "textarea", placeholder: "Done means..." });
  ctx.openInspector(t("newGoal"), [
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("slugLabel") }), slug]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("titleLabel") }), title]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("objectiveLabel") }), obj]),
  ], [
    el("button", {
      class: "btn btn-primary btn-sm",
      type: "button",
      text: t("create"),
      onClick: async () => {
        try {
          await ctx.api("POST", "/api/ui/goals", { slug: slug.value, title: title.value, objective: obj.value, space_slug: ctx.state.selectedSpace || "main" });
          showToast(t("saveOk"), "verified");
          ctx.closeInspector();
          ctx.refreshView();
        } catch (e) { showToast(e.message, "deny"); }
      },
    }),
  ]);
}

// ---------- Domain 2: Studio ----------
export async function renderStudioDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "chat", label: t("subChat") },
    { id: "sessions", label: t("subSessions") },
    { id: "rooms", label: t("subRooms") },
    { id: "visuals", label: t("subVisuals") },
    { id: "artifacts", label: t("subArtifacts") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "sessions") return renderSessionsSub(root, ctx);
  if (sub === "rooms") return renderRoomsSub(root, ctx);
  if (sub === "visuals") return renderVisualsSub(root, ctx);
  if (sub === "artifacts") return renderArtifactsSub(root, ctx);

  const botSlug = ctx.state.selectedBot;
  const [chatsRes, visRes] = await Promise.all([
    botSlug ? fetchOrBanner(ctx, `/api/ui/home-chats?bot=${encodeURIComponent(botSlug)}`, root) : Promise.resolve({ chats: [] }),
    botSlug ? fetchOrBanner(ctx, `/api/ui/visuals?bot=${encodeURIComponent(botSlug)}`, root) : Promise.resolve({ files: [] }),
  ]);
  const tasks = (ctx.state.tasks || []).filter((tk) => !botSlug || tk.bot_slug === botSlug).slice(0, 12);
  const visFiles = (visRes && visRes.files) || [];
  let previewVisual = null;
  if (visFiles.length > 0 && botSlug) {
    const vr = await fetchOrBanner(ctx, `/api/ui/visuals/${encodeURIComponent(visFiles[0])}?bot=${encodeURIComponent(botSlug)}`, root);
    if (vr && vr.visual) previewVisual = vr.visual;
  }

  const thinkingSel = el("select", {
    class: "select select-sm",
    onChange: (e) => { ctx.state.studioThinking = e.target.value; },
  }, ["auto", "off", "low", "medium", "high", "max"].map((lv) => {
    const o = el("option", { value: lv, text: `think:${lv}` });
    if ((ctx.state.studioThinking || "auto") === lv) o.selected = true;
    return o;
  }));
  // M-10: Remove invalid "mock" mode; L-4: preserve mode & dry-run across SSE refreshes
  const modeSel = el("select", {
    class: "select select-sm",
    onChange: (e) => { ctx.state.studioMode = e.target.value; },
  }, ["auto", "router:default", "router:coding", "router:fast"].map((m) => {
    const o = el("option", { value: m, text: m });
    if ((ctx.state.studioMode || "auto") === m) o.selected = true;
    return o;
  }));
  const roleSeg = el("div", { class: "seg-group" }, [
    el("button", { class: ctx.state.studioRole === "chat" ? "seg-btn is-active" : "seg-btn", type: "button", text: t("studioRoleChat"), onClick: () => { ctx.state.studioRole = "chat"; ctx.refreshView(); } }),
    el("button", { class: ctx.state.studioRole === "coding" ? "seg-btn is-active" : "seg-btn", type: "button", text: t("studioRoleCoding"), onClick: () => { ctx.state.studioRole = "coding"; ctx.refreshView(); } }),
  ]);

  // L-8 + L-4: Preserve typed draft across Chat <-> Coding toggle and SSE refreshes
  const promptInput = el("textarea", {
    class: "textarea",
    value: ctx.state.studioDraft || "",
    placeholder: t("studioPromptPlaceholder"),
    onInput: (e) => { ctx.state.studioDraft = e.target.value; },
  });
  const dry = dryRunControl(ctx.state.studioDryRun !== false, (v) => { ctx.state.studioDryRun = v; });

  root.appendChild(el("div", { class: "section-bar", id: "studio-coding-bar" }, [
    el("div", { class: "form-row" }, [roleSeg, modeSel, thinkingSel]),
    el("div", { class: "form-row" }, [
      el("button", { class: "btn btn-sm", type: "button", text: t("studioBotConfig"), onClick: () => ctx.openBotConfigDrawer() }),
      el("button", { class: "btn btn-sm", type: "button", text: t("studioCreateBot"), onClick: () => ctx.openCreateBotDrawer() }),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("studioResetChat"),
        onClick: async () => {
          if (!botSlug) return;
          try {
            await ctx.api("POST", `/api/ui/bots/${encodeURIComponent(botSlug)}/reset-chat`, {});
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
  ]));

  const streamNodes = [];
  for (const tk of tasks) {
    streamNodes.push(el("article", { class: "msg-row", dataset: { role: "user" } }, [
      el("div", { class: "msg-meta" }, [el("span", { text: `owner -> @${tk.bot_slug}` }), createStateChip(tk.state)]),
      el("p", { class: "msg-body", text: tk.prompt || tk.title || "" }),
    ]));
    if (tk.result_summary || tk.response_text) {
      streamNodes.push(el("article", { class: "msg-row", dataset: { role: "assistant" } }, [
        el("div", { class: "msg-meta" }, [el("span", { text: `@${tk.bot_slug}` }), el("span", { text: formatShortTime(tk.updated_at) })]),
        el("p", { class: "msg-body", text: tk.result_summary || tk.response_text }),
      ]));
    }
  }
  if (previewVisual) {
    const frame = createVisualIframe(previewVisual, ctx.state.theme, false);
    streamNodes.push(el("article", { class: "bracket-card" }, [
      el("div", { class: "panel-head" }, [
        el("div", { class: "form-row" }, [
          el("span", { class: "tag mono", text: `::jeo-visual{file=${previewVisual.file}}` }),
          el("span", { class: "muted mono", text: `sandbox="" · ${previewVisual.bytes || 0}B` }),
        ]),
        el("button", { class: "btn btn-sm", type: "button", text: t("visualExpand"), onClick: () => ctx.expandVisual(previewVisual) }),
      ]),
      frame,
    ]));
  }
  if (streamNodes.length === 0) {
    streamNodes.push(el("p", { class: "muted", text: t("emptyNone") }));
  }

  root.appendChild(el("div", { class: "split-workbench" }, [
    el("section", { class: "panel-card view-stack" }, [
      el("div", { class: "chat-stream" }, streamNodes),
      promptInput,
      el("div", { class: "section-bar" }, [
        dry.label,
        el("button", {
          class: "btn btn-primary btn-sm",
          type: "button",
          text: t("studioSend"),
          onClick: async () => {
            if (!botSlug) return;
            const modeVal = modeSel.value;
            // L-8: Always forward selected role ("chat" | "coding") with the task
            const payload = { bot: botSlug, prompt: promptInput.value, role: ctx.state.studioRole, dry_run: dry.chk.checked };
            if (modeVal !== "auto") payload.mode = modeVal;
            if (thinkingSel.value !== "auto") payload.thinking = thinkingSel.value;
            try {
              await ctx.api("POST", "/api/ui/tasks", payload);
              ctx.state.studioDraft = "";
              promptInput.value = "";
              showToast(t("actionOk"), "verified");
              await ctx.reloadState();
              ctx.refreshView();
            } catch (e) { showToast(e.message, "deny"); }
          },
        }),
      ]),
    ]),
    el("aside", { class: "panel-card view-stack" }, [
      el("div", { class: "panel-head" }, [
        el("h3", { class: "panel-title", text: t("studioHomeChats") }),
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("studioNewHomeChat"),
          onClick: async () => {
            if (!botSlug) return;
            try {
              await ctx.api("POST", "/api/ui/home-chats/new", { bot_slug: botSlug, person: "owner", title: "Owner thread" });
              showToast(t("actionOk"), "verified");
              ctx.refreshView();
            } catch (e) { showToast(e.message, "deny"); }
          },
        }),
      ]),
      createEnforcementBadge(true, t("studioOwnerOnly")),
      createDataTable([
        { label: t("studioChatCol"), render: (r) => el("span", { text: r.title || r.id }) },
        { label: t("studioPersonCol"), render: (r) => el("span", { class: "tag mono", text: r.person || "owner" }) },
      ], (chatsRes && chatsRes.chats) || []),
    ]),
  ]));
}

async function renderSessionsSub(root, ctx) {
  const data = ctx.state.selectedBot
    ? await fetchOrBanner(ctx, `/api/ui/sessions?bot=${encodeURIComponent(ctx.state.selectedBot)}`, root)
    : { sessions: [] };
  const sessions = (data && data.sessions) || [];
  const startBtn = el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("sessionStart"),
    onClick: () => {
      const prompt = el("input", { class: "input", placeholder: t("studioInitialPromptPlaceholder") });
      const rule = el("input", { class: "input mono", placeholder: t("studioPinnedRulePlaceholder") });
      const dry = dryRunControl(false);
      ctx.openInspector(t("sessionStart"), [
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("promptLabel") }), prompt]),
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("studioPinnedRuleLabel") }), rule]),
        dry.label,
      ], [el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("create"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/sessions/start", { bot: ctx.state.selectedBot, prompt: prompt.value, pinned_rule: rule.value, dry_run: dry.chk.checked });
            showToast(t("actionOk"), "verified");
            ctx.closeInspector();
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      })]);
    },
  });
  root.appendChild(el("div", { class: "section-bar" }, [el("h3", { class: "panel-title", text: t("studioSessionsTitle") }), startBtn]));
  root.appendChild(createDataTable([
    { label: t("studioSessionCol"), render: (r) => el("span", { class: "mono", text: shortDigest(r.id || r.session_id) }) },
    { label: t("providerLabel"), render: (r) => el("span", { class: "mono", text: `${r.provider || "auto"} / ${r.model || "—"}` }) },
    { label: t("stateLabel"), render: (r) => createStateChip(r.state || "active", `t${r.turn_count || 0}`) },
    { label: t("studioNativeIdCol"), render: (r) => el("span", { class: "mono muted", text: shortDigest(r.native_session_id) }) },
    {
      label: t("opsLabel"),
      // L-9: Fixed `aria-label` (was invalid `arialabel`)
      render: (r) => el("button", {
        class: "btn btn-sm btn-icon btn-ghost",
        type: "button",
        "aria-label": t("actionsLabel"),
        onClick: (e) => {
          e.stopPropagation();
          const sid = r.id || r.session_id;
          openContextMenu([
            {
              label: t("sessionSend"),
              onClick: () => {
                const promptIn = el("textarea", { class: "textarea", placeholder: t("studioPromptPlaceholder") });
                const dry = dryRunControl(false);
                ctx.openInspector(`${t("sessionSend")} · ${shortDigest(sid)}`, [promptIn, dry.label], [
                  el("button", {
                    class: "btn btn-sm btn-primary",
                    type: "button",
                    text: t("studioSend"),
                    onClick: async () => {
                      try {
                        await ctx.api("POST", "/api/ui/sessions/send", { session_id: sid, prompt: promptIn.value, dry_run: dry.chk.checked });
                        showToast(t("actionOk"), "verified");
                        ctx.closeInspector();
                        ctx.refreshView();
                      } catch (err) { showToast(err.message, "deny"); }
                    },
                  }),
                ]);
              },
            },
            {
              label: t("sessionFork"),
              onClick: () => {
                const dry = dryRunControl(false);
                ctx.openInspector(`${t("sessionFork")} · ${shortDigest(sid)}`, [dry.label], [
                  el("button", {
                    class: "btn btn-sm btn-primary",
                    type: "button",
                    text: t("sessionFork"),
                    onClick: async () => {
                      try {
                        await ctx.api("POST", "/api/ui/sessions/fork", { session_id: sid, dry_run: dry.chk.checked });
                        showToast(t("actionOk"), "verified");
                        ctx.closeInspector();
                        ctx.refreshView();
                      } catch (err) { showToast(err.message, "deny"); }
                    },
                  }),
                ]);
              },
            },
            { label: t("sessionCompact"), onClick: async () => { try { await ctx.api("POST", "/api/ui/sessions/compact", { session_id: sid, keep: 4 }); ctx.refreshView(); } catch (err) { showToast(err.message, "deny"); } } },
            { label: t("sessionResume"), onClick: async () => { try { await ctx.api("POST", "/api/ui/sessions/resume", { session_id: sid }); ctx.refreshView(); } catch (err) { showToast(err.message, "deny"); } } },
            "divider",
            { label: t("sessionStop"), danger: true, onClick: async () => { try { await ctx.api("POST", "/api/ui/sessions/stop", { session_id: sid }); ctx.refreshView(); } catch (err) { showToast(err.message, "deny"); } } },
          ]);
        },
      }, [createIcon("kebab", "ico-sm")]),
    },
  ], sessions, null, createQuickStartCard({
    icon: "session",
    title: t("qsSessionsTitle"),
    desc: t("qsSessionsDesc"),
    steps: [t("qsSessionsStep1"), t("qsSessionsStep2"), t("qsSessionsStep3")],
    ctaLabel: t("sessionStart"),
    onCta: () => startBtn.click(),
    cliCmd: "jeo-bot session start --bot secretary",
  })));
}

async function openRoomTranscript(ctx, roomId, roomName) {
  try {
    const det = await ctx.api("GET", `/api/ui/rooms?room=${encodeURIComponent(roomId)}`);
    const d = det.detail || {};
    const messages = d.messages || [];
    const handoffs = d.handoffs || [];
    ctx.openInspector(`${t("roomTranscriptTitle")} · ${roomName || roomId}`, [
      el("div", { class: "field-label", text: `${t("roomMessagesLabel")} (${messages.length})` }),
      messages.length
        ? el("div", { class: "chat-stream" }, messages.map((m) =>
          el("article", { class: "msg-row" }, [
            el("div", { class: "msg-meta" }, [el("span", { text: `${m.sender || m.author || "—"}` }), el("span", { text: formatShortTime(m.created_at) })]),
            el("p", { class: "msg-body", text: m.body || m.text || "" }),
          ])
        ))
        : el("p", { class: "muted", text: t("emptyNone") }),
      el("div", { class: "field-label", text: `${t("roomHandoffsLabel")} (${handoffs.length})` }),
      el("pre", { class: "code-block", text: JSON.stringify(handoffs, null, 2) }),
    ]);
  } catch (err) { showToast(err.message, "deny"); }
}

async function renderRoomsSub(root, ctx) {
  const data = await fetchOrBanner(ctx, "/api/ui/rooms", root);
  if (!data) return;
  const rooms = data.rooms || [];
  const createBtn = el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("roomCreate"),
    onClick: () => {
      const name = el("input", { class: "input", placeholder: "triage-room" });
      const members = el("input", { class: "input mono", value: ctx.state.selectedBot || "secretary" });
      const hops = el("input", { class: "input mono", type: "number", value: "4" });
      const turns = el("input", { class: "input mono", type: "number", value: "12" });
      ctx.openInspector(t("roomCreate"), [
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("nameLabel") }), name]),
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("roomMembers") }), members]),
        el("div", { class: "form-grid" }, [
          el("div", { class: "field" }, [el("label", { class: "field-label", text: t("roomMaxHops") }), hops]),
          el("div", { class: "field" }, [el("label", { class: "field-label", text: t("roomMaxTurns") }), turns]),
        ]),
      ], [el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("create"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/rooms/create", {
              name: name.value,
              members: members.value.split(",").map((s) => s.trim()).filter(Boolean),
              max_hops: Number(hops.value) || 4,
              max_turns: Number(turns.value) || 12,
            });
            showToast(t("saveOk"), "verified");
            ctx.closeInspector();
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      })]);
    },
  });
  root.appendChild(el("div", { class: "section-bar" }, [el("h3", { class: "panel-title", text: t("roomsTitle") }), createBtn]));
  root.appendChild(createDataTable([
    { label: t("idLabel"), render: (r) => el("span", { class: "mono", text: r.id }) },
    { label: t("nameLabel"), key: "name" },
    { label: t("roomMembers"), render: (r) => el("span", { class: "mono", text: (r.members || []).join(", ") }) },
    { label: t("roomFenceCol"), render: (r) => el("span", { class: "mono", text: `seq≤${r.stopped_through_seq || 0} · h${r.max_hops}/t${r.max_turns}` }) },
    {
      label: t("opsLabel"),
      render: (r) => el("div", { class: "cell-actions" }, [
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("transcript"),
          onClick: (e) => { e.stopPropagation(); openRoomTranscript(ctx, r.id, r.name); },
        }),
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("roomPost"),
          onClick: (e) => {
            e.stopPropagation();
            const txtIn = el("textarea", { class: "textarea", placeholder: "@secretary summarize status" });
            const dry = dryRunControl(false);
            ctx.openInspector(`${t("roomPost")} · ${r.name}`, [txtIn, dry.label], [el("button", {
              class: "btn btn-sm btn-primary",
              type: "button",
              text: t("studioSend"),
              onClick: async () => {
                try {
                  await ctx.api("POST", "/api/ui/rooms/post", { room_id: r.id, text: txtIn.value, dry_run: dry.chk.checked });
                  showToast(t("actionOk"), "verified");
                  ctx.closeInspector();
                  ctx.refreshView();
                } catch (err) { showToast(err.message, "deny"); }
              },
            })]);
          },
        }),
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("roomMembers"),
          onClick: (e) => {
            e.stopPropagation();
            const addIn = el("input", { class: "input mono", placeholder: "slug1,slug2" });
            const rmIn = el("input", { class: "input mono", placeholder: "slug3" });
            ctx.openInspector(`${t("roomMembers")} · ${r.name}`, [
              el("div", { class: "field" }, [el("label", { class: "field-label", text: t("roomAddMembersLabel") }), addIn]),
              el("div", { class: "field" }, [el("label", { class: "field-label", text: t("roomRemoveMembersLabel") }), rmIn]),
            ], [el("button", {
              class: "btn btn-sm btn-primary",
              type: "button",
              text: t("apply"),
              onClick: async () => {
                try {
                  await ctx.api("POST", "/api/ui/rooms/members", {
                    room_id: r.id,
                    add: addIn.value.split(",").map((s) => s.trim()).filter(Boolean),
                    remove: rmIn.value.split(",").map((s) => s.trim()).filter(Boolean),
                  });
                  showToast(t("saveOk"), "verified");
                  ctx.closeInspector();
                  ctx.refreshView();
                } catch (err) { showToast(err.message, "deny"); }
              },
            })]);
          },
        }),
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("roomStop"),
          onClick: async (e) => {
            e.stopPropagation();
            try {
              await ctx.api("POST", "/api/ui/rooms/stop", { room_id: r.id });
              showToast(t("actionOk"), "verified");
              ctx.refreshView();
            } catch (err) { showToast(err.message, "deny"); }
          },
        }),
      ]),
    },
  ], rooms, (r) => openRoomTranscript(ctx, r.id, r.name), createQuickStartCard({
    icon: "studio",
    title: t("qsRoomsTitle"),
    desc: t("qsRoomsDesc"),
    steps: [t("qsRoomsStep1"), t("qsRoomsStep2"), t("qsRoomsStep3")],
    ctaLabel: t("roomCreate"),
    onCta: () => createBtn.click(),
    cliCmd: "jeo-bot room create triage --members secretary",
  })));
}

async function renderVisualsSub(root, ctx) {
  const botSlug = ctx.state.selectedBot || "secretary";
  const fileIn = el("input", {
    class: "input mono",
    value: ctx.state.visualFileDraft || "overview.html",
    onInput: (e) => { ctx.state.visualFileDraft = e.target.value; },
  });
  const htmlIn = el("textarea", {
    class: "textarea",
    value: ctx.state.visualHtmlDraft ?? "<h3>Foundry Metrics</h3><p>Sandboxed visual inheriting active theme tokens.</p>",
    onInput: (e) => { ctx.state.visualHtmlDraft = e.target.value; },
  });
  const previewWrap = el("div", { class: "view-stack" });

  // M-10 + L-4: Use valid Slack card block type "text" and preserve draft across SSE refreshes
  const slackIn = el("textarea", {
    class: "textarea",
    value: ctx.state.slackCardDraft ?? JSON.stringify({ title: "Deploy Ready", subtitle: "Wave 4.5B", blocks: [{ type: "text", text: "All 10 gates green." }] }, null, 2),
    onInput: (e) => { ctx.state.slackCardDraft = e.target.value; },
  });
  const slackOut = el("div");

  root.appendChild(el("div", { class: "split-2" }, [
    el("section", { class: "panel-card view-stack" }, [
      el("h3", { class: "panel-title", text: t("visualsTitle") }),
      el("p", { class: "field-hint", text: t("visualThemeBridgeNote") }),
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("visualFileLabel") }), fileIn]),
      htmlIn,
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("visualSave"),
        onClick: async () => {
          try {
            const vis = await ctx.api("POST", "/api/ui/visuals/save", { bot_slug: botSlug, file: fileIn.value, html: htmlIn.value });
            clearEl(previewWrap);
            previewWrap.appendChild(createVisualIframe(vis, ctx.state.theme, false));
            showToast(t("saveOk"), "verified");
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
      previewWrap,
    ]),
    el("section", { class: "panel-card view-stack" }, [
      el("h3", { class: "panel-title", text: t("slackValidatorTitle") }),
      slackIn,
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("slackValidate"),
        onClick: async () => {
          try {
            const parsed = JSON.parse(slackIn.value);
            const res = await ctx.api("POST", "/api/ui/slack-cards/validate", { card: parsed });
            clearEl(slackOut);
            slackOut.appendChild(createStateChip(res.valid ? "valid" : "denied", `${(res.issues || []).length}`));
            if (res.issues && res.issues.length) {
              slackOut.appendChild(el("pre", { class: "code-block", text: JSON.stringify(res.issues, null, 2) }));
            }
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
      slackOut,
    ]),
  ]));
}

// ---------- Domain 3: Orchestrator ----------
export async function renderOrchestratorDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "runs", label: t("subRuns") },
    { id: "mail", label: t("subMail") },
    { id: "worktrees", label: t("subWorktrees") },
    { id: "tasks", label: t("subTasks") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "mail") return renderMailSub(root, ctx);
  if (sub === "worktrees") return renderWorktreesSub(root, ctx);
  if (sub === "tasks") return renderTasksSub(root, ctx);

  const [runsRes, workersRes, wtsRes] = await Promise.all([
    fetchOrBanner(ctx, "/v1/orchestration/runs", root),
    fetchOrBanner(ctx, "/v1/orchestration/workers", root),
    ctx.api("GET", "/v1/worktrees").catch(() => ({ worktrees: [] })),
  ]);
  const runs = (runsRes && runsRes.runs) || [];
  const workers = (workersRes && workersRes.workers) || [];
  const managedWts = ((wtsRes && wtsRes.worktrees) || []).filter((w) => w && w.managed && w.managed.id);

  root.appendChild(kpiStrip([
    { label: t("orchRunsKpi"), value: runs.length },
    { label: t("orchWorkersKpi"), value: workers.length, tone: workers.length ? "rust" : "neutral" },
    { label: t("orchDepthGauge"), value: "max 4" },
    { label: t("orchCircuitKpi"), value: "3 fails" },
  ]));

  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("orchWorkersTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("orchNewRun"),
        onClick: () => {
          const objIn = el("input", { class: "input", placeholder: t("objectiveLabel") });
          ctx.openInspector(t("orchNewRun"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("objectiveLabel") }), objIn]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("create"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/v1/orchestration/runs", { objective: objIn.value, bot: ctx.state.selectedBot || undefined });
                showToast(t("saveOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("orchStartWorker"),
        onClick: () => {
          const cmdIn = el("input", { class: "input mono", placeholder: "echo ok" });
          const wtSel = el("select", { class: "select" }, [
            ...managedWts.map((w) => el("option", { value: w.managed.id, text: `${w.managed.name || w.managed.id} (${w.managed.id})` })),
            el("option", { value: "__path__", text: t("orchExplicitPathOpt") }),
          ]);
          const wtPathIn = el("input", { class: "input mono", placeholder: "/abs/path/to/worktree" });
          const wtPathField = el("div", { class: "field" }, [
            el("label", { class: "field-label", text: t("orchWorktreePathLabel") }),
            wtPathIn,
          ]);
          const syncWtMode = () => { wtPathField.hidden = wtSel.value !== "__path__"; };
          wtSel.addEventListener("change", syncWtMode);
          if (managedWts.length === 0) wtSel.value = "__path__";
          syncWtMode();
          const runIn = el("input", { class: "input mono", value: (runs[0] && runs[0].id) || "", placeholder: "run_id" });
          const prIn = el("textarea", { class: "textarea", placeholder: t("promptLabel") });
          const dry = dryRunControl(true);
          ctx.openInspector(t("orchStartWorker"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("commandLabel") }), cmdIn]),
            el("div", { class: "field" }, [
              el("label", { class: "field-label", text: t("orchWorktreeCol") }),
              wtSel,
              managedWts.length === 0 ? el("span", { class: "field-hint", text: t("orchNoManagedWtHint") }) : null,
            ]),
            wtPathField,
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("orchRunsKpi") }), runIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("promptLabel") }), prIn]),
            dry.label,
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("orchStartWorker"),
            onClick: async () => {
              try {
                const body = {
                  bot: ctx.state.selectedBot || "secretary",
                  command: cmdIn.value.trim() || undefined,
                  run_id: runIn.value.trim() || undefined,
                  prompt: prIn.value.trim() || undefined,
                  dry_run: dry.chk.checked,
                };
                if (wtSel.value && wtSel.value !== "__path__") body.worktree_id = wtSel.value;
                else body.worktree_path = wtPathIn.value.trim() || undefined;
                await ctx.api("POST", "/v1/orchestration/workers/start", body);
                showToast(t("actionOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
    ]),
  ]));

  const dagNodes = workers.length > 0
    ? workers.slice(0, 6).flatMap((w, i) => {
      const n = el("div", { class: "dag-node" }, [
        el("span", { class: "mono muted", text: w.role || `worker-${i + 1}` }),
        el("strong", { class: "mono", text: shortDigest(w.id || w.dispatch_id) }),
        createLivenessBadge(w.liveness || w.verdict || w.state),
      ]);
      return i === 0 ? [n] : [el("span", { class: "dag-arrow", text: "→" }), n];
    })
    : [];

  if (dagNodes.length > 0) {
    root.appendChild(el("section", { class: "bracket-card" }, [
      el("div", { class: "panel-head" }, [el("h3", { class: "panel-title", text: t("orchRunsTitle") })]),
      el("div", { class: "dag-row" }, dagNodes),
    ]));
  }

  root.appendChild(createDataTable([
    { label: t("orchDispatchCol"), render: (r) => el("span", { class: "mono", text: shortDigest(r.id || r.dispatch_id) }) },
    { label: t("orchBotRoleCol"), render: (r) => el("span", { class: "mono", text: `${r.bot_slug || "—"} (${r.role || "worker"})` }) },
    { label: t("orchLivenessCol"), render: (r) => createLivenessBadge(r.liveness || r.verdict || r.state) },
    { label: t("orchDepthCol"), render: (r) => el("span", { class: "mono", text: `${r.depth ?? 0}/4` }) },
    { label: t("orchWorktreeCol"), render: (r) => el("span", { class: "mono muted", text: r.worktree_name || r.worktree_path || "—" }) },
    {
      label: t("opsLabel"),
      render: (r) => el("button", {
        class: "btn btn-sm btn-danger",
        type: "button",
        text: t("stop"),
        onClick: async (e) => {
          e.stopPropagation();
          try {
            await ctx.api("POST", `/v1/orchestration/workers/${encodeURIComponent(r.id || r.dispatch_id)}/stop`, {});
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (err) { showToast(err.message, "deny"); }
        },
      }),
    },
  ], workers, (r) => ctx.openInspector(shortDigest(r.id || r.dispatch_id), [
    createLivenessBadge(r.liveness || r.verdict || r.state),
    el("p", { class: "field-hint", text: t("livenessTip") }),
    kv([
      ["id", r.id || r.dispatch_id || "—"],
      ["bot", r.bot_slug || "—"],
      ["state", r.state || "—"],
      ["depth", `${r.depth ?? 0}/4`],
      ["worktree", r.worktree_path || "—"],
      ["heartbeat", formatShortTime(r.last_heartbeat_at || r.updated_at)],
    ]),
  ]), createQuickStartCard({
    icon: "orchestrator",
    title: t("qsOrchTitle"),
    desc: t("qsOrchDesc"),
    steps: [t("qsOrchStep1"), t("qsOrchStep2"), t("qsOrchStep3")],
    ctaLabel: t("subWorktrees"),
    onCta: () => ctx.setSubView("worktrees"),
    cliCmd: "jeo-bot orch worker-list",
  })));
}

async function renderMailSub(root, ctx) {
  const data = await fetchOrBanner(ctx, "/v1/orchestration/mail", root);
  if (!data) return;
  const msgs = data.messages || data.mail || [];
  const composeBtn = el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("orchComposeMail"),
    onClick: () => {
      const to = el("input", { class: "input mono", placeholder: "@all | @idle | bot:secretary" });
      const subj = el("input", { class: "input", placeholder: t("subjectLabel") });
      const prio = el("select", { class: "select" }, ["normal", "high", "urgent", "low"].map((p) => el("option", { value: p, text: p })));
      const kind = el("select", { class: "select" }, ["status", "question", "handoff", "worker_done", "escalation", "decision", "reply", "cancel", "heartbeat"].map((k) => el("option", { value: k, text: k })));
      const text = el("textarea", { class: "textarea" });
      ctx.openInspector(t("orchComposeMail"), [
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("toLabel") }), to]),
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("subjectLabel") }), subj]),
        el("div", { class: "form-grid" }, [
          el("div", { class: "field" }, [el("label", { class: "field-label", text: t("kindLabel") }), kind]),
          el("div", { class: "field" }, [el("label", { class: "field-label", text: t("priorityLabel") }), prio]),
        ]),
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("bodyLabel") }), text]),
      ], [el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("orchSendMail"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/v1/orchestration/mail/send", {
              to: to.value,
              subject: subj.value || undefined,
              kind: kind.value,
              priority: prio.value,
              body: text.value,
            });
            showToast(t("actionOk"), "verified");
            ctx.closeInspector();
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      })]);
    },
  });
  root.appendChild(el("div", { class: "section-bar" }, [el("h3", { class: "panel-title", text: t("orchMailTitle") }), composeBtn]));
  root.appendChild(createDataTable([
    { label: t("kindLabel"), render: (r) => el("span", { class: "tag mono", text: r.kind || "status" }) },
    // M-6: Read `from_addr` / `to_addr`
    { label: t("fromToLabel"), render: (r) => el("span", { class: "mono", text: `${r.from_addr || r.sender || "—"} → ${r.to_addr || r.recipient || "—"}` }) },
    { label: t("subjectLabel"), render: (r) => el("span", { text: r.subject || "—" }) },
    { label: t("priorityLabel"), render: (r) => createStateChip(r.priority || "normal") },
    { label: t("summaryLabel"), render: (r) => el("span", { text: (r.body || r.summary || "").slice(0, 80) }) },
    {
      label: t("opsLabel"),
      render: (r) => el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("reply"),
        onClick: (e) => {
          e.stopPropagation();
          const bodyIn = el("textarea", { class: "textarea" });
          const prio = el("select", { class: "select" }, ["normal", "high", "urgent", "low"].map((p) => el("option", { value: p, text: p })));
          ctx.openInspector(`${t("orchReplyMail")} #${r.id}`, [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("priorityLabel") }), prio]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("bodyLabel") }), bodyIn]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("orchSendMail"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/v1/orchestration/mail/reply", { reply_to_id: r.id, body: bodyIn.value, priority: prio.value });
                showToast(t("actionOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          })]);
        },
      }),
    },
  ], msgs));
}

async function renderWorktreesSub(root, ctx) {
  const data = await fetchOrBanner(ctx, "/v1/worktrees", root);
  if (!data) return;
  const wts = data.worktrees || [];
  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("orchWorktreesTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("orchNewWorktree"),
        onClick: () => {
          const nameIn = el("input", { class: "input mono", placeholder: "feat-task" });
          const repoIn = el("input", { class: "input mono", placeholder: "/abs/path/to/repo" });
          const branchIn = el("input", { class: "input mono", placeholder: "feat/branch" });
          ctx.openInspector(t("orchNewWorktree"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("nameLabel") }), nameIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("repoLabel") }), repoIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("branchLabel") }), branchIn]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("create"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/v1/worktrees", {
                  name: nameIn.value.trim(),
                  repo: repoIn.value.trim(),
                  branch: branchIn.value.trim() || undefined,
                  bot: ctx.state.selectedBot || undefined,
                });
                showToast(t("saveOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("orchPrune"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/v1/worktrees/prune", {});
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
  ]));
  root.appendChild(createDataTable([
    { label: t("nameLabel"), render: (r) => el("span", { class: "mono", text: (r.managed && r.managed.name) || r.name || "—" }) },
    { label: t("idLabel"), render: (r) => el("span", { class: "mono muted", text: (r.managed && r.managed.id) || r.id || "—" }) },
    { label: t("branchLabel"), render: (r) => el("span", { class: "mono", text: r.branch || (r.managed && r.managed.branch) || "—" }) },
    { label: t("orchDirtyCol"), render: (r) => createStateChip(r.dirty ? "stale" : "verified", r.dirty ? t("orchDirtyLabel") : t("orchCleanLabel")) },
    { label: t("pathLabel"), render: (r) => el("span", { class: "mono muted", text: r.path || (r.managed && r.managed.worktree_path) || r.worktree_path || "—" }) },
    {
      label: t("opsLabel"),
      render: (r) => {
        const managedId = (r.managed && r.managed.id) || r.id || "";
        const managedName = (r.managed && r.managed.name) || r.name || "";
        if (!managedId) {
          return el("span", { class: "muted mono", text: "—" });
        }
        return el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("remove"),
          onClick: (e) => {
            e.stopPropagation();
            const delBranchChk = el("input", { type: "checkbox" });
            const forceChk = el("input", { type: "checkbox" });
            ctx.openInspector(`${t("remove")} · ${managedName || managedId}`, [
              el("p", { text: t("orchConfirmRemoveWt") }),
              el("label", { class: "form-row" }, [forceChk, el("span", { class: "field-hint", text: t("forceLabel") })]),
              el("label", { class: "form-row" }, [delBranchChk, el("span", { class: "field-hint", text: t("orchDeleteBranchLabel") })]),
            ], [el("button", {
              class: "btn btn-sm btn-danger",
              type: "button",
              text: t("remove"),
              onClick: async () => {
                try {
                  await ctx.api("POST", `/v1/worktrees/${encodeURIComponent(managedId)}/rm`, { force: forceChk.checked, delete_branch: delBranchChk.checked });
                  showToast(t("actionOk"), "verified");
                  ctx.closeInspector();
                  ctx.refreshView();
                } catch (err) { showToast(err.message, "deny"); }
              },
            })]);
          },
        });
      },
    },
  ], wts));
}

async function renderTasksSub(root, ctx) {
  const tasks = ctx.state.tasks || [];
  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("orchTasksTitle") }),
    el("button", {
      class: "btn btn-sm btn-primary",
      type: "button",
      text: t("orchSubmitTask"),
      onClick: () => {
        const promptIn = el("textarea", { class: "textarea", placeholder: t("studioPromptPlaceholder") });
        const dry = dryRunControl(true);
        ctx.openInspector(t("orchSubmitTask"), [
          el("div", { class: "field" }, [el("label", { class: "field-label", text: t("promptLabel") }), promptIn]),
          dry.label,
        ], [el("button", {
          class: "btn btn-sm btn-primary",
          type: "button",
          text: t("orchSubmitTask"),
          onClick: async () => {
            try {
              await ctx.api("POST", "/api/ui/tasks", { bot: ctx.state.selectedBot, prompt: promptIn.value, dry_run: dry.chk.checked });
              showToast(t("actionOk"), "verified");
              ctx.closeInspector();
              await ctx.reloadState();
              ctx.refreshView();
            } catch (e) { showToast(e.message, "deny"); }
          },
        })]);
      },
    }),
  ]));
  const confirmTaskChoice = async (taskId, choiceIndex) => {
    try {
      await ctx.api("POST", `/api/ui/tasks/${encodeURIComponent(taskId)}/confirm`, { choice_index: choiceIndex });
      showToast(t("actionOk"), "verified");
      ctx.closeInspector();
      await ctx.reloadState();
      ctx.refreshView();
    } catch (err) { showToast(err.message, "deny"); }
  };
  root.appendChild(createDataTable([
    { label: t("idLabel"), render: (r) => el("span", { class: "mono", text: `#${r.id}` }) },
    { label: t("stateLabel"), render: (r) => createStateChip(r.state) },
    { label: t("botLabel"), render: (r) => el("span", { class: "mono", text: r.bot_slug || "—" }) },
    {
      label: t("promptLabel"),
      render: (r) => {
        const st = String(r.state || "").toLowerCase();
        const wrap = el("div", { class: "view-stack" }, [
          el("span", { text: (r.prompt || r.title || "").slice(0, 120) }),
        ]);
        if (st === "needs_confirm" && r.confirm_question) {
          wrap.appendChild(el("div", { class: "confirm-question-text" }, [
            el("strong", { text: `${t("orchConfirmQuestionLabel")}: ` }),
            el("span", { text: String(r.confirm_question) }),
          ]));
        }
        return wrap;
      },
    },
    { label: t("updatedLabel"), render: (r) => el("span", { class: "mono muted", text: formatShortTime(r.updated_at) }) },
    {
      label: t("opsLabel"),
      render: (r) => {
        const st = String(r.state || "").toLowerCase();
        const opts = Array.isArray(r.confirm_options) ? r.confirm_options : [];
        return el("div", { class: "cell-actions" }, [
          ...(st === "needs_confirm"
            ? (opts.length > 0
              ? opts.map((opt, idx) => el("button", {
                class: idx === 0 ? "btn btn-sm btn-primary" : "btn btn-sm",
                type: "button",
                text: String(opt),
                onClick: (e) => {
                  e.stopPropagation();
                  confirmTaskChoice(r.id, idx);
                },
              }))
              : [el("button", {
                class: "btn btn-sm btn-primary",
                type: "button",
                text: t("orchConfirmTask"),
                onClick: (e) => {
                  e.stopPropagation();
                  confirmTaskChoice(r.id, 0);
                },
              })])
            : []),
          !["done", "completed", "failed", "canceled", "cancelled"].includes(st) ? el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("cancel"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", `/api/ui/tasks/${encodeURIComponent(r.id)}/cancel`, { reason: "cancelled from ADE" });
                showToast(t("actionOk"), "verified");
                await ctx.reloadState();
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }) : null,
        ]);
      },
    },
  ], tasks, (r) => {
    const st = String(r.state || "").toLowerCase();
    const opts = Array.isArray(r.confirm_options) ? r.confirm_options : [];
    const body = [
      createStateChip(r.state),
      kv([
        ["id", `#${r.id}`],
        ["bot", r.bot_slug || "—"],
        ["updated_at", formatShortTime(r.updated_at)],
      ]),
      el("pre", { class: "code-block", text: r.prompt || r.title || "—" }),
    ];
    if (st === "needs_confirm" && r.confirm_question) {
      body.push(el("div", { class: "confirm-question-text" }, [
        el("strong", { text: `${t("orchConfirmQuestionLabel")}: ` }),
        el("span", { text: String(r.confirm_question) }),
      ]));
    }
    const footer = st === "needs_confirm"
      ? (opts.length > 0
        ? [el("span", { class: "field-hint", text: t("orchConfirmOptionsLabel") }), ...opts.map((opt, idx) => el("button", {
          class: idx === 0 ? "btn btn-sm btn-primary" : "btn btn-sm",
          type: "button",
          text: String(opt),
          onClick: () => confirmTaskChoice(r.id, idx),
        }))]
        : [el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("orchConfirmTask"), onClick: () => confirmTaskChoice(r.id, 0) })])
      : [];
    ctx.openInspector(`#${r.id}`, body, footer);
  }));
}

// ---------- Domain 4: Automations ----------
export async function renderAutomationsDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "schedules", label: t("subSchedules") },
    { id: "lookaround", label: t("subLookAround") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "lookaround") return renderLookAroundSub(root, ctx);

  const data = await fetchOrBanner(ctx, "/v1/automations", root);
  if (!data) return;
  const autos = data.automations || [];
  const tickDry = dryRunControl(Boolean(ctx.state.dryRuns && ctx.state.dryRuns.autoTick), (v) => { ctx.state.dryRuns.autoTick = v; });
  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("autoTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("autoNew"),
        onClick: () => {
          const nameIn = el("input", { class: "input", placeholder: "daily-triage" });
          const promptIn = el("textarea", { class: "textarea", placeholder: t("promptLabel") });
          const cronIn = el("input", { class: "input mono", placeholder: "0 9 * * *" });
          const everyIn = el("input", { class: "input mono", type: "number", placeholder: "3600000" });
          const onIn = el("input", { class: "input mono", placeholder: "github.pr.opened" });
          const onceChk = el("input", { type: "checkbox" });
          ctx.openInspector(t("autoNew"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("nameLabel") }), nameIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("promptLabel") }), promptIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("autoCronLabel") }), cronIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("autoEveryMsLabel") }), everyIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("autoOnSpecLabel") }), onIn]),
            el("label", { class: "form-row" }, [onceChk, el("span", { class: "field-hint", text: t("autoOnceLabel") })]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("create"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/v1/automations", {
                  bot: ctx.state.selectedBot || "secretary",
                  name: nameIn.value.trim(),
                  prompt: promptIn.value.trim(),
                  cron: cronIn.value.trim() || undefined,
                  every_ms: everyIn.value ? Number(everyIn.value) : undefined,
                  on: onIn.value.trim() || undefined,
                  once: onceChk.checked,
                });
                showToast(t("saveOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("autoWatchPr"),
        onClick: () => {
          const prIn = el("input", { class: "input mono", placeholder: "org/repo#42" });
          const forIn = el("input", { class: "input mono", placeholder: "merged | checks" });
          const promptIn = el("textarea", { class: "textarea", placeholder: t("promptLabel") });
          ctx.openInspector(t("autoWatchPr"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("autoPrLabel") }), prIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("autoConditionLabel") }), forIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("promptLabel") }), promptIn]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("create"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/v1/automations/watch-pr", {
                  bot: ctx.state.selectedBot || "secretary",
                  pr: prIn.value.trim(),
                  for: forIn.value.trim() || undefined,
                  prompt: promptIn.value.trim() || undefined,
                });
                showToast(t("saveOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("autoWatchWf"),
        onClick: () => {
          const runIn = el("input", { class: "input mono", placeholder: "run url or id" });
          const repoIn = el("input", { class: "input mono", placeholder: "org/repo" });
          const promptIn = el("textarea", { class: "textarea", placeholder: t("promptLabel") });
          ctx.openInspector(t("autoWatchWf"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("autoRunUrlLabel") }), runIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("autoRepoIdLabel") }), repoIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("promptLabel") }), promptIn]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("create"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/v1/automations/watch-workflow", {
                  bot: ctx.state.selectedBot || "secretary",
                  run_url: runIn.value.trim(),
                  repo_id: repoIn.value.trim() || undefined,
                  prompt: promptIn.value.trim() || undefined,
                });
                showToast(t("saveOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      tickDry.label,
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("autoTick"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/v1/automations/tick", { dry_run: tickDry.chk.checked });
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
  ]));

  root.appendChild(createDataTable([
    { label: t("nameLabel"), render: (r) => el("span", { class: "mono", text: r.name || r.id }) },
    { label: t("kindLabel"), render: (r) => el("span", { class: "tag mono", text: r.kind || r.trigger_kind || "cron" }) },
    // M-6 + L-5: Read `status`, `consecutive_failures`, and computed `next_run_at`
    { label: t("stateLabel"), render: (r) => createStateChip(r.status || r.state || "active", `f${r.consecutive_failures ?? r.failure_streak ?? 0}`) },
    { label: t("autoNextCol"), render: (r) => el("span", { class: "mono muted", text: formatShortTime(r.next_run_at || r.deadline_at) }) },
    {
      label: t("opsLabel"),
      render: (r) => {
        const isPaused = String(r.status || r.state || "").toLowerCase() === "paused";
        return el("div", { class: "cell-actions" }, [
          el("button", {
            class: "btn btn-sm",
            type: "button",
            text: isPaused ? t("resume") : t("pause"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", `/v1/automations/${encodeURIComponent(r.id)}/${isPaused ? "resume" : "pause"}`, {});
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("remove"),
            onClick: (e) => {
              e.stopPropagation();
              ctx.openConfirmModal(t("remove"), t("autoConfirmRemove"), false, async () => {
                await ctx.api("POST", `/v1/automations/${encodeURIComponent(r.id)}/remove`, {});
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              });
            },
          }),
        ]);
      },
    },
  ], autos, null, createQuickStartCard({
    icon: "automations",
    title: t("qsAutoTitle"),
    desc: t("qsAutoDesc"),
    steps: [t("qsAutoStep1"), t("qsAutoStep2"), t("qsAutoStep3")],
    ctaLabel: t("subLookAround"),
    onCta: () => ctx.setSubView("lookaround"),
    cliCmd: "jeo-bot automations list",
  })));

  // M-10: Event Ingest Simulator sends required `source` + `event`
  const evSource = el("input", { class: "input mono", value: "github" });
  const evEvent = el("input", { class: "input mono", value: "pr.opened" });
  const evPayload = el("textarea", { class: "textarea", value: JSON.stringify({ repo: "org/repo", pr: 42 }, null, 2) });
  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("autoEventSim") }),
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("autoSendEvent"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/v1/events/ingest", { source: evSource.value.trim(), event: evEvent.value.trim(), payload: JSON.parse(evPayload.value) });
            showToast(t("actionOk"), "verified");
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    el("div", { class: "form-grid" }, [
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("sourceLabel") }), evSource]),
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("eventLabel") }), evEvent]),
    ]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("payloadLabel") }), evPayload]),
  ]));
}

async function renderLookAroundSub(root, ctx) {
  const bot = ctx.state.selectedBot;
  const showAll = Boolean(ctx.state.sugShowAll);
  const [laRes, sugRes] = await Promise.all([
    bot ? fetchOrBanner(ctx, `/api/ui/look-around?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({ config: {} }),
    bot ? fetchOrBanner(ctx, `/api/ui/suggestions?bot=${encodeURIComponent(bot)}${showAll ? "&all=1" : ""}`, root) : Promise.resolve({ suggestions: [], total: 0 }),
  ]);
  const cfg = (laRes && laRes.config) || {};
  const sugs = (sugRes && sugRes.suggestions) || [];
  const onChk = el("input", { type: "checkbox", checked: Boolean(cfg.on) });
  const everySel = el("select", { class: "select select-sm" }, ["every-4h", "every-2h", "twice-daily", "mornings"].map((v) => {
    const o = el("option", { value: v, text: v });
    if (cfg.every === v) o.selected = true;
    return o;
  }));
  const focusIn = el("input", { class: "input", value: cfg.focus || "", placeholder: t("lookAroundFocusPlaceholder") });
  const dry = dryRunControl(Boolean(ctx.state.dryRuns && ctx.state.dryRuns.lookAround), (v) => { ctx.state.dryRuns.lookAround = v; });

  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("lookAroundTitle") }),
      createEnforcementBadge(true, t("lookAroundAllowlist")),
    ]),
    el("div", { class: "form-row-wrap" }, [
      onChk,
      el("label", { class: "field-label", text: t("lookAroundCadenceLabel") }),
      everySel,
      focusIn,
    ]),
    el("div", { class: "form-row-wrap" }, [
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("lookAroundSave"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/look-around/set", { bot_slug: bot, on: onChk.checked, every: everySel.value, focus: focusIn.value });
            showToast(t("saveOk"), "verified");
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
      dry.label,
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("lookAroundRun"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/look-around/run", { bot_slug: bot, dry_run: dry.chk.checked });
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
  ]));

  root.appendChild(el("section", { class: "panel-card" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: `${t("suggestionsTitle")} (${sugs.length}/${(sugRes && sugRes.total) || sugs.length})` }),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("sugShowAll"),
        onClick: () => { ctx.state.sugShowAll = !ctx.state.sugShowAll; ctx.refreshView(); },
      }),
    ]),
    createDataTable([
      { label: t("titleLabel"), key: "title" },
      { label: t("statusLabel"), render: (r) => createStateChip(r.status || "pending") },
      {
        label: t("opsLabel"),
        render: (r) => el("div", { class: "cell-actions" }, [
          el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("sugAccept"), onClick: async (e) => { e.stopPropagation(); try { await ctx.api("POST", "/api/ui/suggestions/accept", { id: r.id }); ctx.refreshView(); } catch (err) { showToast(err.message, "deny"); } } }),
          el("button", { class: "btn btn-sm", type: "button", text: t("sugDismiss"), onClick: async (e) => { e.stopPropagation(); try { await ctx.api("POST", "/api/ui/suggestions/dismiss", { id: r.id }); ctx.refreshView(); } catch (err) { showToast(err.message, "deny"); } } }),
        ]),
      },
    ], sugs),
  ]));
}

// ---------- Domain 5: Knowledge & Skills ----------
export async function renderKnowledgeDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "memory", label: t("subMemory") },
    { id: "kg", label: t("subKg") },
    { id: "skills", label: t("subSkills") },
    { id: "files", label: t("subFiles") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "kg") return renderKgSub(root, ctx);
  if (sub === "skills") return renderSkillsSub(root, ctx);
  if (sub === "files") return renderFilesSub(root, ctx);

  const bot = ctx.state.selectedBot;
  const [memRes, histRes, jRes, tidyRes] = await Promise.all([
    bot ? fetchOrBanner(ctx, `/api/ui/memory/md?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({ content: "" }),
    bot ? fetchOrBanner(ctx, `/api/ui/memory/history?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({ history: [] }),
    bot ? fetchOrBanner(ctx, `/api/ui/memory/journal?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({ journal: "" }),
    bot ? fetchOrBanner(ctx, `/api/ui/memory/tidy-up-config?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({ cadence: "night" }),
  ]);

  const forgetIn = el("input", { class: "input", placeholder: t("memoryForgetPlaceholder") });
  const recallIn = el("input", { class: "input", placeholder: t("memoryRecallPlaceholder") });
  const recallOut = el("div");
  const curCadence = (tidyRes && tidyRes.cadence) || "night";
  const cadenceSel = el("select", { class: "select select-sm" }, ["night", "week", "off"].map((c) => {
    const o = el("option", { value: c, text: c });
    if (c === curCadence) o.selected = true;
    return o;
  }));

  root.appendChild(el("div", { class: "alert-banner" }, [el("span", { text: t("memoryForgetWarn") })]));
  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("memoryTitle") }),
      el("div", { class: "form-row-wrap" }, [
        el("label", { class: "field-label", text: t("memoryTidyCadenceLabel") }),
        cadenceSel,
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("save"),
          onClick: async () => {
            if (!bot) return;
            try {
              await ctx.api("POST", "/api/ui/memory/tidy-up-config", { bot_slug: bot, cadence: cadenceSel.value });
              showToast(t("saveOk"), "verified");
            } catch (e) { showToast(e.message, "deny"); }
          },
        }),
        el("button", { class: "btn btn-sm", type: "button", text: t("memoryTidyDry"), onClick: async () => { if (!bot) return; try { await ctx.api("POST", "/api/ui/memory/tidy-up", { bot_slug: bot, dry_run: true }); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
        el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("memoryTidyApply"), onClick: async () => { if (!bot) return; try { await ctx.api("POST", "/api/ui/memory/tidy-up", { bot_slug: bot, dry_run: false }); showToast(t("actionOk"), "verified"); ctx.refreshView(); } catch (e) { showToast(e.message, "deny"); } } }),
      ]),
    ]),
    el("div", { class: "form-row" }, [
      recallIn,
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("memorySearchBtn"),
        onClick: async () => {
          if (!bot) return;
          try {
            const res = await ctx.api("GET", `/api/ui/memory/search?bot=${encodeURIComponent(bot)}&q=${encodeURIComponent(recallIn.value)}`);
            clearEl(recallOut);
            recallOut.appendChild(el("pre", { class: "code-block", text: JSON.stringify(res.hits || [], null, 2) }));
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    recallOut,
    el("div", { class: "form-row" }, [
      forgetIn,
      el("button", {
        class: "btn btn-sm btn-danger",
        type: "button",
        text: t("memoryForget"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/memory/forget", { bot_slug: bot, fact: forgetIn.value });
            forgetIn.value = "";
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    el("div", { class: "split-2" }, [
      el("div", { class: "field" }, [el("label", { class: "field-label", text: "MEMORY.md" }), el("pre", { class: "code-block editorial", text: (memRes && memRes.content) || "—" })]),
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("memoryJournal") }), el("pre", { class: "code-block editorial", text: (jRes && jRes.journal) || "—" })]),
    ]),
    createDataTable([
      { label: t("memoryOpCol"), render: (r) => el("span", { class: "tag mono", text: r.op || r.kind || "edit" }) },
      // M-6: Read `fact_text`
      { label: t("summaryLabel"), render: (r) => el("span", { text: r.fact_text || r.summary || r.detail || r.id }) },
      {
        label: t("memoryUndo"),
        render: (r) => r.undoable === false
          ? el("span", { class: "muted mono", text: "redacted" })
          : el("button", { class: "btn btn-sm", type: "button", text: t("memoryUndo"), onClick: async (e) => { e.stopPropagation(); try { await ctx.api("POST", "/api/ui/memory/undo", { bot_slug: bot, id: r.id }); ctx.refreshView(); } catch (err) { showToast(err.message, "deny"); } } }),
      },
    ], (histRes && histRes.history) || []),
  ]));
}

async function renderKgSub(root, ctx) {
  const bot = ctx.state.selectedBot;
  const [ontoRes, kgRes] = await Promise.all([
    bot ? fetchOrBanner(ctx, `/api/ui/evolve/ontology?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({}),
    bot ? fetchOrBanner(ctx, `/api/ui/kg/search?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({ stats: {}, turns: [], code_hits: [] }),
  ]);
  const stats = (kgRes && kgRes.stats) || {};
  const snapshots = (ontoRes && ontoRes.ontology && ontoRes.ontology.drift && ontoRes.ontology.drift.snapshots) || [];
  const qIn = el("input", { class: "input", placeholder: t("kgSearchPlaceholder") });
  const resultsWrap = el("div");
  const usedBytes = Number(stats.db_bytes || 0);
  const maxBytes = 256 * 1024 * 1024;
  ctx.state.kgBytesLabel = `${(usedBytes / (1024 * 1024)).toFixed(1)} MiB`;

  // M-5: Snapshot selector + send `{ version }` (positive integer) instead of `target_version`
  const snapSel = snapshots.length > 0
    ? el("select", { class: "select select-sm" }, snapshots.map((s) =>
      el("option", { value: String(s.version), text: `v${s.version} · ${s.label || ""} (${shortDigest(s.schema_hash)})` })
    ))
    : el("input", { class: "input mono", type: "number", min: "1", value: "1", "aria-label": t("kgSnapshotLabel") });

  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("kgTitle") }),
      el("div", { class: "form-row-wrap" }, [
        el("label", { class: "field-label", text: t("kgSnapshotLabel") }),
        snapSel,
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("kgRollback"),
          onClick: () => ctx.openConfirmModal(t("kgRollback"), t("kgRollbackDesc"), true, async (reason) => {
            await ctx.api("POST", "/api/ui/evolve/ontology/rollback", {
              bot,
              version: Number(snapSel.value),
              reason,
            });
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          }),
        }),
      ]),
    ]),
    el("div", { class: "field" }, [
      el("label", { class: "field-label", text: `${t("kgQuotaLabel")}: ${(usedBytes / (1024 * 1024)).toFixed(1)} / 256 MiB` }),
      createMeter(usedBytes, maxBytes, usedBytes > maxBytes * 0.85 ? "deny" : "verified"),
    ]),
    el("div", { class: "form-row" }, [
      qIn,
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("kgSearchBtn"),
        onClick: async () => {
          try {
            const res = await ctx.api("GET", `/api/ui/kg/search?bot=${encodeURIComponent(bot)}&q=${encodeURIComponent(qIn.value)}`);
            clearEl(resultsWrap);
            resultsWrap.appendChild(el("pre", { class: "code-block", text: JSON.stringify({ turns: res.turns || [], code_hits: res.code_hits || [] }, null, 2) }));
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    resultsWrap,
    el("pre", { class: "code-block", text: JSON.stringify(ontoRes || {}, null, 2).slice(0, 1200) }),
  ]));
}

async function renderSkillsSub(root, ctx) {
  const bot = ctx.state.selectedBot;
  const [skRes, stRes] = await Promise.all([
    bot ? fetchOrBanner(ctx, `/api/ui/evolve/skills?bot=${encodeURIComponent(bot)}`, root) : Promise.resolve({ skills: {} }),
    fetchOrBanner(ctx, `/api/ui/skills/standalone${bot ? `?bot=${encodeURIComponent(bot)}` : ""}`, root),
  ]);
  // H-3: `/api/ui/evolve/skills` returns `{ skills: { pending_confirm, quarantined, all_skills } }` (an object, never an array!)
  const skObj = (skRes && skRes.skills && !Array.isArray(skRes.skills)) ? skRes.skills : {};
  const pending = Array.isArray(skObj.pending_confirm) ? skObj.pending_confirm : [];
  const quarantined = Array.isArray(skObj.quarantined) ? skObj.quarantined : [];
  const allSkills = Array.isArray(skObj.all_skills) ? skObj.all_skills : (skRes && Array.isArray(skRes.skills) ? skRes.skills : []);
  const standalone = (stRes && stRes.skills) || [];

  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [el("h3", { class: "panel-title", text: t("skillsTitle") })]),
    pending.length > 0 ? el("div", { class: "view-stack" }, [
      el("h4", { class: "field-label", text: `${t("skillsPendingTitle")} (${pending.length})` }),
      createDataTable([
        { label: t("skillsSkillCol"), render: (c) => el("span", { class: "mono", text: (c.record && c.record.name) || "—" }) },
        { label: t("stateLabel"), render: (c) => createStateChip((c.record && c.record.state) || "needs_confirm") },
        { label: t("skillsEvalRubric"), render: (c) => el("span", { class: "mono", text: `${(c.eval && c.eval.rubric_score_bps) ?? "—"} bps` }) },
        { label: t("skillsD3Preserved"), render: (c) => el("span", { class: "mono", text: `${(c.eval && c.eval.d3_stage2_preserved_bps) ?? "—"} bps` }) },
        {
          label: t("opsLabel"),
          render: (c) => {
            const rec = c.record || {};
            return el("div", { class: "cell-actions" }, [
              el("button", {
                class: "btn btn-sm btn-primary",
                type: "button",
                text: t("skillsPromote"),
                onClick: async (e) => {
                  e.stopPropagation();
                  try {
                    await ctx.api("POST", "/api/ui/evolve/skills/decision", {
                      owner_confirmed: true,
                      bot,
                      skill: rec.name,
                      action: "approve",
                      expected_content_sha256: rec.content_sha256,
                    });
                    showToast(t("actionOk"), "verified");
                    ctx.refreshView();
                  } catch (err) { showToast(err.message, "deny"); }
                },
              }),
              el("button", {
                class: "btn btn-sm btn-danger",
                type: "button",
                text: t("skillsRetire"),
                onClick: async (e) => {
                  e.stopPropagation();
                  try {
                    await ctx.api("POST", "/api/ui/evolve/skills/decision", {
                      owner_confirmed: true,
                      bot,
                      skill: rec.name,
                      action: "reject",
                      expected_content_sha256: rec.content_sha256,
                    });
                    showToast(t("actionOk"), "verified");
                    ctx.refreshView();
                  } catch (err) { showToast(err.message, "deny"); }
                },
              }),
            ]);
          },
        },
      ], pending),
    ]) : null,
    quarantined.length > 0 ? el("div", { class: "view-stack" }, [
      el("h4", { class: "field-label", text: `${t("skillsQuarantinedTitle")} (${quarantined.length})` }),
      createDataTable([
        { label: t("skillsSkillCol"), render: (c) => el("span", { class: "mono", text: (c.record && c.record.name) || "—" }) },
        { label: t("stateLabel"), render: (c) => createStateChip("quarantined") },
        {
          label: t("opsLabel"),
          render: (c) => {
            const rec = c.record || {};
            return el("button", {
              class: "btn btn-sm",
              type: "button",
              text: t("skillsRestore"),
              onClick: async (e) => {
                e.stopPropagation();
                try {
                  await ctx.api("POST", "/api/ui/evolve/skills/restore", {
                    owner_confirmed: true,
                    bot,
                    batch_id: rec.quarantine_batch_id,
                    expected_content_sha256: rec.content_sha256,
                  });
                  showToast(t("actionOk"), "verified");
                  ctx.refreshView();
                } catch (err) { showToast(err.message, "deny"); }
              },
            });
          },
        },
      ], quarantined),
    ]) : null,
    el("h4", { class: "field-label", text: `${t("skillsAllTitle")} (${allSkills.length})` }),
    createDataTable([
      { label: t("skillsSkillCol"), render: (r) => el("span", { class: "mono", text: r.name || r.id }) },
      { label: t("stateLabel"), render: (r) => createStateChip(r.state || "observed") },
      { label: t("originLabel"), render: (r) => el("span", { class: "tag mono", text: r.origin || "—" }) },
      { label: "SHA", render: (r) => el("span", { class: "mono muted", text: shortDigest(r.content_sha256) }) },
    ], allSkills, null, createQuickStartCard({
      icon: "knowledge",
      title: t("qsSkillsTitle"),
      desc: t("qsSkillsDesc"),
      steps: [t("qsSkillsStep1"), t("qsSkillsStep2"), t("qsSkillsStep3")],
      ctaLabel: t("skillsSyncDry"),
      onCta: async () => { try { await ctx.api("POST", "/api/ui/skills/sync", { dry_run: true }); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } },
      cliCmd: "jeo-bot skills sync --dry-run",
    })),
  ]));

  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("skillsStandaloneTitle") }),
      el("div", { class: "form-row-wrap" }, [
        el("button", { class: "btn btn-sm", type: "button", text: t("skillsSyncDry"), onClick: async () => { try { await ctx.api("POST", "/api/ui/skills/sync", { dry_run: true }); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
        el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("skillsSyncApply"), onClick: async () => { try { await ctx.api("POST", "/api/ui/skills/sync", { dry_run: false }); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
        el("button", { class: "btn btn-sm btn-danger", type: "button", text: t("skillsUnsync"), onClick: async () => { try { await ctx.api("POST", "/api/ui/skills/unsync", {}); showToast(t("actionOk"), "verified"); ctx.refreshView(); } catch (e) { showToast(e.message, "deny"); } } }),
      ]),
    ]),
    createDataTable([
      { label: t("nameLabel"), render: (r) => el("span", { class: "mono", text: r.name || r.slug }) },
      { label: t("skillsToonBytes"), render: (r) => el("span", { class: "mono", text: `${r.toon_bytes ?? "—"} / 1536 B` }) },
      // M-6: Read `source` (not `origin`)
      { label: t("originLabel"), render: (r) => el("span", { class: "tag mono", text: r.source || "canonical" }) },
    ], standalone, async (r) => {
      try {
        const sname = r.name || r.slug;
        const det = await ctx.api("GET", `/api/ui/skills/standalone/get?name=${encodeURIComponent(sname)}`);
        ctx.openInspector(`${t("skillsSkillCol")} · ${sname}`, [
          el("div", { class: "field" }, [el("label", { class: "field-label", text: "SKILL.toon" }), el("pre", { class: "code-block mono", text: det.toon || "—" })]),
          el("div", { class: "field" }, [el("label", { class: "field-label", text: "SKILL.md" }), el("pre", { class: "code-block editorial", text: det.content || "—" })]),
        ]);
      } catch (e) { showToast(e.message, "deny"); }
    }),
  ]));
}

// ---------- Domain 6: Providers & JEV ----------
export async function renderProvidersDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "cli", label: t("subCliAgents") },
    { id: "api", label: t("subApiProviders") },
    { id: "router", label: t("subRouter") },
    { id: "jev", label: t("subJev") },
    { id: "proxy", label: t("subProxy") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "api") return renderApiProvidersSub(root, ctx);
  if (sub === "router") return renderRouterSub(root, ctx);
  if (sub === "jev") return renderJevSub(root, ctx);
  if (sub === "proxy") return renderProxySub(root, ctx);

  const [agRes, acRes] = await Promise.all([
    fetchOrBanner(ctx, "/api/ui/agents", root),
    fetchOrBanner(ctx, "/api/ui/accounts", root),
  ]);
  const agents = (agRes && (agRes.agents || (agRes.oauth_providers && agRes.oauth_providers.agents))) || [];
  // M-6: Read `managed_accounts` (not `accounts`)
  const accounts = (acRes && acRes.managed_accounts) || [];

  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("providersCliTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", { class: "btn btn-sm", type: "button", text: t("providersRefresh"), onClick: async () => { try { await ctx.api("POST", "/api/ui/agents/refresh", {}); showToast(t("actionOk"), "verified"); ctx.refreshView(); } catch (e) { showToast(e.message, "deny"); } } }),
      el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("providersSyncRouter"), onClick: async () => { try { await ctx.api("POST", "/api/ui/agents/sync-router", {}); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
    ]),
  ]));
  root.appendChild(createDataTable([
    { label: t("agentLabel"), render: (r) => el("span", { class: "mono", text: r.agent || r.id || "—" }) },
    { label: t("statusLabel"), render: (r) => createStateChip(r.logged_in ? "active" : "off", r.logged_in ? "AUTH" : "OFF") },
    { label: t("modelLabel"), render: (r) => el("span", { class: "mono", text: r.default_model || "—" }) },
    { label: t("providersChatCol"), render: (r) => el("span", { class: "mono", text: r.supports_chat ? t("providersYes") : t("providersNo") }) },
    {
      label: t("opsLabel"),
      render: (r) => el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("select"),
        onClick: async (e) => {
          e.stopPropagation();
          try {
            await ctx.api("POST", "/api/ui/agents/select", { agent: r.agent || r.id, model: r.default_model || undefined });
            showToast(t("saveOk"), "verified");
            await ctx.reloadState();
            ctx.refreshView();
          } catch (err) { showToast(err.message, "deny"); }
        },
      }),
    },
  ], agents));

  if (accounts.length > 0) {
    root.appendChild(el("section", { class: "panel-card view-stack" }, [
      el("h3", { class: "panel-title", text: t("providersAccountsTitle") }),
      createDataTable([
        { label: t("accountLabel"), render: (r) => el("span", { class: "mono", text: r.label || r.id || "—" }) },
        { label: t("agentLabel"), render: (r) => el("span", { class: "mono", text: r.agent || "—" }) },
        { label: t("providersCooldownCol"), render: (r) => createStateChip(r.in_cooldown || r.cooldown_until ? "cooldown" : "active") },
        {
          label: t("opsLabel"),
          render: (r) => el("div", { class: "cell-actions" }, [
            el("button", {
              class: "btn btn-sm btn-primary",
              type: "button",
              text: t("select"),
              onClick: async (e) => {
                e.stopPropagation();
                try {
                  await ctx.api("POST", "/api/ui/accounts/select", { agent: r.agent, account: r.id });
                  showToast(t("saveOk"), "verified");
                  ctx.refreshView();
                } catch (err) { showToast(err.message, "deny"); }
              },
            }),
            (r.in_cooldown || r.cooldown_until)
              ? el("button", {
                class: "btn btn-sm",
                type: "button",
                text: t("providersClearCooldown"),
                onClick: async (e) => {
                  e.stopPropagation();
                  try {
                    await ctx.api("POST", "/api/ui/accounts/clear-cooldown", { agent: r.agent, account: r.id });
                    showToast(t("actionOk"), "verified");
                    ctx.refreshView();
                  } catch (err) { showToast(err.message, "deny"); }
                },
              })
              : null,
          ]),
        },
      ], accounts),
    ]));
  }
}

function openConfigureProviderDrawer(ctx, prov) {
  const providerId = (prov && (prov.provider || prov.id)) || "";
  const provIn = el("input", { class: "input mono", value: providerId, placeholder: "anthropic" });
  const modelIn = el("input", { class: "input mono", value: (prov && prov.default_model) || "", placeholder: "claude-sonnet-4-5" });
  const authSel = el("select", { class: "select" }, ["stored_key", "env_var", "local"].map((a) => {
    const o = el("option", { value: a, text: a });
    if (prov && prov.auth_source === a) o.selected = true;
    return o;
  }));
  const keyIn = el("input", { class: "input mono", type: "password", autocomplete: "off", spellcheck: "false" });
  const peekBtn = el("button", { class: "btn btn-sm", type: "button", text: t("vaultHoldPeek") });
  peekBtn.addEventListener("pointerdown", () => { keyIn.type = "text"; });
  peekBtn.addEventListener("pointerup", () => { keyIn.type = "password"; });
  peekBtn.addEventListener("pointerleave", () => { keyIn.type = "password"; });
  const envIn = el("input", { class: "input mono", value: (prov && prov.api_key_env) || "", placeholder: "ANTHROPIC_API_KEY" });
  const urlIn = el("input", { class: "input mono", value: (prov && prov.base_url) || "", placeholder: (prov && prov.default_base_url) || "" });
  const localChk = el("input", { type: "checkbox" });
  const syncChk = el("input", { type: "checkbox", checked: true });

  ctx.openInspector(`${t("providersConfigure")} · ${providerId || t("providerLabel")}`, [
    el("div", { class: "alert-banner", text: t("vaultSecurityNote") }),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("providerLabel") }), provIn]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("modelLabel") }), modelIn]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("providersAuthSourceCol") }), authSel]),
    el("div", { class: "field" }, [
      el("label", { class: "field-label", text: t("providersApiKeyLabel") }),
      el("div", { class: "input-addon-row" }, [keyIn, peekBtn]),
    ]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("providersApiKeyEnvLabel") }), envIn]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("providersBaseUrlLabel") }), urlIn]),
    el("label", { class: "form-row" }, [localChk, el("span", { class: "field-hint", text: t("providersAllowLocalLabel") })]),
    el("label", { class: "form-row" }, [syncChk, el("span", { class: "field-hint", text: t("providersSyncRouterChk") })]),
  ], [el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("save"),
    onClick: async () => {
      try {
        // M-4: Call `/api/ui/providers/configure` so row activates cleanly without echoing secret
        await ctx.api("POST", "/api/ui/providers/configure", {
          provider: provIn.value.trim(),
          model: modelIn.value.trim() || undefined,
          auth_source: authSel.value,
          api_key: keyIn.value.trim() || undefined,
          api_key_env: envIn.value.trim() || undefined,
          base_url: urlIn.value.trim() || undefined,
          allow_local: localChk.checked,
          sync_router: syncChk.checked,
        });
        keyIn.value = "";
        showToast(t("noSecretsEchoed"), "verified");
        ctx.closeInspector();
        await ctx.reloadState();
        ctx.refreshView();
      } catch (err) {
        keyIn.value = "";
        showToast(err.message, "deny");
      }
    },
  })]);
}

async function renderApiProvidersSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/providers", root);
  if (!res) return;
  const providers = res.api_providers || [];
  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("providersApiSubhead") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", { class: "btn btn-sm", type: "button", text: t("providersConfigureVault"), onClick: () => ctx.openVaultModal({ kind: "api_key", scope: "openai" }) }),
      el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("providersConfigure"), onClick: () => openConfigureProviderDrawer(ctx, null) }),
    ]),
  ]));
  root.appendChild(createDataTable([
    { label: t("providerLabel"), render: (r) => el("span", { class: "mono", text: r.provider || r.id }) },
    { label: t("statusLabel"), render: (r) => createStateChip(r.available || r.configured ? "active" : "off") },
    { label: t("providersAuthSourceCol"), render: (r) => el("span", { class: "tag mono", text: r.auth_source || "none" }) },
    { label: t("modelLabel"), render: (r) => el("span", { class: "mono muted", text: r.default_model || "—" }) },
    {
      label: t("opsLabel"),
      render: (r) => {
        const pid = r.provider || r.id;
        return el("div", { class: "cell-actions" }, [
          el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("providersConfigure"), onClick: (e) => { e.stopPropagation(); openConfigureProviderDrawer(ctx, r); } }),
          r.configured || r.available ? el("button", {
            class: "btn btn-sm",
            type: "button",
            text: t("select"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", "/api/ui/providers/select", { provider: pid, bot: ctx.state.selectedBot || undefined, sync_router: true });
                showToast(t("saveOk"), "verified");
                await ctx.reloadState();
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }) : null,
          r.configured ? el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("providersRemove"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", "/api/ui/providers/remove", { provider: pid, sync_router: true });
                showToast(t("actionOk"), "verified");
                await ctx.reloadState();
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }) : null,
        ]);
      },
    },
  ], providers));
}

async function renderRouterSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/router/config", root);
  if (!res) return;
  const cfg = res.config || {};
  const strat = el("select", { class: "select select-sm" }, ["priority", "cost", "local_first", "task_auto"].map((s) => {
    const o = el("option", { value: s, text: s });
    if (cfg.strategy === s) o.selected = true;
    return o;
  }));
  const think = el("select", { class: "select select-sm" }, ["off", "low", "medium", "high", "max"].map((s) => {
    const o = el("option", { value: s, text: s });
    if (cfg.default_thinking === s) o.selected = true;
    return o;
  }));
  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [el("h3", { class: "panel-title", text: t("routerTitle") }), el("span", { class: "tag mono", text: t("routerPrecedence") })]),
    el("div", { class: "form-row-wrap" }, [
      strat, think,
      el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("routerSaveStrategy"), onClick: async () => { try { await ctx.api("POST", "/api/ui/router/config", { action: "update_strategy", strategy: strat.value, default_thinking: think.value }); showToast(t("saveOk"), "verified"); ctx.refreshView(); } catch (e) { showToast(e.message, "deny"); } } }),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("routerAddRoute"),
        onClick: () => {
          const prov = el("input", { class: "input mono", placeholder: "openai" });
          const model = el("input", { class: "input mono", placeholder: "gpt-4.1" });
          const prio = el("input", { class: "input mono", type: "number", value: "10" });
          const tier = el("select", { class: "select" }, ["free", "local", "cheap", "standard", "premium"].map((c) => el("option", { value: c, text: c })));
          ctx.openInspector(t("routerAddRoute"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("providerLabel") }), prov]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("modelLabel") }), model]),
            el("div", { class: "form-grid" }, [
              el("div", { class: "field" }, [el("label", { class: "field-label", text: t("priorityLabel") }), prio]),
              el("div", { class: "field" }, [el("label", { class: "field-label", text: t("routerCostCol") }), tier]),
            ]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("create"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/api/ui/router/config", { action: "add_route", provider: prov.value.trim(), model: model.value.trim(), priority: Number(prio.value) || 10, cost_tier: tier.value });
                showToast(t("saveOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      el("button", { class: "btn btn-sm", type: "button", text: t("routerResetHealth"), onClick: async () => { try { await ctx.api("POST", "/api/ui/router/config", { action: "reset_health" }); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
    ]),
    createDataTable([
      { label: t("providerLabel"), render: (r) => el("span", { class: "mono", text: r.provider }) },
      { label: t("modelLabel"), render: (r) => el("span", { class: "mono", text: r.model }) },
      { label: t("priorityLabel"), render: (r) => el("span", { class: "mono", text: String(r.priority ?? 0) }) },
      { label: t("routerCostCol"), render: (r) => el("span", { class: "tag mono", text: r.cost_tier || "standard" }) },
      {
        label: t("opsLabel"),
        render: (r) => el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("routerRemoveRoute"),
          onClick: async (e) => {
            e.stopPropagation();
            try {
              await ctx.api("POST", "/api/ui/router/config", { action: "remove_route", provider: r.provider, model: r.model });
              showToast(t("actionOk"), "verified");
              ctx.refreshView();
            } catch (err) { showToast(err.message, "deny"); }
          },
        }),
      },
    ], cfg.routes || []),
  ]));
}

async function renderJevSub(root, ctx) {
  const res = ctx.state.selectedBot
    ? await fetchOrBanner(ctx, `/api/ui/evolve/jev?bot=${encodeURIComponent(ctx.state.selectedBot)}`, root)
    : {};
  if (!res) return;
  // M-6 + M-10 + H-4: Read nested `res.jev` and pre-select actual active backend across all 10 JevBackendKind values
  const jev = res.jev || res || {};
  const activeBackend = String(jev.backend || "offline_fallback");
  ctx.state.jevModeLabel = jev.mode || "off";
  const backendSel = el("select", { class: "select select-sm", "aria-label": t("jevBackendLabel") }, JEV_BACKENDS.map((b) => {
    const o = el("option", { value: b, text: b });
    if (b === activeBackend) o.selected = true;
    return o;
  }));
  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("jevTitle") }),
      el("div", { class: "form-row-wrap" }, [
        el("label", { class: "field-label", text: t("jevBackendLabel") }),
        backendSel,
        el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("save"), onClick: async () => { try { await ctx.api("POST", "/api/ui/evolve/jev/backend", { backend: backendSel.value }); showToast(t("saveOk"), "verified"); ctx.refreshView(); } catch (e) { showToast(e.message, "deny"); } } }),
      ]),
    ]),
    el("pre", { class: "code-block", text: JSON.stringify(res, null, 2).slice(0, 1800) }),
  ]));
}

async function renderProxySub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/proxy/status", root);
  if (!res) return;
  root.appendChild(kpiStrip([
    { label: t("proxyActiveConns"), value: `${res.active_proxy_conns ?? 0}/${res.max_proxy_conns ?? 32}`, tone: "verified" },
    { label: t("proxyMaxTools"), value: res.max_tools ?? 64 },
    { label: t("proxyMaxImages"), value: res.max_images_per_request ?? 8 },
    { label: t("proxyMaxMsgs"), value: res.max_messages ?? 128 },
  ]));
  root.appendChild(el("h3", { class: "panel-title", text: t("proxyTitle") }));
  root.appendChild(el("div", { class: "alert-banner" }, [el("span", { text: t("proxy422Note") })]));
  root.appendChild(createDataTable([
    { label: t("proxyMethodCol"), render: (r) => el("span", { class: "tag mono", text: r.method }) },
    { label: t("pathLabel"), render: (r) => el("span", { class: "mono", text: r.path }) },
    { label: t("proxyCompatCol"), key: "compat" },
  ], res.endpoints || []));
}

// ---------- Domain 7: Connectors & Extensions ----------
export async function renderConnectorsDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "connectors", label: t("subConnectors") },
    { id: "webhooks", label: t("subWebhooks") },
    { id: "plugins", label: t("subPlugins") },
    { id: "mcp-client", label: t("subMcpClient") },
    { id: "mcp-server", label: t("subMcpServer") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "webhooks") return renderWebhooksSub(root, ctx);
  if (sub === "plugins") return renderPluginsSub(root, ctx);
  if (sub === "mcp-client") return renderMcpClientSub(root, ctx);
  if (sub === "mcp-server") return renderMcpServerSub(root, ctx);

  const [cRes, outRes] = await Promise.all([
    fetchOrBanner(ctx, "/api/ui/connectors", root),
    fetchOrBanner(ctx, "/api/ui/connectors/outbox", root),
  ]);
  const bindings = (cRes && cRes.bindings) || [];
  const outbox = (outRes && outRes.outbox) || [];
  const drainDry = dryRunControl(Boolean(ctx.state.dryRuns && ctx.state.dryRuns.connectorsDrain), (v) => { ctx.state.dryRuns.connectorsDrain = v; });
  const testDry = dryRunControl(ctx.state.dryRuns ? ctx.state.dryRuns.connectorsTest !== false : true, (v) => { ctx.state.dryRuns.connectorsTest = v; }, t("connectorsTestDryRun"));
  const addBtn = el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("connectorsAdd"),
    onClick: () => openAddConnectorDrawer(ctx),
  });

  root.appendChild(el("div", { class: "identity-diagram" }, [
    createIcon("connectors", "ico-sm"),
    el("span", { text: t("connectorsIdentitySplit") }),
    createEnforcementBadge(true, t("connectorsWhoCanAskAcl")),
  ]));

  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("connectorsTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", { class: "btn btn-sm", type: "button", text: t("connectorsSyncSkills"), onClick: async () => { try { await ctx.api("POST", "/api/ui/connectors/sync-skills", {}); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
      testDry.label,
      drainDry.label,
      el("button", { class: "btn btn-sm", type: "button", text: `${t("connectorsDrainOutbox")} (${outbox.length})`, onClick: async () => { try { await ctx.api("POST", "/api/ui/connectors/drain-outbox", { dry_run: drainDry.chk.checked }); showToast(t("actionOk"), "verified"); ctx.refreshView(); } catch (e) { showToast(e.message, "deny"); } } }),
      addBtn,
    ]),
  ]));

  root.appendChild(createDataTable([
    { label: t("kindLabel"), render: (r) => el("span", { class: "tag mono", text: r.kind }) },
    { label: t("botLabel"), render: (r) => el("span", { class: "mono", text: r.bot_slug }) },
    { label: t("workspaceIdLabel"), render: (r) => el("span", { class: "mono", text: r.workspace_id }) },
    { label: t("membersLabel"), render: (r) => el("span", { class: "mono", text: String((r.members || []).length) }) },
    {
      label: t("opsLabel"),
      render: (r) => el("div", { class: "cell-actions" }, [
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("testBtn"),
          onClick: async (e) => {
            e.stopPropagation();
            try {
              const res = await ctx.api("POST", "/api/ui/connectors/test", { bot_slug: r.bot_slug, kind: r.kind, workspace_id: r.workspace_id, dry_run: testDry.chk.checked });
              ctx.openInspector(`${t("testBtn")} · ${r.kind}`, [el("pre", { class: "code-block", text: JSON.stringify(res, null, 2) })]);
            } catch (err) { showToast(err.message, "deny"); }
          },
        }),
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("delete"),
          onClick: async (e) => {
            e.stopPropagation();
            try {
              await ctx.api("POST", "/api/ui/connectors/remove", { bot_slug: r.bot_slug, kind: r.kind, workspace_id: r.workspace_id });
              ctx.refreshView();
            } catch (err) { showToast(err.message, "deny"); }
          },
        }),
      ]),
    },
  ], bindings, null, createQuickStartCard({
    icon: "connectors",
    title: t("qsConnectorsTitle"),
    desc: t("qsConnectorsDesc"),
    steps: [t("qsConnectorsStep1"), t("qsConnectorsStep2"), t("qsConnectorsStep3")],
    ctaLabel: t("connectorsAdd"),
    onCta: () => addBtn.click(),
    cliCmd: "jeo-bot connector add --kind github --bot secretary",
  })));
}

function openAddConnectorDrawer(ctx) {
  const kind = el("select", { class: "select" }, ["github", "slack", "discord", "telegram", "linear", "google"].map((k) => el("option", { value: k, text: k })));
  const wsId = el("input", { class: "input mono", placeholder: "org/repo or G12345" });
  const members = el("input", { class: "input mono", placeholder: "alice,bob" });
  ctx.openInspector(t("connectorsAdd"), [
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("kindLabel") }), kind]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("workspaceIdLabel") }), wsId]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("connectorsWhoCanAsk") }), members]),
  ], [el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("create"),
    onClick: async () => {
      try {
        await ctx.api("POST", "/api/ui/connectors/add", {
          bot_slug: ctx.state.selectedBot || "secretary",
          kind: kind.value,
          workspace_id: wsId.value,
          members: members.value.split(",").map((s) => s.trim()).filter(Boolean),
        });
        showToast(t("saveOk"), "verified");
        ctx.closeInspector();
        ctx.refreshView();
      } catch (e) { showToast(e.message, "deny"); }
    },
  })]);
}

async function renderWebhooksSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/webhooks", root);
  if (!res) return;
  const hooks = res.hooks || [];
  const drainDry = dryRunControl(Boolean(ctx.state.dryRuns && ctx.state.dryRuns.webhooksDrain), (v) => { ctx.state.dryRuns.webhooksDrain = v; });
  const createBtn = el("button", {
    class: "btn btn-sm btn-primary",
    type: "button",
    text: t("webhookCreate"),
    onClick: () => {
      const name = el("input", { class: "input mono", placeholder: "ci-alerts" });
      const adapter = el("select", { class: "select" }, ["standard", "github", "sentry", "linear", "pagerduty", "stripe"].map((a) => el("option", { value: a, text: a })));
      const ruleIn = el("input", { class: "input mono", value: "webhook.call where=\"body.action = opened\"" });
      ctx.openInspector(t("webhookCreate"), [
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("nameLabel") }), name]),
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("adapterLabel") }), adapter]),
        el("div", { class: "field" }, [el("label", { class: "field-label", text: t("ruleLabel") }), ruleIn]),
      ], [el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("create"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/webhooks/create", {
              bot_slug: ctx.state.selectedBot || "secretary",
              name: name.value,
              adapter: adapter.value,
              rule: ruleIn.value.trim() || undefined,
            });
            showToast(t("saveOk"), "verified");
            ctx.closeInspector();
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      })]);
    },
  });

  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("webhooksTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("webhookCheck"),
        onClick: () => {
          // M-10: Valid `parse_webhook_rule_spec` syntax
          const ruleIn = el("input", { class: "input mono", value: "webhook.call where=\"body.action = opened\"" });
          const payIn = el("textarea", { class: "textarea", value: JSON.stringify({ action: "opened" }, null, 2) });
          const out = el("pre", { class: "code-block", text: "—" });
          ctx.openInspector(t("webhookCheck"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("ruleLabel") }), ruleIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("payloadLabel") }), payIn]),
            out,
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("webhookCheck"),
            onClick: async () => {
              try {
                const ck = await ctx.api("POST", "/api/ui/webhooks/check", { rule: ruleIn.value, payload: JSON.parse(payIn.value), headers: {} });
                out.textContent = JSON.stringify(ck, null, 2);
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      drainDry.label,
      el("button", { class: "btn btn-sm", type: "button", text: t("webhookDrain"), onClick: async () => { try { await ctx.api("POST", "/api/ui/webhooks/drain", { dry_run: drainDry.chk.checked }); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
      createBtn,
    ]),
  ]));

  root.appendChild(createDataTable([
    { label: t("nameLabel"), render: (r) => el("span", { class: "mono", text: r.name || r.hook_id }) },
    { label: t("adapterLabel"), render: (r) => el("span", { class: "tag mono", text: r.adapter || "standard" }) },
    { label: t("stateLabel"), render: (r) => createStateChip(r.state || "live", `ep${r.epoch ?? 0}`) },
    {
      label: t("opsLabel"),
      render: (r) => {
        const hid = r.hook_id || r.id;
        const isPaused = String(r.state || "").toLowerCase() === "paused";
        return el("div", { class: "cell-actions" }, [
          el("button", {
            class: "btn btn-sm",
            type: "button",
            text: t("callsLedger"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                const cl = await ctx.api("GET", `/api/ui/webhooks/calls?hook=${encodeURIComponent(hid)}`);
                ctx.openInspector(`${t("callsLedger")} · ${r.name || hid}`, [el("pre", { class: "code-block", text: JSON.stringify(cl.calls || [], null, 2) })]);
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
          el("button", { class: "btn btn-sm", type: "button", text: t("webhookReveal"), onClick: (e) => { e.stopPropagation(); ctx.revealWebhookOnce(hid); } }),
          el("button", {
            class: "btn btn-sm",
            type: "button",
            text: isPaused ? t("resume") : t("pause"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", isPaused ? "/api/ui/webhooks/resume" : "/api/ui/webhooks/pause", { hook_id: hid });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
          el("button", {
            class: "btn btn-sm",
            type: "button",
            text: t("webhookRotate"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", "/api/ui/webhooks/rotate", { hook_id: hid, stop_now: false });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("webhookStopNow"),
            onClick: (e) => {
              e.stopPropagation();
              ctx.openConfirmModal(t("webhookStopNow"), t("webhookStopNowWarn"), false, async () => {
                await ctx.api("POST", "/api/ui/webhooks/rotate", { hook_id: hid, stop_now: true });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              });
            },
          }),
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("delete"),
            onClick: (e) => {
              e.stopPropagation();
              ctx.openConfirmModal(t("delete"), t("webhookDeleteWarn"), false, async () => {
                await ctx.api("POST", "/api/ui/webhooks/delete", { hook_id: hid });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              });
            },
          }),
        ]);
      },
    },
  ], hooks, null, createQuickStartCard({
    icon: "connectors",
    title: t("qsWebhooksTitle"),
    desc: t("qsWebhooksDesc"),
    steps: [t("qsWebhooksStep1"), t("qsWebhooksStep2"), t("qsWebhooksStep3")],
    ctaLabel: t("webhookCreate"),
    onCta: () => createBtn.click(),
    cliCmd: "jeo-bot webhooks create ci-alerts --adapter github",
  })));
}

async function renderPluginsSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/plugins", root);
  if (!res) return;
  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("pluginsTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", { class: "btn btn-sm", type: "button", text: t("pluginsKilllist"), onClick: async () => { try { await ctx.api("POST", "/api/ui/plugins/killlist/refresh", {}); showToast(t("actionOk"), "verified"); } catch (e) { showToast(e.message, "deny"); } } }),
      el("button", { class: "btn btn-sm", type: "button", text: t("pluginsDoctor"), onClick: async () => { try { const d = await ctx.api("GET", "/api/ui/plugins/doctor"); ctx.openInspector(t("pluginsDoctorTitle"), [el("pre", { class: "code-block", text: JSON.stringify(d, null, 2) })]); } catch (e) { showToast(e.message, "deny"); } } }),
    ]),
  ]));
  root.appendChild(createDataTable([
    { label: t("pluginKeyCol"), render: (r) => el("span", { class: "mono", text: r.plugin_key || r.key }) },
    { label: t("pluginTierCol"), render: (r) => el("span", { class: "tag mono", text: r.tier || "declarative" }) },
    { label: t("stateLabel"), render: (r) => createStateChip(r.state || "discovered") },
    {
      label: t("opsLabel"),
      render: (r) => {
        const pk = r.plugin_key || r.key;
        const enabled = String(r.state || "").toLowerCase() === "enabled" || String(r.state || "").toLowerCase() === "active";
        return el("div", { class: "cell-actions" }, [
          el("button", {
            class: "btn btn-sm",
            type: "button",
            text: t("pluginReverify"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", "/api/ui/plugins/reverify", { plugin_key: pk });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
          el("button", {
            class: "btn btn-sm",
            type: "button",
            text: enabled ? t("pluginDisable") : t("pluginEnable"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", enabled ? "/api/ui/plugins/disable" : "/api/ui/plugins/enable", { plugin_key: pk });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("revoke"),
            onClick: (e) => {
              e.stopPropagation();
              ctx.openConfirmModal(t("revoke"), pk, true, async (reason) => {
                await ctx.api("POST", "/api/ui/plugins/revoke", { plugin_key: pk, reason });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              });
            },
          }),
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("remove"),
            onClick: (e) => {
              e.stopPropagation();
              ctx.openConfirmModal(t("remove"), t("pluginConfirmRemove"), false, async () => {
                await ctx.api("POST", "/api/ui/plugins/remove", { plugin_key: pk });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              });
            },
          }),
        ]);
      },
    },
  ], res.plugins || []));
}

async function renderMcpClientSub(root, ctx) {
  const res = await fetchOrBanner(ctx, `/api/ui/bot-tools${ctx.state.selectedBot ? `?bot=${encodeURIComponent(ctx.state.selectedBot)}` : ""}`, root);
  if (!res) return;
  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("mcpClientTitle") }),
    el("div", { class: "form-row-wrap" }, [
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("mcpClientAdd"),
        onClick: () => {
          const srvIn = el("input", { class: "input mono", placeholder: "linear" });
          const urlIn = el("input", { class: "input mono", placeholder: "https://example.com/status" });
          const cmdIn = el("input", { class: "input mono", placeholder: "npx" });
          const argsIn = el("input", { class: "input mono", placeholder: "-y,@modelcontextprotocol/server-..." });
          ctx.openInspector(t("mcpClientAdd"), [
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("mcpServerCol") }), srvIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("urlLabel") }), urlIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("commandLabel") }), cmdIn]),
            el("div", { class: "field" }, [el("label", { class: "field-label", text: t("argsLabel") }), argsIn]),
          ], [el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("add"),
            onClick: async () => {
              try {
                await ctx.api("POST", "/api/ui/bot-tools/add", {
                  bot: ctx.state.selectedBot || "secretary",
                  server_name: srvIn.value.trim(),
                  url: urlIn.value.trim() || undefined,
                  command: cmdIn.value.trim() || undefined,
                  args: argsIn.value.split(",").map((s) => s.trim()).filter(Boolean),
                });
                showToast(t("saveOk"), "verified");
                ctx.closeInspector();
                ctx.refreshView();
              } catch (e) { showToast(e.message, "deny"); }
            },
          })]);
        },
      }),
      el("button", { class: "btn btn-sm", type: "button", text: t("vaultCaptureBtn"), onClick: () => ctx.openVaultModal({ kind: "mcp_relay", scope: "mcp" }) }),
    ]),
  ]));
  root.appendChild(createDataTable([
    { label: t("mcpServerCol"), render: (r) => el("span", { class: "mono", text: r.server_name || r.name || "—" }) },
    { label: t("mcpTransportCol"), render: (r) => el("span", { class: "tag mono", text: r.transport || "stdio" }) },
    { label: t("mcpTargetCol"), render: (r) => el("span", { class: "mono muted", text: r.target || "—" }) },
    { label: t("mcpRevGenCol"), render: (r) => el("span", { class: "mono", text: String(r.revocation_generation ?? 0) }) },
    {
      label: t("opsLabel"),
      render: (r) => el("div", { class: "cell-actions" }, [
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("revoke"),
          onClick: async (e) => {
            e.stopPropagation();
            try {
              await ctx.api("POST", "/api/ui/bot-tools/revoke", { bot: r.bot_slug || ctx.state.selectedBot, server_name: r.server_name });
              showToast(t("actionOk"), "verified");
              ctx.refreshView();
            } catch (err) { showToast(err.message, "deny"); }
          },
        }),
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("remove"),
          onClick: async (e) => {
            e.stopPropagation();
            try {
              await ctx.api("POST", "/api/ui/bot-tools/rm", { bot: r.bot_slug || ctx.state.selectedBot, server_name: r.server_name });
              showToast(t("actionOk"), "verified");
              ctx.refreshView();
            } catch (err) { showToast(err.message, "deny"); }
          },
        }),
      ]),
    },
  ], res.tools || []));
}

async function renderMcpServerSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/mcp/server", root);
  if (!res) return;
  const cfg = res.config || {};
  const awChk = el("input", { type: "checkbox", checked: Boolean(cfg.allow_writes) });
  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: `${t("mcpServerTitle")} (${res.tool_count ?? (res.tools || []).length})` }),
      el("label", { class: "form-row-wrap" }, [
        awChk,
        el("span", { class: "field-label", text: t("mcpAllowWrites") }),
        el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("save"), onClick: async () => { try { await ctx.api("POST", "/api/ui/mcp/server", { allow_writes: awChk.checked }); showToast(t("saveOk"), "verified"); ctx.refreshView(); } catch (e) { showToast(e.message, "deny"); } } }),
      ]),
    ]),
    el("pre", { class: "code-block", text: res.stdio_snippet || "jeo-bot mcp serve --stdio --read-only" }),
    createDataTable([
      { label: t("mcpToolCol"), render: (r) => el("span", { class: "mono", text: r.name }) },
      { label: t("mcpDescCol"), render: (r) => el("span", { text: localizeMcpToolDesc(r) }) },
    ], res.tools || []),
  ]));
}

// ---------- Domain 8: Governance & Cloud ----------
export async function renderGovernanceDomain(root, ctx) {
  const sub = ctx.state.subView;
  root.appendChild(subtabs([
    { id: "security", label: t("subSecurity") },
    { id: "ops", label: t("subOps") },
    { id: "vault", label: t("subVault") },
    { id: "cua", label: t("subCua") },
    { id: "cloud", label: t("subCloud") },
  ], sub, (id) => ctx.setSubView(id)));

  if (sub === "ops") return renderOpsSub(root, ctx);
  if (sub === "vault") return renderVaultSub(root, ctx);
  if (sub === "cua") return renderCuaSub(root, ctx);
  if (sub === "cloud") return renderCloudSub(root, ctx);

  const [rattle, brStatus, brProfiles, hostSt] = await Promise.all([
    fetchOrBanner(ctx, "/api/ui/security/rattle", root),
    fetchOrBanner(ctx, "/api/ui/browser/status", root),
    fetchOrBanner(ctx, "/api/ui/browser/profiles", root),
    fetchOrBanner(ctx, "/api/ui/host/status", root),
  ]);
  const posture = (rattle && rattle.posture) || {};
  const fsms = (rattle && rattle.fsms) || [];

  root.appendChild(el("div", { class: "alert-banner" }, [
    el("div", { class: "form-row-wrap" }, [
      createStateChip("stale", "rattleCompilerExecuted: false"),
      el("span", { text: t("rattleHonestNote") }),
    ]),
  ]));

  root.appendChild(el("div", { class: "split-2" }, [
    el("section", { class: "panel-card view-stack" }, [
      el("div", { class: "panel-head" }, [el("h3", { class: "panel-title", text: t("securityEnforcedCol") }), createEnforcementBadge(true)]),
      el("div", { class: "posture-list" }, (posture.enforced_controls || []).map((c) => {
        const loc = localizeSecurityControl(c);
        return el("div", { class: "posture-item" }, [
          el("div", { class: "form-row" }, [el("strong", { text: loc.title }), el("span", { class: "tag mono", text: loc.layer })]),
          el("span", { class: "field-hint", text: loc.detail }),
        ]);
      })),
    ]),
    el("section", { class: "panel-card view-stack" }, [
      el("div", { class: "panel-head" }, [el("h3", { class: "panel-title", text: t("securityPromptCol") }), createEnforcementBadge(false)]),
      el("div", { class: "posture-list" }, (posture.prompt_instructed_controls || []).map((c) => {
        const loc = localizeSecurityControl(c);
        return el("div", { class: "posture-item" }, [
          el("div", { class: "form-row" }, [el("strong", { text: loc.title }), el("span", { class: "tag mono", text: loc.layer })]),
          el("span", { class: "field-hint", text: loc.detail }),
        ]);
      })),
    ]),
  ]));

  root.appendChild(el("div", { class: "rattle-grid" }, fsms.map((f) =>
    el("article", { class: "bracket-card view-stack" }, [
      el("div", { class: "form-row" }, [
        createIcon("rattle", "ico-sm"),
        el("strong", { class: "mono", text: f.name }),
        el("span", { class: "tag mono", text: `${f.states} ${t("statesUnit")}` }),
      ]),
      el("div", { class: "pill-list" }, (f.state_names || []).map((sn) => el("span", { class: "tag mono", text: sn }))),
      el("p", { class: "field-hint", text: localizeFsmInvariant(f) }),
    ])
  )));

  // M-10: Include URL scheme in placeholder
  const snapUrl = el("input", { class: "input mono", placeholder: "https://example.com/status" });
  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("browserTitle") }),
      el("div", { class: "form-row-wrap" }, [
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("browserCreateProfile"),
          onClick: async () => {
            try {
              await ctx.api("POST", "/api/ui/browser/profiles", { space_slug: ctx.state.selectedSpace || "main" });
              showToast(t("actionOk"), "verified");
              ctx.refreshView();
            } catch (e) { showToast(e.message, "deny"); }
          },
        }),
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("browserResetProfile"),
          onClick: async () => {
            try {
              await ctx.api("POST", "/api/ui/browser/profiles", { space_slug: ctx.state.selectedSpace || "main", action: "reset" });
              showToast(t("actionOk"), "verified");
              ctx.refreshView();
            } catch (e) { showToast(e.message, "deny"); }
          },
        }),
      ]),
    ]),
    el("div", { class: "form-row" }, [
      snapUrl,
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("browserSnapshot"),
        onClick: async () => {
          try {
            const snap = await ctx.api("POST", "/api/ui/browser/snapshot", { space_slug: ctx.state.selectedSpace || "main", url: snapUrl.value.trim(), bot_slug: ctx.state.selectedBot || undefined });
            ctx.openInspector(t("browserSnapshot"), [el("pre", { class: "code-block", text: JSON.stringify(snap, null, 2) })]);
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    el("pre", { class: "code-block", text: JSON.stringify({ status: brStatus || {}, profiles: (brProfiles && brProfiles.profiles) || [] }, null, 2).slice(0, 900) }),
  ]));

  // Wave 5A D1: Split-Privilege Host/Cell UDS & PeerACL
  const hs = hostSt || {};
  const aclMap = hs.peer_acl || {};
  const aclRows = Object.entries(aclMap).map(([role, methods]) => ({
    role,
    methods: Array.isArray(methods) ? methods.join(", ") : "",
  }));
  const roleSel = el("select", { class: "select select-sm" }, ["readonly", "worker", "connector"].map((r) => el("option", { value: r, text: r })));
  const scopeIn = el("input", { class: "input mono", value: "default", placeholder: t("hostScopeLabel") });
  const tokOut = el("div", { hidden: true, class: "alert-banner", dataset: { tone: "verified" } });
  root.appendChild(el("section", { class: "panel-card view-stack", id: "host-peer-acl-panel" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("hostTitle") }),
      createStateChip(hs.socket_exists ? "live" : "exited", hs.socket_exists ? "UDS" : "IDLE"),
    ]),
    kv([
      [t("hostSocketLabel"), hs.uds_path || "run/jeo-host.sock"],
      [t("cloudBindKpi"), `max_peers=${hs.max_concurrent_peers ?? 32} · max_frame=${hs.max_frame_bytes ?? 262144}`],
    ]),
    createDataTable([
      { label: t("hostRoleLabel"), render: (r) => el("span", { class: "tag mono", text: r.role }) },
      { label: t("hostMethodsCol"), render: (r) => el("span", { class: "mono", text: r.methods }) },
    ], aclRows),
    el("div", { class: "form-row-wrap" }, [
      roleSel,
      scopeIn,
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("hostIssueToken"),
        onClick: async () => {
          try {
            const resp = await ctx.api("POST", "/api/ui/host/acl/issue", {
              role: roleSel.value,
              scope: scopeIn.value.trim() || "default",
              space_slug: ctx.state.selectedSpace || "main",
              label: "ui_issued",
            });
            tokOut.textContent = `${t("hostTokenOnceNote")} ${resp.summary ? resp.summary.id : ""}`;
            tokOut.hidden = false;
            showToast(t("actionOk"), "verified");
            ctx.openInspector(t("hostIssueToken"), [
              el("div", { class: "alert-banner", dataset: { tone: "warn" }, text: t("hostTokenOnceNote") }),
              el("pre", { class: "code-block mono", text: resp.token_once || "" }),
              el("button", { class: "btn btn-sm", type: "button", text: t("copy"), onClick: () => copyToClipboard(resp.token_once || "") }),
            ]);
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    tokOut,
    createDataTable([
      { label: t("idLabel"), render: (r) => el("span", { class: "mono", text: r.id }) },
      { label: t("hostRoleLabel"), render: (r) => el("span", { class: "tag mono", text: r.role }) },
      { label: t("hostScopeLabel"), render: (r) => el("span", { class: "mono", text: r.scope }) },
      { label: t("statusLabel"), render: (r) => createStateChip(r.revoked ? "revoked" : "active") },
      {
        label: t("opsLabel"),
        render: (r) => r.revoked
          ? el("span", { class: "muted", text: "—" })
          : el("button", {
              class: "btn btn-sm btn-danger",
              type: "button",
              text: t("revoke"),
              onClick: async (e) => {
                e.stopPropagation();
                try {
                  await ctx.api("POST", "/api/ui/host/acl/revoke", { id: r.id });
                  showToast(t("actionOk"), "verified");
                  ctx.refreshView();
                } catch (err) { showToast(err.message, "deny"); }
              },
            }),
      },
    ], hs.tokens || []),
    el("h4", { class: "field-label", text: t("hostCaptureRequestsTitle") }),
    createDataTable([
      { label: t("idLabel"), render: (r) => el("span", { class: "mono", text: r.id }) },
      { label: t("hostRoleLabel"), render: (r) => el("span", { class: "tag mono", text: r.role }) },
      { label: t("kindLabel"), render: (r) => el("span", { class: "mono", text: r.kind }) },
      { label: t("hostScopeLabel"), render: (r) => el("span", { class: "mono", text: `${r.space_slug || "main"}/${r.scope || "default"}` }) },
      { label: t("hostCaptureReasonCol"), render: (r) => el("span", { text: r.reason || "" }) },
      { label: t("statusLabel"), render: (r) => createStateChip(r.status || "pending") },
      {
        label: t("opsLabel"),
        render: (r) => el("div", { class: "cell-actions" }, [
          el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("hostCaptureResolveBtn"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", "/api/ui/host/captures/resolve", { id: r.id, status: "resolved" });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("hostCaptureDismissBtn"),
            onClick: async (e) => {
              e.stopPropagation();
              try {
                await ctx.api("POST", "/api/ui/host/captures/resolve", { id: r.id, status: "dismissed" });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              } catch (err) { showToast(err.message, "deny"); }
            },
          }),
        ]),
      },
    ], hs.capture_requests || []),
  ]));
}

async function renderVaultSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/vault/status", root);
  if (!res) return;
  const entries = res.entries || [];
  root.appendChild(el("div", { class: "section-bar" }, [
    el("h3", { class: "panel-title", text: t("vaultTitle") }),
    el("button", { class: "btn btn-sm btn-primary", type: "button", text: t("vaultCaptureBtn"), onClick: () => ctx.openVaultModal() }),
  ]));
  root.appendChild(createDataTable([
    { label: t("vaultHandleCol"), render: (r) => el("span", { class: "mono", text: r.handle || r.id }) },
    { label: t("kindLabel"), render: (r) => el("span", { class: "tag mono", text: r.kind || "api_key" }) },
    { label: t("vaultScopeCol"), render: (r) => el("span", { class: "mono", text: r.scope || "—" }) },
    { label: t("spaceFieldLabel"), render: (r) => el("span", { class: "mono", text: r.space_slug || "main" }) },
    {
      label: t("opsLabel"),
      render: (r) => el("button", {
        class: "btn btn-sm btn-danger",
        type: "button",
        text: t("revoke"),
        onClick: async (e) => {
          e.stopPropagation();
          try {
            await ctx.api("POST", "/api/ui/vault/revoke", { id: r.id || r.handle });
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (err) { showToast(err.message, "deny"); }
        },
      }),
    },
  ], entries));
}

async function renderCuaSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/evolve/cua", root);
  if (!res) return;
  root.appendChild(el("div", { class: "alert-banner" }, [el("span", { text: t("cuaDisabledNotice") })]));
  root.appendChild(el("section", { class: "panel-card" }, [
    el("h3", { class: "panel-title", text: t("cuaTitle") }),
    el("pre", { class: "code-block", text: JSON.stringify(res, null, 2).slice(0, 1400) }),
  ]));
}

async function renderCloudSub(root, ctx) {
  const res = await fetchOrBanner(ctx, "/api/ui/cloud/status", root);
  if (!res) return;
  const p5a = res.phase_5a_self_host || {};
  root.appendChild(kpiStrip([
    { label: t("cloudBindKpi"), value: p5a.bind_addr || "127.0.0.1" },
    { label: t("cloudSessionsKpi"), value: `${p5a.active_ui_session_count ?? 0}/${p5a.max_ui_sessions ?? 64}`, tone: "rust" },
    { label: t("cloudSseKpi"), value: `${p5a.active_sse_conns ?? 0}/${p5a.max_sse_conns ?? 64}`, tone: "verified" },
    { label: t("cloudProxyKpi"), value: `${p5a.active_proxy_conns ?? 0}/${p5a.max_proxy_conns ?? 32}` },
  ]));
  root.appendChild(el("section", { class: "panel-card view-stack" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("cloudTitle") }),
      el("div", { class: "form-row-wrap" }, [
        el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("cloudLogoutOne"),
          onClick: () => ctx.performLogout(false),
        }),
        el("button", {
          class: "btn btn-sm btn-danger",
          type: "button",
          text: t("cloudLogoutAll"),
          onClick: () => ctx.openConfirmModal(t("cloudLogoutAll"), t("cloudLogoutAllWarn"), false, async () => {
            await ctx.performLogout(true);
            showToast(t("actionOk"), "verified");
          }),
        }),
      ]),
    ]),
    createDataTable([
      { label: t("cloudSessionPrefixCol"), render: (r) => el("span", { class: "mono", text: r.id_prefix }) },
      { label: t("cloudTtlCol"), render: (r) => el("span", { class: "mono", text: String(r.remaining_ttl_secs) }) },
    ], p5a.active_ui_sessions || []),
    el("div", { class: "split-2" }, [
      el("div", { class: "posture-item" }, [el("strong", { text: t("cloudRelayTitle") }), el("span", { class: "field-hint", text: t("cloudRelayNote") })]),
      el("div", { class: "posture-item" }, [el("strong", { text: t("cloudVmTitle") }), el("span", { class: "field-hint", text: t("cloudVmNote") })]),
    ]),
  ]));
}

// ---------- Wave 5A D5: Studio -> Artifact Builder ----------
async function renderArtifactsSub(root, ctx) {
  const space = ctx.state.selectedSpace || "main";
  const res = await fetchOrBanner(ctx, `/api/ui/artifacts?space=${encodeURIComponent(space)}`, root);
  if (!res) return;
  const list = res.artifacts || [];

  const titleIn = el("input", { class: "input", placeholder: t("titleLabel") });
  const fmtSel = el("select", { class: "select select-sm" }, ["markdown", "html", "svg", "code", "csv", "json"].map((f) => el("option", { value: f, text: f })));
  const noteIn = el("input", { class: "input", placeholder: t("artifactNotePlaceholder") });
  const contentIn = el("textarea", { class: "textarea", placeholder: t("artifactContentPlaceholder") });

  root.appendChild(el("section", { class: "panel-card view-stack", id: "artifacts-builder-panel" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("artifactsTitle") }),
      el("span", { class: "tag mono", text: `space:${space}` }),
    ]),
    el("div", { class: "form-grid" }, [
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("titleLabel") }), titleIn]),
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("artifactFormatLabel") }), fmtSel]),
    ]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("bodyLabel") }), contentIn]),
    el("div", { class: "form-row-wrap" }, [
      noteIn,
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("artifactCreate"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/artifacts", {
              space_slug: space,
              bot_slug: ctx.state.selectedBot || undefined,
              title: titleIn.value.trim(),
              format: fmtSel.value,
              content: contentIn.value,
              note: noteIn.value.trim() || undefined,
            });
            titleIn.value = "";
            contentIn.value = "";
            noteIn.value = "";
            showToast(t("saveOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    createDataTable([
      { label: t("titleLabel"), render: (r) => el("strong", { text: r.title }) },
      { label: t("artifactFormatLabel"), render: (r) => el("span", { class: "tag mono", text: r.format }) },
      { label: t("idLabel"), render: (r) => el("span", { class: "mono", text: `v${r.current_version} · ${r.id}` }) },
      { label: t("filesSizeCol"), render: (r) => el("span", { class: "mono", text: `${r.size_bytes}B` }) },
      {
        label: t("opsLabel"),
        render: (r) => el("div", { class: "form-row" }, [
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("delete"),
            onClick: (e) => {
              e.stopPropagation();
              ctx.openConfirmModal(t("delete"), t("artifactConfirmDelete"), false, async () => {
                await ctx.api("POST", `/api/ui/artifacts/${encodeURIComponent(r.id)}/delete`, {});
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              });
            },
          }),
        ]),
      },
    ], list, async (row) => {
      try {
        const [detail, versRes] = await Promise.all([
          ctx.api("GET", `/api/ui/artifacts/${encodeURIComponent(row.id)}`),
          ctx.api("GET", `/api/ui/artifacts/${encodeURIComponent(row.id)}/versions`),
        ]);
        const art = detail.artifact || row;
        const ver = detail.version || {};
        const editArea = el("textarea", { class: "textarea", value: ver.content || "" });
        const editNote = el("input", { class: "input", placeholder: t("artifactNotePlaceholder") });
        const nodes = [
          el("div", { class: "form-row-wrap" }, [
            el("span", { class: "tag mono", text: art.format }),
            el("span", { class: "mono", text: `v${art.current_version} · ${shortDigest(ver.content_sha256 || "")}` }),
            el("button", { class: "btn btn-sm", type: "button", text: t("artifactCopyContent"), onClick: () => copyToClipboard(ver.content || "") }),
          ]),
        ];
        if ((art.format === "html" || art.format === "svg") && detail.sandboxed_srcdoc) {
          nodes.push(el("h4", { class: "field-label", text: t("artifactPreviewTitle") }));
          nodes.push(createVisualIframe({ file: art.title, srcdoc: detail.sandboxed_srcdoc }, ctx.state.theme, false));
        } else {
          nodes.push(el("pre", { class: "code-block", text: (ver.content || "").slice(0, 4000) }));
        }
        nodes.push(el("div", { class: "field" }, [el("label", { class: "field-label", text: t("bodyLabel") }), editArea]));
        nodes.push(el("div", { class: "form-row-wrap" }, [
          editNote,
          el("button", {
            class: "btn btn-sm btn-primary",
            type: "button",
            text: t("artifactUpdate"),
            onClick: async () => {
              try {
                await ctx.api("POST", `/api/ui/artifacts/${encodeURIComponent(art.id)}/update`, {
                  content: editArea.value,
                  note: editNote.value.trim() || undefined,
                });
                showToast(t("saveOk"), "verified");
                ctx.refreshView();
                ctx.closeInspector();
              } catch (e) { showToast(e.message, "deny"); }
            },
          }),
        ]));
        nodes.push(el("h4", { class: "field-label", text: t("artifactVersions") }));
        nodes.push(createDataTable([
          { label: t("idLabel"), render: (v) => el("span", { class: "mono", text: `v${v.version}` }) },
          { label: t("filesSizeCol"), render: (v) => el("span", { class: "mono", text: `${v.size_bytes}B` }) },
          { label: t("filesShaCol"), render: (v) => el("span", { class: "mono", text: shortDigest(v.content_sha256 || "") }) },
          {
            label: t("opsLabel"),
            render: (v) => el("button", {
              class: "btn btn-sm",
              type: "button",
              text: t("artifactRollback"),
              onClick: async () => {
                try {
                  await ctx.api("POST", `/api/ui/artifacts/${encodeURIComponent(art.id)}/rollback`, { version: v.version });
                  showToast(t("actionOk"), "verified");
                  ctx.refreshView();
                  ctx.closeInspector();
                } catch (e) { showToast(e.message, "deny"); }
              },
            }),
          },
        ], (versRes && versRes.versions) || []));
        ctx.openInspector(art.title, nodes);
      } catch (e) { showToast(e.message, "deny"); }
    }),
  ]));
}

// ---------- Wave 5A D5: Knowledge -> Your Files Vault ----------
async function renderFilesSub(root, ctx) {
  const space = ctx.state.selectedSpace || "main";
  const res = await fetchOrBanner(ctx, `/api/ui/files?space=${encodeURIComponent(space)}`, root);
  if (!res) return;
  const files = res.files || [];

  const pathIn = el("input", { class: "input mono", placeholder: t("filesPathPlaceholder") });
  const mimeIn = el("input", { class: "input mono", placeholder: "text/plain" });
  const contentIn = el("textarea", { class: "textarea", placeholder: t("bodyLabel") });

  root.appendChild(el("section", { class: "panel-card view-stack", id: "space-files-panel" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("filesTitle") }),
      el("span", { class: "tag mono", text: `space:${space}` }),
    ]),
    el("div", { class: "form-grid" }, [
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("filesPathLabel") }), pathIn]),
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("filesMimeLabel") }), mimeIn]),
    ]),
    el("div", { class: "field" }, [el("label", { class: "field-label", text: t("bodyLabel") }), contentIn]),
    el("div", { class: "form-row" }, [
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("filesUpload"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/files/put", {
              space_slug: space,
              path: pathIn.value.trim(),
              content: contentIn.value,
              mime_type: mimeIn.value.trim() || undefined,
            });
            pathIn.value = "";
            contentIn.value = "";
            mimeIn.value = "";
            showToast(t("saveOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    createDataTable([
      { label: t("pathLabel"), render: (r) => el("span", { class: "mono", text: r.rel_path }) },
      { label: t("kindLabel"), render: (r) => el("span", { class: "tag mono", text: r.mime_type }) },
      { label: t("filesSizeCol"), render: (r) => el("span", { class: "mono", text: `${r.size_bytes}B` }) },
      { label: t("filesShaCol"), render: (r) => el("span", { class: "mono", text: shortDigest(r.sha256 || "") }) },
      {
        label: t("opsLabel"),
        render: (r) => el("div", { class: "form-row" }, [
          el("a", {
            class: "btn btn-sm",
            href: `/api/ui/files/download?space=${encodeURIComponent(space)}&path=${encodeURIComponent(r.rel_path)}`,
            download: "",
            text: t("filesDownload"),
          }),
          el("button", {
            class: "btn btn-sm btn-danger",
            type: "button",
            text: t("delete"),
            onClick: (e) => {
              e.stopPropagation();
              ctx.openConfirmModal(t("delete"), t("filesConfirmDelete"), false, async () => {
                await ctx.api("POST", "/api/ui/files/delete", { space_slug: space, path: r.rel_path });
                showToast(t("actionOk"), "verified");
                ctx.refreshView();
              });
            },
          }),
        ]),
      },
    ], files),
  ]));
}

// ---------- Wave 5A D2/D3/D4: Governance -> Ops (DB / Backup / Telemetry / Self-Update) ----------
async function renderOpsSub(root, ctx) {
  const [bkpSt, updSt] = await Promise.all([
    fetchOrBanner(ctx, "/api/ui/backup/status", root),
    fetchOrBanner(ctx, "/api/ui/self-update/status", root),
  ]);
  const db = (bkpSt && bkpSt.db_encryption) || {};
  const tel = (bkpSt && bkpSt.telemetry) || {};
  const backups = (bkpSt && bkpSt.backups) || [];

  root.appendChild(kpiStrip([
    { label: t("opsSqlcipherLabel"), value: String(Boolean(db.sqlcipher_compiled)), tone: db.sqlcipher_compiled ? "verified" : "warn" },
    { label: t("schemaKpi"), value: `v${db.schema_version ?? ctx.state.schemaVersion}` },
    { label: t("opsBackupsKpi"), value: String(backups.length) },
    { label: t("opsActivityKpi"), value: String(tel.activity_entries ?? 0) },
  ]));

  root.appendChild(el("section", { class: "panel-card view-stack", id: "ops-db-backup-panel" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("opsDbTitle") }),
      el("button", {
        class: "btn btn-sm btn-primary",
        type: "button",
        text: t("opsBackupCreate"),
        onClick: async () => {
          try {
            await ctx.api("POST", "/api/ui/backup/create", { encrypt: false });
            showToast(t("actionOk"), "verified");
            ctx.refreshView();
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    kv([
      [t("pathLabel"), db.db_path || "state.db"],
      [t("opsSqlcipherLabel"), String(Boolean(db.sqlcipher_compiled))],
      [t("statusLabel"), db.note || ""],
    ]),
    el("h4", { class: "field-label", text: t("opsBackupTitle") }),
    createDataTable([
      { label: t("nameLabel"), render: (r) => el("span", { class: "mono", text: r.name }) },
      { label: t("filesSizeCol"), render: (r) => el("span", { class: "mono", text: `${r.size_bytes}B` }) },
      {
        label: t("opsLabel"),
        render: (r) => el("button", {
          class: "btn btn-sm",
          type: "button",
          text: t("opsBackupVerify"),
          onClick: async (e) => {
            e.stopPropagation();
            try {
              const rep = await ctx.api("POST", "/api/ui/backup/verify", { name: r.name });
              showToast(rep.ok ? t("actionOk") : t("actionFailed"), rep.ok ? "verified" : "deny");
              ctx.openInspector(t("opsBackupVerify"), [el("pre", { class: "code-block", text: JSON.stringify(rep, null, 2) })]);
            } catch (err) { showToast(err.message, "deny"); }
          },
        }),
      },
    ], backups),
  ]));

  const telOut = el("pre", { class: "code-block", hidden: true });
  root.appendChild(el("section", { class: "panel-card view-stack", id: "ops-telemetry-panel" }, [
    el("div", { class: "panel-head" }, [
      el("h3", { class: "panel-title", text: t("opsTelemetryTitle") }),
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("opsTelemetryExport"),
        onClick: async () => {
          try {
            const resp = await ctx.api("GET", "/api/ui/telemetry/export?format=otel-json&limit=20");
            telOut.textContent = (resp.content || "").slice(0, 4000);
            telOut.hidden = false;
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
    kv([
      [t("pathLabel"), tel.sink_path || "telemetry/otel.jsonl"],
      [t("statusLabel"), `lines=${tel.sink_lines ?? 0} · activity=${tel.activity_entries ?? 0} · redacted=${Boolean(tel.redaction_enabled)}`],
    ]),
    telOut,
  ]));

  const mUrlIn = el("input", { class: "input mono", placeholder: "releases.example.com/manifest.json" });
  const pkIn = el("input", { class: "input mono", placeholder: "64-hex ed25519 pubkey" });
  root.appendChild(el("section", { class: "panel-card view-stack", id: "ops-self-update-panel" }, [
    el("h3", { class: "panel-title", text: t("opsSelfUpdateTitle") }),
    kv([
      [t("statusLabel"), `v${(updSt && updSt.current_version) || "—"} (${(updSt && updSt.target) || "—"}) · rollback=${Boolean(updSt && updSt.rollback_available)}`],
    ]),
    el("div", { class: "form-grid" }, [
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("opsManifestUrlLabel") }), mUrlIn]),
      el("div", { class: "field" }, [el("label", { class: "field-label", text: t("opsPubkeyHexLabel") }), pkIn]),
    ]),
    el("div", { class: "form-row" }, [
      el("button", {
        class: "btn btn-sm",
        type: "button",
        text: t("opsSelfUpdateCheck"),
        onClick: async () => {
          try {
            const resp = await ctx.api("POST", "/api/ui/self-update/check", {
              manifest_url: mUrlIn.value.trim(),
              pubkey_hex: pkIn.value.trim(),
            });
            ctx.openInspector(t("opsSelfUpdateTitle"), [el("pre", { class: "code-block", text: JSON.stringify(resp, null, 2) })]);
          } catch (e) { showToast(e.message, "deny"); }
        },
      }),
    ]),
  ]));
}
