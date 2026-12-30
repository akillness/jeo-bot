  function syncSelectors() {
    const bot = getSelectedBotObj();
    const sess = getComposerSession();
    const botMode = bot ? safeStr(bot.execution_mode) : "";
    const currentMode = composerMode();

    const profiles = state.profiles.length > 0 ? state.profiles : DEFAULT_PROFILES;
    const loggedInAgents = (state.agents && Array.isArray(state.agents.agents))
      ? state.agents.agents.filter(function (a) { return a && a.logged_in === true; })
      : [];
    const availApiProviders = Array.isArray(state.apiProviders)
      ? state.apiProviders.filter(function (p) { return p && p.available === true && p.provider; })
      : [];
    const routes = (state.router && Array.isArray(state.router.routes))
      ? state.router.routes.filter(function (r) { return r && r.enabled !== false && r.provider && r.model; })
      : [];
    const agentsModePart = loggedInAgents.map(function (a) {
      const ms = Array.isArray(a.models) ? a.models.filter(function (m) { return m && m.available; }) : [];
      return a.agent + ":" + (a.supports_chat === false ? "nc:" : "c:") + ms.map(function (m) { return m.id + "[" + safeStr(m.source) + "]"; }).join("+");
    }).join(";");
    const apiModePart = availApiProviders.map(function (p) {
      const ms = Array.isArray(p.models) ? p.models : [];
      return p.provider + ":" + safeStr(p.kind) + ":" + safeStr(p.auth_source) + ":" + ms.join("+");
    }).join(";");
    const modeSig = state.lang + "|" + state.composerRole + "|" + profiles.join(",") + "|" + agentsModePart + "|" + apiModePart + "|" +
      routes.map(function (r) { return r.provider + "/" + r.model + ":" + safeStr(r.cost_tier); }).join(",") +
      "|" + currentMode + "|" + (sess ? "session:" + botMode : "");

    if (modeSig !== state.modeSelectSig) {
      state.modeSelectSig = modeSig;
      clearNode(dom.modeSelect);
      const seen = new Set();
      if (sess) {
        const inheritMode = el("option", "", t("thinkingInheritPrefix") + (botMode || "auto") + ")");
        inheritMode.value = "";
        dom.modeSelect.appendChild(inheritMode);
      }

      const grpProfiles = el("optgroup");
      grpProfiles.setAttribute("label", t("groupProfiles"));
      for (let i = 0; i < profiles.length; i += 1) {
        const val = "router:" + profiles[i];
        if (!seen.has(val)) {
          seen.add(val);
          const opt = el("option", "", val);
          opt.value = val;
          grpProfiles.appendChild(opt);
        }
      }
      dom.modeSelect.appendChild(grpProfiles);

      if (loggedInAgents.length > 0) {
        const grpAgents = el("optgroup");
        grpAgents.setAttribute("label", t("groupAgents"));
        let agentOpts = 0;
        for (let i = 0; i < loggedInAgents.length; i += 1) {
          const ag = loggedInAgents[i];
          if (state.composerRole !== "coding" && ag.supports_chat === false) continue;
          const models = Array.isArray(ag.models) ? ag.models : [];
          for (let j = 0; j < models.length; j += 1) {
            const m = models[j];
            if (!m || !m.available || !m.id) continue;
            const val = "agent:" + ag.agent + "/" + m.id;
            if (!seen.has(val)) {
              seen.add(val);
              const srcTag = m.source === "discovered" ? t("agentsDiscoveredTag") : t("agentsCatalogTag");
              const opt = el("option", "", ag.agent + " / " + m.id + " [" + srcTag + "]");
              opt.value = val;
              grpAgents.appendChild(opt);
              agentOpts += 1;
            }
          }
        }
        if (agentOpts > 0) dom.modeSelect.appendChild(grpAgents);
      }

      if (availApiProviders.length > 0) {
        const grpApi = el("optgroup");
        grpApi.setAttribute("label", t("groupApiModels"));
        let apiOpts = 0;
        for (let i = 0; i < availApiProviders.length; i += 1) {
          const ap = availApiProviders[i];
          const models = Array.isArray(ap.models) && ap.models.length > 0 ? ap.models : [ap.default_model];
          const tag = ap.kind === "local" ? t("providersLocalBadge") : t("providersApiBadge");
          for (let j = 0; j < models.length; j += 1) {
            const mId = safeStr(models[j]);
            if (!mId) continue;
            const val = "pinned:" + ap.provider + "/" + mId;
            if (!seen.has(val)) {
              seen.add(val);
              const opt = el("option", "", ap.provider + " / " + mId + " [" + tag + "]");
              opt.value = val;
              grpApi.appendChild(opt);
              apiOpts += 1;
            }
          }
        }
        if (apiOpts > 0) dom.modeSelect.appendChild(grpApi);
      }

      if (routes.length > 0) {
        const grpRoutes = el("optgroup");
        grpRoutes.setAttribute("label", t("groupRoutes"));
        let routeOpts = 0;
        for (let i = 0; i < routes.length; i += 1) {
          const r = routes[i];
          if (state.composerRole !== "coding" && r.provider === "opencode-cli") continue;
          const val = "pinned:" + r.provider + "/" + r.model;
          if (!seen.has(val)) {
            seen.add(val);
            const suffix = r.cost_tier ? " (" + r.cost_tier + ")" : "";
            const opt = el("option", "", val + suffix);
            opt.value = val;
            grpRoutes.appendChild(opt);
            routeOpts += 1;
          }
        }
        if (routeOpts > 0) dom.modeSelect.appendChild(grpRoutes);
      }

      const grpPresets = el("optgroup");
      grpPresets.setAttribute("label", t("groupPresets"));
      let presetAdded = 0;
      for (let i = 0; i < COMMON_PINNED_PRESETS.length; i += 1) {
        const val = "pinned:" + COMMON_PINNED_PRESETS[i];
        if (!seen.has(val)) {
          seen.add(val);
          const opt = el("option", "", val);
          opt.value = val;
          grpPresets.appendChild(opt);
          presetAdded += 1;
        }
      }
      if (presetAdded > 0) dom.modeSelect.appendChild(grpPresets);

      if (currentMode && !seen.has(currentMode)) {
        const grpCurrent = el("optgroup");
        grpCurrent.setAttribute("label", t("groupCurrent"));
        const opt = el("option", "", currentMode);
        opt.value = currentMode;
        grpCurrent.appendChild(opt);
        dom.modeSelect.appendChild(grpCurrent);
      }

      const customOpt = el("option", "", t("customPinnedOption"));
      customOpt.value = CUSTOM_PINNED_VALUE;
      dom.modeSelect.appendChild(customOpt);
    }

    if (!state.customPinnedOpen && (currentMode || sess)) {
      dom.modeSelect.value = currentMode;
    }

    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const inheritedLevel = (bot && (sess || !bot.thinking) && bot.effective_thinking)
      ? bot.effective_thinking
      : ((state.router && state.router.default_thinking) ? state.router.default_thinking : "auto");
    const thinkSig = state.lang + "|" + inheritedLevel + "|" + levels.join(",");
    if (thinkSig !== state.thinkingSelectSig) {
      state.thinkingSelectSig = thinkSig;
      clearNode(dom.thinkingSelect);
      const inheritOpt = el("option", "", t("thinkingInheritPrefix") + inheritedLevel + ")");
      inheritOpt.value = "";
      dom.thinkingSelect.appendChild(inheritOpt);
      for (let i = 0; i < levels.length; i += 1) {
        const opt = el("option", "", levels[i]);
        opt.value = levels[i];
        dom.thinkingSelect.appendChild(opt);
      }
    }
    const ownThinking = sess ? sess.thinking : (bot && bot.thinking);
    dom.thinkingSelect.value = ownThinking || "";
    const readOnly = Boolean(sess && sess.status === "archived");
    dom.modeSelect.disabled = !bot || readOnly;
    dom.thinkingSelect.disabled = !bot || readOnly;
    dom.resetChatBtn.disabled = !bot;
  }

