  /* --- The lists Model and Thinking time of the menu "plus" --- */
  const PROFILE_NAMES = new Map([
    ["fast", "modelFast"], ["coding", "modelCoding"], ["reasoning", "modelReasoning"], ["cheap", "modelCheap"], ["local", "modelLocal"]
  ]);

  function isAutoMode(mode) {
    return !mode || mode === "auto" || mode === "router:default";
  }

  /* One model for every message. With such a choice the team does not help. */
  function isFixedMode(mode) {
    return /^(pinned|agent):/.test(safeStr(mode));
  }

  function connectedAgents() {
    const all = state.agents && Array.isArray(state.agents.agents) ? state.agents.agents : [];
    return all.filter(function (agent) { return agent && agent.logged_in === true; });
  }

  /* What a person calls it: "agent:codex/gpt-5.4" is "GPT-5.4". A word without a name stays as it is. */
  function modeName(mode) {
    if (isAutoMode(mode)) return t("modelAuto");
    const kind = mode.slice(0, mode.indexOf(":"));
    const rest = mode.slice(mode.indexOf(":") + 1);
    if (kind === "router") return PROFILE_NAMES.has(rest) ? t(PROFILE_NAMES.get(rest)) : rest;
    const model = rest.indexOf("/") < 0 ? "" : rest.slice(rest.indexOf("/") + 1);
    if (kind !== "agent") return model || rest;
    const agent = connectedAgents().find(function (a) { return a.agent === rest.split("/")[0]; });
    const known = agent && (agent.models || []).find(function (m) { return m && m.id === model; });
    return known ? known.display_name || model : model || (agent && agent.display_name) || rest;
  }

  function levelName(level) {
    const key = "think" + level.charAt(0).toUpperCase() + level.slice(1);
    return t(key) === key ? level : t(key);
  }

  /* What answers when nobody chose an AI: a list of the server, called routes. */
  function usedRoutes() {
    const routes = state.router && Array.isArray(state.router.routes) ? state.router.routes : [];
    return routes.filter(function (r) { return r && r.enabled !== false; });
  }

  /* Without a router every message with "Fast" or "Coding" fails, and so does a real "Automatic". That
     is so for everybody who connected an AI on the page and never ran the setup in the terminal, and
     after the last AI was removed. */
  function hasRouter() {
    return !state.router || usedRoutes().length > 0;
  }

  /* Every choice but the first: by purpose, then the models of each AI that is connected. `coding`: with
     the agents that only change files. */
  function modeGroups(coding) {
    const seen = new Set();
    const groups = [];
    const addGroup = function (label, options) {
      const names = new Set();
      const fresh = options.filter(function (option) {
        if (seen.has(option[0])) return false;
        seen.add(option[0]);
        return true;
      }).map(function (option) {
        const name = names.has(option[1]) ? option[1] + " (" + option[0].slice(option[0].indexOf("/") + 1) + ")" : option[1];
        names.add(name);
        return [option[0], name];
      });
      if (fresh.length > 0) groups.push({ label: label, options: fresh });
    };
    const profiles = !hasRouter() ? [] : (state.profiles.length > 0 ? state.profiles : DEFAULT_PROFILES);
    const routes = usedRoutes().filter(function (r) { return r.provider && r.model; });
    const routesOf = function (provider) {
      return routes.filter(function (r) { return r.provider === provider; }).map(function (r) { return "pinned:" + r.provider + "/" + r.model; });
    };
    addGroup(t("groupProfiles"), profiles.filter(function (name) { return name !== "default"; }).map(function (name) {
      return ["router:" + name, modeName("router:" + name)];
    }));
    connectedAgents().forEach(function (agent) {
      if (!coding && agent.supports_chat === false) return;
      const models = (agent.models || []).filter(function (m) { return m && m.available && m.id; });
      const ids = models.map(function (m) { return m.id; });
      addGroup(agent.display_name || agent.agent, models.map(function (m) {
        return ["agent:" + agent.agent + "/" + m.id, m.display_name || m.id];
      }).concat(routesOf(agent.agent + "-cli").map(function (mode) {
        return [mode, modeName(mode)];
      }).filter(function (option) { return ids.indexOf(option[1]) < 0; })));
    });
    (Array.isArray(state.apiProviders) ? state.apiProviders : []).forEach(function (api) {
      if (!api || api.available !== true || !api.provider) return;
      const models = Array.isArray(api.models) && api.models.length > 0 ? api.models : [api.default_model];
      addGroup(api.display_name || api.provider, models.map(safeStr).filter(Boolean).map(function (id) {
        return "pinned:" + api.provider + "/" + id;
      }).concat(routesOf(api.provider)).map(function (mode) { return [mode, modeName(mode)]; }));
    });
    return groups;
  }

  /* What is chosen for the open chat; "" means "as the bot is set". A stored conversation keeps it on
     the server. The first conversation of a bot and a new one have no such place: there it stands
     beside the typed text. */
  function chosenOptions() {
    const sess = getActiveSession();
    const kept = sess ? { mode: sess.mode, thinking: sess.thinking } : draftOf(currentChatKey());
    const bot = getSelectedBotObj();
    const own = { mode: safeStr(kept.mode), thinking: safeStr(kept.thinking) };
    // For the server "auto" is the setting of the bot.
    if (own.mode === "auto" || (own.mode === "router:default" && isAutoMode(bot && bot.execution_mode))) own.mode = "";
    if (own.thinking === "auto" && botThinking(bot) === "auto") own.thinking = "";
    return own;
  }

  function botThinking(bot) {
    return safeStr(bot && bot.effective_thinking) || safeStr(state.router && state.router.default_thinking) || "auto";
  }

  function addOptions(box, options) {
    options.forEach(function (option) {
      const node = el("option", "", option[1]);
      node.value = option[0];
      box.appendChild(node);
    });
  }

  /* Draws the list again when it has other entries, but never under the finger: an open list would
     close. Only what is chosen has to be in it. `sigName`: "" in the state of the page means that it
     must be drawn. */
  function fillSelect(select, sigName, first, groups, last, value) {
    const sig = JSON.stringify([first, groups, last]);
    const used = isPage("plus") && (document.activeElement === select || state.pressedTarget === select);
    const missing = value !== null && !Array.from(select.options).some(function (option) { return option.value === value; });
    if (state[sigName] !== sig && (!used || missing)) {
      state[sigName] = sig;
      clearNode(select);
      addOptions(select, first);
      groups.forEach(function (group) {
        const box = el("optgroup");
        box.setAttribute("label", group.label);
        addOptions(box, group.options);
        select.appendChild(box);
      });
      addOptions(select, last);
    }
    if (value !== null) select.value = value;
  }

  function syncSelectors() {
    const bot = getSelectedBotObj();
    const own = chosenOptions();
    const asSet = function (value) { return bot ? tf("plusAsSet", { bot: botName(bot.slug), value: value }) : value; };

    const botMode = bot ? safeStr(bot.execution_mode) : "";
    const modes = [["", isAutoMode(botMode) ? t("modelAuto") : asSet(modeName(botMode))]];
    if (!isAutoMode(botMode) && hasRouter()) modes.push(["router:default", t("modelAuto")]);
    const groups = modeGroups(openChoices().files);
    const listed = modes.concat.apply(modes, groups.map(function (group) { return group.options; }));
    // Its AI may not be connected any more, or it was typed under "Other model".
    if (!listed.some(function (option) { return option[0] === own.mode; })) {
      groups.push({ label: t("groupCurrent"), options: [[own.mode, modeName(own.mode)]] });
    }
    fillSelect(dom.modeSelect, "modeSelectSig", modes, groups, [[CUSTOM_PINNED_VALUE, t("modelOther")]], state.customPinnedOpen ? null : own.mode);

    const botLevel = botThinking(bot);
    const levels = (state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING).filter(function (level) {
      return level !== "auto" || botLevel !== "auto";
    });
    if (own.thinking && levels.indexOf(own.thinking) < 0) levels.push(own.thinking);
    fillSelect(dom.thinkingSelect, "thinkingSelectSig", [["", botLevel === "auto" ? t("thinkAuto") : asSet(levelName(botLevel))]], [], levels.map(function (level) {
      return [level, levelName(level)];
    }), own.thinking);

    const sess = getActiveSession();
    const readOnly = Boolean(sess && sess.status === "archived");
    dom.modeSelect.disabled = !bot || readOnly;
    dom.thinkingSelect.disabled = !bot || readOnly;
  }

