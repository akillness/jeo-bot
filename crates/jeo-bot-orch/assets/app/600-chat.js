  /* --- The conversation --- */
  const CHAT_I18N = {
    en: {
      newChat: "New conversation",
      headWaits: "waits for your OK",
      headWorkingBots: "{n} bots are working",
      channelEmpty: "Here you talk with {bot} alone. Messages from {channel} and the answers there are not shown here.",
      older: "Older messages",
      emptyHost: "{bot} shares your request with the team.",
      waitOne: "{bot}: {title}",
      waitMany: "{n} waiting · {bot}: {title}",
      look: "Look",
      msgMenu: "More for this message",
      inlineConfirmMoreSuffix: " more waiting → Activity"
    },
    ko: {
      newChat: "새 대화",
      headWaits: "승인을 기다리는 중",
      headWorkingBots: "봇 {n}개가 작업 중",
      channelEmpty: "여기서는 {bot} 봇과 둘이서만 이야기합니다. {channel}의 메시지와 답변은 여기에 나오지 않습니다.",
      older: "이전 메시지",
      emptyHost: "{bot} 봇이 요청을 팀에 나눠 맡깁니다.",
      waitOne: "{bot}: {title}",
      waitMany: "{n}건 대기 · {bot}: {title}",
      look: "보기",
      msgMenu: "이 메시지 메뉴",
      inlineConfirmMoreSuffix: "건 승인 대기 → 활동"
    }
  };
  Object.assign(I18N.en, CHAT_I18N.en);
  Object.assign(I18N.ko, CHAT_I18N.ko);

  /* Chat & Multi-Bot Rooms */
  function renderChatSessionBar() {
    const activeSess = getActiveSession();
    const kind = activeSess ? safeStr(activeSess.kind) : (state.activeRoomDetail ? "room" : "direct");
    dom.chatSessionKindPill.className = "kind-badge is-" + (["direct", "discord", "slack", "room"].indexOf(kind) >= 0 ? kind : "direct");
    dom.chatSessionKindPill.textContent = kindLabel(kind);

    if (document.activeElement === dom.chatSessionSelect) return;
    const activeList = state.sessions.filter(function (s) { return s.status !== "archived"; });
    if (activeSess && activeList.indexOf(activeSess) < 0) activeList.unshift(activeSess);
    const room = !activeSess && state.activeRoomDetail ? state.activeRoomDetail.room : null;
    const sig = state.lang + "|" + safeStr(state.selectedSessionId) + "|" + JSON.stringify(room && [room.id, room.name]) + "|" + activeList.map(function (s) {
      return safeStr(s.id) + "\x1e" + safeStr(s.kind) + "\x1e" + safeStr(s.status) + "\x1e" + safeStr(s.title);
    }).join("\x1f");
    if (state.sessionsBarSig === sig && dom.chatSessionSelect.options.length > 0) return;

    clearNode(dom.chatSessionSelect);
    const noneOpt = el("option", "", t("chatNoSessionOpt"));
    noneOpt.value = "";
    dom.chatSessionSelect.appendChild(noneOpt);
    if (room) {
      const roomOpt = el("option", "", "[" + kindLabel("room") + "] " + safeStr(room.name));
      roomOpt.value = "room:" + room.id;
      dom.chatSessionSelect.appendChild(roomOpt);
    }
    for (let i = 0; i < activeList.length; i += 1) {
      const s = activeList[i];
      const tag = s.status === "archived" ? t("filterArchived") : kindLabel(s.kind);
      const opt = el("option", "", "[" + tag + "] " + safeStr(s.title));
      opt.value = String(s.id);
      if (String(state.selectedSessionId) === String(s.id)) opt.selected = true;
      dom.chatSessionSelect.appendChild(opt);
    }
    dom.chatSessionSelect.value = state.selectedSessionId ? String(state.selectedSessionId) : (room ? "room:" + room.id : "");
    state.sessionsBarSig = sig;
  }

  function getSortedTasks() {
    const list = [];
    state.tasksById.forEach(function (task) { list.push(task); });
    list.sort(function (a, b) { return Number(b.id || 0) - Number(a.id || 0); });
    return list;
  }

  function syncConfirmCards(container, tasks, compactMode) {
    reconcileChildren(container, tasks, function (task) {
      return "confirm:" + task.id;
    }, function (task) {
      return JSON.stringify([
        state.lang, compactMode, task.bot_slug, task.dry_run, task.confirm_question, task.confirm_options,
        task.title || task.prompt, state.pendingConfirm.has(task.id), state.pendingCancel.has(task.id)
      ]);
    }, function (task) {
      return buildConfirmCard(task, compactMode);
    });
  }

  /* A person in a Slack or Discord channel wrote this task. */
  function isChannelTask(task) {
    return Boolean(task.execution_options && task.execution_options.origin === "channel");
  }

  /* The question of a card in the language of the page, built from the facts of the server. A
     question without facts is shown as it is. */
  function confirmText(task) {
    const card = task.confirm_card;
    if (!card || !I18N.en["confirmAsk_" + card.kind]) return safeStr(task.confirm_question) || t("needsConfirmHint");
    const lines = [tf("confirmAsk_" + card.kind, { bot: "@" + safeStr(task.bot_slug), risky: card.risky })];
    if (card.folder) {
      lines.push(tf("confirmAgent", { agent: card.agent || t("confirmAgentLater"), model: card.model || t("confirmModelOwn") }));
      lines.push(tf("confirmFolder", { folder: card.folder }));
    }
    // Before the text itself, which may be long and written by a stranger.
    if (card.from_channel) lines.push(t(isChannelTask(task) ? "confirmFromChannel" : "confirmAfterChannel"));
    if (card.from_bots) lines.push(tf("confirmFromBots", { bots: card.from_bots.join(", ") }));
    lines.push(tf("confirmTitle", { title: card.title }));
    return lines.join("\n") + (card.text ? "\n\n" + card.text : "");
  }

  /* The choices of JeoBts are stored in English. */
  function confirmChoiceText(label) {
    const known = { "Proceed as requested": "confirmOptProceed", "Run read-only / dry-run instead": "confirmOptDryRun", "Cancel task": "confirmOptCancel" };
    return known[label] ? t(known[label]) : safeStr(label);
  }

  /* The server stores these words in English. An unknown one is shown as it is. */
  function knownText(prefix, word) {
    return I18N.en[prefix + word] ? t(prefix + word) : safeStr(word);
  }

  /* The host's own two tasks of a team run are named after the request. */
  function taskTitle(task, title) {
    const text = safeStr(title === undefined ? task.title : title);
    const own = isTeamTask(task) ? /^(Plan|Summary): ([\s\S]*)$/.exec(text) : null;
    return own ? tf("taskTitle_" + own[1], { text: own[2] }) : text;
  }

  const EVENT_TEXTS = [
    [/^Task queued: ([\s\S]*)$/, "eventQueued"], [/^Task claimed for execution$/, "eventStarted"],
    [/^Assembling prompt and recall memory for (\S+)$/, "eventPrompt"], [/^calling (.+)$/, "eventCalling"],
    [/^Selected (\S+\/.+)$/, "eventRoute"], [/^Fallback hop \d+: (.+)$/, "eventFallback"],
    [/^Finalizing response and recording audit trail$/, "eventFinalizing"], [/^Task completed$/, "eventCompleted"],
    // Older versions of JeoBts wrote the number of the answer in another way.
    [/^Confirmed (?:with answer|option) \d+: ([\s\S]*)$/, "eventConfirmed"],
    [/^Cancelled (?:with answer|via confirmation option) \d+: ([\s\S]*)$/, "eventCancelled"]
  ];

  /* A line of the history of a task in the language of the page. */
  function eventText(task, evt) {
    const text = safeStr(evt.message);
    if (evt.event_kind === "needs_confirm" && text === task.confirm_question) return confirmText(task);
    for (let i = 0; i < EVENT_TEXTS.length; i += 1) {
      const hit = EVENT_TEXTS[i][0].exec(text);
      if (!hit) continue;
      const key = EVENT_TEXTS[i][1];
      return tf(key, { text: key === "eventQueued" ? taskTitle(task, hit[1]) : confirmChoiceText(hit[1]) });
    }
    return text;
  }

  function buildConfirmCard(task, compactMode) {
    const card = el("div", "confirm-card");
    card.setAttribute("tabindex", "-1");
    card.setAttribute("data-action", "confirm-card:" + task.id);
    const head = el("div", "confirm-card-head");
    const idLine = el("div", "confirm-card-idline");
    idLine.appendChild(el("span", "task-id", "#" + task.id));
    idLine.appendChild(makeStatusPill("needs_confirm"));
    idLine.appendChild(makeBotAvatar(safeStr(task.bot_slug), "is-sm"));
    idLine.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) idLine.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    head.appendChild(idLine);

    const headActions = el("div", "msg-actions");
    const inspectBtn = el("button", "btn btn-ghost btn-xs", t("viewDetail"));
    inspectBtn.type = "button";
    inspectBtn.setAttribute("data-action", "confirm-detail:" + task.id);
    inspectBtn.setAttribute("data-inspect-task", String(task.id));
    inspectBtn.setAttribute("data-inspect-source", compactMode ? "chat-confirm" : "tasks-confirm");
    inspectBtn.addEventListener("click", function () { openInspector(task.id, inspectBtn); });
    headActions.appendChild(inspectBtn);

    const isCancelling = state.pendingCancel.has(task.id);
    const cancelBtn = el("button", "btn btn-danger btn-xs", isCancelling ? t("cancelling") : t("cancel"));
    cancelBtn.type = "button";
    cancelBtn.setAttribute("data-action", "confirm-cancel:" + task.id);
    cancelBtn.disabled = isCancelling;
    cancelBtn.addEventListener("click", function () { cancelTask(task.id); });
    headActions.appendChild(cancelBtn);
    head.appendChild(headActions);
    card.appendChild(head);

    const qText = confirmText(task);
    const text = el("div", "confirm-card-text");
    // Above the chat only this part scrolls, so that the answers below it are always in sight.
    if (compactMode) {
      text.setAttribute("tabindex", "0");
      text.setAttribute("role", "group");
      text.setAttribute("aria-label", t("secConfirm"));
      text.setAttribute("data-action", "confirm-text:" + task.id);
    }
    text.appendChild(el("div", "confirm-question", qText));
    const ctxText = truncate(task.title || task.prompt, 150);
    if (!compactMode && !task.confirm_card && ctxText && qText.toLowerCase().indexOf(ctxText.toLowerCase()) < 0) {
      text.appendChild(el("div", "confirm-context", ctxText));
    }
    appendTeamBrief(text, task);
    card.appendChild(text);

    const choicesWrap = el("div", "confirm-choices");
    const options = Array.isArray(task.confirm_options) ? task.confirm_options : [];
    const busy = state.pendingConfirm.has(task.id);
    for (let idx = 0; idx < options.length; idx += 1) {
      const label = safeStr(options[idx]);
      const isCancelOpt = options.length >= 2 && idx === options.length - 1 && /cancel|취소/i.test(label);
      const choiceClass = "confirm-choice-btn " + (idx === 0 ? "is-primary-choice" : ((isCancelOpt || (options.length >= 3 && idx === options.length - 1)) ? "is-danger-choice" : "is-neutral-choice"));
      const btn = el("button", choiceClass);
      btn.type = "button";
      btn.setAttribute("data-action", "confirm-choice:" + task.id + ":" + idx);
      btn.disabled = busy;
      btn.appendChild(el("span", "choice-idx", "[" + (idx + 1) + "]"));
      btn.appendChild(document.createTextNode(busy ? t("confirming") : confirmChoiceText(label)));
      btn.addEventListener("click", (function (taskId, choiceIndex) {
        return function () { confirmTask(taskId, choiceIndex); };
      })(task.id, idx));
      choicesWrap.appendChild(btn);
    }
    card.appendChild(choicesWrap);
    return card;
  }

  function resolveComposerParentId() {
    const bot = getSelectedBotObj();
    if (!bot) return null;
    const resetAfter = Number(bot.reset_after_task_id || 0);
    if (state.replyParentId !== null) {
      const explicitTask = state.tasksById.get(state.replyParentId);
      if (explicitTask && explicitTask.bot_slug === bot.slug && Number(explicitTask.id || 0) > resetAfter) return explicitTask.id;
      return null;
    }
    const cutoff = Math.max(resetAfter, Number(state.parentClearedAfterId || 0));
    let latest = null;
    const sess = getActiveSession();
    state.tasksById.forEach(function (task) {
      if (!task || task.bot_slug !== bot.slug || task.state !== "done" || Number(task.id || 0) <= cutoff || isTeamTask(task)) return;
      // The owner may pick such a task, but a message of theirs does not follow it by itself.
      if (isChannelTask(task)) return;
      if (sess && sess.kind !== "room" && String(task.session_id || "") !== String(sess.id)) return;
      if (!sess && task.session_id) return;
      if (!latest || Number(task.id) > Number(latest.id)) latest = task;
    });
    return latest ? latest.id : null;
  }

  function renderComposerParentBar() {
    const sess = getActiveSession();
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && state.activeRoomDetail));
    if (isRoom) {
      dom.composerParentBar.hidden = true;
      return;
    }
    const parentId = resolveComposerParentId();
    if (parentId === null) {
      dom.composerParentBar.hidden = true;
      dom.composerParentLabel.textContent = "";
      return;
    }
    dom.composerParentBar.hidden = false;
    dom.composerParentLabel.textContent = "↳ " + t("parentContinuing") + parentId;
  }

  function renderRoomThread(roomDetail, forceScrollBottom) {
    const scrollEl = dom.threadScroll;
    const prevGap = scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight;
    const wasNearBottom = prevGap < 96;

    const room = (roomDetail && roomDetail.room) || {};
    const messages = (roomDetail && Array.isArray(roomDetail.messages)) ? roomDetail.messages : [];
    const handoffs = (roomDetail && Array.isArray(roomDetail.handoffs)) ? roomDetail.handoffs : [];
    const members = Array.isArray(room.members) ? room.members : [];

    dom.chatConfirmBanner.hidden = true;
    dom.roomStatusBar.hidden = false;
    const restoreBarFocus = captureActionFocus(dom.roomStatusBar);
    clearNode(dom.roomStatusBar);

    const top = el("div", "room-status-top");
    const left = el("div", "room-status-left");
    left.appendChild(makeKindBadge("room"));
    left.appendChild(el("strong", "", safeStr(room.name || "Room")));
    for (let i = 0; i < members.length; i += 1) {
      left.appendChild(el("span", "meta-pill is-bot", "@" + members[i]));
    }
    top.appendChild(left);

    const stopBtn = el("button", "btn btn-danger btn-xs", t("roomStop"));
    stopBtn.type = "button";
    stopBtn.setAttribute("data-action", "thread-room-stop");
    stopBtn.addEventListener("click", function () { if (room.id) stopRoom(room.id); });
    top.appendChild(stopBtn);
    dom.roomStatusBar.appendChild(top);

    const budgetRow = el("div", "room-budget-row");
    const maxTurns = Number(room.max_turns || 8);
    const maxHops = Number(room.max_hops || 4);
    const usedHops = handoffs.reduce(function (acc, h) { return Math.max(acc, Number(h.hop || h.hop_count || 0)); }, 0);
    budgetRow.appendChild(el("span", "", t("roomBudgetLabel") + ": " + tf("roomUsed", { hops: usedHops + "/" + maxHops, turns: handoffs.length + "/" + maxTurns })));
    const meterWrap = el("div", "room-budget-meter");
    meterWrap.appendChild(makeMeter(handoffs.length, maxTurns, handoffs.length >= maxTurns ? "is-danger" : "is-ok", t("roomBudgetLabel")));
    budgetRow.appendChild(meterWrap);
    dom.roomStatusBar.appendChild(budgetRow);

    if (handoffs.length > 0) {
      const hRow = el("div", "room-handoff-row");
      for (let i = Math.max(0, handoffs.length - 8); i < handoffs.length; i += 1) {
        const h = handoffs[i];
        const st = safeStr(h.status || h.state || "queued").replace(/[^a-z0-9_]/gi, "");
        const target = safeStr(h.to_bot || h.target_bot || h.bot_slug || "?");
        hRow.appendChild(el("span", "status-pill status-" + st, "@" + target + ": " + st));
      }
      dom.roomStatusBar.appendChild(hRow);
    }

    restoreBarFocus();

    // Mention chips
    const restoreChipFocus = captureActionFocus(dom.roomMentionChips);
    clearNode(dom.roomMentionChips);
    dom.roomMentionChips.hidden = members.length === 0;
    if (members.length > 0) {
      dom.roomMentionChips.appendChild(el("span", "compact-label", t("roomMentionHint")));
      for (let i = 0; i < members.length; i += 1) {
        const chip = el("button", "mention-chip", "@" + members[i]);
        chip.type = "button";
        chip.setAttribute("data-action", "room-mention:" + members[i]);
        chip.addEventListener("click", (function (slug) {
          return function () {
            const cur = dom.promptInput.value;
            const sep = cur && !/\s$/.test(cur) ? " " : "";
            dom.promptInput.value = cur + sep + "@" + slug + " ";
            dom.promptInput.focus();
          };
        })(members[i]));
        dom.roomMentionChips.appendChild(chip);
      }
    }
    restoreChipFocus();

    // Thread messages
    clearNode(dom.threadHeaderMeta);
    dom.threadHeaderMeta.appendChild(el("span", "", safeStr(room.name || "Room") + " · " + members.map(function (m) { return "@" + m; }).join(", ")));
    dom.threadHeaderMeta.appendChild(el("span", "task-time", messages.length + " " + t("roomMessagesLabel")));

    if (messages.length === 0) {
      clearNode(dom.threadList);
      dom.threadList.appendChild(el("div", "empty-state", tf("roomEmpty", { bot: roomCallExample(room) })));
    } else {
      const buildRoomMessage = function (m) {
        const sender = safeStr(m.sender || m.sender_bot || m.author || m.role || "owner");
        const isUser = sender === "user" || sender === "owner" || sender === "human" || m.role === "user";
        const bodyTxt = safeStr(m.text || m.body || m.content || "");
        const seqNum = m.sequence !== undefined ? m.sequence : m.seq;
        const row = el("div", "msg-row " + (isUser ? "is-user" : "is-assistant"));
        const bubble = el("div", "msg-bubble");
        const head = el("div", "msg-head");
        head.appendChild(el("span", "msg-author", isUser ? t("youLabel") : "@" + sender));
        if (seqNum !== undefined) head.appendChild(el("span", "task-id", "#" + seqNum));
        if (!isUser && typeof m.hop === "number" && m.hop > 0) head.appendChild(el("span", "meta-pill", tf("roomHop", { n: m.hop })));
        head.appendChild(el("span", "task-time", formatTimestamp(m.created_at, true)));
        bubble.appendChild(head);
        bubble.appendChild(el("div", "msg-body", bodyTxt));
        row.appendChild(bubble);

        if (!isUser) {
          return withAvatar(sender, row);
        }
        return row;
      };
      reconcileChildren(dom.threadList, messages, function (m) {
        return "room:" + safeStr(room.id) + ":" + safeStr(m.sequence !== undefined ? m.sequence : m.seq);
      }, function (m) {
        return state.lang + "|" + formatTimestamp(m.created_at, true) + "|" + JSON.stringify(m);
      }, buildRoomMessage);
    }

    if (forceScrollBottom || wasNearBottom) {
      window.requestAnimationFrame(function () { scrollEl.scrollTop = scrollEl.scrollHeight; });
    }
  }

  /* The answers of every card shown above the conversation must fit there. */
  function maxChatCards() {
    return window.innerWidth <= 768 || window.innerHeight < 1000 ? 1 : 2;
  }

  /* Nothing was said yet: the face of the bot, and what it is there for. It is not a message. */
  function buildEmptyChat(chat, bot) {
    const box = el("div", "chat-empty");
    if (chat && chat.kind === "channel") {
      box.appendChild(makeRowFace({ kind: (chat.channel || chat.session).kind, faces: [] }));
      box.appendChild(el("h2", "chat-empty-name", chat.name));
      box.appendChild(el("p", "chat-empty-text", tf("channelEmpty", { bot: bot.name || bot.slug, channel: chat.name })));
      return box;
    }
    box.appendChild(makeBotAvatar(bot, "is-huge"));
    box.appendChild(el("h2", "chat-empty-name", bot.name || bot.slug));
    const about = botDescription(bot);
    if (about) box.appendChild(el("p", "chat-empty-text", about));
    if (teamUi.live && teamUi.live.auto_delegate && bot.slug === teamHostSlug()) {
      box.appendChild(el("p", "chat-empty-text", tf("emptyHost", { bot: bot.name || bot.slug })));
    }
    return box;
  }

  /* "...": what else can be done with a message. `arg`: "task:12" or "run:abc". */
  function makeMoreButton(arg, text) {
    const button = makeButton("more:" + arg, "", "", function () { openMessageMenu(arg, button); });
    button.className = "msg-more";
    button.setAttribute("aria-haspopup", "dialog");
    button.setAttribute("aria-label", t("msgMenu") + ": " + truncate(text, 40));
    button.appendChild(makeSvgIcon("more", ""));
    return button;
  }

  function renderThread(forceScrollBottom) {
    renderChatSessionBar();
    renderHistory();
    const sess = getActiveSession();
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && (state.activeRoomDetail || state.roomDetailLoadingId)));
    syncComposerRoleUi();

    if (isRoom) {
      const targetRoomId = (sess && sess.room_id) || (state.activeRoomDetail && state.activeRoomDetail.room && state.activeRoomDetail.room.id);
      if (!state.activeRoomDetail) clearNode(dom.threadList);
      dom.chatConfirmBanner.hidden = true;
      if (state.activeRoomDetail && (!targetRoomId || String(state.activeRoomDetail.room.id) === String(targetRoomId))) {
        renderRoomThread(state.activeRoomDetail, forceScrollBottom);
      } else if (targetRoomId && state.roomDetailLoadingId !== String(targetRoomId)) {
        loadRoomDetail(targetRoomId);
      }
      renderComposerParentBar();
      return;
    }

    dom.roomStatusBar.hidden = true;
    dom.roomMentionChips.hidden = true;

    const bot = getSelectedBotObj();
    const scrollEl = dom.threadScroll;
    const prevGap = scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight;
    const wasNearBottom = prevGap < 96;

    // The questions of this conversation. The ones of the team stand in its run, the others in the
    // line above the message field.
    const here = currentChatKey();
    const bannerTasks = getSortedTasks().filter(function (task) {
      return task.state === "needs_confirm" && !isTeamTask(task) && chatOf(task) === here;
    });
    if (bannerTasks.length === 0) {
      clearNode(dom.chatConfirmBanner);
      dom.chatConfirmBanner.hidden = true;
    } else {
      dom.chatConfirmBanner.hidden = false;
      const restoreFocus = captureActionFocus(dom.chatConfirmBanner);
      let inner = dom.chatConfirmBanner.firstElementChild;
      if (!inner) {
        inner = el("div", "inline-confirm-inner");
        dom.chatConfirmBanner.appendChild(inner);
      }
      const maxCards = maxChatCards();
      syncConfirmCards(inner, bannerTasks.slice(0, maxCards), true);
      if (bannerTasks.length > maxCards) {
        const moreBar = el("div", "inline-confirm-more-bar");
        const remaining = bannerTasks.length - maxCards;
        const moreBtn = el("button", "btn btn-confirm btn-xs", t("inlineConfirmMorePrefix") + remaining + t("inlineConfirmMoreSuffix"));
        moreBtn.type = "button";
        moreBtn.setAttribute("data-action", "confirm-more");
        moreBtn.addEventListener("click", function () { openPopup("activity"); });
        moreBar.appendChild(moreBtn);
        inner.appendChild(moreBar);
      }
      restoreFocus();
    }

    clearNode(dom.threadHeaderMeta);
    if (!bot) {
      clearNode(dom.threadList);
      const none = el("div", "chat-empty");
      none.appendChild(makeArt("sleep", 140, 112));
      none.appendChild(el("p", "chat-empty-text", t("chatNoBot")));
      if (state.isOwner) none.appendChild(makeButton("chat-add-bots", "btn-primary btn-sm", t("startBots"), openStarterBots));
      dom.threadList.appendChild(none);
      renderComposerParentBar();
      return;
    }

    const resetAfter = sess ? 0 : Number(bot.reset_after_task_id || 0);
    let turns = [];
    state.tasksById.forEach(function (task) {
      if (isTeamTask(task) || state.newChat) return;
      if (sess) {
        if (String(task.session_id || "") !== String(sess.id)) return;
      } else {
        if (task.bot_slug !== bot.slug || task.session_id || Number(task.id || 0) <= resetAfter) return;
      }
      turns.push(task);
    });
    turns.sort(function (a, b) { return Number(a.id || 0) - Number(b.id || 0); });
    if (!state.newChat) turns = withTeamRuns(turns, bot, sess, resetAfter);

    const leftText = sess
      ? safeStr(sess.title) + " · @" + safeStr(sess.bot_slug || bot.slug)
      : (bot.name || bot.slug) + " (@" + bot.slug + ")";
    const rightParts = [turns.length + " " + t("threadCountSuffix")];
    if (resetAfter > 0) rightParts.push(t("threadResetHint") + resetAfter);
    dom.threadHeaderMeta.appendChild(el("span", "", leftText));
    dom.threadHeaderMeta.appendChild(el("span", "task-time", rightParts.join(" · ")));

    if (turns.length === 0) {
      reconcileChildren(dom.threadList, [bot], function () { return "empty:" + here; }, function () {
        return JSON.stringify([state.lang, bot.name, bot.avatar, botDescription(bot), teamHostSlug()]);
      }, function () { return buildEmptyChat(chatInfo(here), bot); });
      renderComposerParentBar();
      return;
    }

    const buildTurn = function (task) {
      if (isTeamRun(task)) return buildRunTurn(task);
      const turn = el("div", "thread-turn");

      const userRow = el("div", "msg-row is-user");
      const userBubble = el("div", "msg-bubble");
      const userHead = el("div", "msg-head");
      userHead.appendChild(el("span", "msg-author", t(isChannelTask(task) ? "channelAuthor" : "youLabel")));
      userHead.appendChild(el("span", "task-id", "#" + task.id));
      if (task.parent_task_id) userHead.appendChild(el("span", "meta-pill", "↳ #" + task.parent_task_id));
      userHead.appendChild(el("span", "task-time", formatTimestamp(task.created_at, true)));
      userBubble.appendChild(userHead);
      userBubble.appendChild(el("div", "msg-body", safeStr(task.prompt || task.title)));
      userRow.appendChild(userBubble);
      turn.appendChild(userRow);
      const notice = state.notices.get(task.id);
      if (notice) turn.appendChild(el("p", "msg-notice", notice));

      const botRow = el("div", "msg-row is-assistant" + (task.id === state.selectedTaskId ? " is-selected" : ""));
      const botBubble = el("div", "msg-bubble");
      const botHead = el("div", "msg-head");
      botHead.appendChild(el("span", "msg-author", "@" + task.bot_slug));
      botHead.appendChild(makeStatusPill(task.state));
      if (task.dry_run) botHead.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      botBubble.appendChild(botHead);

      if (task.result_text) {
        botBubble.appendChild(el("div", "msg-body", safeStr(task.result_text)));
      } else if (task.state === "queued") {
        botBubble.appendChild(el("div", "msg-body is-muted", t("waitingQueued")));
      } else if (task.state === "running") {
        botBubble.appendChild(el("div", "msg-body is-muted", task.stage ? t("waitingStagePrefix") + knownText("taskStep_", task.stage) : t("waitingRunning")));
      } else if (task.state === "cancelled" && !task.error_text) {
        botBubble.appendChild(el("div", "msg-body is-muted", t("statusCancelled")));
      }
      if (task.state === "needs_confirm") {
        botBubble.appendChild(el("div", "msg-confirm-note", confirmText(task)));
      }
      if (task.error_text) botBubble.appendChild(makeErrorNote(task.error_text));

      const footer = el("div", "msg-footer");
      const meta = el("div", "msg-meta");
      const routeText = routeBadgeText(task);
      if (routeText) meta.appendChild(el("span", "meta-pill", truncate(routeText, 38)));
      const thinkText = thinkingBadgeText(task);
      if (thinkText) meta.appendChild(el("span", "meta-pill is-thinking", thinkText));
      if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
        meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
      }
      const latText = formatLatency(task.latency_ms);
      if (latText) meta.appendChild(el("span", "meta-pill is-latency", latText));
      footer.appendChild(meta);

      footer.appendChild(makeMoreButton("task:" + task.id, safeStr(task.result_text || task.prompt || task.title)));
      botBubble.appendChild(footer);
      botRow.appendChild(botBubble);
      turn.appendChild(withAvatar(safeStr(task.bot_slug), botRow));
      return turn;
    };
    reconcileChildren(dom.threadList, turns, function (task) {
      return (isTeamRun(task) ? "run:" : "turn:") + task.id;
    }, function (task) {
      if (isTeamRun(task)) return runSig(task, "chat");
      return JSON.stringify([
        state.lang, (findBot(task.bot_slug) || {}).avatar, task.id === state.selectedTaskId, task.state, task.stage, task.bot_slug, task.dry_run,
        task.parent_task_id, formatTimestamp(task.created_at, true), task.prompt || task.title,
        task.result_text, task.error_text, task.confirm_question, routeBadgeText(task),
        thinkingBadgeText(task), task.fallback_count, task.latency_ms, state.notices.get(task.id)
      ]);
    }, buildTurn);

    renderComposerParentBar();
    if (forceScrollBottom || wasNearBottom) {
      window.requestAnimationFrame(function () { scrollEl.scrollTop = scrollEl.scrollHeight; });
    }
  }

