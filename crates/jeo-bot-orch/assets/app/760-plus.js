  /* --- "+": options for your messages, what is chosen above the field, and "..." at a message --- */
  const WRITE_I18N = {
    en: {
      fieldBot: "Message {bot}",
      fieldNobody: "Message",
      fieldGroup: "Write to the group. @ calls a bot.",
      fieldChannel: "Ask {bot}. Only you see the answer.",
      fieldFiles: "What should change in the files?",
      send: "Send",
      sendStart: "Start",
      plusStay: "For this conversation",
      plusNext: "Only for the next message",
      plusFiles: "Change files in a project",
      plusFolder: "Folder",
      plusModel: "Model",
      plusThink: "Thinking time",
      plusAsk: "Ask me before it starts",
      plusTest: "Test only",
      plusTestFixed: "Test only. Fixed: JeoBts was started as a test.",
      plusFresh: "Without the earlier messages",
      chipFiles: "Changes files in {folder}",
      chipFilesNone: "Changes files",
      chipModel: "Model: {model}",
      chipThink: "Thinking: {level}",
      chipAsk: "Asks me first",
      chipTest: "Test only",
      chipFresh: "Without the earlier messages",
      chipReply: "Reply to: {text}",
      chipOff: "Remove: {name}",
      msgReply: "Reply",
      msgCopy: "Copy text",
      msgDetails: "Details",
      msgCopied: "Copied."
    },
    ko: {
      fieldBot: "{bot}에게 메시지 보내기",
      fieldNobody: "메시지 쓰기",
      fieldGroup: "단체 대화에 쓰기. @로 봇을 부르세요.",
      fieldChannel: "{bot}에게 묻기. 답변은 나만 봅니다.",
      fieldFiles: "파일에서 무엇을 바꿀까요?",
      send: "보내기",
      sendStart: "시작",
      plusStay: "이 대화에서 계속",
      plusNext: "다음 메시지 하나만",
      plusFiles: "프로젝트 파일 바꾸기",
      plusFolder: "폴더",
      plusModel: "모델",
      plusThink: "생각하는 시간",
      plusAsk: "시작하기 전에 묻기",
      plusTest: "시험만 하기",
      plusTestFixed: "시험만 하기. 고정됨: JeoBts가 시험 모드로 시작되었습니다.",
      plusFresh: "이전 메시지 없이 답하기",
      chipFiles: "{folder}의 파일을 바꿉니다",
      chipFilesNone: "파일을 바꿉니다",
      chipModel: "모델: {model}",
      chipThink: "생각: {level}",
      chipAsk: "먼저 묻습니다",
      chipTest: "시험만",
      chipFresh: "이전 메시지 없이",
      chipReply: "답장: {text}",
      chipOff: "해제: {name}",
      msgReply: "답장",
      msgCopy: "글 복사",
      msgDetails: "자세히",
      msgCopied: "복사했습니다."
    }
  };
  Object.assign(I18N.en, WRITE_I18N.en);
  Object.assign(I18N.ko, WRITE_I18N.ko);

  function setComposerRole(role) {
    state.composerRole = role;
    state.modeSelectSig = "";
    syncSelectors();
    afterOption();
  }

  /* Something in the menu or a chip changed. The menu stays open, so that several can be set. */
  function afterOption() {
    syncComposerRoleUi();
    if (isPage("plus")) renderPlus();
  }

  /* The next message begins anew: nothing of what was said goes with it. */
  function setFresh(on) {
    state.replyParentId = null;
    state.parentCleared = on;
    state.parentClearedAfterId = on ? Math.max.apply(null, [0].concat(Array.from(state.tasksById.keys()).map(Number))) : 0;
    afterOption();
  }

  /* The server adds earlier work of the team by itself. There the switch would not tell the truth. */
  function canStartFresh() {
    if (state.newChat || !state.selectedBot || state.selectedBot === teamHostSlug()) return false;
    if (historyOf(currentChatKey()).runs.length > 0) return false;
    return state.parentCleared || resolveComposerParentId() !== null;
  }

  /* --- What is not normal: one chip for each, with an x --- */
  function composerChips() {
    const chat = chatInfo(currentChatKey());
    const chips = [];
    const add = function (name, text, off) { chips.push({ name: name, text: text, off: off }); };
    if (chat && chat.kind !== "room") {
      const sess = getComposerSession();
      if (state.composerRole === "coding") {
        const folder = dom.codingWorkspaceInput.value.trim();
        add("files", folder ? tf("chipFiles", { folder: folder }) : t("chipFilesNone"), function () { setComposerRole("chat"); });
      }
      if (sess && sess.mode) add("model", tf("chipModel", { model: sess.mode }), function () { updateComposerConfig({ mode: null }); });
      if (sess && sess.thinking) add("think", tf("chipThink", { level: sess.thinking }), function () { updateComposerConfig({ thinking: null }); });
      if (dom.requireConfirmCheckbox.checked && state.composerRole !== "coding") {
        add("ask", t("chipAsk"), function () { dom.requireConfirmCheckbox.checked = false; afterOption(); });
      }
      const reply = state.replyParentId !== null ? taskById(state.replyParentId) : null;
      if (reply) add("reply", tf("chipReply", { text: truncate(reply.result_text || reply.title || reply.prompt, 60) }), function () { state.replyParentId = null; afterOption(); });
      else if (state.parentCleared) add("fresh", t("chipFresh"), function () { setFresh(false); });
    }
    // A server that only makes tests says so under the head.
    if (dom.dryRunCheckbox.checked && !state.executor.dry_run) {
      add("test", t("chipTest"), function () { dom.dryRunCheckbox.checked = false; afterOption(); });
    }
    return chips;
  }

  function renderChips() {
    const chips = composerChips();
    dom.composerChips.hidden = chips.length === 0;
    dom.composerChips.setAttribute("aria-label", t("pagePlus"));
    reconcileChildren(dom.composerChips, chips, function (chip) { return chip.name; }, function (chip) { return state.lang + chip.text; }, function (chip) {
      const box = el("span", "chip is-" + chip.name);
      box.appendChild(el("span", "chip-text", chip.text));
      const off = makeButton("chip:" + chip.name, "", "", function () {
        chip.off();
        dom.promptInput.focus();
      });
      off.className = "chip-off";
      off.setAttribute("aria-label", tf("chipOff", { name: chip.text }));
      off.appendChild(makeSvgIcon("close", ""));
      box.appendChild(off);
      return box;
    });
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

  function renderPlus() {
    const chat = chatInfo(currentChatKey());
    const talks = Boolean(chat) && chat.kind !== "room";
    const fill = function (slot, sig, build) {
      const full = JSON.stringify([state.lang, sig]);
      if (renderedSigs.get(slot) === full) return;
      renderedSigs.set(slot, full);
      const restoreFocus = captureActionFocus(slot);
      clearNode(slot);
      if (sig !== null) slot.appendChild(build());
      restoreFocus();
    };
    fill(dom.plusFilesSlot, talks ? state.composerRole : null, function () {
      return buildPlusSwitch("files", "plusFiles", "tipFiles", state.composerRole === "coding", function (on) { setComposerRole(on ? "coding" : "chat"); });
    });
    fill(dom.plusNextSlot, talks && canStartFresh() ? state.parentCleared : null, function () {
      return buildPlusSwitch("fresh", "plusFresh", "tipFresh", state.parentCleared, setFresh);
    });
  }

  PAGES.plus = {
    size: "menu", node: "pg-plus", marks: ["chat"],
    title: function () { return t("pagePlus"); },
    open: function () { syncSelectors(); syncComposerRoleUi(); },
    draw: renderPlus
  };

  /* --- "..." at a message. `arg`: "task:12" or "run:abc" --- */
  function openMessageMenu(arg, button) {
    openPopup("msg", arg, { from: button });
  }

  function replyTo(taskId) {
    state.replyParentId = taskId;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    afterOption();
    dom.promptInput.focus();
  }

  async function copyMessage(text) {
    try {
      await navigator.clipboard.writeText(text);
      showToast(t("msgCopied"), "success");
    } catch (_err) {
      copyText(text);
    }
  }

  PAGES.msg = {
    size: "menu", node: "pg-menu", marks: [],
    title: function () { return t("pageMsg"); },
    open: function (arg) {
      const at = safeStr(arg).indexOf(":");
      const id = safeStr(arg).slice(at + 1);
      const run = safeStr(arg).slice(0, at) === "run" ? teamRunList().find(function (item) { return item.id === id; }) : null;
      const task = run ? null : taskById(id);
      const rows = [];
      if (run) {
        rows.push({ action: "msg-copy", icon: "tasks", label: t("msgCopy"), open: function () { closePopup(function () { copyMessage(safeStr(run.result || run.request)); }); } });
        rows.push({ action: "msg-run", icon: "team", label: t("pageRun"), open: function () { openPopup("run", run.id); } });
      } else if (task) {
        const text = safeStr(task.result_text || task.error_text || task.prompt);
        rows.push({ action: "msg-reply", icon: "chat", label: t("msgReply"), open: function () { closePopup(function () { replyTo(task.id); }); } });
        rows.push({ action: "msg-copy", icon: "tasks", label: t("msgCopy"), open: function () { closePopup(function () { copyMessage(text); }); } });
        rows.push({ action: "msg-details", icon: "info", label: t("msgDetails"), open: function () { openPopup("details", task.id); } });
      }
      buildMenu(rows);
    }
  };

  function bindPlus() {
    dom.plusBtn.addEventListener("click", function () { openPopup("plus", undefined, { from: dom.plusBtn }); });
    dom.dryRunCheckbox.addEventListener("change", afterOption);
    dom.requireConfirmCheckbox.addEventListener("change", afterOption);
    dom.codingWorkspaceInput.addEventListener("input", renderChips);
  }
