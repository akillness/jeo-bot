  /* --- Bot editor: page "botedit" --- */
  // `forCode`: opened to let the bot change files. `refused`: the field the server did not take.
  // `kept`: edits of other bots that were left with Back and not saved, by slug.
  const botEditor = { slug: "", saved: null, draft: null, detail: null, forCode: false, refused: null, saving: false, pressed: false, seq: 0, kept: new Map() };

  function isBotEditorDirty() {
    return Boolean(botEditor.draft) && stableJson(botEditor.draft) !== stableJson(botEditor.saved);
  }

  function hasBotEdits(slug) {
    return botEditor.slug === slug ? isBotEditorDirty() : botEditor.kept.has(slug);
  }

  async function openBotEditor(slug, focusField, forCode) {
    const waits = keepBotEdits(slug);
    botEditor.forCode = Boolean(forCode);
    openPopup("botedit", slug);
    if (!waits && !(await loadBotEditor(slug))) return;
    buildBotEditor();
    // Nothing can be changed on a paired device, and no field takes the focus by itself.
    if (!state.isOwner || !focusField || !isPage("botedit")) return;
    // Nothing can be saved while the working folder is gone, so that comes first.
    const folders = botEditor.detail.folders;
    focusEditorField(focusField === "coding_workspace" && folders && folders.problems.workspace ? "workspace" : focusField);
  }

  /* Put the edits of the bot before aside. True: this bot has edits that wait. */
  function keepBotEdits(slug) {
    if (botEditor.slug === slug) return isBotEditorDirty();
    if (isBotEditorDirty()) {
      botEditor.kept.set(botEditor.slug, { saved: botEditor.saved, draft: botEditor.draft, detail: botEditor.detail });
    }
    const waits = botEditor.kept.get(slug) || null;
    botEditor.kept.delete(slug);
    Object.assign(botEditor, { slug: slug, saved: null, draft: null, detail: null, refused: null, saving: false, seq: botEditor.seq + 1 }, waits);
    showEditorError("");
    return Boolean(waits);
  }

  async function loadBotEditor(slug) {
    Object.assign(botEditor, { slug: slug, saved: null, draft: null, detail: null, refused: null, saving: false });
    const seq = ++botEditor.seq;
    const body = byId("bot-editor-body");
    clearNode(body);
    body.appendChild(el("div", "empty-state", t("teamLoading")));
    showEditorError("");
    renderEditorBar();
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug));
    if (seq !== botEditor.seq) return false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { clearNode(body); showEditorError(extractErrMsg(res.data, res.status)); return false; }
    const d = res.data;
    botEditor.detail = d;
    botEditor.saved = {
      name: safeStr(d.bot.name),
      // Changing it replaces both languages of a starter text.
      description: botDescription(d.bot),
      avatar: d.bot.avatar || null,
      soul: safeStr(d.soul),
      mode: safeStr(d.bot.execution_mode) || "auto",
      access_mode: d.bot.access_mode,
      tools_allow: d.tools_allow || null,
      skills_allow: d.skills_allow || null,
      skills_dirs: d.skills_dirs || null,
      allow_mcp_in_readonly: Boolean(d.allow_mcp_in_readonly)
    };
    if (d.folders) {
      botEditor.saved.coding_workspace = safeStr(d.folders.coding_workspace);
      botEditor.saved.workspace = safeStr(d.folders.workspace);
    }
    botEditor.draft = cloneJson(botEditor.saved);
    return true;
  }

  function focusEditorField(key) {
    const target = byId("bot-editor-body").querySelector("[data-action='bot-edit:" + key + "']");
    if (!target) return false;
    target.focus();
    target.scrollIntoView({ block: "center" });
    return true;
  }

  /* The two folders, for the owner at the computer with JeoBts. Elsewhere the server leaves them out. */
  function buildFolderFields(body) {
    const folders = botEditor.detail.folders;
    if (!folders) return;
    const d = botEditor.draft;
    const fromChat = folders.gap === "none" && d.workspace === botEditor.saved.workspace;
    const add = function (key, label, hint, placeholder) {
      const input = makeText("bot-edit:" + key, d[key], 1024, placeholder, function (value) {
        botEditor.refused = null;
        editBot(key, value);
      });
      input.classList.add("mono-input");
      input.spellcheck = false;
      input.setAttribute("autocapitalize", "off");
      input.readOnly = folders.locked;
      const field = makeField(t(label), input, hint);
      const refused = botEditor.refused;
      const stored = d[key] === botEditor.saved[key] ? folders.problems[key] : null;
      if (refused && refused.field === key) markField(field, input, refused.text);
      else if (stored) markField(field, input, t("botEditFolder_" + (stored === "missing" ? "gone" : stored)));
      body.appendChild(field);
    };
    const codeHint = d.access_mode === "readonly" ? "botEditCodeFolderLater" : (fromChat && !d.coding_workspace.trim() ? "botEditCodeFolderNeeded" : "botEditCodeFolderHint");
    add("coding_workspace", "botEditCodeFolder", folders.locked ? tf("botEditFolderLocked", { slug: botEditor.slug }) : t(codeHint), "~/projects/my-app");
    add("workspace", "botEditFolder", t("botEditFolderHint"), "");
  }

  function editBot(key, value, rebuild) {
    botEditor.draft[key] = value;
    if (rebuild) rebuildBotEditor();
    renderEditorBar();
  }

  /* Leaving a word field adds the word. The button pressed to leave it must stay until the click. */
  function rebuildBotEditor() {
    if (!botEditor.draft) return;
    if (botEditor.pressed) window.setTimeout(rebuildBotEditor, 50);
    else buildBotEditor();
  }

  function showEditorError(text) {
    const box = byId("bot-editor-error");
    box.textContent = text;
    box.hidden = !text;
    // It stands below the fields, right above the bar with the button that was pressed.
    if (text) box.scrollIntoView({ block: "nearest" });
  }

  function buildBotEditor() {
    const body = byId("bot-editor-body");
    const restoreFocus = captureActionFocus(body);
    const top = dom.popupBody.scrollTop;
    const d = botEditor.draft;
    const act = "bot-edit:";
    clearNode(body);
    if (!state.isOwner) body.appendChild(el("div", "alert-banner is-warn", t("hostOwnerOnly")));
    const pair = el("div", "form-grid-2");
    pair.appendChild(makeField(t("botEditName"), makeText(act + "name", d.name, 64, "", function (v) { editBot("name", v); })));
    pair.appendChild(makeField(t("botEditDesc"), makeText(act + "description", d.description, 500, "", function (v) { editBot("description", v); })));
    body.appendChild(pair);

    const faces = el("fieldset", "team-faces-pick");
    faces.appendChild(el("legend", "compact-label", t("botEditAvatar")));
    [null].concat(AVATAR_IDS).forEach(function (id) {
      const label = el("label", "team-face" + (d.avatar === id ? " is-chosen" : ""));
      const radio = el("input", "sr-only");
      radio.type = "radio";
      radio.name = "bot-edit-avatar";
      radio.checked = d.avatar === id;
      radio.setAttribute("data-action", act + "avatar:" + (id || "none"));
      radio.setAttribute("aria-label", id || t("botEditNoAvatar"));
      radio.addEventListener("change", function () { editBot("avatar", id, true); });
      label.appendChild(radio);
      label.appendChild(makeAvatar(id, id ? botMonogram(id) : botMonogram(d.name || botEditor.slug), id || botEditor.slug, "is-xl"));
      label.appendChild(el("span", "team-face-name", id || t("botEditNoAvatar")));
      faces.appendChild(label);
    });
    body.appendChild(faces);

    const soul = makeText(act + "soul", d.soul, 100000, "", function (v) { editBot("soul", v); }, 8);
    soul.readOnly = !botEditor.detail.soul_editable;
    soul.classList.add("team-soul");
    body.appendChild(makeField(t("botEditSoul"), soul, t(soul.readOnly ? "botEditSoulLocked" : "botEditSoulHint")));

    const mode = makeSelect(act + "mode", [["auto", t("botEditModeAuto")]], "auto", function (v) { editBot("mode", v); });
    copyModeOptions(mode, d.mode);
    body.appendChild(makeField(t("botEditMode"), mode, t("botEditModeLater")));

    const folders = botEditor.detail.folders;
    if (botEditor.forCode && folders) {
      const missing = missingForCode(botEditor.saved.access_mode === "readonly", folders.gap);
      if (missing) body.appendChild(el("div", "alert-banner is-info", tf("botEditNeed_" + missing, { bot: botName(botEditor.slug) })));
    }
    const was = botEditor.saved.access_mode;
    const levels = ["readonly", "worktree-write"].concat(was === "full" ? ["full"] : []);
    const access = makeSelect(act + "access_mode", levels.map(function (v) {
      return [v, t("botEditAccess_" + v.replace("-", "_"))];
    }), d.access_mode, function (v) { editBot("access_mode", v, true); });
    const raised = was === "readonly" && d.access_mode !== "readonly";
    body.appendChild(makeField(t("botEditAccess"), access, raised ? t("botEditAccessUp") : (was === "full" ? "" : tf("botEditAccessFull", { slug: botEditor.slug }))));
    buildFolderFields(body);
    if (d.access_mode === "readonly") {
      body.appendChild(makeSwitch(act + "mcp", t("botEditMcp"), t("botEditMcpHint"), d.allow_mcp_in_readonly, function (on) { editBot("allow_mcp_in_readonly", on); }));
    }
    buildAllowList(body, "tools_allow", "botEditTools", "botEditToolAdd", botEditor.detail.tools_known, t("botEditToolsHint"));
    buildAllowList(body, "skills_allow", "botEditSkills", "botEditSkillAdd", botEditor.detail.skills_known);
    if (botEditor.saved.skills_dirs) {
      const box = el("div", "team-field");
      box.appendChild(el("span", "compact-label", t("botEditFolders")));
      if (d.skills_dirs) {
        d.skills_dirs.forEach(function (dir) { box.appendChild(el("span", "mono-cell", dir)); });
        box.appendChild(makeButton(act + "dirs", "btn-ghost btn-xs team-inline-btn", t("botEditFoldersClear"), function () { editBot("skills_dirs", null, true); }));
      } else box.appendChild(el("span", "form-hint", t("botEditFoldersCleared")));
      body.appendChild(box);
    }
    if (!state.isOwner) body.querySelectorAll("input, textarea, select, button").forEach(function (c) { c.disabled = true; });
    dom.popupBody.scrollTop = top;
    restoreFocus();
    renderEditorBar();
  }

  /* The choices of the composer's model menu, without the ones that belong to an open session. */
  function copyModeOptions(select, current) {
    const seen = ["auto"];
    dom.modeSelect.querySelectorAll("optgroup").forEach(function (group) {
      if (group.label === t("groupCurrent")) return;
      select.appendChild(group.cloneNode(true));
      for (let i = 0; i < group.children.length; i += 1) seen.push(group.children[i].value);
    });
    if (seen.indexOf(current) < 0) {
      const own = el("option", "", current);
      own.value = current;
      select.insertBefore(own, select.children[1] || null);
    }
    select.value = current;
  }

  /* `null` follows the default, a list allows only its entries, an empty list allows none. */
  function buildAllowList(body, key, title, addLabel, known, hint) {
    const list = botEditor.draft[key];
    const box = el("div", "team-field");
    const kind = list === null ? "inherit" : (list.length === 0 && !teamUi.open.has("only:" + key) ? "none" : "only");
    const select = makeSelect("bot-edit:" + key, [["inherit", t("botEditInherit")], ["only", t("botEditOnly")], ["none", t("botEditNone")]], kind, function (v) {
      if (v === "only") teamUi.open.add("only:" + key);
      else teamUi.open.delete("only:" + key);
      editBot(key, v === "inherit" ? null : (v === "none" ? [] : (botEditor.saved[key] || known || []).slice()), true);
    });
    box.appendChild(makeField(t(title), select, hint));
    if (kind === "only") {
      box.appendChild(makeChips("bot-edit:" + key + ":word", t(title), list, 64, t(addLabel), function (next) { editBot(key, next, true); }));
    }
    body.appendChild(box);
  }

  function renderEditorBar() {
    renderPopupFoot();
    byId("bot-editor-text").textContent = t("teamUnsaved");
    const discard = byId("bot-editor-cancel");
    discard.textContent = t("teamDiscard");
    discard.disabled = botEditor.saving;
    const save = byId("bot-editor-save");
    save.textContent = botEditor.saving ? t("teamSaving") : t("teamSave");
    save.disabled = botEditor.saving || !state.isOwner || !isBotEditorDirty() || !botEditor.draft.name.trim();
  }

  function discardBotEdits() {
    if (!botEditor.saved) return;
    botEditor.draft = cloneJson(botEditor.saved);
    botEditor.refused = null;
    showEditorError("");
    buildBotEditor();
  }

  /* The session ended: nothing of it stays. */
  function dropBotEdits() {
    botEditor.kept.clear();
    Object.assign(botEditor, { slug: "", saved: null, draft: null, detail: null, refused: null, saving: false, seq: botEditor.seq + 1 });
    clearNode(byId("bot-editor-body"));
  }

  async function saveBotEditor() {
    if (botEditor.saving || !isBotEditorDirty()) return;
    const slug = botEditor.slug;
    const patch = {};
    Object.keys(botEditor.draft).forEach(function (key) {
      if (stableJson(botEditor.draft[key]) !== stableJson(botEditor.saved[key])) patch[key] = botEditor.draft[key];
    });
    if (typeof patch.name === "string") patch.name = patch.name.trim();
    botEditor.saving = true;
    showEditorError("");
    renderEditorBar();
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/config", { method: "POST", body: patch });
    botEditor.saving = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    // It was left while saving. The edits wait there, and the owner still hears about it.
    if (!res.ok && !isPage("botedit")) showToast(extractErrMsg(res.data, res.status), "error");
    if (!res.ok) {
      const field = safeStr(res.data && res.data.field);
      if (field && field in botEditor.draft) {
        const key = "botEditFolder_" + res.data.reason;
        botEditor.refused = { field: field, text: TEAM_I18N.en[key] ? t(key) : extractErrMsg(res.data, res.status) };
        buildBotEditor();
        focusEditorField(field);
      } else showEditorError(extractErrMsg(res.data, res.status));
      renderEditorBar();
      return;
    }
    if (res.data.bot) {
      state.bots = state.bots.map(function (b) { return b.slug === slug ? res.data.bot : b; });
    }
    state.modeSelectSig = "";
    syncSelectors();
    Object.assign(botEditor, { slug: "", saved: null, draft: null, detail: null });
    if (isPage("botedit")) backPopup();
    showToast(t("botEditSaved"), "success");
    renderAll(false);
    if ("mode" in patch) checkChannelsOf(slug);
    loadTeam(true);
  }

  PAGES.botedit = {
    size: "page", node: "bot-editor", foot: "bot-editor-bar", marks: [],
    title: function (slug) { return tf("pageBotEdit", { bot: botName(slug) }); },
    // Back to the editor of one bot after the editor of another one was open.
    draw: function (slug) { if (botEditor.slug !== slug) openBotEditor(slug); },
    dirty: isBotEditorDirty,
    drop: discardBotEdits
  };

  function bindBotEditor() {
    byId("bot-editor-body").addEventListener("pointerdown", function (e) { botEditor.pressed = e.button === 0 && Boolean(e.target.closest("button")); });
    // The click comes right after the release, so the parts are rebuilt behind it.
    ["pointerup", "pointercancel"].forEach(function (name) {
      document.addEventListener(name, function () { window.setTimeout(function () { botEditor.pressed = false; }, 0); }, true);
    });
    byId("bot-editor-form").addEventListener("submit", function (e) { e.preventDefault(); saveBotEditor(); });
    byId("bot-editor-cancel").addEventListener("click", function () {
      discardBotEdits();
      dom.popupTitle.focus({ preventScroll: true });
    });
  }
  /* ===== Team: end ===== */
