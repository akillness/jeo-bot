  /* --- Bot editor: page "botedit" --- */
  // `forCode`: opened to let the bot change files. `refused`: the field the server did not take.
  // `kept`: edits of other bots that were left with Back and not saved, by slug. They have the same
  // fields as this one, so an answer that comes late finds its place there.
  // `seen`: how the list of bots had this one when the server was asked for it. `notice`: it was changed elsewhere.
  // `gone`: it was removed.
  const botEditor = {
    slug: "", saved: null, draft: null, detail: null, forCode: false, refused: null, saving: false, pressed: false, seq: 0, seen: "", notice: "", gone: false, kept: new Map()
  };
  const BOT_LABELS = {
    name: "botEditName", description: "botEditDesc", avatar: "botEditAvatar", soul: "botEditSoul", mode: "botEditMode",
    access_mode: "botEditAccess", coding_workspace: "botEditCodeFolder", workspace: "botEditFolder", allow_mcp_in_readonly: "botEditMcp",
    tools_allow: "botEditTools", skills_allow: "botEditSkills", skills_dirs: "botEditFolders"
  };

  function isBotEditorDirty() {
    return Boolean(botEditor.draft) && !botEditor.gone && stableJson(botEditor.draft) !== stableJson(botEditor.saved);
  }

  function hasBotEdits(slug) {
    return state.isOwner && (botEditor.slug === slug ? isBotEditorDirty() : botEditor.kept.has(slug));
  }

  /* Edits of a bot that was removed meanwhile are not worth a question. */
  function isAnyBotDirty() {
    return state.bots.some(function (bot) { return hasBotEdits(bot.slug); });
  }

  async function openBotEditor(slug, focusField, forCode) {
    // A paired device that signed in here later does not see what the owner did not save.
    if (!state.isOwner) dropBotEdits(true);
    const waits = keepBotEdits(slug);
    botEditor.forCode = Boolean(forCode);
    openPopup("botedit", slug);
    if (waits) refreshBotEditor();
    else if (!(await loadBotEditor(slug))) return;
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
      const { saved, draft, detail, refused, saving } = botEditor;
      botEditor.kept.set(botEditor.slug, { saved, draft, detail, refused, saving });
    }
    const waits = botEditor.kept.get(slug) || null;
    botEditor.kept.delete(slug);
    Object.assign(botEditor, { slug: slug, saved: null, draft: null, detail: null, refused: null, saving: false, notice: "", gone: false, seen: listedBot(slug), seq: botEditor.seq + 1 }, waits);
    showEditorError("");
    return Boolean(waits);
  }

  async function loadBotEditor(slug) {
    Object.assign(botEditor, { slug: slug, saved: null, draft: null, detail: null, refused: null, saving: false, notice: "", gone: false, seen: listedBot(slug) });
    const seq = ++botEditor.seq;
    const body = byId("bot-editor-body");
    clearNode(body);
    body.appendChild(el("div", "empty-state", t("teamLoading")));
    showEditorError("");
    renderEditorBar();
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug));
    if (seq !== botEditor.seq) return false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) {
      clearNode(body);
      const why = el("p", "msg-error", extractErrMsg(res.data, res.status));
      why.setAttribute("role", "alert");
      body.appendChild(why);
      body.appendChild(makeButton("bot-edit-retry", "btn-ghost btn-sm team-inline-btn", t("teamRetry"), function () { openBotEditor(slug, "name"); }));
      return false;
    }
    botEditor.detail = res.data;
    botEditor.saved = botFields(res.data);
    botEditor.draft = cloneJson(botEditor.saved);
    return true;
  }

  /* The fields of the page, as the server has them. */
  function botFields(d) {
    const fields = {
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
      fields.coding_workspace = safeStr(d.folders.coding_workspace);
      fields.workspace = safeStr(d.folders.workspace);
    }
    return fields;
  }

  /* --- Changed elsewhere, as at the command line, while the page is open or edits wait --- */
  function listedBot(slug) {
    const bot = state.bots.find(function (b) { return b.slug === slug; });
    return bot ? stableJson([bot.updated_at, bot.name, bot.description, bot.avatar, bot.access_mode, bot.execution_mode]) : "";
  }

  function followBot() {
    const now = listedBot(botEditor.slug);
    if (!botEditor.saved || botEditor.saving || now === botEditor.seen) return;
    if (!now) {
      // Nothing can be saved any more. What was typed stays there to copy, and nobody is asked about it.
      Object.assign(botEditor, { gone: true, seen: "" });
      showEditorError(t("botEditRemoved"));
      renderEditorBar();
      return;
    }
    // A field that is being filled in stays as it is. The page looks again when the owner has left it.
    if (isTeamHeld(byId("bot-editor-body"))) state.dirty.page = true;
    else refreshBotEditor();
  }

  async function refreshBotEditor() {
    const slug = botEditor.slug;
    const seq = ++botEditor.seq;
    botEditor.seen = listedBot(slug);
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug));
    if (seq !== botEditor.seq || !botEditor.saved) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) return;
    if (botEditor.saving || isTeamHeld(byId("bot-editor-body"))) {
      botEditor.seen = "";
      state.dirty.page = true;
      return;
    }
    takeBotConfig(res.data);
  }

  /* The fields follow. What the owner changed here and did not save stays on top of it. */
  function takeBotConfig(d) {
    const now = botFields(d);
    const before = botEditor.detail;
    // The half of a starter text changes with the language of the page. That is no news.
    const same = [botEditor.saved, botFields(before)].some(function (fields) { return stableJson(fields) === stableJson(now); });
    const edited = isBotEditorDirty();
    const clashes = [];
    if (botEditor.gone) showEditorError("");
    botEditor.gone = false;
    botEditor.detail = d;
    botEditor.draft = cloneJson(mergeTeam(botEditor.saved, botEditor.draft, now, "", clashes));
    botEditor.saved = now;
    if (!same) {
      const names = clashes.map(function (key) { return t(BOT_LABELS[key]); });
      botEditor.notice = t(edited ? "botEditMerged" : "botEditChanged") + (names.length > 0 ? " " + tf("teamClash", { list: names.join(", ") }) : "");
      if (isPage("botedit")) tellNotice(botEditor.notice);
    }
    if (!same || stableJson(d.folders) !== stableJson(before.folders)) buildBotEditor();
  }

  function focusEditorField(key) {
    const target = byId("bot-editor-body").querySelector("[data-action='bot-edit:" + key + "']");
    if (!target) return false;
    target.focus();
    target.scrollIntoView({ block: "center" });
    return true;
  }

  /* A command in a text breaks only between its words, and is copied as one line. */
  function keepCommand(field) {
    const line = Array.from(field.querySelectorAll(".form-hint")).find(function (hint) { return hint.textContent.indexOf("jbs ") >= 0; });
    if (!line) return;
    const at = line.textContent.indexOf("jbs ");
    const code = el("code", "bot-edit-command");
    line.textContent.slice(at).split(" ").forEach(function (word, n) {
      if (n > 0) code.appendChild(document.createTextNode(" "));
      code.appendChild(el("span", "", word));
    });
    line.textContent = line.textContent.slice(0, at);
    line.appendChild(code);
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
      if (folders.locked) keepCommand(field);
      const refused = botEditor.refused;
      const stored = d[key] === botEditor.saved[key] ? folders.problems[key] : null;
      if (refused && refused.field === key) markField(field, input, refused.text);
      else if (stored) markField(field, input, t("botEditFolder_" + (stored === "missing" ? "gone" : stored)));
      body.appendChild(field);
    };
    const codeHint = d.access_mode === "readonly" ? "botEditCodeFolderLater" : (fromChat && !d.coding_workspace.trim() ? "botEditCodeFolderNeeded" : "botEditCodeFolderHint");
    add("coding_workspace", "botEditCodeFolder", folders.locked ? ["botEditFolderLocked", { slug: botEditor.slug }] : codeHint, "~/projects/my-app");
    add("workspace", "botEditFolder", "botEditFolderHint", "");
  }

  function editBot(key, value, rebuild) {
    botEditor.draft[key] = value;
    // The focus goes on to the next control first, see editTeam().
    if (rebuild === "left") window.setTimeout(rebuildBotEditor, 0);
    else if (rebuild) rebuildBotEditor();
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
    if (botEditor.notice) body.appendChild(el("div", "alert-banner is-warn", botEditor.notice));
    if (state.isOwner && typeof openWorkspacePanel === "function") {
      const wsBar = el("div", "team-inline-actions");
      const wsLabel = state.lang === "ko" ? "워크스페이스 탐색기 (파일 · Diff · PR · Orca)" : "Workspace Inspector (Files · Diff · PR · Orca)";
      wsBar.appendChild(makeButton("bot-edit:workspace-inspector", "btn-ghost btn-sm team-inline-btn", wsLabel, function () {
        openWorkspacePanel(botEditor.slug, "info");
      }));
      body.appendChild(wsBar);
    }
    body.appendChild(makeField(t("botEditName"), makeText(act + "name", d.name, 64, "", function (v) { editBot("name", v); })));
    body.appendChild(makeField(t("botEditDesc"), makeText(act + "description", d.description, 500, "", function (v) { editBot("description", v); })));

    const faces = el("fieldset", "team-faces-pick");
    faces.appendChild(el("legend", "compact-label", t("botEditAvatar")));
    [null].concat(AVATAR_IDS).forEach(function (id) {
      const label = el("label", "team-face" + (d.avatar === id ? " is-chosen" : ""));
      label.title = id || t("botEditNoAvatar");
      const radio = el("input", "sr-only");
      radio.type = "radio";
      radio.name = "bot-edit-avatar";
      radio.checked = d.avatar === id;
      radio.setAttribute("data-action", act + "avatar:" + (id || "none"));
      radio.setAttribute("aria-label", id || t("botEditNoAvatar"));
      radio.addEventListener("change", function () { editBot("avatar", id, true); });
      label.appendChild(radio);
      label.appendChild(makeAvatar(id, id ? botMonogram(id) : botMonogram(d.name || botEditor.slug), id || botEditor.slug, "is-xl"));
      faces.appendChild(label);
    });
    body.appendChild(faces);

    const soul = makeText(act + "soul", d.soul, 100000, "", function (v) { editBot("soul", v); }, 8);
    const locked = !botEditor.detail.soul_editable;
    soul.readOnly = locked || !state.isOwner;
    soul.classList.add("team-soul");
    body.appendChild(makeField(t("botEditSoul"), soul, locked ? "botEditSoulLocked" : "botEditSoulHint"));

    body.appendChild(makeField(t("botEditMode"), makeModeSelect(d.mode), "botEditModeLater"));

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
    const field = makeField(t("botEditAccess"), access, ["botEditAccessFull", { slug: botEditor.slug }]);
    if (was === "readonly" && d.access_mode !== "readonly") {
      const command = access.getAttribute("aria-describedby");
      field.insertBefore(explain(access, t("botEditAccess"), "botEditAccessUp"), access.nextSibling);
      access.setAttribute("aria-describedby", access.getAttribute("aria-describedby") + " " + command);
    }
    keepCommand(field);
    body.appendChild(field);
    buildFolderFields(body);
    if (d.access_mode === "readonly") {
      body.appendChild(makeSwitch(act + "mcp", t("botEditMcp"), "botEditMcpHint", d.allow_mcp_in_readonly, function (on) { editBot("allow_mcp_in_readonly", on); }));
    }
    buildAllowList(body, "tools_allow", "botEditTools", "botEditToolAdd", botEditor.detail.tools_known, "botEditToolsHint");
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
    dom.popupBody.scrollTop = top;
    restoreFocus();
    renderEditorBar();
  }

  /* The AIs that can answer in a chat. What the bot has stands there too when its AI is not connected
     any more, or when it was typed somewhere else. */
  function makeModeSelect(current) {
    const saved = safeStr(botEditor.saved.mode);
    // There are two words for it on the server, and one name.
    const first = [[isAutoMode(saved) ? saved : "auto", t("botEditModeAuto")]];
    const groups = modeGroups(false);
    const offered = first.concat.apply(first, groups.map(function (group) { return group.options; }));
    if (!offered.some(function (option) { return option[0] === current; })) first.push([current, modeName(current)]);
    const select = makeSelect("bot-edit:mode", first, current, function (v) { editBot("mode", v); });
    groups.forEach(function (group) {
      const box = el("optgroup");
      box.setAttribute("label", group.label);
      addOptions(box, group.options);
      select.appendChild(box);
    });
    select.value = current;
    return select;
  }

  /* An AI that was found or signed in later. Never under the finger: an open list would close. */
  function followModes() {
    const select = byId("bot-editor-body").querySelector("[data-action='bot-edit:mode']");
    if (!select) return;
    const fresh = makeModeSelect(botEditor.draft.mode);
    const names = function (list) { return stableJson(Array.from(list.options, function (option) { return [option.value, option.textContent]; })); };
    if (names(select) === names(fresh)) return;
    if (document.activeElement === select || state.pressedTarget === select) { state.dirty.page = true; return; }
    clearNode(select);
    while (fresh.firstChild) select.appendChild(fresh.firstChild);
    select.value = botEditor.draft.mode;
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
      box.appendChild(makeChips("bot-edit:" + key + ":word", t(title), list, 64, t(addLabel), function (next, left) { editBot(key, next, left || true); }));
    }
    body.appendChild(box);
  }

  function renderEditorBar() {
    renderPopupFoot();
    const nameless = Boolean(botEditor.draft) && !botEditor.draft.name.trim();
    const text = byId("bot-editor-text");
    const words = t(nameless ? "botEditNoName" : "teamUnsaved");
    if (text.textContent !== words) text.textContent = words;
    text.classList.toggle("is-problem", nameless);
    const discard = byId("bot-editor-cancel");
    discard.textContent = t("teamDiscard");
    discard.disabled = botEditor.saving;
    const save = byId("bot-editor-save");
    save.textContent = botEditor.saving ? t("teamSaving") : t("teamSave");
    save.disabled = botEditor.saving || !state.isOwner || !isBotEditorDirty() || nameless;
  }

  function discardBotEdits() {
    if (!botEditor.saved) return;
    botEditor.draft = cloneJson(botEditor.saved);
    botEditor.refused = null;
    botEditor.notice = "";
    showEditorError("");
    buildBotEditor();
  }

  /* The page is closed because the session ended. That happens when JeoBts starts again, too, so edits
     wait at their bot as after Back. `forget`: the owner signed out, and nothing stays. */
  function dropBotEdits(forget) {
    keepBotEdits("");
    if (forget) botEditor.kept.clear();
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
    const sent = cloneJson(botEditor.draft);
    botEditor.saving = true;
    showEditorError("");
    renderEditorBar();
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/config", { method: "POST", body: patch });
    // Meanwhile the owner may have gone on to another bot, or signed out.
    const found = botEditor.slug === slug ? botEditor : botEditor.kept.get(slug);
    const edits = found && found.draft ? found : null;
    const shown = edits === botEditor && isPage("botedit");
    if (edits) edits.saving = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!state.authenticated) return;
    if (!res.ok) { showSaveError(slug, edits, shown, res); return; }
    const was = findBot(slug);
    // It may change files now. That is not on by itself, so the message says where.
    const opened = Boolean(was && res.data.bot) && was.access_mode === "readonly" && res.data.bot.access_mode !== "readonly";
    if (res.data.bot) {
      state.bots = state.bots.map(function (b) { return b.slug === slug ? res.data.bot : b; });
    }
    state.modeSelectSig = "";
    syncSelectors();
    if (edits && [stableJson(sent), stableJson(edits.saved)].indexOf(stableJson(edits.draft)) < 0) {
      // Edited further while it was saved: only the rest is unsaved now.
      edits.saved = sent;
      if (edits === botEditor) botEditor.seen = listedBot(slug);
      if (edits.detail.folders) Object.keys(patch).forEach(function (key) { delete edits.detail.folders.problems[key]; });
      if (shown) renderEditorBar();
    } else {
      if (edits === botEditor) Object.assign(botEditor, { slug: "", saved: null, draft: null, detail: null });
      else botEditor.kept.delete(slug);
      // To where the owner wanted to go, if that was asked meanwhile.
      if (shown) (popup.asked || backPopup)();
    }
    showToast(opened ? tf("botEditSavedFiles", { name: t("plusFiles") }) : t("botEditSaved"), "success");
    renderAll(false);
    if ("mode" in patch) checkChannelsOf(slug);
    loadTeam(true);
  }

  /* The edits of `slug` were not taken. They may wait behind another page or another bot. */
  function showSaveError(slug, edits, shown, res) {
    const text = res.status === 404 ? t("botEditRemoved") : extractErrMsg(res.data, res.status);
    const field = safeStr(res.data && res.data.field);
    if (edits && field in edits.draft) {
      const key = "botEditFolder_" + res.data.reason;
      edits.refused = { field: field, text: TEAM_I18N.en[key] ? t(key) : text };
    }
    if (!shown) {
      showToast(botName(slug) + ": " + text, "error");
      return;
    }
    if (field in edits.draft) {
      buildBotEditor();
      focusEditorField(field);
    } else showEditorError(text);
    renderEditorBar();
  }

  PAGES.botedit = {
    size: "page", node: "bot-editor", foot: "bot-editor-bar", marks: ["sidebar"],
    // The long text can only be scrolled while its field is on. It is read-only there.
    looks: /^bot-edit:soul$/,
    title: function (slug) { return tf(state.isOwner ? "pageBotEdit" : "pageBotLook", { bot: botName(slug) }); },
    draw: function (slug) {
      // It was saved, and the way back is not finished yet.
      if (popup.target !== null) return;
      // Back to the editor of one bot after the editor of another one was open.
      if (botEditor.slug !== slug) { openBotEditor(slug); return; }
      followBot();
      followModes();
    },
    dirty: function (slug) { return slug === undefined ? isBotEditorDirty() : hasBotEdits(slug); },
    drop: discardBotEdits
  };

  function bindBotEditor() {
    byId("bot-editor-text").setAttribute("role", "status");
    byId("bot-editor-body").addEventListener("pointerdown", function (e) { botEditor.pressed = e.button === 0 && Boolean(e.target.closest("button")); });
    // The click comes right after the release, so the parts are rebuilt behind it.
    ["pointerup", "pointercancel"].forEach(function (name) {
      document.addEventListener(name, function () { window.setTimeout(function () { botEditor.pressed = false; }, 0); }, true);
    });
    // A change from elsewhere waited until this field was left.
    byId("bot-editor-body").addEventListener("focusout", function (e) { if (isEditableElement(e.target)) flushHeldCards(); });
    byId("bot-editor-form").addEventListener("submit", function (e) { e.preventDefault(); saveBotEditor(); });
    byId("bot-editor-cancel").addEventListener("click", function () {
      discardBotEdits();
      dom.popupTitle.focus({ preventScroll: true });
    });
  }
  /* ===== Team: end ===== */
