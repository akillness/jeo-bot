  /* --- The message field: what it says, and what its button does --- */
  function syncComposerRoleUi() {
    const sess = getActiveSession();
    const chat = chatInfo(currentChatKey());
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && (state.activeRoomDetail || state.roomDetailLoadingId)));
    const mine = syncChoices();
    const isCoding = !isRoom && mine.files;
    // In a group the bots answer as they are set. Changing files always asks first.
    dom.plusStayTitle.hidden = isRoom;
    dom.codingWorkspaceBar.hidden = !isCoding;
    dom.modeControlWrap.hidden = isRoom;
    dom.thinkingControlWrap.hidden = isRoom;
    dom.requireConfirmWrap.hidden = isRoom || isCoding;
    if (isCoding) syncCodingWorkspaceDefault();
    const readOnly = Boolean(sess && sess.status === "archived");
    const isPost = !isRoom && mine.post;
    const hint = readOnly ? t("sessionArchivedReadOnly")
      : isRoom ? t("fieldGroup")
        : isPost ? tf("fieldPost", { channel: channelName(chat) })
          : isCoding ? t("fieldFiles")
            : !findBot(state.selectedBot) ? t("fieldNobody")
              : tf(chat && chat.kind === "channel" ? "fieldChannel" : "fieldBot", { bot: botName(state.selectedBot) });
    dom.promptInput.setAttribute("placeholder", hint);
    dom.promptInputLabel.textContent = hint;
    fitPromptInput();
    dom.promptInput.readOnly = readOnly;
    dom.plusBtn.disabled = readOnly || (!chat && !isRoom);
    dom.sendBtn.disabled = readOnly || state.composerBusy;
    setSendButton(isPost ? "sendPost" : isCoding ? "sendStart" : "send");
    renderCodingPlanCard();
    renderChips();
  }

  /* An arrow. When the button does something else than send, it has a word. */
  function setSendButton(key) {
    const word = key === "send" ? "" : t(key);
    const says = sendNotes.get(currentChatKey()) === "sendWaits" ? t("sendWaits") : t(key);
    dom.sendIcon.hidden = Boolean(word);
    dom.sendLabel.hidden = !word;
    dom.sendLabel.textContent = word;
    dom.sendBtn.setAttribute("aria-label", says);
    dom.sendBtn.title = says;
    dom.sendBtn.classList.toggle("has-word", Boolean(word));
    dom.sendBtn.classList.toggle("is-post", key === "sendPost");
    dom.sendBtn.classList.toggle("is-busy", state.composerBusy);
  }

  /* --- The folder of "Change files" --- */
  // The server sends redacted paths, so a default is shown in the input but never posted back.
  function defaultCodingWorkspace(bot) {
    const sess = getComposerSession();
    return safeStr((sess && sess.workspace) || bot.coding_workspace || bot.workspace || "").trim();
  }

  /* The folder that was typed for the open chat, else the one that is set. */
  function syncCodingWorkspaceDefault() {
    const bot = getSelectedBotObj();
    if (!bot) return;
    const input = dom.codingWorkspaceInput;
    const owner = bot.slug + "|" + currentChatKey();
    const changed = input.dataset.owner !== owner;
    // Not while it is typed.
    if (!changed && document.activeElement === input) return;
    input.value = safeStr(draftOf(currentChatKey()).folder) || defaultCodingWorkspace(bot);
    input.dataset.owner = owner;
    if (changed) clearMark(input);
  }

  function bindFolder() {
    const input = dom.codingWorkspaceInput;
    // `markField` names its message after the field.
    input.name = "coding-workspace";
    input.addEventListener("input", function () {
      const bot = getSelectedBotObj();
      const typed = input.value.trim();
      if (bot) keepDraft(currentChatKey(), { folder: typed === defaultCodingWorkspace(bot) ? "" : typed });
      renderChips();
    });
    // An empty field means the folder that is set.
    input.addEventListener("blur", function () {
      syncCodingWorkspaceDefault();
      renderChips();
    });
  }

  /* What is wrong with the folder, or "" when the answer is about something else. `typed`: the folder
     was sent, it is not the one that is set. */
  function folderErrorText(res, typed) {
    const said = safeStr(res.data && res.data.error);
    if (res.status === 403 && said === "owner_session_required" && typed) return t("plusFolderPhone");
    if (said.indexOf("invalid coding workspace") !== 0) return "";
    if (/not a directory/.test(said)) return t("botEditFolder_not_a_folder");
    if (/cannot canonicalize/.test(said)) return t(typed ? "botEditFolder_missing" : "botEditFolder_gone");
    return t("botEditFolder_protected");
  }

  /* The message stays in the field, and the reason stands at the folder. */
  function showFolderError(key, text) {
    // Something else is on the screen by now.
    if (currentChatKey() !== key || (state.page && !isPage("plus"))) { showToast(text, "error"); return; }
    const input = dom.codingWorkspaceInput;
    openPopup("plus", undefined, { from: dom.plusBtn });
    clearMark(input);
    markField(dom.codingWorkspaceBar, input, text);
    // On a phone the keyboard would cover what is said.
    if (isNarrow()) dom.codingWorkspaceBar.scrollIntoView({ block: "nearest" });
    else input.focus();
  }

  /* --- The plan of a test with files --- */
  /* A message and its answer, like every other one. The server keeps no task for it, so it is there
     until the next message. */
  function renderCodingPlanCard() {
    const box = dom.codingPlanCard;
    const info = state.lastCodingPlan;
    const shown = Boolean(info) && info.key === currentChatKey();
    box.hidden = !shown;
    const sig = shown ? JSON.stringify([state.lang, info]) : "";
    if (safeStr(renderedSigs.get(box)) === sig) return;
    renderedSigs.set(box, sig);
    clearNode(box);
    if (!shown) return;
    const plan = info.plan || {};

    const asked = el("div", "msg-row is-user");
    asked.appendChild(el("div", "msg-bubble msg-body", info.prompt));
    box.appendChild(asked);

    const bubble = el("div", "msg-bubble");
    bubble.appendChild(el("p", "plan-done", t("testDone")));
    const facts = el("dl", "plan-facts");
    [["planFolder", shortFolder(safeStr(plan.workspace))], ["planAi", modeName("agent:" + safeStr(plan.agent) + "/" + safeStr(plan.model))]].forEach(function (fact) {
      if (!fact[1]) return;
      facts.appendChild(el("dt", "", t(fact[0])));
      facts.appendChild(el("dd", "", fact[1]));
    });
    bubble.appendChild(facts);
    if (Array.isArray(plan.command_preview) && plan.command_preview.length > 0) {
      const fold = makeFold("coding-plan", el("summary", "team-fold-head", t("planHow")), "team-fold plan-fold");
      fold.appendChild(el("pre", "code-block", plan.command_preview.join(" ")));
      if (info.receipt_sha256) fold.appendChild(el("p", "plan-receipt", t("planReceipt") + ": " + info.receipt_sha256));
      bubble.appendChild(fold);
    }
    const answer = el("div", "msg-row is-assistant");
    answer.appendChild(bubble);
    box.appendChild(withAvatar(info.bot, answer));
  }

