  /* --- The conversation --- */
  const CHAT_I18N = {
    en: {
      newChat: "New conversation",
      firstChat: "First conversation",
      headWaits: "waits for your OK",
      headWorkingBots: "{n} bots are working",
      sayWaits: "{bot}: waits for your OK",
      fromChannel: "From somebody in Slack or Discord",
      channelEmpty: "Here you talk with {bot} alone. Messages from {channel} and the answers there are not shown here.",
      sendWaits: "Loading this conversation first…",
      loading: "Loading…",
      older: "Older messages",
      olderFailed: "Older messages could not be loaded.",
      chatFailed: "This conversation could not be loaded.",
      tryAgain: "Try again",
      skipMessages: "To the message field",
      startBotsHint: "Choose who should help you. You can add more bots later.",
      startTeam: "Switch on the team",
      startTeamHint: "Turn on \"{team}\" and save. Then {name} shares your requests with the others.",
      startTeamBtn: "Open the team",
      emptyHost: "{bot} shares your request with the team.",
      emptyTry: "For example:",
      emptyTry1: "Compare two laptops for me",
      emptyTry2: "Write a mail to my team",
      emptyTry3: "Plan my week",
      waitOne: "{bot}: {title}",
      waitMany: "{n} waiting · {bot}: {title}",
      waitHere: "Your answer is needed above.",
      confirmOptProceed: "Go ahead",
      confirmOptDryRun: "Only test it, change nothing",
      confirmOptCancel: "Cancel this task",
      look: "Look",
      msgMenu: "More for this message",
      msgDetails: "Details",
      stop: "Stop",
      stWaiting: "Waiting",
      stWorking: "Working",
      stStopped: "Stopped",
      confirmLate: "This was already answered somewhere else.",
      stFailed: "Failed",
      partNext: "Next",
      testOnly: "Test only",
      testDone: "Test only. Nothing was done.",
      stopLeadGone: "The bot that led this was removed.",
      stopTeamOver: "The work of the team was already over.",
      stopWithJeobts: "JeoBts was closed.",
      stopFiles: "A bot was changing files. Some may have changed.",
      helpedOne: "{bot} helped",
      helpedMany: "{n} bots helped",
      uncheckedNote: "no check result",
      howDone: "How it was done",
      talking: "{n} bots are talking",
      talkingOne: "{bot} is writing…",
      roomEmpty: "Nobody has written here yet. Write @ and the name of a bot, for example {bot}. Only the bots you call answer.",
      roomToastStopped: "The bots of this group stopped.",
      serverErr_rate_limited: "Too many requests. Please wait a minute.",
      serverErr_body_too_large: "This is too long to send. Please make it shorter.",
      serverErr_request_timeout: "The connection was too slow, so nothing arrived. Please try again.",
      serverErr_server_overloaded: "JeoBts is very busy right now. Please try again in a moment.",
      serverErr_room_worker_queue_full: "JeoBts is very busy right now. Please try again in a moment.",
      serverErr_channel_worker_queue_full: "JeoBts is very busy right now. Please try again in a moment.",
      serverErr_session_not_found: "This conversation does not exist any more.",
      serverErr_room_not_found: "This group does not exist any more.",
      serverErr_channel_not_found: "This channel is not connected any more.",
      serverErr_bot_not_found: "This bot does not exist any more.",
      serverErr_bot_removed: "This bot was removed.",
      serverErr_bot_is_paused: "This bot is paused.",
      serverErr_bot_busy_lease_held: "This bot was busy with something else for too long.",
      serverErr_room_run_interrupted: "This was interrupted before the bot could answer.",
      serverErr_room_post_aborted: "This was interrupted before the bot could answer.",
      serverErr_stale_queued_handoff_reaped: "This was interrupted before the bot could answer.",
      serverErr_stale_running_handoff_reaped: "This was interrupted before the bot could answer."
    },
    ko: {
      newChat: "새 대화",
      firstChat: "첫 대화",
      headWaits: "승인을 기다리는 중",
      headWorkingBots: "봇 {n}개가 작업 중",
      sayWaits: "{bot}: 승인을 기다립니다",
      fromChannel: "Slack이나 Discord의 다른 사람이 보냄",
      channelEmpty: "여기서는 {bot} 봇과 둘이서만 이야기합니다. {channel}의 메시지와 답변은 여기에 나오지 않습니다.",
      sendWaits: "이 대화를 먼저 불러오는 중…",
      loading: "불러오는 중…",
      older: "이전 메시지",
      olderFailed: "이전 메시지를 불러오지 못했습니다.",
      chatFailed: "이 대화를 불러오지 못했습니다.",
      tryAgain: "다시 시도",
      skipMessages: "메시지 입력 칸으로",
      startBotsHint: "함께 일할 봇을 고르세요. 나중에 더 추가할 수 있습니다.",
      startTeam: "팀 켜기",
      startTeamHint: "'{team}' 스위치를 켜고 저장하세요. 그러면 {name} 봇이 요청을 팀에 나눠 맡깁니다.",
      startTeamBtn: "팀 열기",
      emptyHost: "{bot} 봇이 요청을 팀에 나눠 맡깁니다.",
      emptyTry: "예를 들면:",
      emptyTry1: "노트북 두 종류를 비교해 줘",
      emptyTry2: "팀에 보낼 메일을 써 줘",
      emptyTry3: "이번 주 계획을 세워 줘",
      waitOne: "{bot}: {title}",
      waitMany: "{n}건 대기 · {bot}: {title}",
      waitHere: "위에 답할 질문이 있습니다.",
      confirmOptProceed: "요청대로 진행",
      confirmOptDryRun: "바꾸지 않고 시험만 하기",
      confirmOptCancel: "이 작업만 취소",
      look: "보기",
      msgMenu: "이 메시지 메뉴",
      msgDetails: "자세히",
      stop: "멈추기",
      stWaiting: "대기",
      stWorking: "작업 중",
      stStopped: "멈춤",
      confirmLate: "다른 곳에서 이미 답했습니다.",
      stFailed: "실패",
      partNext: "다음 차례",
      testOnly: "시험만",
      testDone: "시험만 했습니다. 실제로 한 일은 없습니다.",
      stopLeadGone: "이 일을 이끌던 봇이 제거되었습니다.",
      stopTeamOver: "팀 작업이 이미 끝났습니다.",
      stopWithJeobts: "JeoBts가 종료되었습니다.",
      stopFiles: "봇이 파일을 바꾸던 중이었습니다. 일부 파일이 바뀌었을 수 있습니다.",
      helpedOne: "{bot} 봇이 도왔습니다",
      helpedMany: "봇 {n}개가 도왔습니다",
      uncheckedNote: "검사 결과 없음",
      howDone: "처리 과정",
      talking: "봇 {n}개가 이야기 중",
      talkingOne: "{bot} 봇이 쓰는 중…",
      roomEmpty: "아직 아무도 쓰지 않았습니다. {bot}처럼 @\u2060와 봇 이름을 쓰세요. 부른 봇만 답합니다.",
      roomToastStopped: "이 단체 대화의 봇들이 멈췄습니다.",
      serverErr_rate_limited: "요청이 너무 많습니다. 1분 뒤에 다시 시도하세요.",
      serverErr_body_too_large: "너무 길어서 보낼 수 없습니다. 짧게 줄여 주세요.",
      serverErr_request_timeout: "연결이 느려서 전달되지 않았습니다. 다시 시도하세요.",
      serverErr_server_overloaded: "지금 JeoBts가 처리할 일이 많습니다. 잠시 뒤에 다시 시도하세요.",
      serverErr_room_worker_queue_full: "지금 JeoBts가 처리할 일이 많습니다. 잠시 뒤에 다시 시도하세요.",
      serverErr_channel_worker_queue_full: "지금 JeoBts가 처리할 일이 많습니다. 잠시 뒤에 다시 시도하세요.",
      serverErr_session_not_found: "이 대화는 더 이상 없습니다.",
      serverErr_room_not_found: "이 단체 대화는 더 이상 없습니다.",
      serverErr_channel_not_found: "이 채널은 더 이상 연결되어 있지 않습니다.",
      serverErr_bot_not_found: "이 봇은 더 이상 없습니다.",
      serverErr_bot_removed: "이 봇은 삭제되었습니다.",
      serverErr_bot_is_paused: "이 봇은 일시정지되어 있습니다.",
      serverErr_bot_busy_lease_held: "봇이 다른 일을 하느라 답하지 못했습니다.",
      serverErr_room_run_interrupted: "봇이 답하기 전에 중단되었습니다.",
      serverErr_room_post_aborted: "봇이 답하기 전에 중단되었습니다.",
      serverErr_stale_queued_handoff_reaped: "봇이 답하기 전에 중단되었습니다.",
      serverErr_stale_running_handoff_reaped: "봇이 답하기 전에 중단되었습니다."
    }
  };
  Object.assign(I18N.en, CHAT_I18N.en);
  Object.assign(I18N.ko, CHAT_I18N.ko);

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
        taskTitle(task) || task.prompt, state.pendingConfirm.has(task.id), state.pendingCancel.has(task.id)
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

  /* The host's own two tasks of a team run are named after the request. A task that changes files was
     stored as "code: ..." before 0.0.5. */
  function taskTitle(task, title) {
    const text = safeStr(title === undefined ? task.title : title);
    const own = isTeamTask(task) ? /^(Plan|Summary): ([\s\S]*)$/.exec(text) : null;
    if (own) return tf("taskTitle_" + own[1], { text: own[2] });
    const mark = /^(\[channel\] )?code: /;
    const isMarked = Boolean(task.execution_options) && task.execution_options.role === "coding" && !mark.test(safeStr(task.prompt));
    return isMarked ? text.replace(mark, "$1") : text;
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

  /* --- A question that waits for the owner --- */
  const QUESTION_WAIT_MS = 400;
  // When the question of a task was drawn for the first time.
  const questionsDrawn = new Map();

  function noteQuestion(taskId) {
    if (!questionsDrawn.has(taskId)) questionsDrawn.set(taskId, Date.now());
  }

  /* A question can appear just where a finger comes down. The keyboard cannot miss like that. */
  function mayAnswer(taskId, event) {
    return !event || !(event.detail > 0) || Date.now() - questionsDrawn.get(taskId) >= QUESTION_WAIT_MS;
  }

  /* `compactMode`: in the conversation, where the face and "..." stand beside the card. */
  function buildConfirmCard(task, compactMode) {
    noteQuestion(task.id);
    const card = el("div", "confirm-card");
    card.setAttribute("tabindex", "-1");
    card.setAttribute("data-action", "confirm-card:" + task.id);
    if (!compactMode) {
      const head = el("div", "confirm-card-head");
      const who = el("div", "confirm-card-idline");
      who.appendChild(makeBotAvatar(safeStr(task.bot_slug), "is-sm"));
      who.appendChild(el("strong", "", botName(task.bot_slug)));
      head.appendChild(who);
      card.appendChild(head);
    }
    if (task.dry_run) card.appendChild(el("p", "msg-word", t("testOnly")));

    const text = el("div", "confirm-card-text");
    const lines = confirmText(task).split("\n");
    const question = el("div", "confirm-question");
    question.appendChild(el("strong", "", lines[0]));
    if (lines.length > 1) question.appendChild(el("span", "", "\n" + lines.slice(1).join("\n")));
    text.appendChild(question);
    const about = truncate(taskTitle(task) || task.prompt, 150);
    if (!task.confirm_card && about && lines.join("\n").toLowerCase().indexOf(about.toLowerCase()) < 0) {
      text.appendChild(el("div", "confirm-context", about));
    }
    card.appendChild(text);
    appendDeltaCardDetails(text, task);
    appendTeamBrief(text, task);

    const choices = el("div", "confirm-choices");
    const options = Array.isArray(task.confirm_options) ? task.confirm_options : [];
    const busy = state.pendingConfirm.has(task.id);
    options.forEach(function (option, idx) {
      const label = safeStr(option);
      const last = idx > 0 && idx === options.length - 1;
      const tone = idx === 0 ? "is-primary-choice" : (last && (options.length >= 3 || isCancelChoice(label)) ? "is-danger-choice" : "is-neutral-choice");
      const btn = makeButton("confirm-choice:" + task.id + ":" + idx, "", "", function (event) {
        if (mayAnswer(task.id, event)) confirmTask(task.id, idx);
      }, busy);
      btn.className = "confirm-choice-btn " + tone;
      btn.appendChild(el("span", "choice-idx", String(idx + 1)));
      btn.appendChild(el("span", "choice-text", busy ? t("confirming") : confirmChoiceText(label)));
      choices.appendChild(btn);
    });
    // Most questions can be answered with "Cancel task".
    if (!options.some(function (option) { return isCancelChoice(safeStr(option)); })) {
      const stopping = state.pendingCancel.has(task.id);
      const btn = makeButton("confirm-cancel:" + task.id, "", t(stopping ? "cancelling" : "cancel"), function (event) {
        if (mayAnswer(task.id, event)) cancelTask(task.id);
      }, stopping);
      btn.className = "confirm-choice-btn is-danger-choice";
      choices.appendChild(btn);
    }
    card.appendChild(choices);
    if (!compactMode) {
      const details = makeButton("confirm-detail:" + task.id, "btn-ghost btn-xs confirm-more", t("msgDetails"), function () { openInspector(task.id, details); });
      card.appendChild(details);
    }
    return card;
  }

  function isCancelChoice(label) {
    return /cancel|취소/i.test(label);
  }

  /* --- Which message is answered --- */
  function resolveComposerParentId() {
    const bot = getSelectedBotObj();
    if (!bot) return null;
    const resetAfter = getActiveSession() ? 0 : Number(bot.reset_after_task_id || 0);
    if (state.replyParentId !== null) {
      const chosen = taskById(state.replyParentId);
      return chosen && chosen.bot_slug === bot.slug && Number(chosen.id) > resetAfter ? chosen.id : null;
    }
    const cutoff = Math.max(resetAfter, Number(state.parentClearedAfterId || 0));
    let latest = null;
    historyOf(currentChatKey()).tasks.forEach(function (task) {
      // The owner may pick the message of a stranger, but a message of theirs does not follow it by itself.
      if (task.bot_slug !== bot.slug || task.state !== "done" || isChannelTask(task)) return;
      if (Number(task.id) > Math.max(cutoff, latest || 0)) latest = Number(task.id);
    });
    return latest;
  }

  /* --- Messages --- */
  /* "14:02", and the day before it when that is not today. */
  function chatTime(raw) {
    const date = new Date(raw);
    if (!raw || Number.isNaN(date.getTime())) return "";
    const lang = state.lang === "ko" ? "ko-KR" : "en-GB";
    const now = new Date();
    const time = date.toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit", hour12: false });
    if (date.toDateString() === now.toDateString()) return time;
    const day = { day: "numeric", month: "long" };
    if (date.getFullYear() !== now.getFullYear()) day.year = "numeric";
    return date.toLocaleDateString(lang, day) + (state.lang === "ko" ? " " : ", ") + time;
  }

  /* The time stands once for messages that are less than ten minutes apart, and at every new day. */
  function needsTime(before, now) {
    if (!before) return true;
    const from = new Date(before);
    const to = new Date(now);
    return to - from >= 600000 || from.toDateString() !== to.toDateString();
  }

  function withTimes(entries) {
    const list = [];
    let last = "";
    entries.forEach(function (entry) {
      if (needsTime(last, entry.created_at)) list.push({ time: entry.created_at, id: entry.id === undefined ? entry.sequence : entry.id });
      list.push(entry);
      last = entry.finished_at || entry.created_at;
    });
    return list;
  }

  function buildTimeRow(raw) {
    const row = el("div", "thread-time", chatTime(raw));
    // A screen reader hears the time at each message.
    row.setAttribute("aria-hidden", "true");
    return row;
  }

  /* What was asked. The words of a stranger do not stand on the side of the owner. */
  function buildAsked(text, at, stranger) {
    const row = el("div", "msg-row is-user" + (stranger ? " is-stranger" : ""));
    if (stranger) row.appendChild(el("p", "msg-from", t("fromChannel")));
    const bubble = el("div", "msg-bubble");
    bubble.appendChild(el("span", "sr-only", (stranger ? "" : t("youLabel") + ", ") + chatTime(at) + ": "));
    bubble.appendChild(el("div", "msg-body", text));
    row.appendChild(bubble);
    return row;
  }

  /* The face of a bot, what it says, and "...". */
  function buildSaid(slug, at, nodes, more) {
    const row = el("div", "msg-row is-assistant");
    row.appendChild(el("span", "sr-only", botName(slug) + (at ? ", " + chatTime(at) : "") + ": "));
    nodes.forEach(function (node) { row.appendChild(node); });
    const wrap = withAvatar(safeStr(slug), row);
    if (more) wrap.appendChild(more);
    return wrap;
  }

  /* A question or the card of the team. On a phone it needs the whole width: the face, the name and "..."
     stand above it there. */
  function buildCardSaid(slug, card, more) {
    const wrap = buildSaid(slug, "", [card], more);
    wrap.className += " is-card";
    const name = el("span", "msg-name", botName(slug));
    name.setAttribute("aria-hidden", "true");
    wrap.insertBefore(name, wrap.lastChild);
    return wrap;
  }

  function makeDots() {
    const dots = el("span", "msg-dots");
    dots.setAttribute("aria-hidden", "true");
    for (let i = 0; i < 3; i += 1) dots.appendChild(el("i"));
    return dots;
  }

  /* On a paired phone nobody can connect an AI. */
  function buildReason(error) {
    const keys = state.isOwner ? null : noAiKeys(error);
    if (!keys) return makeErrorNote(error);
    return el("div", "msg-error", t(keys[0] === "teamNoAi" ? "noAiPhone" : keys[0]));
  }

  /* Why something was stopped. "" when the text only says that it was stopped: that is nothing new. */
  function stopReason(error) {
    // What the server keeps, in the language of the request or in English. The page has better words.
    const known = {
      "host bot removed": "stopLeadGone",
      "team run ended": "stopTeamOver",
      "the team run has ended": "stopTeamOver",
      "팀 작업이 이미 끝났습니다": "stopTeamOver",
      "cancelled because JeoBts was stopped": "stopWithJeobts",
      "JeoBts가 종료되어 취소되었습니다": "stopWithJeobts"
    };
    // Stands after any reason. That has to be read in every case.
    const files = /(?:; a coding task was running, so files may have changed|\. 코딩 작업이 진행 중이었으므로 파일이 바뀌었을 수 있습니다)$/;
    const text = safeStr(error).replace(files, "");
    // The page sent the first two in its own language before 0.0.5. The others are of the team.
    const own = [I18N.ko.reasonCancelledUi, I18N.ko.teamCancelReason, "team run cancelled", "every part was cancelled", "취소했습니다", "취소되었습니다", "팀 작업이 취소되었습니다", "모든 작업이 취소되었습니다"];
    const isNothingNew = own.indexOf(text) >= 0 || /^cancelled( (from (TUI|REPL|Web UI)|via confirmation choice|by the (owner|submitter)|before execution|during eval))?$/.test(text);
    const why = isNothingNew ? "" : (known[text] ? t(known[text]) : text);
    if (text === safeStr(error)) return why;
    return (why && !/[.!?]$/.test(why) ? why + "." : why) + (why ? " " : "") + t("stopFiles");
  }

  /* "Test only", as it was sent or as it was answered. */
  function isTestOnly(entry) {
    return Boolean(entry.dry_run) || entry.confirm_choice_label === "Run read-only / dry-run instead";
  }

  /* What is not a normal answer yet, or never becomes one: "Failed", or "Test only · Failed". */
  function stateWord(key, test) {
    return (test ? t("testOnly") + " · " : "") + t(key);
  }

  /* A test run has no answer, only a line of the program. The details have it, below "How it was done".
     `slug` is left out where the line can be that of another bot: the host passes on what the team said. */
  function isTestLine(text, slug) {
    if (/^\[dry-run\] Planned coding run: /.test(text)) return true;
    const hit = /^\[dry-run:([^\]\s]+)\]/.exec(text);
    return Boolean(hit) && (slug === undefined || hit[1] === slug);
  }

  /* What stands in the bubble for this answer. */
  function spokenText(text, slug) {
    return isTestLine(safeStr(text), slug) ? t("testDone") : safeStr(text);
  }

  function buildTaskAnswer(task) {
    if (task.state === "needs_confirm") return buildConfirmCard(task, true);
    const botBubble = el("div", "msg-bubble");
    const test = isTestOnly(task);
    if (task.state === "queued" || task.state === "running") {
      const stopping = state.pendingCancel.has(task.id);
      botBubble.className += " is-open";
      if (task.state === "running") botBubble.appendChild(makeDots());
      botBubble.appendChild(el("span", "msg-word", stateWord(stopping ? "cancelling" : (task.state === "running" ? "stWorking" : "stWaiting"), test)));
      botBubble.appendChild(makeButton("task-stop:" + task.id, "btn-ghost btn-xs", t("stop"), function () { cancelTask(task.id); }, stopping));
      return botBubble;
    }
    const answer = safeStr(task.result_text);
    if (answer && !isTestLine(answer, task.bot_slug)) botBubble.appendChild(el("div", "msg-body", answer));
    if (task.state === "failed") {
      botBubble.appendChild(el("strong", "msg-word is-bad", stateWord("stFailed", test)));
      if (!state.isOwner && noAiKeys(task.error_text)) botBubble.appendChild(buildReason(task.error_text));
      else if (task.error_text) botBubble.appendChild(makeErrorNote(task.error_text));
      const row = el("div", "msg-buttons");
      // "Connect an AI" stands beside "Details".
      Array.from(botBubble.lastChild.children).forEach(function (part) { if (part.localName === "button") row.appendChild(part); });
      if (state.isOwner) {
        row.appendChild(makeButton("task-retry:" + task.id, "btn-primary btn-xs", t("steerRetry"), function () { steerTask(task.id, "retry"); }));
        row.appendChild(makeButton("task-fallback:" + task.id, "btn-ghost btn-xs", t("steerFallback"), function () { steerTask(task.id, "fallback_model"); }));
      }
      const details = makeButton("task-details:" + task.id, "btn-ghost btn-xs", t("msgDetails"), function () { openInspector(task.id, details); });
      row.appendChild(details);
      botBubble.appendChild(row);
    } else if (task.state === "cancelled") {
      const reason = stopReason(task.error_text);
      botBubble.appendChild(el("strong", "msg-word", stateWord("stStopped", test)));
      if (reason) botBubble.appendChild(el("div", "msg-reason", reason));
    } else if (test) botBubble.appendChild(el("p", "msg-word", t("testDone")));
    return botBubble;
  }

  function buildTaskTurn(task) {
    const turn = el("div", "thread-turn");
    turn.appendChild(buildAsked(safeStr(task.prompt) || taskTitle(task), task.created_at, isChannelTask(task)));
    // Why the team did not take it.
    const notice = state.notices.get(task.id);
    if (notice) turn.appendChild(el("p", "msg-notice", notice));
    const end = isTerminalState(task.state) ? task.finished_at || task.updated_at : "";
    if (end && needsTime(task.created_at, end)) turn.appendChild(buildTimeRow(end));
    const more = makeMoreButton("task:" + task.id, spokenText(task.result_text, task.bot_slug) || safeStr(task.prompt) || taskTitle(task));
    turn.appendChild(task.state === "needs_confirm" ? buildCardSaid(task.bot_slug, buildTaskAnswer(task), more) : buildSaid(task.bot_slug, end, [buildTaskAnswer(task)], more));
    return turn;
  }

  function taskSig(task) {
    const bot = findBot(task.bot_slug) || {};
    const asks = task.state === "needs_confirm" ? [task.confirm_question, task.confirm_options, task.confirm_card, isTeamTask(task)] : [];
    return JSON.stringify([
      state.lang, state.isOwner, bot.avatar, bot.name, task.state, task.dry_run, task.confirm_choice_label, task.prompt || task.title,
      task.result_text, task.error_text, chatTime(task.created_at), isTerminalState(task.state) ? task.finished_at || task.updated_at : "",
      asks, state.notices.get(task.id), state.pendingConfirm.has(task.id), state.pendingCancel.has(task.id),
      // An error names the AI as its page does, once that is known.
      Boolean(task.error_text && state.agents)
    ]);
  }

  /* --- Work of the team --- */
  /* While it works: who does what, and what the host does before and after that. */
  function buildTeamWork(run) {
    const box = el("div", "msg-bubble " + (run.items.length > 0 ? "team-work" : "is-open"));
    if (run.items.length > 0) {
      const list = el("ul", "team-parts");
      const words = { waiting: "partNext", queued: "partNext", running: "stWorking" };
      run.items.forEach(function (item) {
        const working = item.state === "running";
        const row = el("li", "team-part-row");
        row.appendChild(item.worker_slug ? makeBotAvatar(item.worker_slug, "is-sm") : el("span", "bot-avatar is-sm team-no-bot", "?"));
        const text = el("span", "team-part-text");
        text.appendChild(el("strong", "", item.worker_slug ? botName(item.worker_slug) : t("teamItemNoBot")));
        text.appendChild(el("span", "team-part-title", item.title));
        row.appendChild(text);
        const side = el("span", "team-part-state" + (working ? " is-working" : ""));
        if (working) side.appendChild(makeDots());
        side.appendChild(el("span", "", t(words[item.state] || "teamItem_" + item.state)));
        row.appendChild(side);
        list.appendChild(row);
      });
      box.appendChild(list);
    }

    const busy = teamUi.busy.has(run.id);
    const asked = teamUi.cancelAsk === run.id;
    const row = el("div", "team-work-foot");
    if (run.state !== "running") {
      row.appendChild(makeDots());
      row.appendChild(el("span", "msg-word", stateWord("teamRun_" + run.state, run.dry_run)));
    } else if (run.dry_run) row.appendChild(el("span", "msg-word", t("testOnly")));
    const buttons = el("span", "team-stop");
    buttons.appendChild(makeButton("run-cancel:" + run.id, (asked ? "btn-danger" : "btn-ghost") + " btn-xs", t(asked ? "teamCancelSure" : "stop"), function () {
      if (!asked) { teamUi.cancelAsk = run.id; refreshRuns(); return; }
      teamUi.cancelAsk = null;
      // Kept for ever by the server, see stopReason().
      postRun(runPath(run.id, "/cancel"), { reason: "cancelled by the owner" }, run.id, "");
    }, busy));
    if (asked) {
      buttons.appendChild(makeButton("run-keep:" + run.id, "btn-ghost btn-xs", t("teamCancelKeep"), function () {
        teamUi.cancelAsk = null;
        refreshRuns();
        focusAction("run-cancel:" + run.id);
      }));
    }
    row.appendChild(buttons);
    box.appendChild(row);
    return box;
  }

  /* When it is finished: the answer first, like any other. */
  function buildTeamAnswer(run) {
    const bubble = el("div", "msg-bubble");
    if (run.result && !(run.dry_run && isTestLine(run.result))) bubble.appendChild(el("div", "msg-body", run.result));
    // The list of the team cuts a long answer, and the rest did not come.
    if (!hasWholeTexts(run) && teamUi.lost.has(run.id)) {
      bubble.appendChild(el("p", "msg-error", teamUi.lost.get(run.id)));
      bubble.appendChild(wholeButton(run.id, "teamRetry"));
    }
    if (run.state === "failed") bubble.appendChild(el("strong", "msg-word is-bad", stateWord("stFailed", run.dry_run)));
    else if (run.state === "cancelled") bubble.appendChild(el("strong", "msg-word", stateWord("stStopped", run.dry_run)));
    else if (run.partial) bubble.appendChild(el("strong", "msg-word is-warn", t("teamRun_partial")));
    if (run.error && run.state !== "cancelled") bubble.appendChild(buildReason(run.error));
    else if (run.error && stopReason(run.error)) bubble.appendChild(el("div", "msg-reason", stopReason(run.error)));
    if (run.dry_run && run.state === "done") bubble.appendChild(el("p", "msg-word", t("testDone")));
    return bubble;
  }

  /* "3 bots helped": opens how it was done. In a test nobody did anything. A word about the check stands
     here only when it found something, or was wanted and brought nothing. */
  function buildTeamLine(run) {
    const helpers = run.dry_run ? [] : unique(run.items.filter(function (item) { return item.state === "done" && item.worker_slug; }).map(function (item) { return item.worker_slug; }));
    const words = [helpers.length === 0 ? t("howDone") : (helpers.length === 1 ? tf("helpedOne", { bot: botName(helpers[0]) }) : tf("helpedMany", { n: helpers.length }))];
    const line = makeButton("run-open:" + run.id, "", "", function () { openPopup("run", run.id, { from: line }); });
    line.className = "team-line";
    const text = el("span", "", words[0]);
    const checks = run.items.map(function (item) { return checkOf(run, item); });
    const bad = checks.indexOf("does_not_hold") >= 0;
    if (bad || (run.state === "done" && checks.indexOf("unverified") >= 0)) {
      words.push(t(bad ? "teamChecks_does_not_hold" : "uncheckedNote"));
      text.appendChild(document.createTextNode(" · "));
      text.appendChild(el("span", bad ? "is-bad" : "", words[1]));
    }
    line.appendChild(text);
    line.appendChild(makeSvgIcon("next", "is-sm"));
    line.setAttribute("aria-label", words.concat(helpers.length > 0 ? t("howDone") : []).join(", "));
    return line;
  }

  function buildTeamTurn(run) {
    const turn = el("div", "thread-turn");
    turn.appendChild(buildAsked(run.request, run.created_at, false));
    const more = makeMoreButton("run:" + run.id, spokenText(run.result) || run.request);
    if (runWaits(run)) {
      const card = el("div", "msg-bubble team-run-bubble");
      card.appendChild(buildRunCard(run, "chat"));
      turn.appendChild(buildCardSaid(run.host_slug, card, more));
    } else if (isRunOpen(run)) turn.appendChild(buildSaid(run.host_slug, "", [buildTeamWork(run)], more));
    else {
      if (needsTime(run.created_at, run.finished_at || run.updated_at)) turn.appendChild(buildTimeRow(run.finished_at || run.updated_at));
      turn.appendChild(buildSaid(run.host_slug, run.finished_at || run.updated_at, [buildTeamAnswer(run), buildTeamLine(run)], more));
    }
    return turn;
  }

  /* The list of the team cuts long texts. An answer is shown whole, and nothing of a plan may be missing
     before it gets its OK. */
  function askCutTexts(run) {
    if (runWaits(run) || (!isRunOpen(run) && !hasWholeTexts(run))) askWholeRun(run.id, run);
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

  /* --- Nothing was said yet --- */
  /* The face of the bot, and what it is there for. It is not a message. */
  function buildEmptyChat(chat, bot) {
    const box = el("div", "chat-empty");
    if (chat && chat.kind === "channel") {
      box.appendChild(makeRowFace({ kind: (chat.channel || chat.session).kind, faces: [] }));
      box.appendChild(el("p", "chat-empty-name", chat.name));
      box.appendChild(el("p", "chat-empty-text", tf("channelEmpty", { bot: bot.name || bot.slug, channel: chat.name })));
      return box;
    }
    box.appendChild(makeBotAvatar(bot, "is-huge"));
    box.appendChild(el("p", "chat-empty-name", bot.name || bot.slug));
    const shares = sharesWithTeam(bot);
    const about = shares ? tf("emptyHost", { bot: bot.name || bot.slug }) : botDescription(bot);
    if (about) box.appendChild(el("p", "chat-empty-text", about));
    if (!shares) return box;
    const tries = el("div", "chat-tries");
    tries.appendChild(el("p", "chat-tries-title", t("emptyTry")));
    ["emptyTry1", "emptyTry2", "emptyTry3"].forEach(function (key) {
      const button = makeButton("try:" + key, "", t(key), function () {
        setPromptText(t(key));
        dom.promptInput.focus();
      });
      button.className = "chat-try";
      tries.appendChild(button);
    });
    box.appendChild(tries);
    return box;
  }

  function sharesWithTeam(bot) {
    return Boolean(teamUi.live && teamUi.live.auto_delegate && bot.slug === teamHostSlug());
  }

  /* While the messages are on their way, or when they did not come. Never "No messages". */
  function buildNoHistory(key, failed) {
    const box = el("div", "chat-empty" + (failed ? "" : " is-loading"));
    box.appendChild(el("p", "chat-empty-text", t(failed ? "chatFailed" : "loading")));
    if (failed) box.appendChild(makeButton("history-again", "btn-ghost btn-sm", t("tryAgain"), function () { tryHistoryAgain(key); }));
    return box;
  }

  /* No bot at all. Below stand the first steps, until they are hidden. */
  function buildNoBot() {
    const box = el("div", "chat-empty");
    box.appendChild(makeArt("sleep", 140, 112));
    box.appendChild(el("p", "chat-empty-text", t("chatNoBot")));
    if (state.isOwner && safeStorageGet(STORAGE_START_KEY)) box.appendChild(makeButton("chat-add-bots", "btn-primary btn-sm", t("startBots"), openStarterBots));
    return box;
  }

  /* --- Drawing --- */
  /* The reader keeps the place: at the end it stays at the end, above it the first message that can be
     seen stays where it is, also when older ones come in before it. */
  function holdPlace(toEnd, change) {
    const box = dom.threadScroll;
    const known = toEnd ? null : lastQuestion();
    const knownKey = known ? known.parentNode.getAttribute("data-node-key") : "";
    const atEnd = toEnd || box.scrollHeight - box.scrollTop - box.clientHeight < 96;
    const edge = box.getBoundingClientRect().top;
    const inSight = function (node) { return node.getBoundingClientRect().bottom > edge && !node.classList.contains("thread-time"); };
    const seen = atEnd ? null : Array.from(dom.threadList.children).find(inSight);
    const key = seen ? seen.getAttribute("data-node-key") : "";
    // What was asked stands in the same turn as the answer, and it grows when its whole text comes. So the
    // place is that of the part that is read, counted from the end of the turn.
    const partOf = function (node, n) { return node.children[node.children.length - n] || node; };
    const nth = seen ? seen.children.length - Array.from(seen.children).findIndex(inSight) : 0;
    const from = seen ? partOf(seen, nth).getBoundingClientRect().top : 0;
    change();
    if (atEnd) box.scrollTop = dom.threadList.querySelector(".chat-empty") ? 0 : box.scrollHeight;
    // A new question that is higher than the window begins at its top: nobody says yes to what was never
    // in sight. The line above the field leads to its answers.
    const question = atEnd ? lastQuestion() : null;
    if (question && question.offsetHeight > box.clientHeight && question.parentNode.getAttribute("data-node-key") !== knownKey) {
      box.scrollTop += question.getBoundingClientRect().top - edge - 8;
    }
    const now = key ? threadNode(key) : null;
    if (now) box.scrollTop += partOf(now, nth).getBoundingClientRect().top - from;
    state.threadAtEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 96;
  }

  /* The question that waits at the end, with the face and the name above it. */
  function lastQuestion() {
    const last = dom.threadList.lastElementChild;
    return last ? last.querySelector(".is-card") : null;
  }

  function threadNode(key) {
    return Array.from(dom.threadList.children).find(function (node) { return node.getAttribute("data-node-key") === key; }) || null;
  }

  function threadNodeOf(target) {
    return Array.from(dom.threadList.children).find(function (node) { return Boolean(target) && node.contains(target); }) || null;
  }

  /* Draws the list in place. A message under a finger stays as it is until the finger is lifted, and a
     button that goes away hands the focus to the "..." of its message. `cut`: older ones are not offered. */
  function drawThread(entries, keyOf, sigOf, build, toEnd, cut) {
    const held = threadNodeOf(state.pressedTarget);
    const focused = threadNodeOf(document.activeElement);
    const focusedKey = focused ? focused.getAttribute("data-node-key") : "";
    const timeKey = function (entry) { return "time:" + entry.id; };
    state.threadHeld = false;
    holdPlace(toEnd, function () {
      reconcileChildren(dom.threadList, entries, function (entry) {
        return entry.time ? timeKey(entry) : keyOf(entry);
      }, function (entry) {
        if (entry.time) return chatTime(entry.time);
        const sig = sigOf(entry);
        if (!held || held.getAttribute("data-node-key") !== keyOf(entry) || renderedSigs.get(held) === sig) return sig;
        state.threadHeld = true;
        return renderedSigs.get(held);
      }, function (entry) {
        return entry.time ? buildTimeRow(entry.time) : build(entry);
      });
      renderHistory(cut);
    });
    renderSkip();
    if (!focusedKey || dom.threadList.contains(document.activeElement)) return;
    const node = threadNode(focusedKey);
    const next = (node && node.querySelector(".msg-more")) || (isNarrow() ? dom.chatNameBtn : dom.promptInput);
    if (document.activeElement === document.body || !document.activeElement) next.focus({ preventScroll: true });
  }

  /* For the keyboard and a screen reader: every message has its "...", and they stand between the head and
     the field. This one button before them leads past all of them. It is seen only while it has the focus. */
  function renderSkip() {
    let skip = byId("skip-messages");
    if (!skip) {
      skip = makeButton("skip-messages", "", "", function () { dom.promptInput.focus(); });
      skip.id = "skip-messages";
      skip.className = "skip-link";
      dom.threadScroll.before(skip);
    }
    if (skip.textContent !== t("skipMessages")) skip.textContent = t("skipMessages");
    skip.hidden = dom.threadList.querySelectorAll(".msg-more").length < 2;
  }

  /* "Hide older messages" hides what is older than the task `resetAfter`, and finished runs of the team
     together with the messages around them. What still waits or works then stays, also when it ends. */
  const keptOpen = new Set();
  function isHiddenByOwner(entry, resetAfter) {
    const run = isTeamRun(entry);
    const ids = run ? entry.items.map(function (item) { return item.task_id; }).concat(entry.plan_task_id, entry.synthesis_task_id).map(Number).filter(Boolean) : [Number(entry.id)];
    if (ids.length === 0 || Math.max.apply(null, ids) > resetAfter) return false;
    const mark = entry.id + " " + resetAfter;
    if (run ? isRunOpen(entry) : !isTerminalState(entry.state)) keptOpen.add(mark);
    return !keptOpen.has(mark);
  }

  function renderThread(forceScrollBottom) {
    const sess = getActiveSession();
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && (state.activeRoomDetail || state.roomDetailLoadingId)));
    syncComposerRoleUi();
    if (isRoom) {
      const roomId = sess ? sess.room_id : (state.activeRoomDetail ? state.activeRoomDetail.room.id : state.roomDetailLoadingId);
      const known = state.activeRoomDetail && String(state.activeRoomDetail.room.id) === String(roomId);
      if (!known && state.roomDetailLoadingId !== String(roomId)) loadRoomDetail(roomId);
      renderRoomThread(known ? state.activeRoomDetail : null, forceScrollBottom);
      return;
    }
    dom.roomStatusBar.hidden = true;
    dom.roomMentionChips.hidden = true;

    const key = currentChatKey();
    const bot = getSelectedBotObj();
    if (!bot) {
      drawThread([{}], function () { return "nobody"; }, function () {
        return JSON.stringify([state.lang, state.isOwner, Boolean(safeStorageGet(STORAGE_START_KEY))]);
      }, buildNoBot, forceScrollBottom, true);
      return;
    }

    openHistory(key);
    // The runs of the team are part of the conversation with its host.
    if (teamUi.live && teamUi.live.host_slug === bot.slug && !teamUi.page && !teamUi.loadError) loadTeam();
    const history = historyOf(key);
    const resetAfter = sess ? 0 : Number(bot.reset_after_task_id || 0);
    const all = Array.from(history.tasks.values()).concat(Array.from(history.runs.values()));
    const entries = all.filter(function (entry) { return !isHiddenByOwner(entry, resetAfter); });
    entries.sort(function (a, b) {
      if (a.created_at !== b.created_at) return a.created_at < b.created_at ? -1 : 1;
      return Number(a.id) - Number(b.id) || 0;
    });
    entries.forEach(function (entry) { if (isTeamRun(entry)) askCutTexts(entry); });

    hushSteps(entries);
    const shown = withTimes(entries);
    if (shown.length === 0) shown.push({ empty: history.state });
    drawThread(shown, function (entry) {
      if (entry.empty) return "empty:" + key;
      return (isTeamRun(entry) ? "run:" : "turn:") + entry.id;
    }, function (entry) {
      if (entry.empty) return JSON.stringify([state.lang, entry.empty, bot.name, bot.avatar, botDescription(bot), sharesWithTeam(bot)]);
      return isTeamRun(entry) ? JSON.stringify([state.isOwner, Boolean(state.agents)]) + runSig(entry, "chat") : taskSig(entry);
    }, function (entry) {
      if (entry.empty) return entry.empty === "ready" ? buildEmptyChat(chatInfo(key), bot) : buildNoHistory(key, entry.empty === "failed");
      return isTeamRun(entry) ? buildTeamTurn(entry) : buildTaskTurn(entry);
    }, forceScrollBottom, all.length > entries.length);
    renderWaitingLine();
  }

  /* --- A group --- */
  /* The messages of a group did not come. It stays open, or the next message would go to another chat. */
  function groupNotLoaded() {
    state.roomFailed = state.roomFetchSeq;
    showHistory(currentChatKey(), false);
  }

  /* Until the group is asked for again, or left. */
  function isGroupFailed() {
    return !state.activeRoomDetail && state.roomFailed === state.roomFetchSeq;
  }

  /* The bots that write or will write next. One of them can be called several times. */
  function talkingBots(handoffs) {
    return unique(handoffs.filter(function (h) { return h.status === "running" || h.status === "queued"; }).map(function (h) { return h.to_bot; }));
  }

  function renderRoomThread(roomDetail, forceScrollBottom) {
    const room = roomDetail ? roomDetail.room : {};
    const messages = roomDetail && Array.isArray(roomDetail.messages) ? roomDetail.messages : [];
    const handoffs = roomDetail && Array.isArray(roomDetail.handoffs) ? roomDetail.handoffs : [];

    // One line, and only while the bots talk. The numbers are in "About".
    const talking = talkingBots(handoffs);
    // The button to stop them goes away with the line.
    if (talking.length === 0 && dom.roomStatusBar.contains(document.activeElement)) (isNarrow() ? dom.chatNameBtn : dom.promptInput).focus();
    dom.roomStatusBar.hidden = talking.length === 0;
    const line = talking.length === 0 ? "" : (talking.length === 1 ? tf("talkingOne", { bot: botName(talking[0]) }) : tf("talking", { n: talking.length }));
    if (renderedSigs.get(dom.roomStatusBar) !== line + room.id) {
      renderedSigs.set(dom.roomStatusBar, line + room.id);
      const restoreBarFocus = captureActionFocus(dom.roomStatusBar);
      clearNode(dom.roomStatusBar);
      if (line) {
        dom.roomStatusBar.appendChild(makeDots());
        dom.roomStatusBar.appendChild(el("span", "room-status-text", line));
        dom.roomStatusBar.appendChild(makeButton("thread-room-stop", "btn-ghost btn-xs", t("stop"), function () { stopRoom(room.id); }));
      }
      restoreBarFocus();
    }
    renderMentionChips(room);

    // A bot that was called and could not answer, or was stopped.
    const silent = handoffs.filter(function (h) { return h.status === "dead_mail" || h.status === "cancelled_by_stop"; }).map(function (h) {
      const stopped = h.status === "cancelled_by_stop";
      return { handoff: h.id, id: h.id, created_at: h.updated_at || h.created_at, slug: h.to_bot, stopped: stopped, error: stopped ? "" : safeStr(h.error) };
    });
    const entries = messages.concat(silent).sort(function (a, b) {
      return a.created_at === b.created_at ? 0 : (a.created_at < b.created_at ? -1 : 1);
    });
    const shown = withTimes(entries);
    if (shown.length === 0) shown.push({ empty: roomDetail ? "ready" : (isGroupFailed() ? "failed" : "loading") });
    drawThread(shown, function (m) {
      if (m.empty) return "empty:" + m.empty + safeStr(room.id);
      return "room:" + safeStr(room.id) + ":" + (m.handoff || m.sequence);
    }, function (m) {
      const bot = findBot(m.sender || m.slug) || {};
      return JSON.stringify([state.lang, m, bot.name, bot.avatar, m.empty ? room.members : null, m.created_at ? chatTime(m.created_at) : ""]);
    }, function (m) {
      if (m.empty) return roomDetail ? buildEmptyRoom(room) : buildNoHistory(currentChatKey(), m.empty === "failed");
      return buildRoomMessage(m);
    }, forceScrollBottom, true);
  }

  function buildRoomMessage(m) {
    const sender = safeStr(m.sender || m.slug);
    if (sender === "human" || sender === "user" || sender === "owner") return buildAsked(safeStr(m.text), m.created_at, false);
    // In a group the name says who speaks.
    const name = el("span", "msg-name", botName(sender));
    name.setAttribute("aria-hidden", "true");
    const bubble = el("div", "msg-bubble");
    if (m.stopped) bubble.appendChild(el("strong", "msg-word", t("stStopped")));
    else if (m.handoff) {
      bubble.appendChild(el("strong", "msg-word is-bad", t("stFailed")));
      // Some reasons have nothing to do with an AI: the bot is paused, or was removed.
      const why = m.error ? extractErrMsg({ error: m.error }, 0) : "";
      if (why) bubble.appendChild(why === m.error ? buildReason(m.error) : el("div", "msg-error", why));
    } else if (isTestLine(safeStr(m.text), sender)) bubble.appendChild(el("p", "msg-word", t("testDone")));
    else bubble.appendChild(el("div", "msg-body", safeStr(m.text)));
    return buildSaid(sender, m.created_at, [name, bubble], null);
  }

  function buildEmptyRoom(room) {
    const box = el("div", "chat-empty");
    const faces = el("div", "chat-empty-faces");
    room.members.slice(0, 5).forEach(function (slug) { faces.appendChild(makeBotAvatar(slug, "is-about")); });
    box.appendChild(faces);
    box.appendChild(el("p", "chat-empty-name", safeStr(room.name)));
    box.appendChild(el("p", "chat-empty-text", tf("roomEmpty", { bot: roomCallExample(room) })));
    return box;
  }

  /* The members of the group: a tap calls one. */
  function renderMentionChips(room) {
    const members = room.members || [];
    dom.roomMentionChips.hidden = members.length === 0;
    reconcileChildren(dom.roomMentionChips, members, function (slug) { return slug; }, function (slug) {
      return JSON.stringify([state.lang, findBot(slug)]);
    }, function (slug) {
      const chip = makeButton("room-mention:" + slug, "", "", function () {
        // What was begun with "Call a bot" becomes one word.
        const text = dom.promptInput.value.replace(/(^|\s)@\s*$/, "$1");
        setPromptText(text + (text && !/\s$/.test(text) ? " " : "") + "@" + slug + " ");
        dom.promptInput.focus();
      });
      chip.className = "mention-chip";
      chip.appendChild(makeBotAvatar(slug, "is-sm"));
      chip.appendChild(el("span", "", atBot(slug)));
      return chip;
    });
  }
