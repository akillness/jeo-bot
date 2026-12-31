  function safeStorageGet(key) {
    try {
      return window.localStorage ? window.localStorage.getItem(key) : null;
    } catch (_err) {
      return null;
    }
  }

  function safeStorageSet(key, val) {
    try {
      if (window.localStorage) {
        window.localStorage.setItem(key, val);
      }
    } catch (_err) {
      // ignore storage errors
    }
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function clearNode(node) {
    if (!node) return;
    while (node.firstChild) {
      node.removeChild(node.firstChild);
    }
  }

  // Signature each keyed node was last built from.
  const renderedSigs = new WeakMap();

  // Remember which `data-action` control holds focus so a rebuild of `container` can hand it back.
  function captureActionFocus(container) {
    const active = document.activeElement;
    const action = active && container.contains(active) ? active.getAttribute("data-action") : null;
    return function () {
      if (!action || container.contains(document.activeElement)) return;
      const nodes = container.querySelectorAll("[data-action]");
      for (let i = 0; i < nodes.length; i += 1) {
        if (nodes[i].getAttribute("data-action") !== action) continue;
        // A disabled control cannot take focus, so keep it on the card until the control is back.
        const target = nodes[i].disabled ? nodes[i].closest("[tabindex='-1'][data-action]") : nodes[i];
        if (target) target.focus({ preventScroll: true });
        return;
      }
    };
  }

  // A card must not be replaced while the user edits a field in it, is pressing a control in it,
  // or waits for a request it started.
  function isCardHeld(card) {
    const active = document.activeElement;
    if (active && card.contains(active) && isEditableElement(active)) return true;
    if (state.pressedTarget && card.contains(state.pressedTarget)) return true;
    return card.hasAttribute("data-busy");
  }

  // Make `container` show `items` in order. A child whose signature did not change keeps its node, so
  // focus survives and an aria-live region announces only what is new.
  function reconcileChildren(container, items, keyOf, sigOf, build) {
    const restoreFocus = captureActionFocus(container);
    const keys = items.map(keyOf);
    const wanted = new Set(keys);
    const existing = new Map();
    Array.prototype.slice.call(container.childNodes).forEach(function (node) {
      const key = node.getAttribute ? node.getAttribute("data-node-key") : null;
      if (key !== null && wanted.has(key)) existing.set(key, node);
      else container.removeChild(node);
    });
    for (let i = 0; i < items.length; i += 1) {
      const sig = sigOf(items[i]);
      const prev = existing.get(keys[i]) || null;
      let node = prev;
      if (!prev || renderedSigs.get(prev) !== sig) {
        node = build(items[i]);
        node.setAttribute("data-node-key", keys[i]);
        renderedSigs.set(node, sig);
        if (prev) container.replaceChild(node, prev);
      }
      if (container.childNodes[i] !== node) container.insertBefore(node, container.childNodes[i] || null);
    }
    restoreFocus();
  }

  function svgEl(tag, attrs) {
    const node = document.createElementNS(SVG_NS, tag);
    const keys = Object.keys(attrs || {});
    for (let i = 0; i < keys.length; i += 1) {
      node.setAttribute(keys[i], String(attrs[keys[i]]));
    }
    return node;
  }

  function makeSvgIcon(name, sizeClass) {
    const svg = svgEl("svg", {
      viewBox: "0 0 24 24",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": "1.9",
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true"
    });
    svg.setAttribute("class", sizeClass ? "svg-icon " + sizeClass : "svg-icon");
    if (name === "sessions") {
      svg.appendChild(svgEl("rect", { x: "3", y: "3", width: "7", height: "7", rx: "1.5" }));
      svg.appendChild(svgEl("rect", { x: "14", y: "3", width: "7", height: "7", rx: "1.5" }));
      svg.appendChild(svgEl("rect", { x: "3", y: "14", width: "7", height: "7", rx: "1.5" }));
      svg.appendChild(svgEl("rect", { x: "14", y: "14", width: "7", height: "7", rx: "1.5" }));
    } else if (name === "channels") {
      svg.appendChild(svgEl("path", { d: "M4 9h16M4 15h16M10 3L8 21M16 3l-2 18" }));
    } else if (name === "chat") {
      svg.appendChild(svgEl("path", { d: "M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" }));
    } else if (name === "tasks") {
      svg.appendChild(svgEl("rect", { x: "3", y: "4", width: "18", height: "16", rx: "2" }));
      svg.appendChild(svgEl("path", { d: "M8 9h8M8 13h5M8 17h3" }));
    } else if (name === "skills") {
      svg.appendChild(svgEl("path", { d: "M12 2l2.4 7.4L22 12l-7.6 2.6L12 22l-2.4-7.4L2 12l7.6-2.6z" }));
    } else if (name === "ontology") {
      svg.appendChild(svgEl("circle", { cx: "6", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "18", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "12", cy: "18", r: "3" }));
      svg.appendChild(svgEl("path", { d: "M8.8 7.4L10.8 15.2M15.2 7.4L13.2 15.2M9 6h6" }));
    } else if (name === "jev") {
      svg.appendChild(svgEl("path", { d: "M13 2L3 14h8l-1 8 10-12h-8z" }));
    } else if (name === "jev-mode") {
      svg.appendChild(svgEl("path", { d: "M12 3v18M7 21h10M5 7h14M5 7l-3 7h6zM19 7l-3 7h6z" }));
    } else if (name === "cua") {
      svg.appendChild(svgEl("rect", { x: "3", y: "4", width: "18", height: "12", rx: "2" }));
      svg.appendChild(svgEl("path", { d: "M8 20h8M12 16v4" }));
    } else if (name === "team") {
      svg.appendChild(svgEl("circle", { cx: "12", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "5", cy: "17", r: "2.5" }));
      svg.appendChild(svgEl("circle", { cx: "19", cy: "17", r: "2.5" }));
      svg.appendChild(svgEl("path", { d: "M10.4 8.6L6.4 14.8M13.6 8.6l4 6.2M7.5 17h9" }));
    } else if (name === "more") {
      svg.appendChild(svgEl("circle", { cx: "5", cy: "12", r: "1.5" }));
      svg.appendChild(svgEl("circle", { cx: "12", cy: "12", r: "1.5" }));
      svg.appendChild(svgEl("circle", { cx: "19", cy: "12", r: "1.5" }));
    } else if (name === "logout") {
      svg.appendChild(svgEl("path", { d: "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" }));
      svg.appendChild(svgEl("path", { d: "M16 17l5-5-5-5M21 12H9" }));
    } else if (name === "menu") {
      svg.appendChild(svgEl("path", { d: "M4 6h16M4 12h16M4 18h16" }));
    } else if (name === "close") {
      svg.appendChild(svgEl("path", { d: "M18 6L6 18M6 6l12 12" }));
    } else if (name === "check") {
      svg.appendChild(svgEl("path", { d: "M5 12.5l4.5 4.5L19 7.5" }));
    } else if (name === "refresh") {
      svg.appendChild(svgEl("path", { d: "M21 12a9 9 0 1 1-2.64-6.36" }));
      svg.appendChild(svgEl("path", { d: "M21 3v6h-6" }));
    } else if (name === "plus") {
      svg.appendChild(svgEl("path", { d: "M12 5v14M5 12h14" }));
    } else if (name === "back") {
      svg.appendChild(svgEl("path", { d: "M15 5l-7 7 7 7" }));
    } else if (name === "next") {
      svg.appendChild(svgEl("path", { d: "M9 5l7 7-7 7" }));
    } else if (name === "pencil") {
      svg.appendChild(svgEl("path", { d: "M12 20H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h5" }));
      svg.appendChild(svgEl("path", { d: "M18.4 3.6a2 2 0 0 1 2.8 2.8L13 14.6 9 15.6l1-4z" }));
    } else if (name === "send") {
      svg.appendChild(svgEl("path", { d: "M12 19V5M6 11l6-6 6 6" }));
    } else if (name === "info") {
      svg.appendChild(svgEl("circle", { cx: "12", cy: "12", r: "9" }));
      svg.appendChild(svgEl("path", { d: "M12 11v5.5M12 7.6v.1" }));
    } else if (name === "phone") {
      svg.appendChild(svgEl("rect", { x: "7", y: "2.5", width: "10", height: "19", rx: "2.5" }));
      svg.appendChild(svgEl("path", { d: "M11 18.2h2" }));
    } else if (name === "settings") {
      svg.appendChild(svgEl("path", { d: "M4 7h9M19 7h1M4 17h1M11 17h9" }));
      svg.appendChild(svgEl("circle", { cx: "16", cy: "7", r: "2.6" }));
      svg.appendChild(svgEl("circle", { cx: "8", cy: "17", r: "2.6" }));
    } else if (name === "look") {
      svg.appendChild(svgEl("circle", { cx: "12", cy: "12", r: "4" }));
      svg.appendChild(svgEl("path", { d: "M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6L7 7M17 17l1.4 1.4M18.4 5.6L17 7M7 17l-1.4 1.4" }));
    } else if (name === "status") {
      svg.appendChild(svgEl("path", { d: "M3 12h4l3-8 4 16 3-8h4" }));
    } else if (name === "shield") {
      svg.appendChild(svgEl("path", { d: "M12 2l8 4v6c0 5-3.4 9.7-8 10-4.6-.3-8-5-8-10V6l8-4z" }));
    }
    return svg;
  }

  function makeBrandIcon() {
    const img = el("img", "brand-icon");
    img.src = "/assets/icon.png";
    img.alt = "";
    return img;
  }

  function mountStaticIcons() {
    [dom.authLogoSlot, dom.brandLogoSlot].forEach(function (slot) {
      clearNode(slot);
      slot.appendChild(makeBrandIcon());
    });
    [
      [dom.listAddBtn, "plus"], [dom.sidebarCloseBtn, "close"], [dom.mobileMenuIcon, "back"], [dom.chatNewSessionBtn, "pencil"],
      [dom.plusBtn, "plus"], [dom.sendIcon, "send"], [dom.popupBack, "back"], [dom.popupClose, "close"],
      [dom.globalRefreshIcon, "refresh"], [dom.logoutIcon, "logout"]
    ].forEach(function (item) {
      clearNode(item[0]);
      item[0].appendChild(makeSvgIcon(item[1], ""));
    });
    document.querySelectorAll(".nav-item-icon[data-icon]").forEach(function (slot) {
      clearNode(slot);
      slot.appendChild(makeSvgIcon(slot.getAttribute("data-icon"), ""));
    });
  }

  function safeStr(val) {
    if (val === null || val === undefined) {
      return "";
    }
    return typeof val === "string" ? val : String(val);
  }

  function truncate(str, maxLen) {
    const text = safeStr(str).replace(/\s+/g, " ").trim();
    if (text.length <= maxLen) {
      return text;
    }
    return text.slice(0, Math.max(0, maxLen - 1)) + "…";
  }

  function parseCsv(val) {
    return safeStr(val)
      .split(",")
      .map(function (s) { return s.trim(); })
      .filter(Boolean);
  }

  function toCsv(val) {
    if (Array.isArray(val)) {
      return val.map(safeStr).filter(Boolean).join(", ");
    }
    return safeStr(val);
  }

  function shortHash(raw) {
    const s = safeStr(raw).trim();
    if (s.length <= 16) return s;
    return s.slice(0, 8) + "…" + s.slice(-6);
  }

  function makeHashPill(rawHash, labelPrefix) {
    const full = safeStr(rawHash).trim();
    const wrap = el("div", "hash-row");
    if (labelPrefix) {
      wrap.appendChild(el("span", "hash-label", labelPrefix));
    }
    const expanded = state.expandedHashes.has(full);
    const btn = el("button", "hash-pill" + (expanded ? " is-expanded" : ""), expanded ? full : shortHash(full));
    btn.type = "button";
    btn.setAttribute("data-action", "hash:" + full);
    btn.setAttribute("title", full + " — " + t("evolveHashExpand"));
    btn.addEventListener("click", function () {
      if (state.expandedHashes.has(full)) state.expandedHashes.delete(full);
      else state.expandedHashes.add(full);
      scheduleRender({ jev: true, skills: true, ontology: true, cua: true });
    });
    wrap.appendChild(btn);
    return wrap;
  }

  function makeMeter(value, maxVal, toneClass, ariaLabel) {
    const bar = document.createElement("progress");
    bar.className = "meter" + (toneClass ? " " + toneClass : "");
    const maxNum = Number(maxVal || 100);
    bar.setAttribute("max", String(maxNum));
    const clamped = Math.max(0, Math.min(maxNum, Number(value || 0)));
    bar.setAttribute("value", String(clamped));
    if (ariaLabel) bar.setAttribute("aria-label", ariaLabel);
    bar.value = clamped;
    return bar;
  }

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (n >= 1024 * 1024) return (n / (1024 * 1024)).toFixed(2) + " MiB";
    if (n >= 1024) return (n / 1024).toFixed(1) + " KiB";
    return n + " B";
  }

  function formatLatency(ms) {
    if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) return "";
    if (ms >= 1000) return (ms / 1000).toFixed(ms >= 10000 ? 1 : 2) + "s";
    return Math.round(ms) + "ms";
  }

  function formatTimestamp(raw, compact) {
    if (raw === null || raw === undefined || raw === "") return "—";
    let date = null;
    if (typeof raw === "number" && Number.isFinite(raw)) {
      date = new Date(raw < 1e12 ? raw * 1000 : raw);
    } else if (typeof raw === "string") {
      const trimmed = raw.trim();
      if (/^\d+$/.test(trimmed)) {
        const num = Number(trimmed);
        date = new Date(num < 1e12 ? num * 1000 : num);
      } else {
        date = new Date(trimmed);
      }
    }
    if (!date || Number.isNaN(date.getTime())) return safeStr(raw);
    const pad = function (n) { return n < 10 ? "0" + n : String(n); };
    const time = pad(date.getHours()) + ":" + pad(date.getMinutes()) + ":" + pad(date.getSeconds());
    if (compact) return time;
    return date.getFullYear() + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate()) + " " + time;
  }

  function botColorIndex(slug) {
    const s = safeStr(slug);
    let h = 0;
    for (let i = 0; i < s.length; i += 1) {
      h = (h * 31 + s.charCodeAt(i)) % 5;
    }
    return Math.abs(h);
  }

  function botMonogram(botOrSlug) {
    const src = typeof botOrSlug === "string"
      ? botOrSlug
      : safeStr((botOrSlug && (botOrSlug.name || botOrSlug.slug)) || "");
    // Whole characters: half of an emoji is not one.
    const chars = Array.from(src.normalize("NFC").trim());
    const words = chars.map(function (c) { return /[\p{L}\p{N}]/u.test(c) ? c : (/[\s_-]/.test(c) ? " " : ""); }).join("").split(" ").filter(Boolean);
    if (words.length === 0) return chars[0] || "JB";
    const first = Array.from(words[0]);
    return (first[0] + (words.length >= 2 ? Array.from(words[1])[0] : (first[1] || ""))).toUpperCase();
  }

  function kindLabel(kind) {
    if (kind === "discord") return t("kindDiscord");
    if (kind === "slack") return t("kindSlack");
    if (kind === "room") return t("kindRoom");
    return t("kindDirect");
  }

  function makeKindBadge(kind) {
    const k = ["direct", "discord", "slack", "room"].indexOf(kind) >= 0 ? kind : "direct";
    return el("span", "kind-badge is-" + k, kindLabel(k));
  }

  function isTerminalState(taskState) {
    return taskState === "done" || taskState === "failed" || taskState === "cancelled";
  }

  function statusLabel(taskState) {
    if (taskState === "queued") return t("statusQueued");
    if (taskState === "running") return t("statusRunning");
    if (taskState === "needs_confirm") return t("statusNeedsConfirm");
    if (taskState === "done") return t("statusDone");
    if (taskState === "failed") return t("statusFailed");
    if (taskState === "cancelled") return t("statusCancelled");
    return safeStr(taskState);
  }

  function makeStatusPill(taskState) {
    const safeState = safeStr(taskState).replace(/[^a-z0-9_]/gi, "") || "queued";
    const pill = el("span", "status-pill status-" + safeState);
    if (safeState === "running") {
      const spin = el("span", "spinner");
      spin.setAttribute("aria-hidden", "true");
      pill.appendChild(spin);
    }
    pill.appendChild(document.createTextNode(statusLabel(safeState)));
    return pill;
  }

  /* --- Short messages: one at a time, in a place of their own, so that they never cover a question --- */
  // Errors that wait until the one that is shown was closed.
  let laterErrors = [];

  /* An error stays until it is closed. Any other message goes by itself, and it takes the place of an
     error too: it answers something the owner did after that. */
  function showToast(message, kind) {
    const shown = dom.toastContainer.firstChild;
    if (kind !== "error" || !shown || shown.getAttribute("role") !== "alert") { drawToast(message, kind); return; }
    if (laterErrors.concat(shown.firstChild.textContent).indexOf(message) < 0) laterErrors.push(message);
  }

  function drawToast(message, kind) {
    const toast = el("div", "toast" + (kind ? " is-" + kind : ""));
    toast.setAttribute("role", kind === "error" ? "alert" : "status");
    toast.appendChild(el("span", "toast-text", message));
    const close = el("button", "icon-btn toast-close");
    close.type = "button";
    close.setAttribute("aria-label", t("popupClose"));
    close.appendChild(makeSvgIcon("close", ""));
    close.addEventListener("click", function () { endToast(toast); });
    toast.appendChild(close);
    keepThreadEnd(function () {
      clearNode(dom.toastContainer);
      placeToasts();
      dom.toastContainer.appendChild(toast);
    });
    if (kind !== "error") window.setTimeout(function () { fadeToast(toast); }, TOAST_TTL_MS + 30 * message.length);
  }

  function endToast(toast) {
    if (!toast.isConnected) return;
    const hadFocus = toast.contains(document.activeElement);
    keepThreadEnd(function () { toast.remove(); });
    if (laterErrors.length > 0) drawToast(laterErrors.shift(), "error");
    if (hadFocus) (dom.toastContainer.querySelector("button") || (state.page ? dom.popupTitle : (isNarrow() ? dom.chatNameBtn : dom.promptInput))).focus({ preventScroll: true });
  }

  /* The time is over. While somebody reads it or is on its button, it stays a little longer. The answers
     to a question must not move under a finger, so beside one its place is only given back after the
     next click. */
  function fadeToast(toast) {
    if (!toast.isConnected) return;
    if (toast.matches(":hover, :focus-within")) { window.setTimeout(function () { fadeToast(toast); }, 1000); return; }
    const near = state.page ? byId(PAGES[state.page].node) : dom.mainColumn;
    if (!near.querySelector(".confirm-card")) { endToast(toast); return; }
    toast.classList.add("is-gone");
    document.addEventListener("click", function () { endToast(toast); }, { once: true });
  }

  /* Above the message field, or above the foot of what lies over it. */
  function placeToasts() {
    const signIn = !dom.authOverlay.hidden;
    const list = !state.page && state.drawerOpen;
    const box = signIn ? dom.authForm.parentNode : (state.page ? dom.popup : (list ? dom.navSidebar : dom.composerForm.parentNode));
    const next = signIn ? null : (state.page ? dom.popupFoot : (list ? dom.listNote : box.querySelector(":scope > :not(#toast-container)")));
    if (dom.toastContainer.parentNode === box && dom.toastContainer.nextElementSibling === next) return;
    box.insertBefore(dom.toastContainer, next);
  }

  function clearToasts() {
    laterErrors = [];
    clearNode(dom.toastContainer);
  }

  /* Something below the messages grows or shrinks: whoever read the last ones still sees them. */
  function keepThreadEnd(change) {
    const box = dom.threadScroll;
    const atEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 96;
    change();
    if (atEnd) box.scrollTop = box.scrollHeight;
  }

  function copyText(text) {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).then(
        function () { showToast(t("agentsCopied"), "success"); },
        function () { showToast(t("agentsCopyFallback") + text, "error"); }
      );
    } else {
      showToast(t("agentsCopyFallback") + text, "error");
    }
  }

