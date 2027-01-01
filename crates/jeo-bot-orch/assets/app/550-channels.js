  /* --- Slack and Discord --- */
  /* Page "channels": one row for each channel with its state. A tap leads to what belongs to it. */
  function renderChannelsView() {
    reconcileChildren(dom.channelsGrid, state.channels.length > 0 ? state.channels : [null], function (ch) { return ch ? ch.name : ""; }, function (ch) {
      return JSON.stringify([state.lang, state.isOwner, ch && [ch.name, ch.kind, ch.bot_slug, channelWord(ch), botName(ch.bot_slug)]]);
    }, function (ch) { return ch ? buildChannelRow(ch) : el("p", "empty-state", t("channelsEmpty")); });
    const hosting = hostingUi.data;
    const canKeep = state.channels.length > 0 && Boolean(hosting && hosting.can_manage);
    reconcileChildren(dom.ingressBanner, canKeep ? ["again", "addresses"] : ["addresses"], function (name) { return name; }, function (name) {
      if (name === "again") return JSON.stringify([state.lang, hosting.config.resume_channels, hostingUi.tries]);
      return JSON.stringify([state.lang, state.isOwner, hosting && hosting.public_origin, state.ingressPaths]);
    }, function (name) { return name === "again" ? makeKeepSwitch("resume_channels", "hostChannels") : buildIngress(hosting); });
    renderConnectorsCatalog();
  }

  function buildChannelRow(ch) {
    const word = channelWord(ch);
    const row = makeButton("channel-about:" + ch.name, "", "", function () { openPopup("about", chatKey("channel", ch.name)); });
    row.className = "chat-row channel-row";
    row.appendChild(makeRowFace({ kind: ch.kind, faces: [] }));
    const main = el("span", "chat-row-main");
    main.appendChild(el("strong", "chat-row-name", channelTitle(ch.kind, ch.name)));
    main.appendChild(el("span", "chat-row-text" + (word.isBad ? " is-bad" : ""), word.text + " · " + botName(ch.bot_slug)));
    row.appendChild(main);
    row.appendChild(makeSvgIcon("next", "is-sm"));
    return row;
  }

  /* The addresses for webhooks. Few need them, so they stay folded. */
  function buildIngress(hosting) {
    const box = el("div", "fold-line");
    const summary = el("summary", "team-fold-head", t("ingressTitle"));
    const fold = makeFold("ingress", summary, "team-fold");
    const list = el("div", "fold-body");
    const publicOrigin = safeStr(hosting && hosting.public_origin);
    const origin = publicOrigin || window.location.origin;
    if (hosting && !publicOrigin) {
      const note = el("div", "alert-banner is-info team-banner");
      note.appendChild(el("span", "", t("ingressLocalOnly")));
      if (state.isOwner) note.appendChild(makeButton("ingress-address", "btn-ghost btn-sm", t("ingressSetAddress"), openHostingAddress));
      list.appendChild(note);
    }
    [["slack", "ingressSlackSig"], ["discord", "ingressDiscordSig"]].forEach(function (item) {
      const url = origin + safeStr(state.ingressPaths[item[0]]);
      const part = el("div", "ingress-item");
      const head = el("div", "ingress-item-head");
      head.appendChild(makeKindBadge(item[0]));
      head.appendChild(el("span", "badge badge-live", t(item[1])));
      part.appendChild(head);
      const row = el("div", "ingress-url-row");
      row.appendChild(el("code", "ingress-url-code", url));
      const copy = makeButton("ingress-copy:" + item[0], "btn-ghost btn-sm", t("agentsCopyBtn"), function () { copyText(url); });
      copy.setAttribute("aria-label", t("agentsCopyBtn") + ": " + url);
      row.appendChild(copy);
      part.appendChild(row);
      list.appendChild(part);
    });
    fold.appendChild(list);
    box.appendChild(fold);
    box.appendChild(explain(summary, t("ingressTitle"), "ingressSubtitle"));
    return box;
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

  /* What keeps JeoBts from reading a channel, or from posting there. The server would refuse both. */
  function whyNotRead(ch) {
    if (!ch.token_env || !ch.channel_id) return t("channelNoWay");
    return (ch.env_status || {}).token_env_set ? "" : tf("channelMissing", { names: ch.token_env });
  }

  function whyNotPost(ch) {
    return ch.webhook_env || (ch.token_env && ch.channel_id) ? "" : t("channelNoPost");
  }

  /* Why the bot cannot answer in the channel, and the button that leads to where it is changed. */
  function buildChannelProblem(ch) {
    const note = el("div", "alert-banner is-warn team-banner");
    if (ch.problems.length > 0) {
      const first = ch.problems[0];
      const text = channelProblemText(ch.problems);
      note.appendChild(first.agents.length > 0 ? textWithDot("banner-text", text, t("rowCannot"), "channelFilesTip", { agents: aiNames(first.agents) }) : el("div", "banner-text", text));
      // A paired device may change neither.
      if (state.isOwner) {
        const inBot = isFixedInBot(first);
        note.appendChild(makeButton("channel-fix:" + ch.name, "btn-ghost btn-sm", t(inBot ? "channelFixBot" : "channelFixAi"), function () {
          if (inBot) openBotEditor(first.bot, "mode");
          else openAiSetup();
        }));
      }
      return note;
    }
    const env = ch.env_status || {};
    const missing = ["webhook_env", "token_env", "signing_secret_env", "public_key_env"].filter(function (name) { return ch[name] && !env[name + "_set"]; });
    note.appendChild(el("span", "", missing.length > 0 ? tf("channelMissing", { names: missing.map(function (name) { return ch[name]; }).join(", ") }) : t("channelNoWay")));
    if (state.isOwner) note.appendChild(makeButton("channel-edit-now:" + ch.name, "btn-ghost btn-sm", t("channelEdit"), function () { openChannelCreateForm(ch); }));
    return note;
  }

  /* How often and how it looks for new messages: what was chosen here, else what runs now. */
  function channelPoll(ch) {
    const listener = ch.listener || {};
    return Object.assign({ interval_secs: Number(listener.interval_secs || 15), dry_run: Boolean(listener.dry_run) }, state.channelPollDrafts[ch.name]);
  }

  /* Start or stop listening. While it runs, a new choice needs a new start. */
  async function listenToChannel(ch, on, again) {
    const why = on ? whyNotRead(ch) : "";
    if (why) { showToast(why, "warn"); return false; }
    const poll = channelPoll(ch);
    if (again && !(await channelAction(ch.name, "/listen/stop", {}, ""))) return false;
    if (!on) return channelAction(ch.name, "/listen/stop", {}, t("channelToastPollStop") + ch.name);
    const ok = await channelAction(ch.name, "/listen/start", poll, t("channelToastPollStart") + ch.name);
    // Something else may have been chosen meanwhile.
    if (ok && JSON.stringify(channelPoll(ch)) === JSON.stringify(poll)) delete state.channelPollDrafts[ch.name];
    return ok;
  }

  /* The switch, how often, and only reading. */
  function buildListening(ch, busyWith) {
    const box = el("div", "card-field card-listen");
    const isRunning = Boolean(ch.listener && ch.listener.running);
    const poll = channelPoll(ch);
    const keep = function (change) { state.channelPollDrafts[ch.name] = Object.assign(channelPoll(ch), change); };
    // Whether it runs, and how, is asked when it is its turn: another choice may be on its way.
    const restart = function () {
      busyWith(async function () {
        const now = findChannel(ch.name);
        const listener = (now && now.listener) || {};
        const wants = channelPoll(now || ch);
        const isNew = Number(listener.interval_secs) !== wants.interval_secs || Boolean(listener.dry_run) !== wants.dry_run;
        return Boolean(listener.running) && isNew && listenToChannel(now, true, true);
      });
    };

    box.appendChild(makeSwitch("channel-listen:" + ch.name, t("aboutListen"), ["aboutListenTip", { bot: botName(ch.bot_slug) }], isRunning, function (on) {
      busyWith(function () { return listenToChannel(ch, on, false); });
    }));
    const secs = makeNumber("channel-secs:" + ch.name, poll.interval_secs, 5, 3600, function () {});
    secs.addEventListener("change", function () {
      const value = Math.min(3600, Math.max(5, Math.round(Number(secs.value)) || 15));
      secs.value = String(value);
      if (value === channelPoll(ch).interval_secs) return;
      keep({ interval_secs: value });
      restart();
    });
    const every = makeField(t("aboutEvery"), secs);
    every.classList.add("is-inline");
    box.appendChild(every);
    box.appendChild(makeSwitch("channel-dry:" + ch.name, t("aboutTest"), "aboutTestTip", poll.dry_run, function (on) {
      keep({ dry_run: on });
      restart();
    }));
    return box;
  }

  function buildChannelTimes(ch) {
    const listener = ch.listener || {};
    const box = el("div", "card-facts");
    // For the owner the switch says it, and the line above why it does not work.
    if (!state.isOwner && isChannelConnected(ch)) box.appendChild(el("p", "", channelWord(ch).text));
    if (listener.last_poll_at) box.appendChild(el("p", "", tf("aboutLastLook", { time: formatTimestamp(listener.last_poll_at, true) })));
    if (listener.last_error) box.appendChild(el("p", "msg-error", tf("aboutLastErr", { text: safeStr(listener.last_error) })));
    return box;
  }

  function buildChannelLog(ch) {
    const fold = makeFold("channel-log:" + ch.name, el("summary", "team-fold-head", t("aboutLog")), "team-fold");
    const panel = el("div", "fold-body");
    const part = function (title, items, row) {
      if (items.length === 0) return;
      panel.appendChild(el("span", "compact-label", title + " (" + items.length + ")"));
      const list = el("div", "audit-list");
      items.slice(0, 8).forEach(function (item) { list.appendChild(row(item)); });
      panel.appendChild(list);
    };
    const line = function (name, time, detail) {
      const row = el("div", "audit-row");
      const top = el("div", "audit-row-top");
      top.appendChild(el("span", "mono-cell", safeStr(name)));
      top.appendChild(el("span", "task-time", formatTimestamp(time, false)));
      row.appendChild(top);
      if (detail) row.appendChild(el("div", "audit-row-reason", formatAuditDetail(detail)));
      return row;
    };
    const events = Array.isArray(ch.recent_events) ? ch.recent_events : [];
    const audits = Array.isArray(ch.recent_audit) ? ch.recent_audit : [];
    if (events.length === 0 && audits.length === 0) panel.appendChild(el("p", "card-note", t("channelAuditEmpty")));
    part(t("channelRecentEvents"), events, function (item) { return line(item.event_id, item.created_at); });
    part(t("channelRecentAudit"), audits, function (item) { return line(item.action, item.created_at, item.detail); });
    fold.appendChild(panel);
    return fold;
  }

  /* What only few need: how it is set, what happened, and how to end it. */
  function buildChannelMore(ch, onceWith) {
    const fold = makeFold("channel:" + ch.name, el("summary", "team-fold-head", t("more")), "team-fold");
    const body = el("div", "fold-body");
    const env = ch.env_status || {};
    const listener = ch.listener || {};
    const room = ch.room_id ? getRoomById(ch.room_id) : null;
    const dry = { dry_run: Boolean(state.executor.dry_run) };

    const facts = el("div", "card-facts");
    if (ch.channel_id) facts.appendChild(el("p", "", tf("aboutChannelId", { id: safeStr(ch.channel_id) })));
    if (ch.room_id) facts.appendChild(el("p", "", t("kindRoom") + ": " + safeStr(room ? room.name : ch.room_id)));
    if (ch.require_mention) facts.appendChild(el("p", "", t("aboutMention")));
    const pills = el("div", "channel-env-matrix");
    pills.appendChild(makeEnvPill(t("envToken"), ch.token_env, env.token_env_set));
    pills.appendChild(makeEnvPill(t("envWebhook"), ch.webhook_env, env.webhook_env_set));
    if (ch.kind === "slack") pills.appendChild(makeEnvPill(t("envSigning"), ch.signing_secret_env, env.signing_secret_env_set));
    else pills.appendChild(makeEnvPill(t("envPubkey"), ch.public_key_env, env.public_key_env_set));
    facts.appendChild(pills);
    if (ch.listener) {
      facts.appendChild(el("p", "", tf("aboutCounts", {
        polls: Number(listener.polls || 0), seen: Number(listener.fetched || 0), done: Number(listener.dispatched || 0),
        answers: Number(listener.replied || 0), errors: Number(listener.poll_errors || 0)
      })));
    }
    const list = makeLinkList([
      facts,
      makeLinkRow("channel-edit:" + ch.name, t("channelEdit"), "", function () { openChannelCreateForm(ch); }),
      makeLinkRow("about-thread", t("aboutThread"), "", function () { openPopup("thread", ch.name); }),
      makeActRow("channel-test:" + ch.name, t("channelTest"), function () {
        const why = whyNotPost(ch);
        if (why) showToast(why, "warn");
        else onceWith(function () { return channelAction(ch.name, "/test", dry, t("channelToastTested") + ch.name); });
      })
    ]);
    const again = makeActRow("channel-cursor:" + ch.name, t("startAgain"), function () {
      onceWith(function () { return channelAction(ch.name, "/reset-cursor", {}, t("channelToastCursorReset") + ch.name); });
    });
    list.appendChild(again);
    list.appendChild(explain(again, t("startAgain"), "startAgainNote"));
    list.appendChild(makeLossRow("channel-remove:" + ch.name, "del_ch:" + ch.name, "channelRemove", "channelConfirmRemove", function () { removeChannel(ch.name); }));
    body.appendChild(list);
    body.appendChild(buildChannelLog(ch));
    fold.appendChild(body);
    return fold;
  }

  /* All about a channel. A paired phone only sees how it is: the server lets it change nothing there. */
  function buildChannelCard(ch) {
    const card = el("div", "about-parts channel-card");
    card.setAttribute("data-channel-card", ch.name);
    // Until the server has answered the card stays as it is. Then the switch shows what is true. What is
    // chosen meanwhile comes after it, or a start would meet the stop of another choice.
    let works = 0;
    let queue = Promise.resolve();
    const busyWith = function (work) {
      works += 1;
      card.setAttribute("data-busy", "1");
      queue = queue.then(work).finally(function () {
        works -= 1;
        if (works > 0) return;
        card.removeAttribute("data-busy");
        renderedSigs.delete(card.closest("[data-node-key]"));
        scheduleRender({ channels: true });
      });
      return queue;
    };
    // A row that does something once. A double tap must not do it twice.
    const onceWith = function (work) { if (works === 0) busyWith(work); };
    if (!isChannelConnected(ch)) card.appendChild(buildChannelProblem(ch));
    const list = el("div", "link-list");
    if (state.isOwner) list.appendChild(buildListening(ch, busyWith));
    const times = buildChannelTimes(ch);
    if (times.childNodes.length > 0) list.appendChild(times);
    // While it listens it looks by itself, and the server refuses a second look.
    if (state.isOwner && !(ch.listener && ch.listener.running)) {
      const look = makeActRow("channel-poll:" + ch.name, t("aboutPollOnce"), function () {
        const why = whyNotRead(ch);
        if (why) { showToast(why, "warn"); return; }
        onceWith(async function () {
          const id = await ensureChannelSession(ch.name);
          return Boolean(id) && pollChannelOnce(id);
        });
      });
      list.appendChild(look);
      list.appendChild(explain(look, t("aboutPollOnce"), "sessionPollOnceHint"));
    }
    if (list.childNodes.length > 0) card.appendChild(list);
    if (state.isOwner) card.appendChild(buildChannelMore(ch, onceWith));
    return card;
  }

  PAGES.channels = {
    size: "page", node: "view-channels", tip: "tipChannels", marks: ["channels"], looks: /^(ingress-copy|channel-about):/,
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
