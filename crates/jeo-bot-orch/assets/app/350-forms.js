  function syncFormOptions() {
    const activeEl = document.activeElement;
    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const levelsSig = levels.join("\x1f");
    const botsSig = state.bots.map(function (b) {
      return safeStr(b.slug) + "\x1e" + safeStr(b.name);
    }).join("\x1f") + "|" + safeStr(state.selectedBot);
    const channelsSig = state.channels.map(function (ch) {
      return safeStr(ch.name) + "\x1e" + safeStr(ch.kind);
    }).join("\x1f");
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
        const opt = el("option", "", levels[i]);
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
      const sig = botsSig;
      if (state.formSigs[sigKey] === sig && (sel.options.length > 0 || state.bots.length === 0)) return;
      const prev = sel.value;
      clearNode(sel);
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
    fillBots(dom.scBot, "scBot");
    fillBots(dom.ccBot, "ccBot");

    // Channel selector in session form
    const scKind = dom.scKind.value;
    if (dom.scChannel && activeEl !== dom.scChannel) {
      const scChanSig = langTag + "|" + scKind + "|" + channelsSig;
      if (state.formSigs.scChannel !== scChanSig || dom.scChannel.options.length === 0) {
        const prevChan = dom.scChannel.value;
        clearNode(dom.scChannel);
        const emptyChan = el("option", "", t("scNoChannelOpt"));
        emptyChan.value = "";
        dom.scChannel.appendChild(emptyChan);
        for (let i = 0; i < state.channels.length; i += 1) {
          const ch = state.channels[i];
          if (scKind === "discord" || scKind === "slack") {
            if (ch.kind !== scKind) continue;
          }
          const opt = el("option", "", ch.name + " (" + ch.kind + ")");
          opt.value = ch.name;
          dom.scChannel.appendChild(opt);
        }
        if (prevChan) dom.scChannel.value = prevChan;
        state.formSigs.scChannel = scChanSig;
      }
    }

    // Room selectors
    const fillRooms = function (sel, sigKey, includeNew) {
      if (!sel || activeEl === sel) return;
      const sig = langTag + "|" + (includeNew ? "1" : "0") + "|" + roomsSig;
      if (state.formSigs[sigKey] === sig && sel.options.length > 0) return;
      const prev = sel.value;
      clearNode(sel);
      const noneOpt = el("option", "", includeNew ? t("scRoomNewOpt") : t("scNoChannelOpt"));
      noneOpt.value = includeNew ? "__new__" : "";
      sel.appendChild(noneOpt);
      for (let i = 0; i < state.rooms.length; i += 1) {
        const rm = state.rooms[i];
        const opt = el("option", "", rm.name + " (" + (Array.isArray(rm.members) ? rm.members.join(", ") : "") + ")");
        opt.value = rm.id;
        sel.appendChild(opt);
      }
      if (prev) sel.value = prev;
      state.formSigs[sigKey] = sig;
    };
    fillRooms(dom.scRoomSelect, "scRoom", true);
    fillRooms(dom.ccRoom, "ccRoom", false);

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
        container.appendChild(el("span", "form-hint", t("fleetBotsEmpty")));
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
        lbl.appendChild(el("span", "", "@" + b.slug));
        container.appendChild(lbl);
      }
      state.formSigs[sigKey] = sig;
    };
    renderMemberChecks(dom.scMembersChecks, "scMembers", "sc");
    renderMemberChecks(dom.rcMembersChecks, "rcMembers", "rc");
    syncSessionCreateKindFields();
  }

  function syncSessionCreateKindFields() {
    const kind = dom.scKind.value;
    const isRoom = kind === "room";
    const isExt = kind === "discord" || kind === "slack";
    dom.scRoomConfig.hidden = !isRoom;
    dom.scChannelWrap.hidden = !isExt;
    dom.scThreadWrap.hidden = !isExt;
    dom.scNewRoomFields.hidden = !isRoom || dom.scRoomSelect.value !== "__new__";
    dom.scBotWrap.hidden = isRoom;
  }

  function syncChannelCreateKindFields() {
    const isDiscord = state.channelCreateKind === "discord";
    dom.ccKindDiscord.classList.toggle("is-active", isDiscord);
    dom.ccKindDiscord.setAttribute("aria-pressed", isDiscord ? "true" : "false");
    dom.ccKindSlack.classList.toggle("is-active", !isDiscord);
    dom.ccKindSlack.setAttribute("aria-pressed", isDiscord ? "false" : "true");
    dom.ccPubkeyWrap.hidden = !isDiscord;
    dom.ccSigningWrap.hidden = isDiscord;
    if (!state.editingChannelName) {
      dom.ccWebhookEnv.placeholder = isDiscord ? "DISCORD_WEBHOOK_URL" : "SLACK_WEBHOOK_URL";
      dom.ccTokenEnv.placeholder = isDiscord ? "DISCORD_BOT_TOKEN" : "SLACK_BOT_TOKEN";
    }
  }

