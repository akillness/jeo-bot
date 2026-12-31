  function syncFormOptions() {
    const activeEl = document.activeElement;
    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const levelsSig = levels.join("\x1f");
    const botsSig = state.bots.map(function (b) {
      return safeStr(b.slug) + "\x1e" + safeStr(b.name);
    }).join("\x1f") + "|" + safeStr(state.selectedBot);
    const roomsSig = state.rooms.map(function (rm) {
      return safeStr(rm.id) + "\x1e" + safeStr(rm.name) + "\x1e" + (Array.isArray(rm.members) ? rm.members.join(",") : "");
    }).join("\x1f");
    const langTag = state.lang;

    const fillThinking = function (sel, sigKey, includeEmpty) {
      if (!sel || activeEl === sel) return;
      const sig = langTag + "|" + (includeEmpty ? "1" : "0") + "|" + levelsSig;
      if (state.formSigs[sigKey] === sig && sel.options.length > 0) return;
      const prev = sel.value;
      clearNode(sel);
      if (includeEmpty) {
        const empty = el("option", "", t("defaultOption"));
        empty.value = "";
        sel.appendChild(empty);
      }
      for (let i = 0; i < levels.length; i += 1) {
        const opt = el("option", "", thinkingWord(levels[i]));
        opt.value = levels[i];
        sel.appendChild(opt);
      }
      if (prev) sel.value = prev;
      state.formSigs[sigKey] = sig;
    };
    fillThinking(dom.botCreateThinking, "botThinking", true);
    fillThinking(dom.scThinking, "scThinking", true);

    const fillBots = function (sel, sigKey) {
      if (!sel || activeEl === sel) return;
      const sig = langTag + "|" + botsSig;
      if (state.formSigs[sigKey] === sig && sel.options.length > 0) return;
      const prev = sel.value;
      clearNode(sel);
      if (state.bots.length === 0) {
        const none = el("option", "", t("listNobody"));
        none.value = "";
        sel.appendChild(none);
      }
      for (let i = 0; i < state.bots.length; i += 1) {
        const b = state.bots[i];
        const opt = el("option", "", (b.name || b.slug) + " (@" + b.slug + ")");
        opt.value = b.slug;
        sel.appendChild(opt);
      }
      if (prev && state.bots.some(function (b) { return b.slug === prev; })) sel.value = prev;
      else if (state.selectedBot) sel.value = state.selectedBot;
      state.formSigs[sigKey] = sig;
    };
    fillBots(dom.ccBot, "ccBot");

    // Room selector
    const roomSel = dom.ccRoom;
    const roomSig = langTag + "|" + roomsSig;
    if (activeEl !== roomSel && (state.formSigs.ccRoom !== roomSig || roomSel.options.length === 0)) {
      const prev = roomSel.value;
      clearNode(roomSel);
      const noneOpt = el("option", "", t("scNoChannelOpt"));
      noneOpt.value = "";
      roomSel.appendChild(noneOpt);
      for (let i = 0; i < state.rooms.length; i += 1) {
        const rm = state.rooms[i];
        const opt = el("option", "", rm.name + " (" + (Array.isArray(rm.members) ? rm.members.join(", ") : "") + ")");
        opt.value = rm.id;
        roomSel.appendChild(opt);
      }
      if (prev) roomSel.value = prev;
      state.formSigs.ccRoom = roomSig;
    }

    // Member checkboxes (preserve checked state)
    const renderMemberChecks = function (container, sigKey, prefix) {
      if (!container || (activeEl && container.contains(activeEl))) return;
      const sig = langTag + "|" + botsSig;
      if (state.formSigs[sigKey] === sig && container.childNodes.length > 0) return;
      const prevChecked = new Set();
      const existing = container.querySelectorAll("input[type='checkbox']");
      for (let i = 0; i < existing.length; i += 1) {
        if (existing[i].checked) prevChecked.add(existing[i].value);
      }
      clearNode(container);
      if (state.bots.length === 0) {
        container.appendChild(el("p", "card-note", t("listNobody")));
        if (state.isOwner) container.appendChild(makeButton("group-add-bot", "btn-ghost btn-sm", t("addBot"), function () { openPopup("newbot"); }));
        state.formSigs[sigKey] = sig;
        return;
      }
      for (let i = 0; i < state.bots.length; i += 1) {
        const b = state.bots[i];
        const lbl = el("label", "member-check-pill");
        const cb = document.createElement("input");
        cb.type = "checkbox";
        cb.value = b.slug;
        cb.name = prefix + "_members";
        cb.checked = prevChecked.has(b.slug);
        lbl.appendChild(cb);
        lbl.appendChild(makeBotAvatar(b, ""));
        lbl.appendChild(el("span", "", nameAmong(b.slug, state.bots.map(function (bot) { return bot.slug; }))));
        container.appendChild(lbl);
      }
      state.formSigs[sigKey] = sig;
    };
    renderMemberChecks(dom.rcMembersChecks, "rcMembers", "rc");
    renderSameNames();
  }

  /* Below the bots of a new group: which of the chosen ones cannot be called by their names. */
  function renderSameNames() {
    const chosen = Array.from(dom.rcMembersChecks.querySelectorAll("input:checked")).map(function (box) { return box.value; });
    const text = sharedNameText(sharedNames(chosen));
    dom.rcMembersNote.hidden = !text;
    if (dom.rcMembersNote.textContent !== text) dom.rcMembersNote.textContent = text;
  }

  /* --- Words of the choices --- */
  function thinkingWord(level) {
    const word = safeStr(level);
    return knownText("think", word.charAt(0).toUpperCase() + word.slice(1));
  }

  function thinkingChoices() {
    return (state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING).map(function (level) { return [level, thinkingWord(level)]; });
  }

  /* A list of the models, as the message field has it. `none`: the words for "nothing chosen here". What is
     chosen stands there too when its AI is not connected any more. */
  function makeModeChoice(action, none, value, onChange) {
    const current = safeStr(value);
    const first = [["", none], ["router:default", t("modelAuto")]];
    const groups = modeGroups(false);
    const offered = first.concat.apply(first, groups.map(function (group) { return group.options; }));
    if (!offered.some(function (option) { return option[0] === current; })) first.push([current, modeName(current)]);
    const select = makeSelect(action, first, current, onChange);
    groups.forEach(function (group) {
      const box = el("optgroup");
      box.setAttribute("label", group.label);
      addOptions(box, group.options);
      select.appendChild(box);
    });
    select.value = current;
    return select;
  }

  /* --- The forms that make something new ---
     The page brings the fields. Their names, their explanations and their order come from here, each
     time their page is opened: then the words are in the right language, and what was typed stays. */
  function fillForm(submit, parts) {
    const actions = submit.parentNode;
    const form = actions.parentNode;
    parts.forEach(function (part) { form.insertBefore(part, actions); });
    Array.from(form.children).forEach(function (child) { if (child !== actions && parts.indexOf(child) < 0) child.remove(); });
  }

  function formField(label, control, hint) {
    return makeField(t(label), control, hint);
  }

  /* What only few need. */
  function formFold(key, label, parts) {
    const fold = makeFold("form:" + key, el("summary", "team-fold-head", t(label)), "team-fold");
    const body = el("div", "fold-body");
    parts.forEach(function (part) { body.appendChild(part); });
    fold.appendChild(body);
    return fold;
  }

  function formPair(one, two) {
    const row = el("div", "form-pair");
    row.appendChild(one);
    row.appendChild(two);
    return row;
  }

  /* As long as the server takes, and no longer than a row or a title can show. */
  function limitFields(fields) {
    fields.forEach(function (item) { item[0].maxLength = item[1]; });
  }

  /* Take away what stands at the fields of the form about their last values. */
  function clearMarks(form) {
    Array.from(form.elements).forEach(clearMark);
  }

  /* Say at the field why its value cannot be used, instead of sending it. */
  function refuseField(control, text) {
    control.name = control.name || control.id;
    markField(control.parentNode, control, text);
    showFormField(control);
  }

  /* A field in a closed fold must be seen before it can be used. */
  function showFormField(control, stay) {
    const fold = control.closest("details");
    if (fold) fold.open = true;
    if (!stay) control.focus();
  }

  function arrangeBotForm() {
    clearMarks(dom.botCreateForm);
    limitFields([[dom.botCreateName, 64], [dom.botCreateSlug, 48], [dom.botCreateDesc, 200]]);
    Array.from(dom.botCreateAccess.options).forEach(function (option) { option.textContent = t("botEditAccess_" + option.value.replace("-", "_")); });
    fillForm(dom.botCreateSubmit, [
      dom.botCreateTitle,
      formField("formName", dom.botCreateName),
      formField("formGoodAt", dom.botCreateDesc),
      formField("botAccessLabel", dom.botCreateAccess, "botAccessHint"),
      formFold("bot", "more", [
        formField("formShort", dom.botCreateSlug, "formShortTip"),
        formPair(formField("formAi", dom.botCreateProvider, "formAiTip"), formField("formAiModel", dom.botCreateModel)),
        formField("formThink", dom.botCreateThinking)
      ])
    ]);
  }

  function arrangeGroupForm() {
    limitFields([[dom.rcName, 60]]);
    dom.rcName.placeholder = t("rcNameExample");
    const members = el("div", "team-field");
    const name = el("div", "field-name");
    name.appendChild(el("span", "compact-label", t("rcMembers")));
    name.appendChild(explain(dom.rcMembersChecks, t("rcMembers"), "rcMembersTip"));
    dom.rcMembersChecks.setAttribute("role", "group");
    dom.rcMembersChecks.setAttribute("aria-label", t("rcMembers"));
    members.appendChild(name);
    members.appendChild(dom.rcMembersChecks);
    members.appendChild(dom.rcMembersNote);
    fillForm(dom.roomCreateSubmit, [
      formField("rcName", dom.rcName),
      members,
      formFold("group", "rcLimits", [
        formField("scMaxHops", dom.rcMaxHops, "rcHopsTip"),
        formField("scMaxTurns", dom.rcMaxTurns, "rcTurnsTip")
      ])
    ]);
  }

  function arrangeChannelForm() {
    clearMarks(dom.channelCreateForm);
    limitFields([[dom.ccName, 48]]);
    const isDiscord = state.channelCreateKind === "discord";
    const mention = dom.ccRequireMention.closest("label");
    const key = formField("ccPubkeyEnv", dom.ccPubkeyEnv, "ccPubkeyTip");
    const signing = formField("ccSigningEnv", dom.ccSigningEnv, "ccSigningTip");
    key.hidden = !isDiscord;
    signing.hidden = isDiscord;
    dom.ccName.placeholder = "team-news";
    dom.ccChannelId.placeholder = isDiscord ? "123456789012345678" : "C0123456789";
    dom.ccAllowedUsers.placeholder = t("ccAllowedUsersPlaceholder");
    dom.ccAllowedChannels.placeholder = t("ccAllowedChannelsPlaceholder");
    fillForm(dom.channelCreateSubmit, [
      formField("ccName", dom.ccName, "ccNameTip"),
      formField("ccBot", dom.ccBot),
      formField("ccChannelId", dom.ccChannelId, "ccChannelIdTip_" + state.channelCreateKind),
      formField("ccTokenEnv", dom.ccTokenEnv, "ccTokenTip"),
      formField("ccAllowedUsers", dom.ccAllowedUsers),
      mention,
      formFold("channel", "ccMore", [
        formField("ccWebhookEnv", dom.ccWebhookEnv, "ccWebhookTip"),
        key,
        signing,
        formField("ccRoom", dom.ccRoom, "ccRoomTip"),
        formField("ccAllowedChannels", dom.ccAllowedChannels)
      ])
    ]);
  }

  function arrangeThreadForm() {
    clearMarks(dom.sessionCreateForm);
    limitFields([[dom.scTitle, 120]]);
    dom.scTitle.placeholder = t("scTitleExample");
    dom.scThread.placeholder = (findChannel(state.threadForm.channel) || {}).kind === "slack" ? "1700000000.123456" : "123456789012345678";
    fillForm(dom.sessionCreateSubmit, [
      formField("scTitle", dom.scTitle),
      formField("scThread", dom.scThread, "scThreadTip"),
      formField("formModel", makeModeChoice("thread-mode", t("defaultOption"), state.threadForm.mode, function (value) { state.threadForm.mode = value; })),
      formField("formThink", dom.scThinking)
    ]);
  }

  function syncChannelCreateKindFields() {
    const isDiscord = state.channelCreateKind === "discord";
    dom.ccKindDiscord.classList.toggle("is-active", isDiscord);
    dom.ccKindDiscord.setAttribute("aria-pressed", isDiscord ? "true" : "false");
    dom.ccKindSlack.classList.toggle("is-active", !isDiscord);
    dom.ccKindSlack.setAttribute("aria-pressed", isDiscord ? "false" : "true");
    dom.ccWebhookEnv.placeholder = isDiscord ? "DISCORD_WEBHOOK_URL" : "SLACK_WEBHOOK_URL";
    dom.ccTokenEnv.placeholder = isDiscord ? "DISCORD_BOT_TOKEN" : "SLACK_BOT_TOKEN";
    arrangeChannelForm();
  }
