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
      noAiPhone: "No AI is connected. Connect one on the computer that runs JeoBts.",
      sendWaits: "Loading this conversation first…",
      loading: "Loading…",
      older: "Older messages",
      olderFailed: "Older messages could not be loaded.",
      tryAgain: "Try again",
      emptyHost: "{bot} shares your request with the team.",
      emptyTry: "For example:",
      emptyTry1: "Compare two laptops for me",
      emptyTry2: "Write a mail to my team",
      emptyTry3: "Plan my week",
      waitOne: "{bot}: {title}",
      waitMany: "{n} waiting · {bot}: {title}",
      waitHere: "Your answer is needed above.",
      look: "Look",
      msgMenu: "More for this message",
      msgDetails: "Details",
      stop: "Stop",
      stWaiting: "Waiting",
      stWorking: "Working",
      stStopped: "Stopped",
      stFailed: "Failed",
      partNext: "Next",
      testOnly: "Test only",
      testDone: "Test only. Nothing was done.",
      helpedOne: "{bot} helped",
      helpedMany: "{n} bots helped",
      uncheckedNote: "results not checked",
      howDone: "How it was done",
      talking: "{n} bots are talking",
      talkingOne: "{bot} is writing…",
      roomEmpty: "Nobody has written here yet. Write @ and the name of a bot, for example {bot}. Only the bots you call answer.",
      roomToastStopped: "The bots of this group stopped."
    },
    ko: {
      newChat: "새 대화",
      firstChat: "첫 대화",
      headWaits: "승인을 기다리는 중",
      headWorkingBots: "봇 {n}개가 작업 중",
      sayWaits: "{bot}: 승인을 기다립니다",
      fromChannel: "Slack이나 Discord의 다른 사람이 보냄",
      channelEmpty: "여기서는 {bot} 봇과 둘이서만 이야기합니다. {channel}의 메시지와 답변은 여기에 나오지 않습니다.",
      noAiPhone: "연결된 AI가 없습니다. JeoBts가 실행 중인 컴퓨터에서 연결하세요.",
      sendWaits: "이 대화를 먼저 불러오는 중…",
      loading: "불러오는 중…",
      older: "이전 메시지",
      olderFailed: "이전 메시지를 불러오지 못했습니다.",
      tryAgain: "다시 시도",
      emptyHost: "{bot} 봇이 요청을 팀에 나눠 맡깁니다.",
      emptyTry: "예를 들면:",
      emptyTry1: "노트북 두 종류를 비교해 줘",
      emptyTry2: "팀에 보낼 메일을 써 줘",
      emptyTry3: "이번 주 계획을 세워 줘",
      waitOne: "{bot}: {title}",
      waitMany: "{n}건 대기 · {bot}: {title}",
      waitHere: "위에 답할 질문이 있습니다.",
      look: "보기",
      msgMenu: "이 메시지 메뉴",
      msgDetails: "자세히",
      stop: "멈추기",
      stWaiting: "대기",
      stWorking: "작업 중",
      stStopped: "멈춤",
      stFailed: "실패",
      partNext: "다음 차례",
      testOnly: "시험만",
      testDone: "시험만 했습니다. 실제로 한 일은 없습니다.",
      helpedOne: "{bot} 봇이 도왔습니다",
      helpedMany: "봇 {n}개가 도왔습니다",
      uncheckedNote: "결과 검사 안 함",
      howDone: "처리 과정",
      talking: "봇 {n}개가 이야기 중",
      talkingOne: "{bot} 봇이 쓰는 중…",
      roomEmpty: "아직 아무도 쓰지 않았습니다. {bot}처럼 @\u2060와 봇 이름을 쓰세요. 부른 봇만 답합니다.",
      roomToastStopped: "이 단체 대화의 봇들이 멈췄습니다."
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

    // Only this part scrolls when it is long, so that the answers below it are always in sight.
    const text = el("div", "confirm-card-text");
    const lines = confirmText(task).split("\n");
    const question = el("div", "confirm-question");
    if (lines.length > 8 || lines.join("").length > 600) {
      question.setAttribute("tabindex", "0");
      question.setAttribute("role", "group");
      question.setAttribute("aria-label", t("secConfirm"));
      question.setAttribute("data-action", "confirm-text:" + task.id);
    }
    question.appendChild(el("strong", "", lines[0]));
    if (lines.length > 1) question.appendChild(el("span", "", "\n" + lines.slice(1).join("\n")));
    text.appendChild(question);
    const about = truncate(task.title || task.prompt, 150);
    if (!task.confirm_card && about && lines.join("\n").toLowerCase().indexOf(about.toLowerCase()) < 0) {
      text.appendChild(el("div", "confirm-context", about));
    }
    card.appendChild(text);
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

  /* Why something was stopped. "" when the owner did it: that says nothing new. Only whole sentences:
     "Files may have changed" after such a word has to be read. */
  function stopReason(error) {
    const text = safeStr(error);
    const own = [I18N.en.reasonCancelledUi, I18N.ko.reasonCancelledUi, I18N.en.teamCancelReason, I18N.ko.teamCancelReason];
    return own.indexOf(text) >= 0 || /^cancelled (from (TUI|REPL)|via confirmation choice|by the submitter|before execution|during eval)$/.test(text) ? "" : text;
  }

  /* "Test only", as it was sent or as it was answered. */
  function isTestOnly(entry) {
    return Boolean(entry.dry_run) || entry.confirm_choice_label === "Run read-only / dry-run instead";
  }

  /* What is not a normal answer yet, or never becomes one: "Failed", or "Test only · Failed". */
  function stateWord(key, test) {
    return (test ? t("testOnly") + " · " : "") + t(key);
  }

  /* A test run has no answer, only a line of the program. It is in the details. `slug` is left out where
     the line can be that of another bot: the host passes on what the team said. */
  function isTestLine(text, slug) {
    const hit = /^\[dry-run:([^\]\s]+)\]/.exec(text);
    return Boolean(hit) && (slug === undefined || hit[1] === slug);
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
      Array.from(botBubble.lastChild.children).forEach(function (button) { row.appendChild(button); });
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
    turn.appendChild(buildAsked(safeStr(task.prompt || task.title), task.created_at, isChannelTask(task)));
    // Why the team did not take it.
    const notice = state.notices.get(task.id);
    if (notice) turn.appendChild(el("p", "msg-notice", notice));
    const end = isTerminalState(task.state) ? task.finished_at || task.updated_at : "";
    if (end && needsTime(task.created_at, end)) turn.appendChild(buildTimeRow(end));
    const more = makeMoreButton("task:" + task.id, safeStr(task.result_text || task.prompt || task.title));
    turn.appendChild(task.state === "needs_confirm" ? buildCardSaid(task.bot_slug, buildTaskAnswer(task), more) : buildSaid(task.bot_slug, end, [buildTaskAnswer(task)], more));
    return turn;
  }

  function taskSig(task) {
    const bot = findBot(task.bot_slug) || {};
    const asks = task.state === "needs_confirm" ? [task.confirm_question, task.confirm_options, task.confirm_card, isTeamTask(task)] : [];
    return JSON.stringify([
      state.lang, state.isOwner, bot.avatar, bot.name, task.state, task.dry_run, task.confirm_choice_label, task.prompt || task.title,
      task.result_text, task.error_text, chatTime(task.created_at), isTerminalState(task.state) ? task.finished_at || task.updated_at : "",
      asks, state.notices.get(task.id), state.pendingConfirm.has(task.id), state.pendingCancel.has(task.id)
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
      postRun(runPath(run.id, "/cancel"), { reason: t("teamCancelReason") }, run.id, "");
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
    if (run.state === "failed") bubble.appendChild(el("strong", "msg-word is-bad", stateWord("stFailed", run.dry_run)));
    else if (run.state === "cancelled") bubble.appendChild(el("strong", "msg-word", stateWord("stStopped", run.dry_run)));
    else if (run.partial) bubble.appendChild(el("strong", "msg-word is-warn", t("teamRun_partial")));
    if (run.error && run.state !== "cancelled") bubble.appendChild(buildReason(run.error));
    else if (run.error && stopReason(run.error)) bubble.appendChild(el("div", "msg-reason", stopReason(run.error)));
    if (run.dry_run && run.state === "done") bubble.appendChild(el("p", "msg-word", t("testDone")));
    return bubble;
  }

  /* "3 bots helped · results not checked": opens how it was done. In a test nobody did anything. */
  function buildTeamLine(run) {
    const helpers = run.dry_run ? [] : unique(run.items.filter(function (item) { return item.state === "done" && item.worker_slug; }).map(function (item) { return item.worker_slug; }));
    const words = [helpers.length === 0 ? t("howDone") : (helpers.length === 1 ? tf("helpedOne", { bot: botName(helpers[0]) }) : tf("helpedMany", { n: helpers.length }))];
    const line = makeButton("run-open:" + run.id, "", "", function () { openPopup("run", run.id, { from: line }); });
    line.className = "team-line";
    const text = el("span", "", words[0]);
    const bad = run.items.some(function (item) { return item.acceptance === "does_not_hold"; });
    if (bad || (run.state === "done" && !run.dry_run && !run.items.every(function (item) { return item.acceptance === "holds"; }))) {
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
    const more = makeMoreButton("run:" + run.id, run.result || run.request);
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

  /* The list of the team cuts long texts. An answer in the open conversation is asked for once, and
     again only when it did not come. */
  const askedWhole = new Map();
  function askWholeAnswer(run) {
    const mark = run.id + " " + runStamp(run);
    if (isRunOpen(run) || hasWholeTexts(run) || Date.now() < (askedWhole.get(mark) || 0)) return;
    askedWhole.set(mark, Date.now() + HISTORY_AGAIN_MS);
    loadWholeRun(run.id, true);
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
    box.appendChild(el("p", "chat-empty-text", t(failed ? "olderFailed" : "loading")));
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
    const atEnd = toEnd || box.scrollHeight - box.scrollTop - box.clientHeight < 96;
    const edge = box.getBoundingClientRect().top;
    const seen = atEnd ? null : Array.from(dom.threadList.children).find(function (node) {
      return node.getBoundingClientRect().bottom > edge && !node.classList.contains("thread-time");
    });
    const key = seen ? seen.getAttribute("data-node-key") : "";
    const from = seen ? seen.getBoundingClientRect().top : 0;
    change();
    if (atEnd) box.scrollTop = dom.threadList.querySelector(".chat-empty") ? 0 : box.scrollHeight;
    const now = key ? threadNode(key) : null;
    if (now) box.scrollTop += now.getBoundingClientRect().top - from;
    state.threadAtEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 96;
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
    if (!focusedKey || dom.threadList.contains(document.activeElement)) return;
    const node = threadNode(focusedKey);
    const next = (node && node.querySelector(".msg-more")) || (isNarrow() ? dom.chatNameBtn : dom.promptInput);
    if (document.activeElement === document.body || !document.activeElement) next.focus({ preventScroll: true });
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
    dom.chatConfirmBanner.hidden = true;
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
    entries.forEach(function (entry) { if (isTeamRun(entry)) askWholeAnswer(entry); });

    const shown = withTimes(entries);
    if (shown.length === 0) shown.push({ empty: history.state });
    drawThread(shown, function (entry) {
      if (entry.empty) return "empty:" + key;
      return (isTeamRun(entry) ? "run:" : "turn:") + entry.id;
    }, function (entry) {
      if (entry.empty) return JSON.stringify([state.lang, entry.empty, bot.name, bot.avatar, botDescription(bot), sharesWithTeam(bot)]);
      return isTeamRun(entry) ? state.isOwner + runSig(entry, "chat") : taskSig(entry);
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

  function renderRoomThread(roomDetail, forceScrollBottom) {
    const room = roomDetail ? roomDetail.room : {};
    const messages = roomDetail && Array.isArray(roomDetail.messages) ? roomDetail.messages : [];
    const handoffs = roomDetail && Array.isArray(roomDetail.handoffs) ? roomDetail.handoffs : [];

    // One line, and only while the bots talk. The numbers are in "About".
    const talking = unique(handoffs.filter(function (h) { return h.status === "running" || h.status === "queued"; }).map(function (h) { return h.to_bot; }));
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

    // A bot that was called and could not answer.
    const failed = handoffs.filter(function (h) { return h.status === "dead_mail"; }).map(function (h) {
      return { handoff: h.id, id: h.id, created_at: h.updated_at || h.created_at, slug: h.to_bot, error: safeStr(h.error) };
    });
    const entries = messages.concat(failed).sort(function (a, b) {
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
    if (m.handoff) {
      bubble.appendChild(el("strong", "msg-word is-bad", t("stFailed")));
      if (m.error) bubble.appendChild(buildReason(m.error));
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
        const text = dom.promptInput.value;
        setPromptText(text + (text && !/\s$/.test(text) ? " " : "") + "@" + slug + " ");
        dom.promptInput.focus();
      });
      chip.className = "mention-chip";
      chip.appendChild(makeBotAvatar(slug, "is-sm"));
      chip.appendChild(el("span", "", atBot(slug)));
      return chip;
    });
  }

  /* --- Left from the page before 0.0.5: hidden elements and the window still ask for these two --- */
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

  function maxChatCards() {
    return window.innerWidth <= 768 || window.innerHeight < 1000 ? 1 : 2;
  }

