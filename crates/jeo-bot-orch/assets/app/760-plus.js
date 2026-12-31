  /* --- "+": options for your messages, what is chosen above the field, and "..." at a message --- */
  const WRITE_I18N = {
    en: {
      fieldBot: "Message {bot}",
      fieldNobody: "Message",
      fieldGroup: "Write to the group. @ calls a bot.",
      fieldChannel: "Ask {bot}. Only you see the answer.",
      fieldFiles: "What should change?",
      fieldPost: "Text for everybody in {channel}",
      send: "Send",
      sendStart: "Start",
      sendPost: "Post",
      sendWaits: "Loading this conversation first…",
      sendLeft: "Not sent, because another conversation was opened. Your text is still in the one with {bot}.",
      sendChatPaused: "This conversation is paused. Tap the name on top, then Resume.",
      sendBotPaused: "{bot} is paused. Tap the name on top, then Resume.",
      sendBotPausedPhone: "{bot} is paused. Resume it on the computer that runs JeoBts.",
      toastEmptyPrompt: "Write something first.",
      sessionArchivedReadOnly: "This conversation is archived. Restore it to write here.",
      olderFailed: "Older messages could not be loaded.",
      tryAgain: "Try again",
      plusStay: "For this conversation",
      plusNext: "Only for the next message",
      plusFiles: "Change files in a project",
      plusFolder: "Folder",
      plusFolderPhone: "This phone can only use folders that the bot already has. Choose another one on the computer.",
      plusErrWhole: "Write the whole path, starting with /.",
      plusModel: "Model",
      plusThink: "Thinking time",
      plusAlways: "Always for {bot}",
      plusAsSet: "As set for {bot}: {value}",
      plusNotFiles: "This model answers messages. The files are changed by the AI that is set for {bot}.",
      plusAsk: "Ask me before it starts",
      plusTest: "Test only",
      plusTestFixed: "Test only. Fixed: JeoBts was started as a test.",
      plusFresh: "Without the earlier messages",
      plusTeam: "Give it to the team",
      plusMention: "Call a bot",
      plusPost: "Post in {channel}",
      groupProfiles: "By purpose",
      groupCurrent: "Chosen now",
      modelAuto: "Automatic",
      modelFast: "Fast",
      modelCoding: "Coding",
      modelReasoning: "Thinks longer",
      modelCheap: "Cheap",
      modelLocal: "On this computer",
      modelRouter: "Default of the router",
      modelOther: "Other model…",
      customPinnedPlaceholder: "openai/gpt-4.1",
      customPinnedInvalid: "Write the AI and the model with a slash between them, like openai/gpt-4.1.",
      codingWorkspaceRequired: "Enter the folder of the project.",
      toastConfigUpdated: "Saved for this bot.",
      thinkAuto: "Automatic",
      thinkOff: "Off",
      thinkLow: "Short",
      thinkMedium: "Normal",
      thinkHigh: "Long",
      thinkXhigh: "Very long",
      thinkMax: "Longest",
      chipFiles: "Changes files in {folder}",
      chipFilesNone: "Changes files",
      chipModel: "Model: {model}",
      chipThink: "Thinking: {level}",
      chipAsk: "Asks me first",
      chipTest: "Test only",
      chipFresh: "Without the earlier messages",
      chipReply: "Reply to: {text}",
      chipTeam: "For the team",
      chipPost: "Everybody in {channel} can read this",
      chipAlone: " · only {bot} answers",
      chipOff: "Remove: {name}",
      testDone: "Test only. Nothing was done.",
      planFolder: "Folder",
      planAi: "AI",
      planHow: "What it would run",
      planReceipt: "Receipt",
      msgReply: "Reply",
      msgCopy: "Copy text",
      msgDetails: "Details",
      msgCopied: "Copied.",
      msgCopyFailed: "This browser did not copy the text. Select it and copy it yourself."
    },
    ko: {
      fieldBot: "{bot}에게 메시지 보내기",
      fieldNobody: "메시지 쓰기",
      fieldGroup: "단체 대화에 쓰기. @로 봇을 부르세요.",
      fieldChannel: "{bot}에게 묻기. 답변은 나만 봅니다.",
      fieldFiles: "무엇을 바꿀까요?",
      fieldPost: "{channel}의 모든 사람에게 보일 글",
      send: "보내기",
      sendStart: "시작",
      sendPost: "올리기",
      sendWaits: "이 대화를 먼저 불러오는 중…",
      sendLeft: "다른 대화를 열어서 보내지 않았습니다. 쓴 글은 {bot} 봇과의 대화에 그대로 있습니다.",
      sendChatPaused: "이 대화는 일시정지되어 있습니다. 위의 이름을 누르고 재개를 누르세요.",
      sendBotPaused: "{bot} 봇이 일시정지되어 있습니다. 위의 이름을 누르고 재개를 누르세요.",
      sendBotPausedPhone: "{bot} 봇이 일시정지되어 있습니다. JeoBts가 실행 중인 컴퓨터에서 재개하세요.",
      toastEmptyPrompt: "먼저 메시지를 쓰세요.",
      sessionArchivedReadOnly: "보관된 대화입니다. 여기에 쓰려면 복원하세요.",
      olderFailed: "이전 메시지를 불러오지 못했습니다.",
      tryAgain: "다시 시도",
      plusStay: "이 대화에서 계속",
      plusNext: "다음 메시지 하나만",
      plusFiles: "프로젝트 파일 바꾸기",
      plusFolder: "폴더",
      plusFolderPhone: "휴대폰에서는 봇에 이미 지정된 폴더만 쓸 수 있습니다. 다른 폴더는 컴퓨터에서 고르세요.",
      plusErrWhole: "/로 시작하는 전체 경로를 입력하세요.",
      plusModel: "모델",
      plusThink: "생각하는 시간",
      plusAlways: "{bot} 봇에 항상 쓰기",
      plusAsSet: "{bot} 봇 설정대로: {value}",
      plusNotFiles: "이 모델은 메시지에만 답합니다. 파일은 {bot} 봇에 설정된 AI가 바꿉니다.",
      plusAsk: "시작하기 전에 묻기",
      plusTest: "시험만 하기",
      plusTestFixed: "시험만 하기. 고정됨: JeoBts가 시험 모드로 시작되었습니다.",
      plusFresh: "이전 메시지 없이 답하기",
      plusTeam: "팀에게 맡기기",
      plusMention: "봇 부르기",
      plusPost: "{channel}에 올리기",
      groupProfiles: "용도에 맞게",
      groupCurrent: "지금 선택",
      modelAuto: "자동",
      modelFast: "빠르게",
      modelCoding: "코딩",
      modelReasoning: "깊이 생각",
      modelCheap: "저렴하게",
      modelLocal: "이 컴퓨터에서",
      modelRouter: "라우터 기본값",
      modelOther: "다른 모델…",
      customPinnedPlaceholder: "openai/gpt-4.1",
      customPinnedInvalid: "AI와 모델 사이에 /를 넣어 입력하세요. 예: openai/gpt-4.1",
      codingWorkspaceRequired: "프로젝트 폴더를 입력하세요.",
      toastConfigUpdated: "이 봇에 저장했습니다.",
      thinkAuto: "자동",
      thinkOff: "끔",
      thinkLow: "짧게",
      thinkMedium: "보통",
      thinkHigh: "길게",
      thinkXhigh: "아주 길게",
      thinkMax: "가장 길게",
      chipFiles: "{folder}의 파일을 바꿉니다",
      chipFilesNone: "파일을 바꿉니다",
      chipModel: "모델: {model}",
      chipThink: "생각: {level}",
      chipAsk: "먼저 묻습니다",
      chipTest: "시험만",
      chipFresh: "이전 메시지 없이",
      chipReply: "답장: {text}",
      chipTeam: "팀에게 맡김",
      chipPost: "{channel}의 모든 사람이 볼 수 있습니다",
      chipAlone: " · {bot} 봇만 답합니다",
      chipOff: "해제: {name}",
      testDone: "시험만 했습니다. 실제로 한 일은 없습니다.",
      planFolder: "폴더",
      planAi: "AI",
      planHow: "실행할 명령",
      planReceipt: "영수증",
      msgReply: "답장",
      msgCopy: "글 복사",
      msgDetails: "자세히",
      msgCopied: "복사했습니다.",
      msgCopyFailed: "브라우저가 글을 복사하지 못했습니다. 글을 직접 선택해서 복사하세요."
    }
  };
  Object.assign(I18N.en, WRITE_I18N.en);
  Object.assign(I18N.ko, WRITE_I18N.ko);

  /* --- What is chosen for a message, for each chat --- */
  // Beside the typed text stand the choices that must survive a reload: model, thinking time, folder,
  // "ask me" and "test only". These here are off again after a reload, which is the safe side: nobody
  // changes files or posts because of something that was chosen an hour ago.
  const NOTHING_CHOSEN = { files: false, post: false, team: false, reply: null, fresh: false, after: 0 };
  // What cannot be true at the same time. A post goes to the channel as it is: whoever chooses something
  // that only a bot can do, such as asking first, writes to the bot again.
  const TAKES_OFF = {
    files: { post: false, team: false },
    post: { team: false, ask: false, reply: null, fresh: false, after: 0 },
    team: { files: false, post: false, ask: false, reply: null, fresh: false, after: 0 },
    ask: { post: false, team: false },
    reply: { post: false, team: false, fresh: false, after: 0 },
    fresh: { post: false, team: false, reply: null }
  };
  const chosenIn = new Map();
  // Why the message of a chat is not sent yet: the key of a text.
  const sendNotes = new Map();

  function choicesOf(key) {
    const draft = draftOf(key);
    return Object.assign({}, NOTHING_CHOSEN, chosenIn.get(key), { ask: Boolean(draft.ask), test: Boolean(draft.test) });
  }

  function setChoices(key, change) {
    const all = {};
    Object.keys(change).forEach(function (name) { if (change[name]) Object.assign(all, TAKES_OFF[name]); });
    Object.assign(all, change);
    const own = Object.assign({}, NOTHING_CHOSEN, chosenIn.get(key));
    const kept = {};
    Object.keys(all).forEach(function (name) { (name in own ? own : kept)[name] = all[name]; });
    chosenIn.set(key, own);
    if (Object.keys(kept).length > 0) keepDraft(key, kept);
  }

  /* Something in the menu or a chip changed. The menu stays open, so that several can be set. */
  function choose(change) {
    setChoices(currentChatKey(), change);
    afterOption();
  }

  function afterOption() {
    syncComposerRoleUi();
    syncSelectors();
    if (isPage("plus")) renderPlus();
  }

  /* The choices for the open chat, without those that its bot or this device does not allow. */
  function openChoices() {
    const key = currentChatKey();
    const chat = chatInfo(key);
    const mine = choicesOf(key);
    const bot = getSelectedBotObj();
    if ((chat && chat.kind === "room") || (bot && bot.access_mode === "readonly")) mine.files = false;
    if (!state.isOwner || !chat || chat.kind !== "channel") mine.post = false;
    if (mine.team && !canGiveTeam(chat)) mine.team = false;
    // Its task may be gone, or not loaded again yet.
    if (mine.reply !== null && !taskById(mine.reply)) mine.reply = null;
    return mine;
  }

  /* The rest of the page looks at `state` and at the two switches: they show the open chat. */
  function syncChoices() {
    if (!state.authenticated) { chosenIn.clear(); sendNotes.clear(); }
    const mine = openChoices();
    state.composerRole = mine.files ? "coding" : "chat";
    state.replyParentId = mine.reply;
    state.parentCleared = mine.fresh;
    state.parentClearedAfterId = mine.after;
    dom.requireConfirmCheckbox.checked = mine.ask;
    dom.dryRunCheckbox.checked = Boolean(state.executor.dry_run) || mine.test;
    return mine;
  }

  function setComposerRole(role) {
    choose({ files: role === "coding" });
  }

  /* The next message begins anew: nothing of what was said goes with it. Later ones go on from there. */
  function setFresh(on) {
    choose({ fresh: on, after: on ? Math.max.apply(null, [0].concat(Array.from(state.tasksById.keys()).map(Number))) : 0 });
  }

  /* The server adds earlier work of the team by itself, and an agent on this computer may remember.
     There the switch would not tell the truth; a new conversation does. */
  function canStartFresh() {
    const bot = getSelectedBotObj();
    if (state.newChat || !bot || bot.slug === teamHostSlug()) return false;
    if ((chosenOptions().mode || safeStr(bot.execution_mode)).indexOf("agent:") === 0) return false;
    if (historyOf(currentChatKey()).runs.size > 0) return false;
    return state.parentCleared || resolveComposerParentId() !== null;
  }

  function isWithHost(chat) {
    return Boolean(chat) && chat.kind === "bot" && chat.bot === teamHostSlug();
  }

  /* While the host brings in the team by itself, there is nothing to choose. */
  function canGiveTeam(chat) {
    return isWithHost(chat) && !teamUi.live.auto_delegate;
  }

  function channelName(chat) {
    return "#" + safeStr(chat.channel ? chat.channel.name : chat.session && chat.session.channel_name);
  }

  /* The end of a path says which folder it is. */
  function shortFolder(path) {
    const parts = path.split(/[\\/]/).filter(Boolean);
    // The server shortens it as well, with three dots.
    const cut = parts.length > 1 && (path.length > 28 || parts[0] === "...");
    return cut ? "…/" + parts[parts.length - 1] : path;
  }

  /* --- What is not normal: one chip for each, with an x --- */
  function composerChips() {
    const chat = chatInfo(currentChatKey());
    const mine = openChoices();
    const chips = [];
    // The server gives such a message to the bot alone (`is_plain_chat` in team_routing.rs).
    const alone = isWithHost(chat) && !canGiveTeam(chat) ? tf("chipAlone", { bot: chat.name }) : "";
    const add = function (name, text, off, more) { chips.push({ name: name, text: text, more: more || "", off: off }); };
    const drop = function (change) { return function () { choose(change); }; };
    if (chat && chat.kind !== "room" && mine.post) {
      add("post", tf("chipPost", { channel: channelName(chat) }), drop({ post: false }));
    } else if (chat && chat.kind !== "room" && mine.team) {
      add("team", t("chipTeam"), drop({ team: false }));
    } else if (chat && chat.kind !== "room") {
      const own = chosenOptions();
      if (mine.files) {
        const folder = dom.codingWorkspaceInput.value.trim();
        add("files", folder ? tf("chipFiles", { folder: shortFolder(folder) }) : t("chipFilesNone"), drop({ files: false }), alone);
      }
      // Files are changed by an agent. Another choice counts again for the next question.
      if (own.mode && (!mine.files || own.mode.indexOf("agent:") === 0)) {
        add("model", tf("chipModel", { model: modeName(own.mode) }), function () { updateComposerConfig({ mode: null }); }, isFixedMode(own.mode) && !mine.files ? alone : "");
      }
      if (own.thinking) add("think", tf("chipThink", { level: levelName(own.thinking) }), function () { updateComposerConfig({ thinking: null }); });
      if (mine.ask && !mine.files) add("ask", t("chipAsk"), drop({ ask: false }), alone);
      const reply = mine.reply !== null ? taskById(mine.reply) : null;
      if (reply) add("reply", tf("chipReply", { text: truncate(safeStr(reply.result_text || reply.title || reply.prompt).replace(/\s+/g, " "), 60) }), drop({ reply: null }), alone);
      else if (mine.fresh) add("fresh", t("chipFresh"), function () { setFresh(false); });
    }
    // A server that only makes tests says so under the head.
    if (mine.test && !state.executor.dry_run) add("test", t("chipTest"), drop({ test: false }));
    return chips;
  }

  function renderChips() {
    const chips = composerChips();
    const note = sendNotes.get(currentChatKey());
    if (note) chips.unshift({ name: "note", text: note, more: "", off: null });
    dom.composerChips.hidden = chips.length === 0;
    dom.composerChips.setAttribute("aria-label", t("pagePlus"));
    reconcileChildren(dom.composerChips, chips, function (chip) { return chip.name; }, function (chip) { return state.lang + chip.text + chip.more; }, function (chip) {
      if (!chip.off) return buildSendNote(chip.text);
      const box = el("span", "chip is-" + chip.name);
      const words = el("span", "chip-words");
      words.appendChild(el("span", "chip-text", chip.text));
      if (chip.more) words.appendChild(el("span", "chip-more", chip.more));
      box.appendChild(words);
      const off = makeButton("chip:" + chip.name, "", "", function () {
        chip.off();
        // On a phone the field would open the keyboard.
        (isNarrow() ? dom.plusBtn : dom.promptInput).focus();
      });
      off.className = "chip-off";
      off.setAttribute("aria-label", tf("chipOff", { name: chip.text }));
      off.appendChild(makeSvgIcon("close", ""));
      box.appendChild(off);
      return box;
    });
  }

  /* Why a message is not sent yet. It stands where the chips are, right above the field. */
  function buildSendNote(key) {
    const line = el("div", "send-note" + (key === "olderFailed" ? " is-bad" : ""));
    line.setAttribute("role", key === "olderFailed" ? "alert" : "status");
    line.appendChild(el("span", "send-note-text", t(key)));
    if (key === "olderFailed") line.appendChild(makeButton("send-retry", "btn-ghost btn-sm", t("tryAgain"), loadForSending));
    return line;
  }

  /* --- The menu --- */
  function buildPlusSwitch(name, key, tip, checked, onChange) {
    const row = el("div", "plus-switch");
    const label = el("label", "plus-switch-label", t(key));
    const box = el("input");
    box.type = "checkbox";
    box.id = "plus-" + name;
    box.checked = checked;
    box.setAttribute("role", "switch");
    box.setAttribute("data-action", "plus:" + name);
    box.addEventListener("change", function () { onChange(box.checked); });
    label.htmlFor = box.id;
    row.appendChild(label);
    row.appendChild(explain(box, t(key), tip));
    row.appendChild(box);
    return row;
  }

  /* A read-only bot: what is missing, and the way there. A paired phone cannot change a bot. */
  function buildFilesMissing(bot) {
    const box = el("div", "plus-missing");
    box.appendChild(el("p", "plus-label", t("plusFiles")));
    const why = t("teamNeed_" + missingForCode(true, bot.coding_workspace ? "" : "none"));
    box.appendChild(el("p", "form-hint", state.isOwner ? why : why + " " + t("teamSetUpThere")));
    if (state.isOwner) box.appendChild(makeButton("plus:files-setup", "btn-ghost btn-sm", t("teamSetUp"), function () { openBotEditor(bot.slug, "access_mode", true); }));
    return box;
  }

  function buildPlusRow(action, icon, label, open) {
    const button = makeButton(action, "", "", open);
    button.className = "menu-row";
    button.appendChild(makeSvgIcon(icon, ""));
    button.appendChild(el("span", "", label));
    return button;
  }

  /* The lists count for this conversation. One tap makes the choice the setting of the bot. */
  function buildAlways(name, bot) {
    const text = tf("plusAlways", { bot: botName(bot.slug) });
    const button = makeButton("plus:always-" + name, "btn-ghost btn-sm", text, function () { keepForBot(name); });
    // There may be two of them. A screen reader does not see the list above.
    button.setAttribute("aria-label", text + ": " + t(name === "mode" ? "plusModel" : "plusThink"));
    return button;
  }

  function renderPlus() {
    const chat = chatInfo(currentChatKey());
    const talks = Boolean(chat) && chat.kind !== "room";
    const bot = getSelectedBotObj();
    const mine = openChoices();
    const own = chosenOptions();
    const fill = function (slot, sig, build) {
      const full = JSON.stringify([state.lang, sig]);
      if (renderedSigs.get(slot) === full) return;
      renderedSigs.set(slot, full);
      const restoreFocus = captureActionFocus(slot);
      clearNode(slot);
      if (sig !== null) build(slot);
      restoreFocus();
    };
    fill(byId("plus-model-info"), "", function (slot) { slot.appendChild(explain(dom.modeSelect, t("plusModel"), "tipModel")); });

    const locked = Boolean(bot) && bot.access_mode === "readonly";
    fill(dom.plusFilesSlot, talks && bot ? [mine.files, locked, state.isOwner, Boolean(bot.coding_workspace), bot.slug] : null, function (slot) {
      slot.appendChild(locked ? buildFilesMissing(bot)
        : buildPlusSwitch("files", "plusFiles", "tipFiles", mine.files, function (on) { choose({ files: on }); }));
    });

    const canKeep = state.isOwner && talks && Boolean(bot);
    const newMode = canKeep && Boolean(own.mode) && own.mode !== safeStr(bot.execution_mode);
    const notFiles = mine.files && Boolean(own.mode) && own.mode.indexOf("agent:") !== 0;
    fill(byId("plus-model-slot"), newMode || notFiles ? [newMode, notFiles, botName(bot.slug)] : null, function (slot) {
      if (notFiles) slot.appendChild(el("p", "form-hint", tf("plusNotFiles", { bot: botName(bot.slug) })));
      if (newMode) slot.appendChild(buildAlways("mode", bot));
    });
    fill(byId("plus-think-slot"), canKeep && own.thinking && own.thinking !== botThinking(bot) ? botName(bot.slug) : null, function (slot) {
      slot.appendChild(buildAlways("thinking", bot));
    });

    const fresh = talks && canStartFresh();
    const team = canGiveTeam(chat);
    const post = Boolean(chat) && chat.kind === "channel" && state.isOwner;
    fill(dom.plusNextSlot, [fresh, mine.fresh, team, mine.team, post ? channelName(chat) : "", mine.post, Boolean(chat) && !talks], function (slot) {
      if (fresh) slot.appendChild(buildPlusSwitch("fresh", "plusFresh", "tipFresh", mine.fresh, setFresh));
      if (team) slot.appendChild(buildPlusSwitch("team", "plusTeam", "tipGiveTeam", mine.team, function (on) { choose({ team: on }); }));
      if (post) slot.appendChild(buildPostRow(chat));
      if (chat && !talks) {
        const row = el("div", "plus-rows");
        row.appendChild(buildPlusRow("plus:mention", "team", t("plusMention"), function () { closePopup(callSomebody); }));
        slot.appendChild(row);
      }
    });
  }

  /* It only gets the message ready. Nothing goes out before the button "Post" is pressed. */
  function buildPostRow(chat) {
    const rows = el("div", "plus-rows");
    const button = buildPlusRow("plus:post", "channels", tf("plusPost", { channel: channelName(chat) }), function () {
      choose({ post: true });
      closePopup(function () { dom.promptInput.focus(); });
    });
    rows.appendChild(button);
    rows.appendChild(explain(button, tf("plusPost", { channel: channelName(chat) }), "sessionPostHint"));
    return rows;
  }

  /* An "@" at the end of the text. The names of the bots stand above the field. */
  function callSomebody() {
    const text = dom.promptInput.value;
    if (!/(^|\s)@$/.test(text)) setPromptText(text + (text && !/\s$/.test(text) ? " @" : "@"));
    dom.promptInput.focus();
  }

  PAGES.plus = {
    size: "menu", node: "pg-plus", marks: ["chat"],
    title: function () { return t("pagePlus"); },
    open: function () { syncComposerRoleUi(); syncSelectors(); },
    draw: renderPlus
  };

  /* --- "..." at a message. `arg`: "task:12" or "run:abc" --- */
  function openMessageMenu(arg, button) {
    openPopup("msg", arg, { from: button });
  }

  /* An answer that is picked. Its conversation opens if another one is there. */
  function replyTo(taskId) {
    const task = taskById(taskId);
    const key = task ? chatOf(task) : "";
    if (key && key !== currentChatKey()) openChat(key);
    choose({ reply: taskId });
    showChat(function () { dom.promptInput.focus(); });
  }

  /* It is copied right at the tap: an iPhone does not let the page do that once the menu has closed. */
  async function copyMessage(text) {
    const copying = (async function () { await navigator.clipboard.writeText(text); })();
    closePopup();
    try {
      await copying;
      showToast(t("msgCopied"), "success");
    } catch (_err) {
      showToast(t("msgCopyFailed"), "error");
    }
  }

  /* What can be done with a message: "task:12" or "run:abc". */
  function messageRows(arg) {
    const at = safeStr(arg).indexOf(":");
    const id = safeStr(arg).slice(at + 1);
    const copy = function (text) { return { action: "msg-copy", icon: "tasks", label: t("msgCopy"), open: function () { copyMessage(text); } }; };
    if (safeStr(arg).slice(0, at) === "run") {
      // The conversation knows more runs than the list of the newest ones, and their whole texts.
      const run = historyOf(currentChatKey()).runs.get(id) || teamRunList().find(function (item) { return item.id === id; });
      return run ? [copy(safeStr(run.result || run.request)), { action: "msg-run", icon: "team", label: t("pageRun"), open: function () { openPopup("run", id); } }] : [];
    }
    const task = taskById(id);
    if (!task) return [];
    const rows = [];
    const sess = task.session_id ? getSessionById(task.session_id) : null;
    // Nothing can be written in an archived conversation, and nothing follows what is not finished.
    if (isTerminalState(task.state) && (!sess || sess.status !== "archived")) {
      rows.push({ action: "msg-reply", icon: "chat", label: t("msgReply"), open: function () { closePopup(function () { replyTo(task.id); }); } });
    }
    rows.push(copy(safeStr(task.result_text || task.error_text || task.prompt)));
    rows.push({ action: "msg-details", icon: "info", label: t("msgDetails"), open: function () { openPopup("details", task.id); } });
    return rows;
  }

  PAGES.msg = {
    size: "menu", node: "pg-menu", marks: [],
    title: function () { return t("pageMsg"); },
    open: function (arg) { buildMenu(messageRows(arg)); }
  };

  function bindPlus() {
    dom.plusBtn.addEventListener("click", function () { openPopup("plus", undefined, { from: dom.plusBtn }); });
    dom.dryRunCheckbox.addEventListener("change", function () { choose({ test: dom.dryRunCheckbox.checked }); });
    dom.requireConfirmCheckbox.addEventListener("change", function () { choose({ ask: dom.requireConfirmCheckbox.checked }); });
    // The names above the field write into it: what was begun with "Call a bot" becomes one word.
    dom.roomMentionChips.addEventListener("click", function () {
      setPromptText(dom.promptInput.value.replace(/(^|\s)@\s+(?=@)/g, "$1"));
    });
    bindFolder();
  }
