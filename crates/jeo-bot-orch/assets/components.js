// JeoBts Foundry ADE — Pure Safe DOM Component Primitives
// STRICT INVARIANTS: textContent/createElementNS only, zero raw HTML sinks,
// zero inline style mutations, zero external URLs (only W3C SVG namespace URI).

import { t } from "./i18n.js";

const SVG_NS = "http://www.w3.org/2000/svg";

export function el(tag, attrs, children) {
  const node = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") node.className = String(v);
      else if (k === "text") node.textContent = String(v);
      else if (k === "value") node.value = String(v);
      else if (k === "checked") node.checked = Boolean(v);
      else if (k === "disabled") node.disabled = Boolean(v);
      else if (k === "hidden") node.hidden = Boolean(v);
      else if (k === "dataset" && typeof v === "object") {
        for (const [dk, dv] of Object.entries(v)) {
          if (dv !== undefined && dv !== null) node.dataset[dk] = String(dv);
        }
      } else if (k.startsWith("on") && typeof v === "function") {
        node.addEventListener(k.slice(2).toLowerCase(), v);
      } else {
        node.setAttribute(k, v === true ? "" : String(v));
      }
    }
  }
  if (Array.isArray(children)) {
    for (const ch of children) {
      if (ch === null || ch === undefined || ch === false) continue;
      node.appendChild(typeof ch === "string" || typeof ch === "number" ? document.createTextNode(String(ch)) : ch);
    }
  } else if (children !== null && children !== undefined && children !== false) {
    node.appendChild(typeof children === "string" || typeof children === "number" ? document.createTextNode(String(children)) : children);
  }
  return node;
}

export function clearEl(node) {
  while (node.firstChild) node.removeChild(node.firstChild);
  return node;
}

export function createIcon(id, sizeClass = "") {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", sizeClass ? `ico ${sizeClass}` : "ico");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG_NS, "use");
  use.setAttribute("href", `#ico-${id}`);
  svg.appendChild(use);
  return svg;
}

function createGlyph(glyphName) {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", "ico-glyph");
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS(SVG_NS, "use");
  use.setAttribute("href", `#ico-glyph-${glyphName}`);
  svg.appendChild(use);
  return svg;
}

const STATE_MAP = {
  live: { tone: "verified", glyph: "dot" },
  active: { tone: "verified", glyph: "dot" },
  running: { tone: "verified", glyph: "dot" },
  completed: { tone: "verified", glyph: "dot" },
  done: { tone: "verified", glyph: "dot" },
  verified: { tone: "verified", glyph: "dot" },
  enabled: { tone: "verified", glyph: "dot" },
  approved: { tone: "verified", glyph: "dot" },
  allow: { tone: "verified", glyph: "dot" },
  pass: { tone: "verified", glyph: "dot" },
  valid: { tone: "verified", glyph: "dot" },
  working: { tone: "rust", glyph: "diamond" },
  needs_you: { tone: "warn", glyph: "diamond" },
  needsyou: { tone: "warn", glyph: "diamond" },
  needs_confirm: { tone: "warn", glyph: "diamond" },
  needsconfirm: { tone: "warn", glyph: "diamond" },
  pending: { tone: "warn", glyph: "diamond" },
  require_approval: { tone: "warn", glyph: "diamond" },
  evaluated: { tone: "rust", glyph: "diamond" },
  waiting: { tone: "warn", glyph: "split" },
  waiting_capacity: { tone: "warn", glyph: "split" },
  cooldown: { tone: "warn", glyph: "split" },
  queued: { tone: "neutral", glyph: "split" },
  planned: { tone: "neutral", glyph: "hollow" },
  received: { tone: "neutral", glyph: "split" },
  started: { tone: "rust", glyph: "dot" },
  folded: { tone: "neutral", glyph: "split" },
  stale: { tone: "warn", glyph: "tri" },
  advisory: { tone: "warn", glyph: "tri" },
  unverifiable: { tone: "warn", glyph: "tri" },
  quarantined: { tone: "deny", glyph: "tri" },
  deny: { tone: "deny", glyph: "cross" },
  denied: { tone: "deny", glyph: "cross" },
  tampered: { tone: "deny", glyph: "cross" },
  failed: { tone: "deny", glyph: "cross" },
  revoked: { tone: "deny", glyph: "cross" },
  refused: { tone: "deny", glyph: "cross" },
  dead_mail: { tone: "deny", glyph: "cross" },
  cancelled: { tone: "neutral", glyph: "hollow" },
  canceled: { tone: "neutral", glyph: "hollow" },
  exited: { tone: "neutral", glyph: "hollow" },
  paused: { tone: "neutral", glyph: "hollow" },
  disabled: { tone: "neutral", glyph: "hollow" },
  retired: { tone: "neutral", glyph: "hollow" },
  off: { tone: "neutral", glyph: "hollow" },
  ignored: { tone: "neutral", glyph: "hollow" },
  unavailable: { tone: "warn", glyph: "tri" },
  missed: { tone: "warn", glyph: "tri" },
};

