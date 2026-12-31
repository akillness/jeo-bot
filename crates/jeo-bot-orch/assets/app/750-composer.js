  /* Composer Role & Coding Plan */
  function syncComposerRoleUi() {
    const sess = getActiveSession();
    const chat = chatInfo(currentChatKey());
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && (state.activeRoomDetail || state.roomDetailLoadingId)));
    const isCoding = !isRoom && state.composerRole === "coding";
    dom.composerRoleSwitch.hidden = isRoom;
    dom.composerOptionsToggle.hidden = isRoom;
    dom.resetChatBtn.hidden = isRoom || Boolean(sess);
    dom.roleChatBtn.classList.toggle("is-active", !isCoding);
    dom.roleChatBtn.setAttribute("aria-pressed", isCoding ? "false" : "true");
    dom.roleCodingBtn.classList.toggle("is-active", isCoding);
    dom.roleCodingBtn.setAttribute("aria-pressed", isCoding ? "true" : "false");
    // In a group the bots answer as they are set. Changing files always asks first.
    dom.plusStayTitle.hidden = isRoom;
    dom.codingWorkspaceBar.hidden = !isCoding;
    dom.modeControlWrap.hidden = isRoom;
    dom.thinkingControlWrap.hidden = isRoom;
    dom.requireConfirmWrap.hidden = isRoom || isCoding;
    if (isCoding) syncCodingWorkspaceDefault();
    const readOnly = Boolean(sess && sess.status === "archived");
    const hint = readOnly ? t("sessionArchivedReadOnly")
      : isRoom ? t("fieldGroup")
        : isCoding ? t("fieldFiles")
          : !findBot(state.selectedBot) ? t("fieldNobody")
            : tf(chat && chat.kind === "channel" ? "fieldChannel" : "fieldBot", { bot: botName(state.selectedBot) });
    dom.promptInput.setAttribute("placeholder", hint);
    dom.promptInputLabel.textContent = hint;
    fitPromptInput();
    dom.promptInput.readOnly = readOnly;
    dom.sendBtn.disabled = readOnly || state.composerBusy;
    setSendButton(isCoding ? "sendStart" : "send");
    dom.composerOptionsToggle.setAttribute("aria-expanded", state.composerOptionsOpen ? "true" : "false");
    dom.composerOptionsToggle.textContent = state.composerOptionsOpen ? t("chatOptionsHide") : t("chatOptionsToggle");
    renderCodingPlanCard();
    renderChips();
  }

  /* An arrow. When the button does something else than send, it has a word. */
  function setSendButton(key) {
    const word = key === "send" ? "" : t(key);
    dom.sendIcon.hidden = Boolean(word);
    dom.sendLabel.hidden = !word;
    dom.sendLabel.textContent = word;
    dom.sendBtn.setAttribute("aria-label", t(key));
    dom.sendBtn.title = t(key);
    dom.sendBtn.classList.toggle("has-word", Boolean(word));
    dom.sendBtn.classList.toggle("is-busy", state.composerBusy);
  }

  // The server sends redacted paths, so a default is shown in the input but never posted back.
  function defaultCodingWorkspace(bot) {
    const sess = getComposerSession();
    return safeStr((sess && sess.workspace) || bot.coding_workspace || bot.workspace || "").trim();
  }

  function syncCodingWorkspaceDefault() {
    const bot = getSelectedBotObj();
    if (!bot) return;
    const defaultWs = defaultCodingWorkspace(bot);
    const sess = getComposerSession();
    const owner = bot.slug + "|" + (sess ? sess.id : "");
    const curVal = dom.codingWorkspaceInput.value.trim();
    const prevDefault = safeStr(dom.codingWorkspaceInput.dataset.defaultWs || "").trim();
    const ownerChanged = dom.codingWorkspaceInput.dataset.owner !== owner;
    if (!curVal || curVal === prevDefault || ownerChanged) dom.codingWorkspaceInput.value = defaultWs;
    dom.codingWorkspaceInput.dataset.defaultWs = defaultWs;
    dom.codingWorkspaceInput.dataset.owner = owner;
  }

  function renderCodingPlanCard() {
    clearNode(dom.codingPlanCard);
    if (!state.lastCodingPlan || state.composerRole !== "coding") {
      dom.codingPlanCard.hidden = true;
      return;
    }
    const info = state.lastCodingPlan;
    const plan = info.plan || {};
    dom.codingPlanCard.hidden = false;

    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(el("span", "badge badge-dry", "dry-run"));
    left.appendChild(el("span", "card-title", t("codingPlanTitle")));
    head.appendChild(left);
    const closeBtn = el("button", "btn btn-ghost btn-xs", t("codingPlanClose"));
    closeBtn.type = "button";
    closeBtn.addEventListener("click", function () { state.lastCodingPlan = null; renderCodingPlanCard(); });
    head.appendChild(closeBtn);
    dom.codingPlanCard.appendChild(head);

    const grid = el("div", "coding-plan-grid");
    addKv(grid, t("codingPlanRoute"), safeStr(plan.provider) + " / " + safeStr(plan.model));
    addKv(grid, t("codingPlanWorkspace"), safeStr(plan.workspace));
    addKv(grid, t("codingPlanThinking"), safeStr(plan.thinking));
    dom.codingPlanCard.appendChild(grid);

    if (Array.isArray(plan.command_preview) && plan.command_preview.length > 0) {
      dom.codingPlanCard.appendChild(el("div", "hash-label", t("codingPlanCmd")));
      dom.codingPlanCard.appendChild(el("pre", "code-block", plan.command_preview.join(" ")));
    }
    if (info.receipt_sha256) dom.codingPlanCard.appendChild(makeHashPill(info.receipt_sha256, t("codingPlanReceipt")));
  }

