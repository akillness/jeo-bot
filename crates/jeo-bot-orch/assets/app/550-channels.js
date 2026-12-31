  /* Discord & Slack Channels View */
  function renderChannelsView() {
    // Dynamic Webhook Ingress Banner (zero literal schemes!)
    const restoreIngressFocus = captureActionFocus(dom.ingressBanner);
    clearNode(dom.ingressBanner);
    const iHead = el("div", "card-head");
    const iTitles = el("div");
    iTitles.appendChild(el("h3", "card-title", t("ingressTitle")));
    iTitles.appendChild(el("p", "sub-section-subtitle", t("ingressSubtitle")));
    iHead.appendChild(iTitles);
    dom.ingressBanner.appendChild(iHead);

    const grid = el("div", "ingress-grid");
    const hosting = hostingUi.data;
    const publicOrigin = safeStr(hosting && hosting.public_origin);
    const origin = publicOrigin || window.location.origin;
    if (hosting && !publicOrigin) {
      const note = el("div", "alert-banner is-info team-banner");
      note.appendChild(el("span", "", t("ingressLocalOnly")));
      note.appendChild(makeButton("ingress-address", "btn-ghost btn-xs", t("ingressSetAddress"), openHostingAddress));
      dom.ingressBanner.appendChild(note);
    }
    const makeIngressItem = function (platform, pathStr, sigLabel) {
      const item = el("div", "ingress-item");
      const h = el("div", "ingress-item-head");
      h.appendChild(makeKindBadge(platform));
      h.appendChild(el("span", "badge badge-live", sigLabel));
      item.appendChild(h);
      const url = origin + safeStr(pathStr);
      const row = el("div", "ingress-url-row");
      row.appendChild(el("code", "ingress-url-code", url));
      const cBtn = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
      cBtn.type = "button";
      cBtn.setAttribute("data-action", "ingress-copy:" + platform);
      cBtn.setAttribute("aria-label", t("agentsCopyBtn") + ": " + url);
      cBtn.addEventListener("click", function () { copyText(url); });
      row.appendChild(cBtn);
      item.appendChild(row);
      return item;
    };
    grid.appendChild(makeIngressItem("slack", state.ingressPaths.slack, t("ingressSlackSig")));
    grid.appendChild(makeIngressItem("discord", state.ingressPaths.discord, t("ingressDiscordSig")));
    dom.ingressBanner.appendChild(grid);
    restoreIngressFocus();

    // Channel Cards Grid (skip replacing a held card during SSE)
    const restoreFocus = captureActionFocus(dom.channelsGrid);

    if (state.channels.length === 0) {
      clearNode(dom.channelsGrid);
      const empty = el("div", "empty-state", t("channelsEmpty"));
      const cta = el("button", "btn btn-primary btn-sm", t("connectChannelBtn"));
      cta.type = "button";
      cta.addEventListener("click", function () { openChannelCreateForm(null); });
      empty.appendChild(cta);
      dom.channelsGrid.appendChild(empty);
      return;
    }

    const existingByName = Object.create(null);
    const oldNodes = Array.prototype.slice.call(dom.channelsGrid.children);
    for (let i = 0; i < oldNodes.length; i += 1) {
      const nm = oldNodes[i].getAttribute("data-channel-card");
      if (nm) existingByName[nm] = oldNodes[i];
      else dom.channelsGrid.removeChild(oldNodes[i]);
    }
    const desired = new Set();
    for (let i = 0; i < state.channels.length; i += 1) {
      const ch = state.channels[i];
      desired.add(ch.name);
      const existing = existingByName[ch.name] || null;
      if (existing && isCardHeld(existing)) { state.dirty.channels = true; continue; }
      const card = buildChannelCard(ch);
      if (existing) dom.channelsGrid.replaceChild(card, existing);
      else dom.channelsGrid.appendChild(card);
    }
    Object.keys(existingByName).forEach(function (nm) {
      if (!desired.has(nm) && existingByName[nm].parentNode === dom.channelsGrid) {
        dom.channelsGrid.removeChild(existingByName[nm]);
      }
    });
    restoreFocus();
  }

  function makeEnvPill(label, envName, isSet) {
    const hasName = Boolean(safeStr(envName).trim());
    let cls = "env-pill";
    let status = t("envUnset");
    if (isSet === true) { cls += " is-ready"; status = t("envReady"); }
    else if (hasName) { cls += " is-missing"; status = t("envMissing"); }
    return el("span", cls, hasName ? (label + ": " + envName + " · " + status) : (label + ": " + status));
  }

  /* Can its bot hear and answer there? It needs its secrets for that, or it listens already. */
  function isChannelConnected(ch) {
    const env = ch.env_status || {};
    const asBot = Boolean(env.token_env_set && ch.channel_id);
    const hears = asBot || Boolean(env.signing_secret_env_set || env.public_key_env_set);
    const listens = Boolean(ch.listener && ch.listener.running);
    return ch.problems.length === 0 && (listens || (hears && (asBot || Boolean(env.webhook_env_set))));
  }

  function buildChannelCard(ch) {
    const card = el("div", "glass-card channel-card");
    card.setAttribute("data-channel-card", ch.name);

    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(makeKindBadge(ch.kind));
    left.appendChild(el(isPage("about") ? "h4" : "h3", "card-title", safeStr(ch.name)));
    if (ch.bot_slug) left.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(ch.bot_slug)));
    if (ch.room_id) {
      const rm = getRoomById(ch.room_id);
      left.appendChild(el("span", "meta-pill", t("kindRoom") + ": " + safeStr(rm ? rm.name : ch.room_id)));
    }
    if (ch.require_mention) left.appendChild(el("span", "meta-pill", "@mention"));
    head.appendChild(left);
    if (ch.channel_id) head.appendChild(el("span", "mono-cell agent-slug", "id: " + safeStr(ch.channel_id)));
    card.appendChild(head);

    if (ch.problems.length > 0) {
      const first = ch.problems[0];
      const note = el("div", "alert-banner is-warn team-banner");
      note.appendChild(el("span", "", channelProblemText(ch.problems)));
      // A paired device may change neither.
      if (state.isOwner) {
        const inBot = isFixedInBot(first);
        note.appendChild(makeButton("channel-fix:" + ch.name, "btn-ghost btn-xs", t(inBot ? "channelFixBot" : "channelFixAi"), function () {
          if (inBot) openBotEditor(first.bot, "mode");
          else openAiSetup();
        }));
      }
      card.appendChild(note);
    }

    // Env Readiness Matrix
    const es = ch.env_status || {};
    const envRow = el("div", "channel-env-matrix");
    envRow.appendChild(makeEnvPill(t("envWebhook"), ch.webhook_env, es.webhook_env_set));
    envRow.appendChild(makeEnvPill(t("envToken"), ch.token_env, es.token_env_set));
    if (ch.kind === "slack") {
      envRow.appendChild(makeEnvPill(t("envSigning"), ch.signing_secret_env, es.signing_secret_env_set));
    } else {
      envRow.appendChild(makeEnvPill(t("envPubkey"), ch.public_key_env, es.public_key_env_set));
    }
    card.appendChild(envRow);

    // Live Polling Box
    const listener = ch.listener || {};
    const isRunning = Boolean(listener.running);
    const pDraft = state.channelPollDrafts[ch.name] || {
      interval_secs: Number(listener.interval_secs || 15),
      dry_run: Boolean(listener.dry_run)
    };
    const pollBox = el("div", "poll-box");
    const pHead = el("div", "poll-box-head");
    const pStatus = el("div", "confirm-card-idline");
    pStatus.appendChild(el("span", "poll-dot" + (isRunning ? " is-running" : "")));
    pStatus.appendChild(el("span", "badge " + (isRunning ? "badge-live" : "badge-neutral"), isRunning ? t("pollRunning") : t("pollIdle")));
    if (ch.cursor) pStatus.appendChild(el("span", "meta-pill", "cursor: " + truncate(safeStr(ch.cursor), 18)));
    pHead.appendChild(pStatus);

    // A paired device sees how the channel is, and may not listen, write or change anything there.
    const pControls = el("div", "poll-controls");
    const intLbl = el("label", "compact-control");
    intLbl.appendChild(el("span", "compact-label", t("pollIntervalLabel")));
    const intInp = el("input", "text-input poll-interval-input");
    intInp.type = "number";
    intInp.min = "5";
    intInp.max = "3600";
    intInp.value = String(pDraft.interval_secs);
    intInp.addEventListener("input", function () {
      pDraft.interval_secs = Math.max(5, Number(intInp.value || 15));
      state.channelPollDrafts[ch.name] = pDraft;
    });
    intLbl.appendChild(intInp);
    pControls.appendChild(intLbl);

    const dryLbl = el("label", "checkbox-label");
    const dryCb = document.createElement("input");
    dryCb.type = "checkbox";
    dryCb.checked = Boolean(pDraft.dry_run);
    dryCb.addEventListener("change", function () {
      pDraft.dry_run = dryCb.checked;
      state.channelPollDrafts[ch.name] = pDraft;
    });
    dryLbl.appendChild(dryCb);
    dryLbl.appendChild(el("span", "", t("pollDryRun")));
    pControls.appendChild(dryLbl);

    if (isRunning) {
      const stopBtn = el("button", "btn btn-danger btn-xs", t("pollStop"));
      stopBtn.type = "button";
      stopBtn.setAttribute("data-action", "channel-listen:" + ch.name);
      stopBtn.addEventListener("click", function () {
        channelAction(ch.name, "/listen/stop", {}, t("channelToastPollStop") + ch.name);
      });
      pControls.appendChild(stopBtn);
    } else {
      const startBtn = el("button", "btn btn-primary btn-xs", t("pollStart"));
      startBtn.type = "button";
      startBtn.setAttribute("data-action", "channel-listen:" + ch.name);
      startBtn.addEventListener("click", function () {
        const secs = Math.max(5, Number(intInp.value || 15));
        channelAction(ch.name, "/listen/start", { interval_secs: secs, dry_run: dryCb.checked }, t("channelToastPollStart") + ch.name);
      });
      pControls.appendChild(startBtn);
    }
    if (state.isOwner) pHead.appendChild(pControls);
    pollBox.appendChild(pHead);

    const counters = el("div", "poll-counters");
    counters.appendChild(el("span", "", Number(listener.polls || 0) + " " + t("pollStatPolls")));
    counters.appendChild(el("span", "", Number(listener.fetched || 0) + " " + t("pollStatFetched")));
    counters.appendChild(el("span", "", Number(listener.dispatched || 0) + " " + t("pollStatDispatched")));
    counters.appendChild(el("span", "", Number(listener.replied || 0) + " " + t("pollStatReplied")));
    counters.appendChild(el("span", "", Number(listener.poll_errors || 0) + " " + t("pollStatErrors")));
    if (listener.last_poll_at) {
      counters.appendChild(el("span", "", t("pollLastAt") + ": " + formatTimestamp(listener.last_poll_at, true)));
    }
    pollBox.appendChild(counters);
    if (listener.last_error) {
      pollBox.appendChild(el("div", "msg-error", t("pollLastErr") + ": " + safeStr(listener.last_error)));
    }
    card.appendChild(pollBox);

    // Inline Send Message
    const sendRow = el("div", "channel-send-row");
    const sendInp = el("input", "text-input input-sm");
    sendInp.type = "text";
    sendInp.placeholder = t("channelSendPlaceholder");
    sendInp.setAttribute("aria-label", safeStr(ch.name) + " " + t("channelSendPlaceholder"));
    sendInp.value = typeof state.channelDrafts[ch.name] === "string" ? state.channelDrafts[ch.name] : "";
    sendInp.addEventListener("input", function () {
      state.channelDrafts[ch.name] = sendInp.value;
    });
    const sendBtn = el("button", "btn btn-ghost btn-xs", t("channelSendBtn"));
    sendBtn.type = "button";
    sendBtn.setAttribute("data-action", "channel-send:" + ch.name);
    const submitSend = async function () {
      if (sendBtn.disabled) return;
      const txt = sendInp.value.trim();
      if (!txt) { showToast(t("toastEmptyPrompt"), "warn"); return; }
      sendBtn.disabled = true;
      card.setAttribute("data-busy", "1");
      let ok = false;
      try {
        ok = await channelAction(ch.name, "/send", { text: txt, dry_run: state.executor.dry_run ? true : false }, t("channelToastSent"));
      } finally {
        sendBtn.disabled = false;
        card.removeAttribute("data-busy");
        scheduleRender({ channels: true });
      }
      if (ok) {
        sendInp.value = "";
        delete state.channelDrafts[ch.name];
      }
    };
    sendBtn.addEventListener("click", submitSend);
    sendInp.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter") {
        e.preventDefault();
        submitSend();
      }
    });
    sendRow.appendChild(sendInp);
    sendRow.appendChild(sendBtn);
    if (state.isOwner) card.appendChild(sendRow);

    // Actions Row
    const acts = el("div", "session-actions");
    const leftActs = el("div", "session-actions-group");
    const testBtn = el("button", "btn btn-ghost btn-xs", t("channelTest"));
    testBtn.type = "button";
    testBtn.setAttribute("data-action", "channel-test:" + ch.name);
    testBtn.addEventListener("click", function () {
      channelAction(ch.name, "/test", { dry_run: state.executor.dry_run ? true : false }, t("channelToastTested") + ch.name);
    });
    if (state.isOwner) leftActs.appendChild(testBtn);

    const editBtn = el("button", "btn btn-ghost btn-xs", t("channelEdit"));
    editBtn.type = "button";
    editBtn.setAttribute("data-action", "channel-edit:" + ch.name);
    editBtn.addEventListener("click", function () { openChannelCreateForm(ch); });
    if (state.isOwner) leftActs.appendChild(editBtn);

    const cursorBtn = el("button", "btn btn-ghost btn-xs", t("channelResetCursor"));
    cursorBtn.type = "button";
    cursorBtn.setAttribute("data-action", "channel-cursor:" + ch.name);
    cursorBtn.addEventListener("click", function () {
      channelAction(ch.name, "/reset-cursor", {}, t("channelToastCursorReset") + ch.name);
    });
    if (state.isOwner) leftActs.appendChild(cursorBtn);

    const mkSessBtn = el("button", "btn btn-accent btn-xs", t("channelCreateSession"));
    mkSessBtn.type = "button";
    mkSessBtn.setAttribute("data-action", "channel-session:" + ch.name);
    mkSessBtn.addEventListener("click", function () { openChat(chatKey("channel", ch.name)); });
    leftActs.appendChild(mkSessBtn);
    acts.appendChild(leftActs);

    const rightActs = el("div", "session-actions-group");
    const expanded = state.expandedChannelAudit.has(ch.name);
    const auditBtn = el("button", "btn btn-ghost btn-xs", t("channelAuditToggle"));
    auditBtn.type = "button";
    auditBtn.setAttribute("data-action", "channel-audit:" + ch.name);
    auditBtn.addEventListener("click", function () {
      if (expanded) state.expandedChannelAudit.delete(ch.name);
      else state.expandedChannelAudit.add(ch.name);
      redrawCards();
    });
    rightActs.appendChild(auditBtn);

    const rmKey = "del_ch:" + ch.name;
    const confirming = state.pendingConfirmKey === rmKey;
    const rmBtn = el("button", "btn btn-danger btn-xs", confirming ? t("channelConfirmRemove") : t("channelRemove"));
    rmBtn.type = "button";
    rmBtn.setAttribute("data-action", "channel-remove:" + ch.name);
    rmBtn.addEventListener("click", function () {
      if (confirming) {
        state.pendingConfirmKey = null;
        channelAction(ch.name, "/remove", {}, t("channelToastRemoved") + ch.name);
      } else {
        state.pendingConfirmKey = rmKey;
        redrawCards();
      }
    });
    if (state.isOwner) rightActs.appendChild(rmBtn);
    acts.appendChild(rightActs);
    card.appendChild(acts);

    if (expanded) {
      const panel = el("div", "channel-audit-panel");
      const evts = Array.isArray(ch.recent_events) ? ch.recent_events : [];
      const audits = Array.isArray(ch.recent_audit) ? ch.recent_audit : [];
      if (evts.length === 0 && audits.length === 0) {
        panel.appendChild(el("div", "form-hint", t("channelAuditEmpty")));
      } else {
        if (evts.length > 0) {
          panel.appendChild(el("span", "compact-label", t("channelRecentEvents") + " (" + evts.length + ")"));
          const eList = el("div", "audit-list");
          for (let i = 0; i < Math.min(evts.length, 8); i += 1) {
            const r = el("div", "audit-row");
            const top = el("div", "audit-row-top");
            top.appendChild(el("span", "mono-cell", safeStr(evts[i].event_id)));
            top.appendChild(el("span", "task-time", formatTimestamp(evts[i].created_at, false)));
            r.appendChild(top);
            eList.appendChild(r);
          }
          panel.appendChild(eList);
        }
        if (audits.length > 0) {
          panel.appendChild(el("span", "compact-label", t("channelRecentAudit") + " (" + audits.length + ")"));
          const aList = el("div", "audit-list");
          for (let i = 0; i < Math.min(audits.length, 8); i += 1) {
            const a = audits[i];
            const r = el("div", "audit-row");
            const top = el("div", "audit-row-top");
            top.appendChild(el("span", "mono-cell", safeStr(a.action)));
            top.appendChild(el("span", "task-time", formatTimestamp(a.created_at, false)));
            r.appendChild(top);
            if (a.detail) r.appendChild(el("div", "audit-row-reason", formatAuditDetail(a.detail)));
            aList.appendChild(r);
          }
          panel.appendChild(aList);
        }
      }
      card.appendChild(panel);
    }

    return card;
  }

  PAGES.channels = {
    size: "page", node: "view-channels", tip: "tipChannels", marks: ["channels"], looks: /^(ingress-copy|channel-session|channel-audit):/,
    title: function () { return t("pageChannels"); },
    open: function () {
      loadOrch();
      loadHosting();
    },
    draw: function () {
      dom.channelCreateToggle.hidden = !state.isOwner;
      renderChannelsView();
    }
  };
