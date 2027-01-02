  /* --- What is chosen or typed and not saved yet --- */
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

  /* --- Page "ai": one row for each AI. A tap opens its form in place, and only one is open --- */
  // `open`: the open row. `order`: the rows as they stood when the page was opened, so that a row
  // does not walk away under the hand when its AI is connected.
  // `failed`: why an AI with a key or an address did not answer the last test. A key that is saved can
  // still be a wrong one, and the server does not know. `doing`: what is saved, tested or removed now.
  // `lost`: the list could not be loaded.
  const aiUi = { open: "", order: [], layer: null, failed: {}, doing: "", lost: false, loginNotes: {} };

  const LOGIN_ALLOW = ["claude", "codex", "agy", "gemini", "kimi", "opencode", "pi"];

  async function triggerAgentLogin(agentName) {
    const res = await apiFetch("/api/ui/agents/login", { method: "POST", body: { agent: agentName } });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      aiUi.loginNotes[agentName] = { ok: false, text: extractErrMsg(res.data, res.status), url: "" };
      showToast(t("aiLoginFailed"), "error");
      renderAgentsSection({ forceCard: agentName });
      return;
    }
    const d = res.data || {};
    aiUi.loginNotes[agentName] = {
      ok: Boolean(d.ok),
      text: safeStr(d.instructions || t("aiLoginStarted")),
      url: /^https:\/\//.test(safeStr(d.auth_url)) ? safeStr(d.auth_url) : ""
    };
    showToast(t("aiLoginStarted"), d.ok ? "success" : "warn");
    renderAgentsSection({ forceCard: agentName });
  }

  function aiName(item) {
    return safeStr(item.display_name || item.agent || item.provider).replace(/ (CLI|\(Local\))$/, "");
  }

  /* The name of an AI that is reached with a key or an address. */
  function apiName(id) {
    const item = state.apiProviders.find(function (p) { return p && p.provider === id; });
    return item ? aiName(item) : safeStr(id);
  }

  /* Not while a new key is being saved: the AI has not been asked with it yet. */
  function apiWorks(ap) {
    return Boolean(ap && ap.available && !aiUi.failed[ap.provider] && aiUi.doing !== "save:" + ap.provider);
  }

  /* Why it does not answer, in the words of this page. What nobody foresaw stays as the server says it. */
  function aiTrouble(text, localNoKey) {
    const missing = /missing (?:api key|stored key or) env (\S+)/i.exec(text);
    if (missing) return tf("aiNoVariable", { name: missing[1] });
    if (/\bHTTP 401\b/.test(text) && localNoKey) return tf("errAiLocalAuth", { ai: "Server" });
    if (/\bHTTP 40[13]\b/.test(text)) return t("aiKeyRefused");
    return /unreachable|connect|timed out|timeout|dns/i.test(text) ? t("aiNoAnswer") : text;
  }

  /* The owner chose this one: the server gives it the number 1. */
  function isChosen(route) {
    return Number(route.priority) <= 1;
  }

  /* The one that is asked first, or null when JeoBts takes the one that suits the message: nobody chose
     one of several, or the list is empty. */
  function firstRoute() {
    // One that only changes files never answers a message.
    const routes = usedRoutes().filter(function (r) {
      return !agentList().some(function (ag) { return ag.provider === r.provider && ag.supports_chat === false; });
    }).sort(function (a, b) { return Number(a.priority) - Number(b.priority); });
    const alone = routes.every(function (r) { return r.provider === routes[0].provider; });
    return routes.length > 0 && (isChosen(routes[0]) || alone || state.router.strategy === "priority") ? routes[0] : null;
  }

  function agentList() {
    return state.agents && Array.isArray(state.agents.agents) ? state.agents.agents.filter(Boolean) : [];
  }

  /* The names of all that can answer now. */
  function connectedAis() {
    return agentList().filter(function (a) { return a.logged_in; })
      .concat(state.apiProviders.filter(apiWorks)).map(aiName);
  }

  /* All of them: connected first, then those that need only a sign-in, a key, an address, a program. */
  function aiRows() {
    const route = firstRoute();
    const first = route ? route.provider : "";
    const rows = agentList().map(function (ag) {
      const at = ag.logged_in ? 0 : (ag.installed ? 1 : 4);
      return {
        key: "agent:" + ag.agent, id: safeStr(ag.agent), agent: ag, name: aiName(ag), rank: at,
        state: ["aiOn", "aiSignIn", "", "", "aiMissing"][at], on: at === 0, first: at === 0 && ag.provider === first
      };
    }).concat(state.apiProviders.filter(Boolean).map(function (ap) {
      const local = ap.kind === "local";
      const works = apiWorks(ap);
      const at = works ? 0 : (local ? 3 : 2);
      const word = works ? "aiOn" : (ap.configured ? "aiNotReady" : (local ? "aiNotSet" : "aiNeedsKey"));
      return { key: "api:" + ap.provider, id: safeStr(ap.provider), api: ap, name: aiName(ap), rank: at, state: word, on: at === 0, first: at === 0 && ap.provider === first };
    }));
    if (aiUi.order.length === 0) {
      aiUi.order = rows.slice().sort(function (a, b) { return a.rank - b.rank; }).map(function (row) { return row.key; });
    }
    return inAiOrder(rows);
  }

  function inAiOrder(rows) {
    const place = function (row) {
      const at = aiUi.order.indexOf(row.key);
      return at < 0 ? aiUi.order.length : at;
    };
    return rows.sort(function (a, b) { return place(a) - place(b); });
  }

  function findAiRow(key) {
    return Array.from(dom.agentsRouterSection.querySelectorAll(".ai-row")).find(function (row) { return row.getAttribute("data-node-key") === key; }) || null;
  }

  function paintAiState(row, item) {
    const word = row.querySelector(".ai-state");
    word.textContent = t(item.state) + (item.first ? " · " + t("aiFirst") : "");
    word.classList.toggle("is-on", item.on);
  }

  function buildAiRow(item) {
    const row = el("details", "page-fold ai-row");
    row.setAttribute("name", "ai");
    if (item.api) {
      row.setAttribute("data-provider-card", item.id);
      row.setAttribute("data-provider-available", item.on ? "1" : "0");
    }
    row.open = aiUi.open === item.key;
    const head = el("summary", "page-fold-head");
    head.setAttribute("data-action", "ai-open:" + item.key);
    head.appendChild(el("span", "ai-name", item.name));
    head.appendChild(el("span", "ai-state"));
    row.appendChild(head);
    // Not on the row itself: Tab would go past everything in it.
    row.appendChild(holdFocus(state.isOwner ? (item.api ? buildApiProviderCard(item.api) : buildOAuthAgentCard(item.agent, state.agents)) : buildAiFacts(item), "ai-form:" + item.key));
    row.addEventListener("toggle", function () {
      if (!row.open) {
        if (aiUi.open === item.key) aiUi.open = "";
        if (item.api && isRemoving(item.id)) { state.pendingConfirmKey = null; redrawCards(); }
        return;
      }
      aiUi.open = item.key;
      // Browsers that do not know the name of a group leave the others open.
      dom.agentsRouterSection.querySelectorAll(".ai-row[open]").forEach(function (other) { if (other !== row) other.open = false; });
    });
    paintAiState(row, item);
    return row;
  }

  /* On a paired phone: how it stands, without a form that cannot be sent. */
  function buildAiFacts(item) {
    const body = el("div", "ai-body");
    const models = item.agent ? readyModels(item.agent).length : 0;
    body.appendChild(makeFacts(item.agent ? [
      [t("aiAccount"), item.agent.account_label], [t("aiModel"), item.agent.default_model], [t("aiModels"), String(models)], [t("aiVersion"), item.agent.version]
    ] : [
      [t("aiModel"), item.api.default_model], [t("aiAddress"), item.api.base_url]
    ]));
    return body;
  }

  /* --- An AI with a program of its own on this computer --- */
  function readyModels(ag) {
    return (Array.isArray(ag.models) ? ag.models : []).filter(function (m) { return m && m.available; });
  }

  function makeCommand(label, command, action) {
    const box = el("div", "ai-command");
    box.appendChild(el("p", "ai-command-label", label));
    const row = el("div", "agent-cmd-row");
    row.appendChild(el("code", "agent-cmd-code", command));
    row.appendChild(makeButton(action, "btn-ghost btn-sm", t("agentsCopyBtn"), function () { copyText(command); }));
    box.appendChild(row);
    return box;
  }

  /* A list and the buttons that use what is chosen in it. */
  function makeChoice(label, select, hint, buttons) {
    const box = el("div", "ai-choice");
    box.appendChild(makeField(label, select, hint));
    const row = el("div", "provider-actions-row");
    buttons.forEach(function (button) { row.appendChild(button); });
    box.appendChild(row);
    return box;
  }

  function buildOAuthAgentCard(ag, snap) {
    const body = el("div", "ai-body");
    const name = safeStr(ag.agent);
    const bot = getSelectedBotObj();
    if (!ag.logged_in && LOGIN_ALLOW.indexOf(name) >= 0) {
      const loginRow = el("div", "provider-actions-row");
      loginRow.appendChild(makeButton("ai-login:" + name, "btn-primary btn-sm", t("aiLoginNow"), function () { triggerAgentLogin(name); }, state.agentsBusy));
      body.appendChild(loginRow);
      const note = aiUi.loginNotes[name];
      if (note) {
        const box = el("div", "ai-login-note");
        box.appendChild(el("span", "", note.text));
        if (note.url) {
          const link = el("a", "text-link", t("aiLoginOpen"));
          link.href = note.url;
          link.target = "_blank";
          link.rel = "noopener noreferrer";
          box.appendChild(link);
        }
        body.appendChild(box);
      }
    }
    if (!ag.logged_in && ag.login_hint) {
      const fold = makeFold("ai-cmd:" + name, el("summary", "page-fold-head", t("aiLoginCmds")), "page-fold");
      fold.appendChild(makeCommand(t(ag.installed ? "aiSignInHow" : "aiInstallHow"), safeStr(ag.login_hint), "copy:login:" + name));
      body.appendChild(fold);
    }

    const models = readyModels(ag);
    if (ag.logged_in && models.length > 0) {
      const chosen = models.find(function (m) { return m.id === ag.default_model || m.is_default; }) || models[0];
      const list = makeSelect("ai-agent-model:" + name, models.map(function (m) { return [m.id, m.id]; }), chosen.id, function () {});
      keepPick(list, name + ":model");
      body.appendChild(makeChoice(t("aiModel"), list, "", [
        makeButton("ai-use:" + name, "btn-primary btn-sm", tf("aiUseFor", { bot: botName(state.selectedBot) }), function () {
          updateBotConfig({ mode: "agent:" + name + "/" + list.value });
        }, !bot),
        ag.supports_chat === false ? null : makeButton("ai-default:" + name, "btn-ghost btn-sm", t("aiDefault"), function () {
          selectAgentOption({ agent: name, model: list.value, role: "both", default: true });
        }, state.agentsBusy)
      ].filter(Boolean)));
    } else if (ag.logged_in) body.appendChild(el("p", "form-hint", t("aiNoModels")));

    const accounts = Array.isArray(ag.managed_accounts) ? ag.managed_accounts : [];
    if (accounts.length > 1) {
      const active = accounts.find(function (a) { return a.active || a.id === ag.active_managed_account; }) || accounts[0];
      const list = makeSelect("ai-account:" + name, accounts.map(function (a) {
        return [safeStr(a.id), (a.is_system ? t("aiSystemAccount") : safeStr(a.label || a.id)) + (a.jeo_provider ? " (" + safeStr(a.jeo_provider) + ")" : "")];
      }), safeStr(active.id), function () {});
      keepPick(list, name + ":account");
      body.appendChild(makeChoice(t("aiAccount"), list, "agentsManagedNote", [
        makeButton("ai-switch:" + name, "btn-ghost btn-sm", t("aiSwitch"), function () { switchManagedAccount(name, list.value); }, state.agentsBusy)
      ]));
    }

    const orca = Array.isArray(ag.orca_accounts) ? ag.orca_accounts : [];
    if (snap.orca_available && orca.length > 0) {
      const active = orca.find(function (a) { return a.active || a.selected; }) || orca[0];
      const list = makeSelect("ai-orca:" + name, orca.map(function (a) { return [safeStr(a.selector || a.id), safeStr(a.masked_label || a.id)]; }), safeStr(active.selector || active.id), function () {});
      keepPick(list, name + ":orca");
      body.appendChild(makeChoice(t("aiOrcaAccount"), list, "agentsOrcaNote", [
        makeButton("ai-orca-use:" + name, "btn-ghost btn-sm", t("aiSwitch"), function () { selectAgentOption({ agent: name, account: list.value }); }, state.agentsBusy)
      ]));
    }

    if (ag.logged_in && ag.account_add_hint) body.appendChild(makeCommand(t("aiAddAccount"), safeStr(ag.account_add_hint), "copy:add:" + name));
    if (ag.orca_add_hint && snap.orca_available) body.appendChild(makeCommand(t("aiAddOrca"), safeStr(ag.orca_add_hint), "copy:orca:" + name));
    if (ag.installed) {
      body.appendChild(makeFacts([
        [t("aiAccountNow"), ag.account_label], [t("aiModels"), ag.logged_in ? String(models.length) : ""], [t("aiVersion"), ag.version]
      ]));
    }
    return body;
  }

  /* --- An AI that is reached with a key, or a model on this computer --- */
  function makeTextInput(action, type, value, placeholder, onInput) {
    const input = el("input", "text-input");
    nameControl(input, action);
    input.type = type;
    input.autocomplete = type === "password" ? "new-password" : "off";
    input.spellcheck = false;
    input.value = value;
    input.placeholder = placeholder;
    if (onInput) input.addEventListener("input", function () { onInput(input.value); });
    return input;
  }

  /* Where the key comes from: what is chosen now, or what is saved. */
  function keySource(ap, draft, hasKey, local) {
    if (!hasKey) return "local";
    if (typeof draft.auth_source === "string") return draft.auth_source;
    if (local) return ap.has_stored_key ? "stored_key" : (ap.auth_source === "env_var" || ap.env_key_present ? "env_var" : "local");
    return ap.auth_source === "stored_key" || !ap.env_key_present ? "stored_key" : "env_var";
  }

  function buildApiProviderCard(ap) {
    const id = safeStr(ap.provider);
    const local = ap.supports_keyless_local === true || ap.kind === "local";
    const hasKey = ap.supports_api_key !== false && id !== "ollama";
    const draft = state.providerDrafts[id] || {};
    const kept = function (name, saved) { return typeof draft[name] === "string" ? draft[name] : safeStr(saved); };
    const form = el("form", "ai-body");
    form.noValidate = true;
    const trouble = safeStr(aiUi.failed[id] || (ap.available ? "" : ap.availability_reason));
    const localNoKey = local && !ap.has_stored_key && !ap.env_key_present;
    if (ap.configured && trouble) form.appendChild(el("p", "ai-trouble", aiTrouble(trouble, localNoKey)));

    const known = (Array.isArray(ap.models) && ap.models.length > 0 ? ap.models : [ap.default_model]).map(safeStr);
    const model = makeTextInput("ai-model-name:" + id, "text", kept("model", ap.default_model), t("aiModelName"), function (value) { saveProviderDraft(id, { model: value }); });
    const other = known.indexOf(model.value) < 0;
    const list = makeSelect("ai-model:" + id, known.map(function (name) { return [name, name]; }).concat([["", t("aiOtherModel")]]), other ? "" : model.value, function (value) {
      nameField.hidden = value !== "";
      model.value = value;
      saveProviderDraft(id, { model: value });
      if (value === "") model.focus();
    });
    const nameField = makeField(t("aiModelName"), model, "");
    nameField.hidden = !other;
    form.appendChild(makeField(t("aiModel"), list, ""));
    form.appendChild(nameField);

    let source = null;
    let key = null;
    let variable = null;
    if (hasKey) {
      source = makeSelect("ai-source:" + id, (local ? [["local", t("aiKeyNone")]] : []).concat([["stored_key", t("aiKeySaved")], ["env_var", t("aiKeyVariable")]]), keySource(ap, draft, hasKey, local), function (value) {
        saveProviderDraft(id, { auth_source: value });
        showSource();
      });
      key = makeTextInput("ai-key:" + id, "password", "", t(ap.has_stored_key ? "aiKeyReplace" : "aiKeyPaste"), null);
      // A key that is typed and not saved yet stands only in this field. It moves to the new one.
      const before = findAiRow("api:" + id);
      const typed = before ? before.querySelector("input[type='password']") : null;
      if (typed) key.value = typed.value;
      variable = makeTextInput("ai-variable:" + id, "text", kept("api_key_env", ap.api_key_env), "", function (value) { saveProviderDraft(id, { api_key_env: value }); });
      const keyField = makeField(t("aiKey"), key, "aiKeyNote");
      const variableField = makeField(t("aiVariable"), variable, "");
      const showSource = function () {
        keyField.hidden = source.value !== "stored_key";
        variableField.hidden = source.value !== "env_var";
      };
      showSource();
      form.appendChild(makeField(t("aiKeyFrom"), source, ""));
      form.appendChild(keyField);
      form.appendChild(variableField);
    }
    const address = makeTextInput("ai-address:" + id, "text", kept("base_url", ap.base_url), safeStr(ap.default_base_url), function (value) { saveProviderDraft(id, { base_url: value }); });
    form.appendChild(makeField(t(local ? "aiAddress" : "aiAddressOther"), address, ""));

    const save = function () {
      const body = { provider: id, model: model.value.trim() || undefined, base_url: address.value.trim(), sync_router: true, auth_source: source ? source.value : "local" };
      const typedKey = key ? key.value.trim() : "";
      if (body.auth_source === "stored_key") {
        if (!typedKey && ap.has_stored_key !== true) {
          showToast(t("providersKeyRequired"), "warn");
          key.focus();
          return;
        }
        if (typedKey) body.api_key = typedKey;
      } else if (body.auth_source === "env_var") body.api_key_env = variable.value.trim();
      saveProviderDraft(id, { model: model.value, base_url: address.value, auth_source: body.auth_source });
      if (variable) saveProviderDraft(id, { api_key_env: variable.value });
      configureApiProvider(body);
    };
    form.addEventListener("submit", function (e) {
      e.preventDefault();
      save();
    });
    if (isRemoving(id)) {
      const loss = el("p", "alert-banner is-warn card-banner", aiLossText(ap));
      loss.id = "ai-remove-loss";
      form.appendChild(loss);
    }
    form.appendChild(buildProviderActions(ap, id, local, model));
    return form;
  }

  /* The first tap on "Remove" asks, the second one does it. */
  function isRemoving(id) {
    return state.pendingConfirmKey === "del_ai:" + id;
  }

  /* What stops when this AI is removed: the bots that are set to it, with their channels, or everything. */
  function aiLossText(ap) {
    const bots = state.bots.filter(function (b) { return b.provider === ap.provider; });
    const isIn = function (slug) { return bots.some(function (b) { return b.slug === slug; }); };
    const names = bots.map(function (b) { return safeStr(b.name || b.slug); }).concat(state.channels.filter(function (ch) {
      const room = getRoomById(ch.room_id);
      return isIn(ch.bot_slug) || Boolean(room && room.members.some(isIn));
    }).map(function (ch) { return channelTitle(ch.kind, ch.name); }));
    const out = [];
    if (apiWorks(ap) && connectedAis().length === 1) out.push(t("aiRemoveLast"));
    else if (names.length > 0) out.push(tf("aiRemoveUsed", { names: names.join(", ") }));
    if (ap.has_stored_key || out.length === 0) out.push(t(ap.has_stored_key ? "aiRemoveKey" : "aiRemoveSettings"));
    return out.join(" ");
  }

  /* Only what can be done now is offered. */
  function buildProviderActions(ap, id, local, model) {
    const row = el("div", "provider-actions-row");
    const add = function (name, className, label, onClick) {
      const button = makeButton("ai-" + name + ":" + id, className + " btn-sm", providerButtonText(name, id) || label, onClick, state.providersBusy);
      button.setAttribute("data-provider-action", name);
      row.appendChild(button);
      return button;
    };
    add("save", "btn-primary", "", function () {}).type = "submit";
    if (ap.configured || ap.available || local) add("test", "btn-ghost", "", function () { testApiProvider(id); });
    if (apiWorks(ap) && getSelectedBotObj()) {
      add("use-bot", "btn-ghost", tf("aiUseFor", { bot: botName(state.selectedBot) }), function () {
        selectUnifiedProvider({ provider: id, model: model.value.trim() || undefined, bot: state.selectedBot, sync_router: false });
      });
    }
    if (apiWorks(ap)) {
      add("primary", "btn-ghost", t("aiDefault"), function () {
        selectUnifiedProvider({ provider: id, model: model.value.trim() || undefined, sync_router: true });
      });
    }
    if (ap.configured) {
      const asks = isRemoving(id);
      const remove = add("remove", asks ? "btn-danger" : "btn-ghost", "", function () {
        if (asks) { removeApiProvider(id); return; }
        state.pendingConfirmKey = "del_ai:" + id;
        renderAgentsSection({ forceCard: id });
      });
      if (asks) remove.setAttribute("aria-describedby", "ai-remove-loss");
    }
    return row;
  }

  /* Only the button that was pressed says that it works. */
  function providerButtonText(name, id) {
    const words = {
      save: ["providersSaveBtn", "providersSaving"], test: ["providersTestBtn", "providersTesting"],
      remove: [isRemoving(id) ? "channelConfirmRemove" : "providersRemoveBtn", "providersRemoving"]
    }[name];
    return words ? t(words[aiUi.doing === name + ":" + id ? 1 : 0]) : "";
  }

  /* While something is saved or tested the form stays as it is, with what was typed.
     `doing`: what is done to which AI. Empty: nothing any more. */
  function setProvidersBusy(doing) {
    aiUi.doing = doing;
    state.providersBusy = doing !== "";
    dom.agentsRouterSection.querySelectorAll("[data-provider-action]").forEach(function (button) {
      const text = providerButtonText(button.getAttribute("data-provider-action"), button.closest("[data-provider-card]").getAttribute("data-provider-card"));
      // A button that is switched off loses the focus. The pressed one keeps it, and does nothing meanwhile.
      button.disabled = state.providersBusy && button !== document.activeElement;
      if (text) button.textContent = text;
    });
  }

  /* --- The list --- */
  /* Somebody is choosing or writing in this row, or reads its bubble: it must not be built again now. */
  function isAiRowHeld(row) {
    return isCardHeld(row) || holdsBubble(row);
  }

  /* While the file with the keys cannot be read, the server names none of the AIs that take a key. A row
     stays all the same as long as it is in use, or a key is typed in it: that stands nowhere else. */
  function keptAiRows(list, rows) {
    if (!state.providersVaultError) return [];
    return Array.from(list.children).filter(function (row) {
      const key = row.querySelector("input[type='password']");
      return !rows.some(function (item) { return item.key === row.getAttribute("data-node-key"); }) && (isAiRowHeld(row) || Boolean(key && key.value));
    }).map(function (row) { return { key: row.getAttribute("data-node-key"), kept: row }; });
  }

  /* `force`: "all", or the id of the AI that was just saved. A row that is in use shows only its new state. */
  function patchApiProvidersGrid(list, rows, force) {
    const sigOf = function (item) {
      if (item.kept) {
        paintAiState(item.kept, { state: "aiNotReady", on: false });
        return renderedSigs.get(item.kept);
      }
      const sig = JSON.stringify([
        state.lang, item.state, item.first, item.agent || [item.api, aiUi.failed[item.id], isRemoving(item.id)], state.isOwner, state.selectedBot, botName(state.selectedBot),
        item.agent ? [state.agentsBusy, state.agents.orca_available, aiUi.loginNotes[item.id]] : ""
      ]);
      const row = findAiRow(item.key);
      if (!row || renderedSigs.get(row) === sig) return sig;
      const composing = state.isComposing && row.contains(document.activeElement);
      const forced = force === "all" || force === item.id;
      if (!composing && (forced || !isAiRowHeld(row))) return sig;
      if (composing && forced) state.providersRenderDeferred = true;
      paintAiState(row, item);
      state.dirty.page = true;
      return renderedSigs.get(row);
    };
    // Saved or tested: the form shows what the server says now.
    const row = force && force !== "all" ? rows.find(function (item) { return item.id === force; }) : null;
    const node = row ? findAiRow(row.key) : null;
    if (node && !(state.isComposing && node.contains(document.activeElement))) renderedSigs.delete(node);
    reconcileChildren(list, inAiOrder(rows.concat(keptAiRows(list, rows))), function (item) { return item.key; }, sigOf, buildAiRow);
  }

  function renderAiTools(box) {
    const busy = state.agentsBusy;
    let parts = [aiUi.lost ? "lost" : "loading"];
    if (state.agents) parts = connectedAis().length === 0 && state.isOwner && !state.providersVaultError ? ["buttons", "start"] : ["buttons"];
    else if (aiUi.lost) parts.push("buttons");
    reconcileChildren(box, parts, String, function (name) {
      return state.lang + name + busy + Boolean(state.agents);
    }, function (name) {
      if (name === "loading") return el("div", "empty-state", t("detLoading"));
      if (name !== "buttons") return el("p", "page-lead", t(name === "lost" ? "aiLost" : "aiStart"));
      const row = el("div", "page-actions");
      row.appendChild(makeButton("ai-look-again", "btn-ghost btn-sm", t(busy ? "aiLooking" : "aiLookAgain"), refreshAgents, busy));
      if (state.agents) row.appendChild(makeButton("ai-use-all", "btn-ghost btn-sm", t("aiUseAll"), syncAgentsRouter, busy));
      return row;
    });
  }

  /* The file with the keys cannot be read: always on top, with what to do. */
  function renderAiError(box) {
    reconcileChildren(box, state.providersVaultError ? [safeStr(state.providersVaultError)] : [], function () { return "error"; }, function (text) { return state.lang + text; }, function (text) {
      const banner = el("div", "alert-banner is-danger providers-vault-error");
      banner.setAttribute("role", "alert");
      banner.appendChild(el("strong", "", t("providersVaultErrorTitle")));
      banner.appendChild(el("div", "providers-vault-error-msg", text));
      banner.appendChild(explain(banner, t("providersVaultErrorTitle"), "providersVaultErrorHint"));
      return banner;
    });
  }

  function renderAiNumbers(box) {
    const snap = state.agents;
    const agents = agentList();
    const ready = state.apiProviders.filter(apiWorks).length;
    const profiles = snap && Array.isArray(snap.ready_router_profiles) ? snap.ready_router_profiles : [];
    const facts = snap ? [
      [t("aiCountSignedIn"), tf("stOf", { a: agents.filter(function (a) { return a.logged_in; }).length, n: agents.length })],
      [t("aiCountKeys"), tf("stOf", { a: ready, n: state.apiProviders.length })],
      [t("aiModels"), String(Number(snap.total_available_models || 0))],
      [t("aiProfiles"), profiles.join(", ")],
      [t("aiOrca"), t(snap.orca_available ? "setOn" : "setOff")]
    ] : [];
    reconcileChildren(box, snap ? [facts] : [], function () { return "numbers"; }, function (item) { return JSON.stringify([state.lang, item]); }, function (item) {
      const fold = makeFold("ai-numbers", el("summary", "page-fold-head", t("numbers")), "page-fold");
      fold.appendChild(makeFacts(item));
      return fold;
    });
  }

  /* `opts.forceAll`: all rows, also the one that is in use. `opts.forceCard`: the AI that was just saved. */
  function renderAgentsSection(opts) {
    const force = opts && opts.forceAll ? "all" : safeStr(opts && opts.forceCard);
    const box = dom.agentsRouterSection;
    if (box.children.length === 0) {
      ["ai-error", "ai-tools", "ai-list", "ai-numbers"].forEach(function (name) { box.appendChild(el("div", name)); });
    }
    renderAiError(box.querySelector(".ai-error"));
    renderAiTools(box.querySelector(".ai-tools"));
    patchApiProvidersGrid(box.querySelector(".ai-list"), aiRows(), force);
    renderAiNumbers(box.querySelector(".ai-numbers"));
  }

  function applyProvidersPayload(data, opts) {
    if (!data || typeof data !== "object") return;
    // An error in a conversation names the AI.
    if (!state.agents) scheduleRender({ chat: true, detail: true, team: true });
    aiUi.lost = false;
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
    // One says how many are connected, the other lists their models.
    if (isPage("settings") || isPage("botedit")) scheduleRender({ page: true });
  }

  /* An answer without the list. A key file that cannot be read is told on top of the page. */
  function takeProvidersError(res, opts) {
    const text = extractErrMsg(res.data, res.status);
    const data = res.data && typeof res.data === "object" ? res.data : {};
    // A lost connection is told by the line at the top already.
    if (res.status !== 0 || isPage("ai")) showToast(text, "error");
    if (data.vault_error || data.oauth_providers || Array.isArray(data.oauth_agents)) {
      applyProvidersPayload(Object.assign({}, data, { vault_error: safeStr(data.vault_error || text), api_providers: [] }), opts);
    } else if (!state.agents) {
      aiUi.lost = true;
      renderAgentsSection(opts);
    }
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
      if (!res.ok) { takeProvidersError(res, opts); return; }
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

  /* Ask the AI itself, with the key or the address that is saved. */
  function askApiProvider(id) {
    return apiFetch("/api/ui/providers/test", { method: "POST", body: { provider: id, timeout_ms: 3000 } });
  }

  /* Remember how the test ended. Returns why it does not answer. Empty: it answers, or nobody knows. */
  function takeTest(id, res) {
    if (!res.ok || !res.data) return "";
    delete aiUi.failed[id];
    if (res.data.ok === true) return "";
    aiUi.failed[id] = safeStr(res.data.result && res.data.result.message) || t("aiNotReady");
    return aiTrouble(aiUi.failed[id]);
  }

  function isRouted(id) {
    return Boolean(state.router && Array.isArray(state.router.routes)) && state.router.routes.some(function (r) { return r && r.provider === id; });
  }

  /* The AI that has answered until now stays the first choice when `id` is added. While the list of
     routes is empty that is one of those that are connected: a key, else a model here, else a sign-in. */
  async function keepUsedAis(id) {
    // Refused, because this AI is not ready now: no reason not to save the new one.
    const choose = async function (provider, model) {
      const res = await apiFetch("/api/ui/providers/select", { method: "POST", body: { provider: provider, model: model, sync_router: true } });
      if (res.ok && res.data && res.data.router) state.router = res.data.router;
      return res.ok;
    };
    if (usedRoutes().length > 0) {
      const first = firstRoute();
      const works = first && (state.apiProviders.some(function (ap) { return ap.provider === first.provider && apiWorks(ap); })
        || agentList().some(function (ag) { return ag.provider === first.provider && ag.logged_in; }));
      if (works && first.provider !== id && !isChosen(first)) await choose(first.provider, first.model);
      return;
    }
    const signedIn = agentList().filter(function (ag) { return ag.logged_in; });
    if (signedIn.length > 0) {
      const res = await apiFetch("/api/ui/agents/sync-router", { method: "POST", body: {} });
      if (res.ok && res.data && res.data.router) state.router = res.data.router;
    }
    // One on this computer that was only found, not saved, has not answered anybody.
    const others = state.apiProviders.filter(function (ap) {
      return ap.provider !== id && apiWorks(ap) && (ap.kind !== "local" || ap.updated_at || ap.base_url);
    });
    others.sort(function (a, b) { return Number(a.kind === "local") - Number(b.kind === "local"); });
    let kept = false;
    // From the last to the first: each call puts one on top.
    for (let i = others.length - 1; i >= 0; i -= 1) {
      takeTest(others[i].provider, await askApiProvider(others[i].provider));
      if (apiWorks(others[i])) kept = await choose(others[i].provider) || kept;
    }
    const talks = signedIn.filter(function (ag) { return ag.supports_chat !== false; });
    const agent = talks.find(function (ag) { return readyModels(ag).length > 0; }) || talks[0];
    if (!kept && agent) await choose(agent.provider);
  }

  /* Asks the AI, and lets the bots use it when it has answered: a wrong key must not get their messages.
     Returns [what the test said, the last answer that has the list of AIs]. */
  async function tryApiProvider(id, isNew) {
    const test = await askApiProvider(id);
    if (!isNew || !test.ok || !test.data || test.data.ok !== true) return [test, test];
    const added = await apiFetch("/api/ui/providers/configure", { method: "POST", body: { provider: id, sync_router: true } });
    return [added.ok ? test : added, added];
  }

  /* A key that is saved can still be a wrong one: the AI is asked at once, before the page says how it stands. */
  async function configureApiProvider(payload) {
    if (state.providersBusy) return;
    const id = payload.provider;
    setProvidersBusy("save:" + id);
    let res = null;
    let test = null;
    let last = null;
    try {
      await keepUsedAis(id);
      const known = isRouted(id);
      res = await apiFetch("/api/ui/providers/configure", { method: "POST", body: Object.assign({}, payload, { sync_router: known }) });
      if (res.ok) [test, last] = await tryApiProvider(id, !known);
    } finally {
      setProvidersBusy("");
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    clearProviderDraft(id);
    // The key is saved now, so it must not stand in the page any longer. The form may be a new one since.
    const row = findAiRow("api:" + id);
    const typed = row ? row.querySelector("input[type='password']") : null;
    if (typed && typed.value.trim() === payload.api_key) typed.value = "";
    const trouble = test.ok ? takeTest(id, test) : extractErrMsg(test.data, test.status);
    await showProviders(last.ok ? last : res, id);
    if (trouble) showToast(t("aiSavedOnly") + trouble, "error");
    else showToast(t("providersToastSaved") + apiName(id), "success");
  }

  /* `id`: the AI that was saved, tested or removed. Its form shows what the server says now. */
  async function showProviders(res, id) {
    const key = "api:" + id;
    const before = findAiRow(key);
    const focused = Boolean(before) && before.contains(document.activeElement);
    if (res.data && res.data.router) state.router = res.data.router;
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers, { forceCard: id });
    else await loadProviders(false, { forceCard: id });
    // The button that was pressed can be gone now: Remove is.
    const row = findAiRow(key);
    if (focused && row && !row.contains(document.activeElement)) row.querySelector("summary").focus({ preventScroll: true });
  }

  async function removeApiProvider(id) {
    if (state.providersBusy) return;
    setProvidersBusy("remove:" + id);
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/remove", { method: "POST", body: { provider: id, sync_router: true } });
    } finally {
      setProvidersBusy("");
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.pendingConfirmKey = null;
    clearProviderDraft(id);
    delete aiUi.failed[id];
    await showProviders(res, id);
    showToast(t("providersToastRemoved") + apiName(id), "success");
  }

  async function testApiProvider(id) {
    if (state.providersBusy) return;
    const saved = state.apiProviders.some(function (ap) { return ap.provider === id && ap.configured; });
    setProvidersBusy("test:" + id);
    let res = null;
    let last = null;
    try {
      // It was saved with a key that did not work then, or while its program was off.
      const isNew = saved && !isRouted(id);
      if (isNew) await keepUsedAis(id);
      [res, last] = await tryApiProvider(id, isNew);
    } finally {
      setProvidersBusy("");
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    const trouble = takeTest(id, res);
    await showProviders(last, id);
    if (trouble) showToast(t("providersToastTestFail") + trouble, "error");
    else showToast(t("providersToastTestOk") + apiName(id), "success");
  }

  async function selectUnifiedProvider(payload) {
    if (state.providersBusy) return;
    setProvidersBusy("select:" + payload.provider);
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/select", { method: "POST", body: payload });
    } finally {
      setProvidersBusy("");
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers);
    else await loadProviders(false, { force: true });
    const sel = res.data && res.data.selection ? res.data.selection : payload;
    showToast(t("providersToastSelected") + [apiName(sel.provider), safeStr(sel.model)].filter(Boolean).join(" / "), "success");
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
    if (!res.ok) { takeProvidersError(res); renderAgentsSection(); return; }
    applyProvidersPayload(res.data);
    // Which one was found: its row may stand below, out of sight.
    const names = connectedAis();
    if (names.length > 0) showToast(tf("agentsToastFound", { names: names.join(", ") }), "success");
    else showToast(t(state.isOwner ? "aiStart" : "noAiPhone"), "warn");
  }

  async function syncAgentsRouter() {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      // JeoBts chooses among all of them, so none stays the default.
      res = await apiFetch("/api/ui/agents/sync-router", { method: "POST", body: { forget_default: true } });
      if (res.ok && res.data && res.data.router) state.router = res.data.router;
      // The server adds only the ones with a sign-in.
      const rest = res.ok ? state.apiProviders.filter(function (ap) { return ap.configured && apiWorks(ap) && !isRouted(ap.provider); }) : [];
      for (let i = 0; i < rest.length; i += 1) {
        const [test, last] = await tryApiProvider(rest[i].provider, true);
        takeTest(rest[i].provider, test);
        if (last.ok && last.data && last.data.router) state.router = last.data.router;
      }
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    if (res.data && res.data.agents) state.agents = res.data.agents;
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    // Without a connected AI there was nothing to take in.
    if (usedRoutes().length > 0 && connectedAis().length > 0) showToast(t("agentsToastSynced"), "success");
    else showToast(t("aiStart"), "warn");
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
    size: "page", node: "pg-ai", tip: "tipAi", marks: ["jev"],
    // To look again changes nothing, so a paired phone may do it too.
    looks: /^ai-look-again$/,
    title: function () { return t("pageAi"); },
    open: function () { loadProviders(false); },
    draw: function () {
      // Opened anew: the connected ones stand first again.
      if (aiUi.layer !== topLayer()) {
        aiUi.layer = topLayer();
        aiUi.order = [];
      }
      const replayProviders = state.providersRenderDeferred;
      state.providersRenderDeferred = false;
      if (state.authenticated && state.providersStale && !state.providersInFlight) {
        state.providersStale = false;
        loadProviders(false, { force: true });
      }
      renderAgentsSection(replayProviders ? { forceAll: true } : undefined);
    }
  };
