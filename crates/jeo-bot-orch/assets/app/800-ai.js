  /* Providers & Agents Section */
  function saveProviderDraft(provId, patch) {
    if (!provId || !patch || typeof patch !== "object") return;
    const key = String(provId);
    const prev = state.providerDrafts[key] || {};
    state.providerDrafts[key] = {
      model: Object.prototype.hasOwnProperty.call(patch, "model") ? String(patch.model) : prev.model,
      auth_source: Object.prototype.hasOwnProperty.call(patch, "auth_source") ? String(patch.auth_source) : prev.auth_source,
      api_key_env: Object.prototype.hasOwnProperty.call(patch, "api_key_env") ? String(patch.api_key_env) : prev.api_key_env,
      base_url: Object.prototype.hasOwnProperty.call(patch, "base_url") ? String(patch.base_url) : prev.base_url
    };
  }

  function clearProviderDraft(provId) {
    if (!provId) return;
    delete state.providerDrafts[String(provId)];
  }

  /* The page is drawn again now and then. What was chosen in a list stays until it is saved. */
  function keepPick(select, key) {
    const pick = state.agentPicks[key];
    if (Array.from(select.options).some(function (option) { return option.value === pick; })) select.value = pick;
    select.addEventListener("change", function () { state.agentPicks[key] = select.value; });
  }

  function clearPicks(agent) {
    Object.keys(state.agentPicks).forEach(function (key) { if (key.indexOf(agent + ":") === 0) delete state.agentPicks[key]; });
  }

  function updateProviderBusyButtons() {
    if (!dom.agentsRouterSection) return;
    const cards = dom.agentsRouterSection.querySelectorAll(".provider-api-card");
    for (let i = 0; i < cards.length; i += 1) {
      const card = cards[i];
      const isAvail = card.getAttribute("data-provider-available") === "1";
      const hasBot = Boolean(getSelectedBotObj());
      const saveBtn = card.querySelector("[data-provider-action='save']");
      if (saveBtn) { saveBtn.disabled = state.providersBusy; saveBtn.textContent = state.providersBusy ? t("providersSaving") : t("providersSaveBtn"); }
      const testBtn = card.querySelector("[data-provider-action='test']");
      if (testBtn) { testBtn.disabled = state.providersBusy; testBtn.textContent = state.providersBusy ? t("providersTesting") : t("providersTestBtn"); }
      const useBotBtn = card.querySelector("[data-provider-action='use-bot']");
      if (useBotBtn) useBotBtn.disabled = state.providersBusy || !isAvail || !hasBot;
      const primaryBtn = card.querySelector("[data-provider-action='primary']");
      if (primaryBtn) primaryBtn.disabled = state.providersBusy || !isAvail;
      const rmBtn = card.querySelector("[data-provider-action='remove']");
      if (rmBtn) { rmBtn.disabled = state.providersBusy; rmBtn.textContent = state.providersBusy ? t("providersRemoving") : t("providersRemoveBtn"); }
    }
  }

  function renderAgentsSection(opts) {
    const forceAll = Boolean(opts && opts.forceAll);
    const forceCard = opts && opts.forceCard ? String(opts.forceCard) : "";
    const snap = state.agents;

    let headerSlot = dom.agentsRouterSection.querySelector(".providers-header-slot");
    let apiSlot = dom.agentsRouterSection.querySelector(".providers-api-slot");
    let oauthSlot = dom.agentsRouterSection.querySelector(".providers-oauth-slot");
    const activeEl = document.activeElement;
    const composingInsideAgents = Boolean(state.isComposing && activeEl && dom.agentsRouterSection.contains(activeEl));
    if (forceAll && composingInsideAgents) {
      state.providersRenderDeferred = true;
      state.dirty.jev = true;
    }
    if ((forceAll && !composingInsideAgents) || !headerSlot || !apiSlot || !oauthSlot) {
      clearNode(dom.agentsRouterSection);
      headerSlot = el("div", "providers-header-slot");
      apiSlot = el("div", "providers-api-slot");
      oauthSlot = el("div", "providers-oauth-slot");
      dom.agentsRouterSection.appendChild(headerSlot);
      dom.agentsRouterSection.appendChild(apiSlot);
      dom.agentsRouterSection.appendChild(oauthSlot);
    }

    clearNode(headerSlot);

    const headerCard = el("div", "glass-card");
    const head = el("div", "card-head");
    const titleWrap = el("div", "agents-head-copy");
    titleWrap.appendChild(el("h3", "card-title", t("agentsSectionTitle")));
    titleWrap.appendChild(el("p", "view-subtitle", t("agentsSectionSubtitle")));
    head.appendChild(titleWrap);

    const actions = el("div", "agents-head-actions");
    if (snap) {
      actions.appendChild(el("span", "badge " + (snap.orca_available ? "badge-live" : "badge-neutral"), snap.orca_available ? t("agentsOrcaReady") : t("agentsOrcaOffline")));
    }
    const refreshBtn = el("button", "btn btn-ghost btn-sm", state.agentsBusy ? t("agentsRefreshing") : t("agentsRefreshBtn"));
    refreshBtn.type = "button";
    refreshBtn.disabled = state.agentsBusy;
    refreshBtn.addEventListener("click", refreshAgents);
    actions.appendChild(refreshBtn);

    const syncBtn = el("button", "btn btn-primary btn-sm", state.agentsBusy ? t("agentsSyncing") : t("agentsSyncBtn"));
    syncBtn.type = "button";
    syncBtn.disabled = state.agentsBusy;
    syncBtn.addEventListener("click", syncAgentsRouter);
    actions.appendChild(syncBtn);
    head.appendChild(actions);
    headerCard.appendChild(head);

    if (!snap) {
      headerCard.appendChild(el("div", "empty-state", t("agentsLoading")));
      headerSlot.appendChild(headerCard);
      clearNode(apiSlot);
      return;
    }

    const agentsList = Array.isArray(snap.agents) ? snap.agents : [];
    const loggedInCount = Array.isArray(snap.logged_in_agents) ? snap.logged_in_agents.length : 0;
    const apiList = Array.isArray(state.apiProviders) ? state.apiProviders : [];
    const readyApiCount = apiList.filter(function (p) { return p && p.available; }).length;
    const summaryRow = el("div", "agents-summary-row");
    summaryRow.appendChild(el("span", "meta-pill is-bot", loggedInCount + " / " + agentsList.length + " " + t("providersSummaryOauth")));
    summaryRow.appendChild(el("span", "meta-pill", readyApiCount + " / " + apiList.length + " " + t("providersSummaryApi")));
    summaryRow.appendChild(el("span", "meta-pill", Number(snap.total_available_models || 0) + " " + t("agentsSummaryAvailable")));
    if (Array.isArray(snap.ready_router_profiles) && snap.ready_router_profiles.length > 0) {
      summaryRow.appendChild(el("span", "meta-pill", t("agentsReadyProfiles") + ": " + snap.ready_router_profiles.join(", ")));
    }
    headerCard.appendChild(summaryRow);
    headerSlot.appendChild(headerCard);

    const composingInsideApi = Boolean(state.isComposing && activeEl && apiSlot.contains(activeEl));
    if (state.providersVaultError) {
      if (composingInsideApi) {
        state.providersRenderDeferred = true;
        state.dirty.jev = true;
      } else {
        clearNode(apiSlot);
        const apiSubErr = el("div", "providers-subhead");
        apiSubErr.appendChild(el("h4", "providers-subhead-title", t("providersApiSubhead")));
        apiSubErr.appendChild(el("span", "badge badge-danger", t("providersVaultErrorBadge")));
        apiSlot.appendChild(apiSubErr);
        const banner = el("div", "alert-banner is-danger providers-vault-error");
        banner.setAttribute("role", "alert");
        banner.appendChild(el("strong", "", t("providersVaultErrorTitle")));
        banner.appendChild(el("div", "providers-vault-error-msg", safeStr(state.providersVaultError)));
        banner.appendChild(el("div", "providers-vault-error-hint", t("providersVaultErrorHint")));
        apiSlot.appendChild(banner);
      }
    } else if (apiList.length > 0) {
      let apiSub = apiSlot.querySelector(".providers-subhead");
      let apiGrid = apiSlot.querySelector(".providers-api-grid");
      if (!apiSub || !apiGrid) {
        clearNode(apiSlot);
        apiSub = el("div", "providers-subhead");
        apiGrid = el("div", "providers-api-grid");
        apiSlot.appendChild(apiSub);
        apiSlot.appendChild(apiGrid);
      }
      clearNode(apiSub);
      apiSub.appendChild(el("h4", "providers-subhead-title", t("providersApiSubhead")));
      apiSub.appendChild(el("span", "badge badge-neutral", readyApiCount + " / " + apiList.length));
      patchApiProvidersGrid(apiGrid, apiList, forceAll, forceCard);
    } else if (composingInsideApi) {
      state.providersRenderDeferred = true;
      state.dirty.jev = true;
    } else {
      clearNode(apiSlot);
    }

    let oauthSub = oauthSlot.querySelector(".providers-subhead");
    let oauthEmpty = oauthSlot.querySelector(".empty-state");
    let oauthGrid = oauthSlot.querySelector(".agents-grid");
    if (!oauthSub) {
      oauthSub = el("div", "providers-subhead");
      oauthSlot.insertBefore(oauthSub, oauthSlot.firstChild);
    }
    clearNode(oauthSub);
    oauthSub.appendChild(el("h4", "providers-subhead-title", t("providersOauthSubhead")));
    oauthSub.appendChild(el("span", "badge badge-neutral", loggedInCount + " / " + agentsList.length));

    if (agentsList.length === 0) {
      if (oauthGrid && oauthGrid.parentNode === oauthSlot) oauthSlot.removeChild(oauthGrid);
      if (!oauthEmpty) {
        oauthEmpty = el("div", "empty-state", t("agentsEmpty"));
        oauthSlot.appendChild(oauthEmpty);
      } else {
        oauthEmpty.textContent = t("agentsEmpty");
      }
      return;
    }

    if (oauthEmpty && oauthEmpty.parentNode === oauthSlot) oauthSlot.removeChild(oauthEmpty);
    if (!oauthGrid) {
      oauthGrid = el("div", "agents-grid");
      oauthSlot.appendChild(oauthGrid);
    }
    patchOAuthAgentsGrid(oauthGrid, agentsList, snap, forceAll, forceCard);
  }

  function buildOAuthAgentCard(ag, snap) {
      const card = el("div", "glass-card agent-card" + (ag.logged_in ? " is-online" : ""));
      card.setAttribute("data-agent-card", safeStr(ag.agent));
      const cHead = el("div", "agent-card-head");
      const nameWrap = el("div", "agent-title-wrap");
      nameWrap.appendChild(el("span", "badge badge-neutral", t("providersOauthBadge")));
      nameWrap.appendChild(el("strong", "agent-name", safeStr(ag.display_name || ag.agent)));
      nameWrap.appendChild(el("span", "mono-cell agent-slug", safeStr(ag.agent)));
      cHead.appendChild(nameWrap);

      let badgeCls = "badge-neutral";
      let badgeTxt = t("agentsNotInstalled");
      if (ag.logged_in) { badgeCls = "badge-live"; badgeTxt = t("agentsLoggedIn"); }
      else if (ag.installed) { badgeCls = "badge-confirm"; badgeTxt = t("agentsSignedOut"); }
      cHead.appendChild(el("span", "badge " + badgeCls, badgeTxt));
      card.appendChild(cHead);

      const meta = el("div", "agent-meta-row");
      if (ag.auth_source) meta.appendChild(el("span", "meta-pill", safeStr(ag.auth_source)));
      if (ag.account_label) meta.appendChild(el("span", "meta-pill is-bot", safeStr(ag.account_label)));
      if (ag.version) meta.appendChild(el("span", "meta-pill", truncate(ag.version, 22)));
      const models = Array.isArray(ag.models) ? ag.models : [];
      const availModels = models.filter(function (m) { return m && m.available; });
      const lockedCount = models.length - availModels.length;
      const discCount = availModels.filter(function (m) { return m.source === "discovered"; }).length;
      const catCount = availModels.length - discCount;
      meta.appendChild(el(
        "span",
        "meta-pill",
        availModels.length + " " + t("agentsModelsCount") +
          (availModels.length > 0 ? " (" + discCount + " " + t("agentsDiscoveredTag") + " / " + catCount + " " + t("agentsCatalogTag") + ")" : "") +
          (lockedCount > 0 ? " · " + lockedCount + " " + t("agentsLockedCount") : "")
      ));
      card.appendChild(meta);

      if (ag.logged_in && availModels.length > 0) {
        const modelRow = el("div", "agent-select-row");
        const modelSel = el("select", "select-input agent-select");
        modelSel.setAttribute("aria-label", ag.agent + " " + t("agentsDefaultModelLabel"));
        for (let m = 0; m < availModels.length; m += 1) {
          const item = availModels[m];
          const srcTag = item.source === "discovered" ? t("agentsDiscoveredTag") : t("agentsCatalogTag");
          const opt = el("option", "", item.id + " [" + srcTag + "]");
          opt.value = item.id;
          if (item.id === ag.default_model || item.is_default) opt.selected = true;
          modelSel.appendChild(opt);
        }
        keepPick(modelSel, ag.agent + ":model");
        modelRow.appendChild(modelSel);

        const setBtn = el("button", "btn btn-ghost btn-xs", t("agentsSetDefault"));
        setBtn.type = "button";
        setBtn.disabled = state.agentsBusy;
        setBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { selectAgentOption({ agent: agentId, model: selEl.value, role: "both" }); };
        })(ag.agent, modelSel));
        modelRow.appendChild(setBtn);

        const useBtn = el("button", "btn btn-primary btn-xs", t("agentsUseNow"));
        useBtn.type = "button";
        useBtn.disabled = !getSelectedBotObj();
        useBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { updateBotConfig({ mode: "agent:" + agentId + "/" + selEl.value }); };
        })(ag.agent, modelSel));
        modelRow.appendChild(useBtn);
        card.appendChild(modelRow);
      } else if (ag.logged_in) {
        card.appendChild(el("div", "agent-orca-note", t("agentsNoModelsReady")));
      }

      const managedAccounts = Array.isArray(ag.managed_accounts) ? ag.managed_accounts : [];
      if (managedAccounts.length > 0) {
        const mgWrap = el("div", "agent-managed-box");
        const mgHead = el("div", "agent-box-head");
        mgHead.appendChild(el("span", "compact-label", t("agentsManagedAccountLabel")));
        mgHead.appendChild(el("span", "badge badge-live", t("agentsDirectCliBadge")));
        mgWrap.appendChild(mgHead);
        const mgRow = el("div", "agent-select-row");
        const mgSel = el("select", "select-input agent-select");
        mgSel.setAttribute("aria-label", ag.agent + " " + t("agentsManagedAccountLabel"));
        for (let mIdx = 0; mIdx < managedAccounts.length; mIdx += 1) {
          const ma = managedAccounts[mIdx];
          const baseLbl = ma.is_system ? t("agentsSystemDefault") : safeStr(ma.label || ma.id);
          const provTag = ma.jeo_provider ? " [" + safeStr(ma.jeo_provider) + "]" : "";
          const countTag = ma.logged_in ? " (" + Number(ma.model_count || 0) + ")" : "";
          const opt = el("option", "", baseLbl + provTag + countTag);
          opt.value = safeStr(ma.id);
          if (ma.active || ma.id === ag.active_managed_account) opt.selected = true;
          mgSel.appendChild(opt);
        }
        keepPick(mgSel, ag.agent + ":account");
        mgRow.appendChild(mgSel);
        const switchBtn = el("button", "btn btn-primary btn-xs", state.agentsBusy ? t("agentsSwitchingAccount") : t("agentsSwitchAccountBtn"));
        switchBtn.type = "button";
        switchBtn.disabled = state.agentsBusy;
        switchBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { switchManagedAccount(agentId, selEl.value); };
        })(ag.agent, mgSel));
        mgRow.appendChild(switchBtn);
        mgWrap.appendChild(mgRow);
        mgWrap.appendChild(el("div", "agent-orca-note", t("agentsManagedNote")));
        card.appendChild(mgWrap);
      }

      const orcaAccounts = Array.isArray(ag.orca_accounts) ? ag.orca_accounts : [];
      if (snap.orca_available && orcaAccounts.length > 0) {
        const orcaWrap = el("div", "agent-orca-box");
        const orcaHead = el("div", "agent-box-head");
        orcaHead.appendChild(el("span", "compact-label", t("agentsOrcaAccountLabel")));
        orcaHead.appendChild(el("span", "badge badge-neutral", t("agentsOrcaHostBadge")));
        orcaWrap.appendChild(orcaHead);
        const orcaRow = el("div", "agent-select-row");
        const acctSel = el("select", "select-input agent-select");
        acctSel.setAttribute("aria-label", ag.agent + " " + t("agentsOrcaAccountLabel"));
        for (let a = 0; a < orcaAccounts.length; a += 1) {
          const acct = orcaAccounts[a];
          const opt = el("option", "", safeStr(acct.masked_label || acct.id));
          opt.value = safeStr(acct.selector || acct.id);
          if (acct.active || acct.selected) opt.selected = true;
          acctSel.appendChild(opt);
        }
        keepPick(acctSel, ag.agent + ":orca");
        orcaRow.appendChild(acctSel);
        const applyBtn = el("button", "btn btn-ghost btn-xs", t("agentsApplyOrca"));
        applyBtn.type = "button";
        applyBtn.disabled = state.agentsBusy;
        applyBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { selectAgentOption({ agent: agentId, account: selEl.value }); };
        })(ag.agent, acctSel));
        orcaRow.appendChild(applyBtn);
        orcaWrap.appendChild(orcaRow);
        orcaWrap.appendChild(el("div", "agent-orca-note", t("agentsOrcaNote")));
        card.appendChild(orcaWrap);
      }

      const addHint = safeStr(ag.account_add_hint || "");
      if (addHint || (!ag.logged_in && ag.login_hint)) {
        const cmdBox = el("div", "agent-cmd-box");
        if (addHint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsAddAccountHintLabel")));
          const addRow = el("div", "agent-cmd-row");
          addRow.appendChild(el("code", "agent-cmd-code", addHint));
          const addCopy = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          addCopy.type = "button";
          addCopy.setAttribute("data-action", "copy:add:" + ag.agent);
          addCopy.addEventListener("click", (function (cmd) { return function () { copyText(cmd); }; })(addHint));
          addRow.appendChild(addCopy);
          cmdBox.appendChild(addRow);
        }
        if (!ag.logged_in && ag.login_hint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsLoginCmdLabel")));
          const cmdRow = el("div", "agent-cmd-row");
          cmdRow.appendChild(el("code", "agent-cmd-code", safeStr(ag.login_hint)));
          const copyBtn = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          copyBtn.type = "button";
          copyBtn.setAttribute("data-action", "copy:login:" + ag.agent);
          copyBtn.addEventListener("click", (function (cmd) { return function () { copyText(cmd); }; })(safeStr(ag.login_hint)));
          cmdRow.appendChild(copyBtn);
          cmdBox.appendChild(cmdRow);
        }
        if (ag.orca_add_hint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsOrcaAddLabel")));
          const oRow = el("div", "agent-cmd-row");
          oRow.appendChild(el("code", "agent-cmd-code", safeStr(ag.orca_add_hint)));
          const oCopy = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          oCopy.type = "button";
          oCopy.setAttribute("data-action", "copy:orca:" + ag.agent);
          oCopy.addEventListener("click", (function (cmd) { return function () { copyText(cmd); }; })(safeStr(ag.orca_add_hint)));
          oRow.appendChild(oCopy);
          cmdBox.appendChild(oRow);
        }
        card.appendChild(cmdBox);
      }
      return card;
  }

  function patchOAuthAgentsGrid(grid, agentsList, snap, forceAll, forceAgent) {
    const existingByAgent = Object.create(null);
    const oldChildren = Array.prototype.slice.call(grid.children);
    for (let i = 0; i < oldChildren.length; i += 1) {
      const aid = oldChildren[i].getAttribute("data-agent-card");
      if (aid) existingByAgent[aid] = oldChildren[i];
    }
    const desiredIds = new Set();
    const activeEl = document.activeElement;
    for (let i = 0; i < agentsList.length; i += 1) {
      const ag = agentsList[i];
      const aid = safeStr(ag.agent);
      desiredIds.add(aid);
      const existing = existingByAgent[aid] || null;
      const isFocused = Boolean(existing && activeEl && existing.contains(activeEl));
      const wantsForce = Boolean(forceAll || forceAgent === aid);
      if (existing && isFocused && state.isComposing) {
        if (wantsForce) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
        }
        continue;
      }
      if (existing && isFocused && !wantsForce) continue;
      const nextCard = buildOAuthAgentCard(ag, snap);
      if (existing) grid.replaceChild(nextCard, existing);
      else grid.appendChild(nextCard);
    }
    for (let i = 0; i < oldChildren.length; i += 1) {
      const aid = oldChildren[i].getAttribute("data-agent-card");
      if (aid && !desiredIds.has(aid) && oldChildren[i].parentNode === grid) {
        if (state.isComposing && activeEl && oldChildren[i].contains(activeEl)) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
          continue;
        }
        grid.removeChild(oldChildren[i]);
      }
    }
  }

  function buildApiProviderCard(ap) {
    const isLocal = ap.kind === "local";
    const supportsApiKey = ap.supports_api_key !== false && ap.provider !== "ollama";
    const supportsKeylessLocal = ap.supports_keyless_local === true || isLocal;
    const provKey = safeStr(ap.provider);
    const draft = state.providerDrafts[provKey] || {};
    const effectiveModel = typeof draft.model === "string" ? draft.model : safeStr(ap.default_model);
    const effectiveBase = typeof draft.base_url === "string" ? draft.base_url : safeStr(ap.base_url || "");
    const effectiveEnv = typeof draft.api_key_env === "string" ? draft.api_key_env : safeStr(ap.api_key_env || "");
    let effectiveAuth = "local";
    if (!supportsApiKey) {
      effectiveAuth = "local";
    } else if (supportsKeylessLocal) {
      effectiveAuth = typeof draft.auth_source === "string"
        ? draft.auth_source
        : (ap.has_stored_key ? "stored_key" : (ap.auth_source === "env_var" || ap.env_key_present ? "env_var" : "local"));
    } else {
      effectiveAuth = typeof draft.auth_source === "string"
        ? draft.auth_source
        : ((ap.auth_source === "stored_key" || !ap.env_key_present) ? "stored_key" : "env_var");
    }

    const card = el("div", "glass-card provider-api-card" + (ap.available ? " is-online" : ""));
    card.setAttribute("data-provider-card", provKey);
    card.setAttribute("data-provider-available", ap.available ? "1" : "0");

    const cHead = el("div", "agent-card-head");
    const nameWrap = el("div", "agent-title-wrap");
    nameWrap.appendChild(el("span", "badge " + (isLocal ? "badge-neutral" : "badge-bot"), isLocal ? t("providersLocalBadge") : t("providersApiBadge")));
    nameWrap.appendChild(el("strong", "agent-name", safeStr(ap.display_name || ap.provider)));
    nameWrap.appendChild(el("span", "mono-cell agent-slug", provKey));
    cHead.appendChild(nameWrap);

    let statusCls = "badge-neutral";
    let statusTxt = t("providersNotConfigured");
    if (ap.has_stored_key) { statusCls = "badge-live"; statusTxt = t("providersStoredKeyBadge"); }
    else if (ap.available && !isLocal) { statusCls = "badge-live"; statusTxt = t("providersEnvReadyBadge"); }
    else if (ap.available) { statusCls = "badge-live"; statusTxt = t("providersConfigured"); }
    else if (ap.configured) { statusCls = "badge-confirm"; statusTxt = t("providersConfigured"); }
    cHead.appendChild(el("span", "badge " + statusCls, statusTxt));
    card.appendChild(cHead);

    const form = el("div", "provider-form-grid");
    const modelField = el("div", "provider-field");
    modelField.appendChild(el("span", "compact-label", t("providersModelLabel")));
    const modelSel = el("select", "select-input");
    modelSel.setAttribute("aria-label", provKey + " model preset");
    const curated = Array.isArray(ap.models) && ap.models.length > 0 ? ap.models : [ap.default_model];
    for (let m = 0; m < curated.length; m += 1) {
      const opt = el("option", "", safeStr(curated[m]));
      opt.value = safeStr(curated[m]);
      if (safeStr(curated[m]) === effectiveModel) opt.selected = true;
      modelSel.appendChild(opt);
    }
    const modelInput = el("input", "text-input");
    modelInput.type = "text";
    modelInput.autocomplete = "off";
    modelInput.spellcheck = false;
    modelInput.value = effectiveModel;
    modelInput.placeholder = t("providersModelCustomPlaceholder");
    modelInput.setAttribute("aria-label", provKey + " custom model id");
    modelSel.addEventListener("change", (function (pId, inp) {
      return function () { inp.value = this.value; saveProviderDraft(pId, { model: this.value }); };
    })(provKey, modelInput));
    modelInput.addEventListener("input", (function (pId) {
      return function () { saveProviderDraft(pId, { model: this.value }); };
    })(provKey));
    modelField.appendChild(modelSel);
    modelField.appendChild(modelInput);
    form.appendChild(modelField);

    let authSel = null;
    let keyInput = null;
    let envInput = null;

    if (supportsApiKey) {
      const authField = el("div", "provider-field");
      authField.appendChild(el("span", "compact-label", t("providersAuthSourceLabel")));
      authSel = el("select", "select-input");
      authSel.setAttribute("aria-label", provKey + " auth source");
      if (supportsKeylessLocal) {
        const optLocal = el("option", "", t("providersAuthLocalOption"));
        optLocal.value = "local";
        if (effectiveAuth === "local") optLocal.selected = true;
        authSel.appendChild(optLocal);
      }
      const optStored = el("option", "", t("providersAuthStoredKey"));
      optStored.value = "stored_key";
      const optEnv = el("option", "", t("providersAuthEnvVar"));
      optEnv.value = "env_var";
      if (effectiveAuth === "env_var") optEnv.selected = true;
      else if (effectiveAuth === "stored_key" || !supportsKeylessLocal) optStored.selected = true;
      authSel.appendChild(optStored);
      authSel.appendChild(optEnv);
      authField.appendChild(authSel);
      form.appendChild(authField);

      const keyField = el("div", "provider-field");
      keyField.appendChild(el("span", "compact-label", t("providersApiKeyLabel")));
      keyInput = el("input", "text-input");
      keyInput.type = "password";
      keyInput.autocomplete = "new-password";
      keyInput.spellcheck = false;
      keyInput.placeholder = ap.has_stored_key ? t("providersApiKeyReplacePlaceholder") : t("providersApiKeyPlaceholder");
      keyInput.setAttribute("aria-label", provKey + " api key");
      keyField.appendChild(keyInput);
      form.appendChild(keyField);

      const envField = el("div", "provider-field");
      envField.appendChild(el("span", "compact-label", t("providersEnvVarLabel")));
      envInput = el("input", "text-input");
      envInput.type = "text";
      envInput.autocomplete = "off";
      envInput.spellcheck = false;
      envInput.value = effectiveEnv;
      envInput.setAttribute("aria-label", provKey + " env var name");
      envInput.addEventListener("input", (function (pId) {
        return function () { saveProviderDraft(pId, { api_key_env: this.value }); };
      })(provKey));
      envField.appendChild(envInput);
      form.appendChild(envField);

      const syncAuthVisibility = function () {
        keyField.hidden = authSel.value !== "stored_key";
        envField.hidden = authSel.value !== "env_var";
      };
      authSel.addEventListener("change", (function (pId) {
        return function () { saveProviderDraft(pId, { auth_source: this.value }); syncAuthVisibility(); };
      })(provKey));
      syncAuthVisibility();
    } else {
      form.appendChild(el("div", "agent-orca-note", t("providersAuthLocal")));
    }

    const baseField = el("div", "provider-field");
    baseField.appendChild(el("span", "compact-label", t("providersBaseUrlLabel")));
    const baseInput = el("input", "text-input");
    baseInput.type = "text";
    baseInput.autocomplete = "off";
    baseInput.spellcheck = false;
    baseInput.value = effectiveBase;
    baseInput.placeholder = safeStr(ap.default_base_url || "");
    baseInput.setAttribute("aria-label", provKey + " base url");
    baseInput.addEventListener("input", (function (pId) {
      return function () { saveProviderDraft(pId, { base_url: this.value }); };
    })(provKey));
    baseField.appendChild(baseInput);
    form.appendChild(baseField);
    card.appendChild(form);

    const actions = el("div", "provider-actions-row");
    const saveBtn = el("button", "btn btn-primary btn-xs", state.providersBusy ? t("providersSaving") : t("providersSaveBtn"));
    saveBtn.type = "button";
    saveBtn.setAttribute("data-provider-action", "save");
    saveBtn.disabled = state.providersBusy;
    saveBtn.addEventListener("click", (function (provId, mInp, aSel, kInp, eInp, bInp, hasKey, apiKeyFlag) {
      return function () {
        const body = {
          provider: provId,
          model: mInp.value.trim() || undefined,
          base_url: bInp.value.trim(),
          sync_router: true
        };
        const draftPatch = { model: mInp.value, base_url: bInp.value };
        if (!apiKeyFlag) {
          body.auth_source = "local";
          draftPatch.auth_source = "local";
        } else {
          const src = aSel.value;
          body.auth_source = src;
          draftPatch.auth_source = src;
          if (src === "stored_key") {
            const kv = kInp.value.trim();
            if (!kv && !hasKey) { showToast(t("providersKeyRequired"), "warn"); return; }
            if (kv) body.api_key = kv;
          } else if (src === "env_var") {
            body.api_key_env = eInp.value.trim();
            draftPatch.api_key_env = eInp.value;
          }
        }
        saveProviderDraft(provId, draftPatch);
        configureApiProvider(body, kInp);
      };
    })(provKey, modelInput, authSel, keyInput, envInput, baseInput, ap.has_stored_key === true, supportsApiKey));
    actions.appendChild(saveBtn);

    const testBtn = el("button", "btn btn-ghost btn-xs", state.providersBusy ? t("providersTesting") : t("providersTestBtn"));
    testBtn.type = "button";
    testBtn.setAttribute("data-provider-action", "test");
    testBtn.disabled = state.providersBusy;
    testBtn.addEventListener("click", (function (provId) { return function () { testApiProvider(provId); }; })(provKey));
    actions.appendChild(testBtn);

    const useBotBtn = el("button", "btn btn-ghost btn-xs", t("providersUseBotBtn"));
    useBotBtn.type = "button";
    useBotBtn.setAttribute("data-provider-action", "use-bot");
    useBotBtn.disabled = state.providersBusy || !ap.available || !getSelectedBotObj();
    useBotBtn.addEventListener("click", (function (provId, mInp) {
      return function () {
        selectUnifiedProvider({ provider: provId, model: mInp.value.trim() || undefined, bot: state.selectedBot, sync_router: false });
      };
    })(provKey, modelInput));
    actions.appendChild(useBotBtn);

    const primaryBtn = el("button", "btn btn-ghost btn-xs", t("providersSetPrimaryBtn"));
    primaryBtn.type = "button";
    primaryBtn.setAttribute("data-provider-action", "primary");
    primaryBtn.disabled = state.providersBusy || !ap.available;
    primaryBtn.addEventListener("click", (function (provId, mInp) {
      return function () {
        selectUnifiedProvider({ provider: provId, model: mInp.value.trim() || undefined, sync_router: true });
      };
    })(provKey, modelInput));
    actions.appendChild(primaryBtn);

    if (ap.configured) {
      const rmBtn = el("button", "btn btn-ghost btn-xs", state.providersBusy ? t("providersRemoving") : t("providersRemoveBtn"));
      rmBtn.type = "button";
      rmBtn.setAttribute("data-provider-action", "remove");
      rmBtn.disabled = state.providersBusy;
      rmBtn.addEventListener("click", (function (provId) { return function () { removeApiProvider(provId); }; })(provKey));
      actions.appendChild(rmBtn);
    }
    card.appendChild(actions);
    return card;
  }

  function patchApiProvidersGrid(grid, apiList, forceAll, forceCard) {
    const existingByProvider = Object.create(null);
    const oldChildren = Array.prototype.slice.call(grid.children);
    for (let i = 0; i < oldChildren.length; i += 1) {
      const pid = oldChildren[i].getAttribute("data-provider-card");
      if (pid) existingByProvider[pid] = oldChildren[i];
    }
    const desiredIds = new Set();
    const activeEl = document.activeElement;
    for (let i = 0; i < apiList.length; i += 1) {
      const ap = apiList[i];
      const pid = safeStr(ap.provider);
      desiredIds.add(pid);
      const existing = existingByProvider[pid] || null;
      const isFocused = Boolean(existing && activeEl && existing.contains(activeEl));
      const wantsForce = Boolean(forceAll || forceCard === pid);
      if (existing && isFocused && state.isComposing) {
        if (wantsForce) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
        }
        continue;
      }
      if (existing && isFocused && !wantsForce) continue;
      const nextCard = buildApiProviderCard(ap);
      if (existing) grid.replaceChild(nextCard, existing);
      else grid.appendChild(nextCard);
    }
    for (let i = 0; i < oldChildren.length; i += 1) {
      const pid = oldChildren[i].getAttribute("data-provider-card");
      if (pid && !desiredIds.has(pid) && oldChildren[i].parentNode === grid) {
        if (state.isComposing && activeEl && oldChildren[i].contains(activeEl)) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
          continue;
        }
        grid.removeChild(oldChildren[i]);
      }
    }
  }

  function applyProvidersPayload(data, opts) {
    if (!data || typeof data !== "object") return;
    state.providersVaultError = (typeof data.vault_error === "string" && data.vault_error) ? data.vault_error : null;
    if (data.oauth_providers && typeof data.oauth_providers === "object") {
      state.agents = data.oauth_providers;
    } else if (Array.isArray(data.oauth_agents)) {
      state.agents = {
        agents: data.oauth_agents.slice(),
        logged_in_agents: data.oauth_agents.filter(function (a) { return a && a.logged_in; }).map(function (a) { return a.agent; }),
        orca_available: false,
        total_available_models: 0,
        ready_router_profiles: []
      };
    }
    if (Array.isArray(data.api_providers)) state.apiProviders = data.api_providers.slice();
    else if (state.providersVaultError) state.apiProviders = [];
    if (data.router && typeof data.router === "object") state.router = data.router;
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection(opts);
    renderSidebar();
    syncStartSteps();
    setConnection();
  }

  async function loadProviders(forceRefresh, opts) {
    const force = Boolean(forceRefresh || (opts && (opts.force || opts.forceCard || opts.forceAll)));
    if (!force) {
      if (state.providersInFlight) return state.providersInFlight;
      if (!state.providersStale && state.agents && state.lastProvidersAt > 0 && Date.now() - state.lastProvidersAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.providersFetchSeq;
    const query = forceRefresh ? "?refresh=1" : "";
    const p = (async function () {
      const res = await apiFetch("/api/ui/providers" + query);
      if (seq !== state.providersFetchSeq) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) {
        const errMsg = extractErrMsg(res.data, res.status);
        showToast(errMsg, "error");
        if (res.data && typeof res.data === "object" && (res.data.vault_error || res.data.oauth_providers || Array.isArray(res.data.oauth_agents))) {
          applyProvidersPayload(Object.assign({}, res.data, { vault_error: safeStr(res.data.vault_error || errMsg), api_providers: [] }), opts);
        } else if (!state.agents) {
          state.providersVaultError = errMsg;
          state.apiProviders = [];
          state.agents = { agents: [], logged_in_agents: [], orca_available: false, total_available_models: 0, ready_router_profiles: [] };
          renderAgentsSection(opts);
        }
        return;
      }
      state.lastProvidersAt = Date.now();
      state.providersStale = false;
      applyProvidersPayload(res.data, opts);
    })();
    state.providersInFlight = p;
    try {
      await p;
    } finally {
      if (seq === state.providersFetchSeq) state.providersInFlight = null;
    }
  }

  async function configureApiProvider(payload, keyInputEl) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/configure", { method: "POST", body: payload });
    } finally {
      state.providersBusy = false;
      if (keyInputEl) keyInputEl.value = "";
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    clearProviderDraft(payload.provider);
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers, { forceCard: payload.provider });
    else await loadProviders(false, { forceCard: payload.provider });
    showToast(t("providersToastSaved") + safeStr(payload.provider), "success");
  }

  async function removeApiProvider(providerId) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/remove", { method: "POST", body: { provider: providerId, sync_router: true } });
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    clearProviderDraft(providerId);
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers, { forceCard: providerId });
    else await loadProviders(false, { forceCard: providerId });
    showToast(t("providersToastRemoved") + safeStr(providerId), "success");
  }

  async function testApiProvider(providerId) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/test", { method: "POST", body: { provider: providerId, timeout_ms: 3000 } });
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers, { forceCard: providerId });
    else await loadProviders(false, { forceCard: providerId });
    const testRes = res.data && res.data.result ? res.data.result : null;
    const msg = testRes && testRes.message ? safeStr(testRes.message) : safeStr(providerId);
    showToast(t(res.data && res.data.ok === true ? "providersToastTestOk" : "providersToastTestFail") + msg, res.data && res.data.ok === true ? "success" : "error");
  }

  async function selectUnifiedProvider(payload) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/select", { method: "POST", body: payload });
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers);
    else await loadProviders(false, { force: true });
    const sel = res.data && res.data.selection ? res.data.selection : payload;
    showToast(t("providersToastSelected") + safeStr(sel.provider) + "/" + safeStr(sel.model || ""), "success");
    if (payload.bot) checkChannelsOf(payload.bot);
  }

  async function refreshAgents() {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers?refresh=1");
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    applyProvidersPayload(res.data);
    showToast(t("agentsToastRefreshed"), "success");
  }

  async function syncAgentsRouter() {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/agents/sync-router", { method: "POST", body: {} });
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    if (res.data && res.data.agents) state.agents = res.data.agents;
    if (res.data && res.data.router) state.router = res.data.router;
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsToastSynced"), "success");
  }

  async function selectAgentOption(payload) {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/agents/select", { method: "POST", body: payload });
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    clearPicks(payload.agent);
    if (res.data && res.data.agents) state.agents = res.data.agents;
    if (res.data && res.data.router) state.router = res.data.router;
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsToastSelected"), "success");
  }

  async function switchManagedAccount(agentId, accountId) {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/accounts/select", { method: "POST", body: { agent: agentId, account: accountId } });
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    clearPicks(agentId);
    if (res.data && res.data.agents) {
      state.agents = res.data.agents;
      if (res.data.agents.router) state.router = res.data.agents.router;
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsAccountSwitched"), "success");
  }

  PAGES.ai = {
    size: "page", node: "pg-ai", tip: "tipAi", marks: ["jev"], looks: true,
    title: function () { return t("pageAi"); },
    open: function () { loadProviders(false); },
    draw: function () {
      const replayProviders = state.providersRenderDeferred;
      state.providersRenderDeferred = false;
      if (state.authenticated && state.providersStale && !state.providersInFlight) {
        state.providersStale = false;
        loadProviders(false, { force: true });
      }
      renderAgentsSection(replayProviders ? { forceAll: true } : undefined);
    }
  };
