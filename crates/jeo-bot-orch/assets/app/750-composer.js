  /* Composer Role & Coding Plan */
  function syncComposerRoleUi() {
    const sess = getActiveSession();
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && state.activeRoomDetail));
    const isCoding = !isRoom && state.composerRole === "coding";
    dom.composerRoleSwitch.hidden = isRoom;
    dom.composerOptionsToggle.hidden = isRoom;
    dom.resetChatBtn.hidden = isRoom || Boolean(sess);
    dom.composerSelectors.hidden = isRoom;
    dom.roleChatBtn.classList.toggle("is-active", !isCoding);
    dom.roleChatBtn.setAttribute("aria-pressed", isCoding ? "false" : "true");
    dom.roleCodingBtn.classList.toggle("is-active", isCoding);
    dom.roleCodingBtn.setAttribute("aria-pressed", isCoding ? "true" : "false");
    dom.codingWorkspaceBar.hidden = !isCoding;
    if (isRoom) {
      const room = (sess && getRoomById(sess.room_id)) || (state.activeRoomDetail && state.activeRoomDetail.room);
      dom.promptInput.setAttribute("placeholder", tf("roomComposerPlaceholder", { bot: roomCallExample(room) }));
      dom.sendBtn.textContent = state.composerBusy ? t("sending") : t("roomSendBtn");
    } else if (isCoding) {
      dom.promptInput.setAttribute("placeholder", t("codingComposerPlaceholder"));
      dom.sendBtn.textContent = state.composerBusy ? t("codingRunning") : t("codingSend");
      syncCodingWorkspaceDefault();
    } else {
      const leads = state.selectedBot && state.selectedBot === teamHostSlug() && teamUi.live.auto_delegate;
      const inChannel = Boolean(sess) && (sess.kind === "discord" || sess.kind === "slack");
      dom.promptInput.setAttribute("placeholder", inChannel || leads
        ? tf(inChannel ? "composerPlaceholderChannel" : "composerPlaceholderHost", { bot: botName(state.selectedBot) })
        : t("composerPlaceholder"));
      dom.sendBtn.textContent = state.composerBusy ? t("sending") : t("send");
    }
    const readOnly = Boolean(sess && sess.status === "archived");
    if (readOnly) dom.promptInput.setAttribute("placeholder", t("sessionArchivedReadOnly"));
    dom.promptInput.readOnly = readOnly;
    dom.sendBtn.disabled = readOnly || state.composerBusy;
    dom.composerForm.classList.toggle("is-options-open", !isRoom && state.composerOptionsOpen);
    dom.composerOptionsToggle.setAttribute("aria-expanded", state.composerOptionsOpen ? "true" : "false");
    dom.composerOptionsToggle.textContent = state.composerOptionsOpen ? t("chatOptionsHide") : t("chatOptionsToggle");
    renderCodingPlanCard();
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