export function createStateChip(stateRaw, extraLabel = "") {
  const key = String(stateRaw || "off").trim().toLowerCase().replaceAll("-", "_");
  const spec = STATE_MAP[key] || { tone: "neutral", glyph: "hollow" };
  const label = extraLabel ? `${String(stateRaw).toUpperCase()} · ${extraLabel}` : String(stateRaw || "off").toUpperCase();
  return el("span", { class: "state-chip", dataset: { tone: spec.tone, state: key } }, [
    createGlyph(spec.glyph),
    el("span", { text: label }),
  ]);
}

export function createLivenessBadge(verdict) {
  const v = String(verdict || "unverifiable").toLowerCase();
  const label = v === "live" ? t("livenessLive") : v === "exited" ? t("livenessExited") : t("livenessUnverifiable");
  return el("span", {
    class: "state-chip",
    dataset: { tone: v === "live" ? "verified" : v === "exited" ? "neutral" : "warn" },
    "data-tip": t("livenessTip"),
    tabindex: "0",
  }, [createIcon(v === "live" ? "live" : v === "exited" ? "exited" : "unverifiable", "ico-sm"), el("span", { text: label })]);
}

export function createEnforcementBadge(isEnforced, customLabel) {
  return el("span", {
    class: "state-chip",
    dataset: { tone: isEnforced ? "verified" : "warn" },
  }, [
    createIcon(isEnforced ? "enforced" : "prompt-rule", "ico-sm"),
    el("span", { text: customLabel || (isEnforced ? t("enforcedBadge") : t("promptBadge")) }),
  ]);
}

export function createProvenanceBadge(tier, tainted = false) {
  const nodes = [el("span", { class: "tag mono", text: String(tier || "unknown") })];
  if (tainted) {
    nodes.push(el("span", { class: "state-chip", dataset: { tone: "deny" } }, [
      createIcon("taint", "ico-sm"),
      el("span", { text: t("taintedBadge") }),
    ]));
  }
  return el("span", { class: "form-row" }, nodes);
}

export function createMeter(value, max, tone = "rust") {
  const m = el("progress", {
    class: "ade-meter",
    value: String(Math.max(0, Number(value) || 0)),
    max: String(Math.max(1, Number(max) || 100)),
    dataset: { tone },
  });
  return m;
}

export function createQuickStartCard({ icon, title, desc, steps, ctaLabel, onCta, cliCmd }) {
  return el("section", { class: "bracket-card quick-start" }, [
    el("div", { class: "qs-schematic" }, [createIcon(icon, "ico-xl")]),
    el("div", {}, [
      el("h3", { class: "qs-title", text: title }),
      el("p", { class: "qs-desc", text: desc }),
      el("ol", { class: "qs-steps" }, (steps || []).map((s) => el("li", { text: s }))),
      el("div", { class: "form-row" }, [
        ctaLabel && onCta ? el("button", { class: "btn btn-primary btn-sm", type: "button", text: ctaLabel, onClick: onCta }) : null,
        cliCmd ? el("button", {
          class: "cli-chip",
          type: "button",
          "data-tip": t("copy"),
          onClick: () => copyToClipboard(cliCmd),
        }, [el("span", { class: "muted", text: `${t("cliEquiv")}:` }), el("code", { text: cliCmd })]) : null,
      ]),
    ]),
  ]);
}

export function createDataTable(columns, rows, onRowClick, emptyNode, selectedKey) {
  if (!rows || rows.length === 0) {
    return emptyNode || el("p", { class: "muted", text: t("emptyNone") });
  }
  const thead = el("thead", {}, [
    el("tr", {}, columns.map((c) => el("th", { text: c.label }))),
  ]);
  const tbody = el("tbody", {}, rows.map((row) => {
    const trAttrs = {
      class: selectedKey && row._key === selectedKey ? "is-selected" : "",
    };
    if (onRowClick) {
      trAttrs.tabindex = "0";
      trAttrs.role = "button";
      trAttrs.onClick = () => onRowClick(row);
      trAttrs.onKeydown = (e) => {
        if (e.target !== tr) {
          const tag = (e.target && e.target.tagName) || "";
          if (["BUTTON", "INPUT", "SELECT", "TEXTAREA", "A"].includes(tag)) return;
        }
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          onRowClick(row);
        }
      };
    }
    const tr = el("tr", trAttrs, columns.map((c) => {
      const content = c.render ? c.render(row) : String(row[c.key] ?? "—");
      return el("td", { "data-label": c.label }, content);
    }));
    return tr;
  }));
  return el("div", { class: "table-wrap" }, [el("table", { class: "ade-table" }, [thead, tbody])]);
}

// Injects a static CSS custom property bridge matching the active theme into sandboxed srcdoc.
const THEME_BRIDGE = {
  "light-paper": `:root{color-scheme:light;--bg:#FAF7F2;--background:#FAF7F2;--card:#FAF7F2;--surface:#FFFFFF;--inset:#EFE9DD;--fg:#1F1A16;--foreground:#1F1A16;--muted:#6C5F51;--border:#DDD4C5;--accent:#B84A24;--ok:#226344;--warn:#8F6010;--deny:#AA2C24;--c1:#B84A24;--c2:#226344;--c3:#8F6010;--c4:#4A5D73;--chart-1:#B84A24;--chart-2:#226344;--chart-3:#8F6010;--chart-4:#4A5D73;--chart-5:#7A4B63;}html,body{margin:0;padding:12px;background:var(--bg);color:var(--fg);font:13px/1.45 -apple-system,BlinkMacSystemFont,"Apple SD Gothic Neo",sans-serif;}`,
  "brown-foundry": `:root{color-scheme:dark;--bg:#221B16;--background:#221B16;--card:#221B16;--surface:#2B221C;--inset:#19130F;--fg:#F3EAE0;--foreground:#F3EAE0;--muted:#A49280;--border:#3B3028;--accent:#DF7543;--ok:#5DB68A;--warn:#DDA748;--deny:#EC736A;--c1:#DF7543;--c2:#5DB68A;--c3:#DDA748;--c4:#7DA2C4;--chart-1:#DF7543;--chart-2:#5DB68A;--chart-3:#DDA748;--chart-4:#7DA2C4;--chart-5:#C4879E;}html,body{margin:0;padding:12px;background:var(--bg);color:var(--fg);font:13px/1.45 -apple-system,BlinkMacSystemFont,"Apple SD Gothic Neo",sans-serif;}`,
};

export function buildThemedSrcdoc(rawHtml, theme) {
  const bridge = THEME_BRIDGE[theme === "brown-foundry" ? "brown-foundry" : "light-paper"];
  const body = String(rawHtml || "");
  if (/<\/head\s*>/i.test(body)) {
    return body.replace(/<\/head\s*>/i, (m) => `<style>${bridge}</style>${m}`);
  }
  return `<!DOCTYPE html><html><head><meta charset="utf-8"><style>${bridge}</style></head><body>${body}</body></html>`;
}

export function createVisualIframe(visual, theme, large = false) {
  const frame = document.createElement("iframe");
  frame.setAttribute("sandbox", "");
  frame.setAttribute("title", visual.title || visual.file || "Inline Visual");
  frame.setAttribute("class", large ? "visual-frame visual-frame-lg" : "visual-frame");
  frame.dataset.rawSrcdoc = visual.srcdoc || "";
  frame.setAttribute("srcdoc", buildThemedSrcdoc(visual.srcdoc || "", theme));
  return frame;
}

export function createLoadingCard(label) {
  return el("div", { class: "loading-card", role: "status", "aria-live": "polite" }, [
    el("span", { class: "loading-bar", "aria-hidden": "true" }),
    el("span", { text: label || t("loading") }),
  ]);
}

export function createErrorBanner(message, onRetry) {
  return el("div", { class: "alert-banner", dataset: { tone: "deny" }, role: "alert" }, [
    el("span", { text: `${t("actionFailed")}: ${message}` }),
    onRetry ? el("button", { class: "btn btn-sm", type: "button", text: t("retry"), onClick: onRetry }) : null,
  ]);
}

export function showToast(msg, tone = "rust") {
  const container = document.getElementById("toast-container");
  if (!container) return;
  const node = el("div", { class: "toast", dataset: { tone }, role: "status", text: String(msg || "") });
  container.appendChild(node);
  try {
    if (container.showPopover && !container.matches(":popover-open")) {
      container.showPopover();
    }
  } catch {}
  window.setTimeout(() => {
    if (node.parentNode) node.parentNode.removeChild(node);
    if (!container.firstChild) {
      try { if (container.hidePopover) container.hidePopover(); } catch {}
    }
  }, 4200);
}

export async function copyToClipboard(text) {
  try {
    await navigator.clipboard.writeText(String(text || ""));
    showToast(t("copied"), "verified");
  } catch {
    showToast(String(text || ""), "rust");
  }
}

export function openContextMenu(items) {
  const menu = document.getElementById("context-menu");
  if (!menu) return;
  clearEl(menu);
  for (const item of items) {
    if (item === "divider") {
      menu.appendChild(el("hr", { class: "menu-divider" }));
      continue;
    }
    menu.appendChild(el("button", {
      class: item.danger ? "menu-item is-danger" : "menu-item",
      type: "button",
      role: "menuitem",
      text: item.label,
      onClick: () => {
        try { menu.hidePopover(); } catch {}
        if (item.onClick) item.onClick();
      },
    }));
  }
  try { menu.showPopover(); } catch {}
}

export function formatShortTime(iso) {
  if (!iso) return "—";
  const s = String(iso);
  return s.length >= 19 ? s.slice(5, 19).replace("T", " ") : s;
}

export function shortDigest(h) {
  if (!h) return "—";
  const s = String(h);
  return s.length > 14 ? `${s.slice(0, 12)}…` : s;
}
