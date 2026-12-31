  /* Tasks & Queue View */
  function renderTasksKpiBar() {
    const c = state.counts;
    const total = c.queued + c.running + c.needs_confirm + c.done + c.failed + c.cancelled;
    const botCount = getSortedTasks().filter(function (task) { return task.bot_slug === state.selectedBot; }).length;
    dom.taskTotalPill.textContent = String(total);

    const specs = [
      ["all", t("filterAll"), total, ""],
      ["needs_confirm", t("filterNeedsConfirm"), c.needs_confirm, "is-confirm"],
      ["running", t("filterRunning"), c.running, "is-running"],
      ["queued", t("filterQueued"), c.queued, ""],
      ["done", t("filterDone"), c.done, "is-done"],
      ["failed", t("filterFailed"), c.failed, "is-failed"],
      ["cancelled", t("filterCancelled"), c.cancelled, ""],
      ["bot", t("filterBot"), botCount, ""]
    ];
    reconcileChildren(dom.tasksKpiBar, specs, function (sp) { return sp[0]; }, function (sp) {
      return JSON.stringify([sp, state.filter === sp[0]]);
    }, function (sp) {
      const active = state.filter === sp[0];
      const btn = el("button", "kpi-filter-btn" + (sp[3] ? " " + sp[3] : "") + (sp[2] > 0 ? " is-nonzero" : "") + (active ? " is-active" : ""));
      btn.type = "button";
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", active ? "true" : "false");
      btn.setAttribute("data-action", "task-filter:" + sp[0]);
      btn.appendChild(el("span", "kpi-filter-label", sp[1]));
      btn.appendChild(el("span", "kpi-filter-val", String(sp[2])));
      btn.addEventListener("click", function () { state.filter = sp[0]; renderTaskList(); });
      return btn;
    });
  }

  function matchesFilter(task) {
    if (state.filter === "needs_confirm") return task.state === "needs_confirm";
    if (state.filter === "running") return task.state === "running";
    if (state.filter === "queued") return task.state === "queued";
    if (state.filter === "done") return task.state === "done";
    if (state.filter === "failed") return task.state === "failed";
    if (state.filter === "cancelled") return task.state === "cancelled";
    if (state.filter === "bot") return task.bot_slug === state.selectedBot;
    return true;
  }

  function matchesSearch(task) {
    const q = state.searchQuery.trim().toLowerCase();
    if (!q) return true;
    const hay = [
      "#" + task.id,
      safeStr(task.bot_slug),
      "@" + safeStr(task.bot_slug),
      safeStr(task.title),
      taskTitle(task),
      safeStr(task.prompt),
      safeStr(task.provider),
      safeStr(task.model),
      safeStr(task.state)
    ].join(" ").toLowerCase();
    return hay.indexOf(q) >= 0;
  }

  /* What a row shows, as texts. Only a row that shows something else now is built again: the list keeps
     its place while the live data comes in, and a click on it is never lost. */
  function taskRowTexts(task) {
    const time = formatTimestamp(task.updated_at || task.created_at, false);
    const title = truncate(taskTitle(task) || task.prompt || t("untitledTask"), 120);
    return { title: title, route: truncate(routeBadgeText(task), 38), thinking: thinkingBadgeText(task), took: formatLatency(task.latency_ms), time: time };
  }

  function taskRowSig(task) {
    const bot = findBot(task.bot_slug) || {};
    return JSON.stringify([
      state.lang, taskRowTexts(task), task.state, task.dry_run, task.parent_task_id, task.fallback_count, task.bot_slug, bot.avatar, bot.name,
      state.pendingCancel.has(task.id)
    ]);
  }

  function buildTaskRow(task) {
    const texts = taskRowTexts(task);
    const row = el("div", "task-row");
    row.setAttribute("role", "listitem");
    if (task.state === "needs_confirm") row.classList.add("is-needs-confirm");
    else if (task.state === "running") row.classList.add("is-running");
    else if (task.state === "failed") row.classList.add("is-failed");

    const main = el("div", "task-row-main");
    const top = el("div", "task-row-top");
    top.appendChild(el("span", "task-id", "#" + task.id));
    top.appendChild(makeStatusPill(task.state));
    top.appendChild(makeBotAvatar(safeStr(task.bot_slug), "is-sm"));
    top.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) top.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    if (task.parent_task_id) top.appendChild(el("span", "meta-pill", "↳ #" + task.parent_task_id));
    main.appendChild(top);

    main.appendChild(el("div", "task-row-title", texts.title));

    const meta = el("div", "task-row-meta");
    if (texts.route) meta.appendChild(el("span", "meta-pill", texts.route));
    if (texts.thinking) meta.appendChild(el("span", "meta-pill is-thinking", texts.thinking));
    if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
      meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
    }
    if (texts.took) meta.appendChild(el("span", "meta-pill is-latency", texts.took));
    meta.appendChild(el("span", "task-time", texts.time));
    main.appendChild(meta);
    row.appendChild(main);

    const side = el("div", "task-row-side");
    const inspectBtn = makeButton("task-detail:" + task.id, "btn-ghost btn-sm", t("viewDetail"), function () { openInspector(task.id, inspectBtn); });
    side.appendChild(inspectBtn);
    if (!isTerminalState(task.state)) {
      const isCancelling = state.pendingCancel.has(task.id);
      side.appendChild(makeButton("task-cancel:" + task.id, "btn-danger btn-sm", t(isCancelling ? "cancelling" : "cancel"), function () { cancelTask(task.id); }, isCancelling));
    }
    row.appendChild(side);
    return row;
  }

  function renderTaskRowsOnly(allSorted) {
    const sorted = Array.isArray(allSorted) ? allSorted : getSortedTasks();
    const filtered = sorted.filter(function (task) { return matchesFilter(task) && matchesSearch(task); });
    const none = t(state.tasksById.size > 0 ? "emptyTasks" : "emptyTasksNone");
    reconcileChildren(dom.taskList, filtered.length > 0 ? filtered : [null], function (task) {
      return task ? "task:" + task.id : "none";
    }, function (task) {
      return task ? taskRowSig(task) : none;
    }, function (task) {
      return task ? buildTaskRow(task) : el("div", "empty-state", none);
    });
  }

  function renderTaskList() {
    renderTasksKpiBar();
    const allSorted = getSortedTasks();
    const pending = allSorted.filter(function (task) { return task.state === "needs_confirm"; });
    dom.tasksConfirmSection.hidden = pending.length === 0;
    if (pending.length > 0) dom.confirmSectionCount.textContent = String(pending.length);
    syncConfirmCards(dom.tasksConfirmList, pending, false);
    renderTaskRowsOnly(allSorted);
  }

  function addKv(grid, label, value, asButtonHandler) {
    if (value === null || value === undefined || value === "") return;
    const card = el("div", "kv-card");
    card.appendChild(el("span", "kv-label", label));
    if (asButtonHandler) {
      const btn = el("button", "kv-link", safeStr(value));
      btn.type = "button";
      btn.addEventListener("click", asButtonHandler);
      card.appendChild(btn);
    } else {
      card.appendChild(el("span", "kv-value", safeStr(value)));
    }
    grid.appendChild(card);
  }

  function formatPayloadJson(raw) {
    if (raw === null || raw === undefined || raw === "") return "";
    if (typeof raw === "object") {
      try {
        const str = JSON.stringify(raw, null, 2);
        return str === "{}" || str === "[]" ? "" : str;
      } catch (_err) {
        return "";
      }
    }
    const trimmed = safeStr(raw).trim();
    if (!trimmed || trimmed === "{}" || trimmed === "[]" || trimmed === "null") return "";
    try {
      const parsed = JSON.parse(trimmed);
      if (parsed === null || typeof parsed === "undefined") return "";
      const pretty = JSON.stringify(parsed, null, 2);
      return pretty === "{}" || pretty === "[]" ? "" : pretty;
    } catch (_err) {
      return trimmed;
    }
  }

  function renderDetail() {
    const id = state.selectedTaskId;
    if (id === null || !state.tasksById.has(id)) {
      state.lastRenderedDetailTaskId = null;
      dom.inspectorHeaderId.textContent = "";
      dom.detailEmpty.hidden = false;
      dom.detailContent.hidden = true;
      clearNode(dom.detailContent);
      return;
    }
    const preserveScroll = state.lastRenderedDetailTaskId === id;
    const savedScrollTop = preserveScroll ? dom.popupBody.scrollTop : 0;
    const task = state.tasksById.get(id);
    dom.inspectorHeaderId.textContent = "#" + task.id + " · @" + safeStr(task.bot_slug);
    dom.detailEmpty.hidden = true;
    dom.detailContent.hidden = false;
    const restoreFocus = captureActionFocus(dom.detailContent);
    clearNode(dom.detailContent);

    const head = el("div", "detail-head");
    const headMain = el("div", "detail-head-main");
    const badges = el("div", "detail-head-badges");
    badges.appendChild(el("span", "task-id", "#" + task.id));
    badges.appendChild(makeStatusPill(task.state));
    badges.appendChild(makeBotAvatar(safeStr(task.bot_slug), "is-sm"));
    badges.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) badges.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
      badges.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
    }
    headMain.appendChild(badges);
    headMain.appendChild(el("h3", "detail-heading", taskTitle(task) || truncate(task.prompt, 120)));
    head.appendChild(headMain);

    if (!isTerminalState(task.state)) {
      const pending = state.pendingCancel.has(task.id);
      const cancelBtn = el("button", "btn btn-danger btn-sm", pending ? t("cancelling") : t("cancel"));
      cancelBtn.type = "button";
      cancelBtn.setAttribute("data-action", "detail-cancel:" + task.id);
      cancelBtn.disabled = pending;
      cancelBtn.addEventListener("click", function () { cancelTask(task.id); });
      head.appendChild(cancelBtn);
    }
    dom.detailContent.appendChild(head);

    const grid = el("div", "detail-grid");
    addKv(grid, t("fieldMode"), task.mode);
    addKv(grid, t("fieldDryRun"), task.dry_run ? t("yes") : t("no"));
    addKv(grid, t("fieldRoute"), [task.provider, task.model].filter(Boolean).join("/") || "—");
    addKv(grid, t("fieldRouteSummary"), task.route_summary);
    addKv(grid, t("fieldReqThinking"), task.requested_thinking);
    addKv(grid, t("fieldEffThinking"), task.effective_thinking);
    addKv(grid, t("fieldStage"), task.stage ? knownText("taskStep_", task.stage) : "");
    if (typeof task.fallback_count === "number") addKv(grid, t("fieldFallbacks"), String(task.fallback_count));
    const latText = formatLatency(task.latency_ms);
    if (latText) addKv(grid, t("fieldLatency"), latText);
    if (task.parent_task_id !== null && task.parent_task_id !== undefined && task.parent_task_id !== "") {
      const parentId = Number(task.parent_task_id);
      const hasParent = Number.isFinite(parentId) && state.tasksById.has(parentId);
      addKv(grid, t("fieldParent"), "#" + task.parent_task_id, hasParent ? function () { openInspector(parentId); } : null);
    }
    addKv(grid, t("fieldCreated"), formatTimestamp(task.created_at, false));
    if (task.started_at) addKv(grid, t("fieldStarted"), formatTimestamp(task.started_at, false));
    if (task.finished_at) addKv(grid, t("fieldFinished"), formatTimestamp(task.finished_at, false));
    else if (task.updated_at) addKv(grid, t("fieldUpdated"), formatTimestamp(task.updated_at, false));
    dom.detailContent.appendChild(grid);

    if (task.thinking_note) {
      const noteSec = el("div", "detail-section");
      noteSec.appendChild(el("h4", "detail-section-title", t("secThinkingNote")));
      noteSec.appendChild(el("div", "detail-note", safeStr(task.thinking_note)));
      dom.detailContent.appendChild(noteSec);
    }

    if (task.confirm_question || (Array.isArray(task.confirm_options) && task.confirm_options.length > 0)) {
      const cSec = el("div", "detail-section");
      cSec.appendChild(el("h4", "detail-section-title", t("secConfirm")));
      const cBox = el("div", "detail-confirm-box");
      if (task.confirm_question) cBox.appendChild(el("div", "confirm-question", confirmText(task)));
      if (task.state === "needs_confirm" && Array.isArray(task.confirm_options) && task.confirm_options.length > 0) {
        const busy = state.pendingConfirm.has(task.id);
        const choices = el("div", "confirm-choices");
        for (let i = 0; i < task.confirm_options.length; i += 1) {
          const label = safeStr(task.confirm_options[i]);
          const isCancelOpt = task.confirm_options.length >= 2 && i === task.confirm_options.length - 1 && /cancel|취소/i.test(label);
          const btn = el("button", "confirm-choice-btn " + (i === 0 ? "is-primary-choice" : (isCancelOpt ? "is-danger-choice" : "is-neutral-choice")));
          btn.type = "button";
          btn.setAttribute("data-action", "detail-choice:" + task.id + ":" + i);
          btn.disabled = busy;
          btn.appendChild(el("span", "choice-idx", "[" + (i + 1) + "]"));
          btn.appendChild(document.createTextNode(busy ? t("confirming") : confirmChoiceText(label)));
          btn.addEventListener("click", (function (taskId, choiceIndex) {
            return function () { confirmTask(taskId, choiceIndex); };
          })(task.id, i));
          choices.appendChild(btn);
        }
        cBox.appendChild(choices);
      } else if (task.confirm_choice_index !== null && task.confirm_choice_index !== undefined) {
        const idx0 = Number(task.confirm_choice_index);
        const label = task.confirm_choice_label || (Array.isArray(task.confirm_options) ? task.confirm_options[idx0] : "");
        cBox.appendChild(el("div", "msg-body", t("choiceSelected") + ": [" + (idx0 + 1) + "] " + confirmChoiceText(label)));
      }
      cSec.appendChild(cBox);
      dom.detailContent.appendChild(cSec);
    }

    const promptSec = el("div", "detail-section");
    promptSec.appendChild(el("h4", "detail-section-title", t("secPrompt")));
    promptSec.appendChild(el("pre", "code-block is-text", safeStr(task.prompt)));
    dom.detailContent.appendChild(promptSec);

    if (task.result_text) {
      const resSec = el("div", "detail-section");
      resSec.appendChild(el("h4", "detail-section-title", t("secResult")));
      resSec.appendChild(el("pre", "code-block is-text", safeStr(task.result_text)));
      dom.detailContent.appendChild(resSec);
    }
    if (task.error_text) {
      const errSec = el("div", "detail-section");
      errSec.appendChild(el("h4", "detail-section-title", t("secError")));
      errSec.appendChild(el("pre", "code-block is-error", noAiKeys(task.error_text) ? t(noAiKeys(task.error_text)[0]) : safeStr(task.error_text)));
      dom.detailContent.appendChild(errSec);
    }

    const evtSec = el("div", "detail-section");
    evtSec.appendChild(el("h4", "detail-section-title", t("secEvents")));
    const events = state.taskEventsById.get(task.id) || [];
    if (events.length === 0) {
      evtSec.appendChild(el("div", "empty-state", t("detailNoEvents")));
    } else {
      const timeline = el("div", "timeline-list");
      for (let i = 0; i < events.length; i += 1) {
        const evt = events[i];
        const kind = safeStr(evt.event_kind || "event");
        const item = el("div", "timeline-item is-" + kind.replace(/[^a-z0-9_-]/gi, ""));
        const tHead = el("div", "timeline-head");
        const tLeft = el("div", "timeline-head-left");
        tLeft.appendChild(el("span", "timeline-kind", knownText("taskStep_", kind)));
        if (evt.stage) tLeft.appendChild(el("span", "meta-pill", knownText("taskStep_", evt.stage)));
        tHead.appendChild(tLeft);
        tHead.appendChild(el("span", "timeline-time", formatTimestamp(evt.created_at, false)));
        item.appendChild(tHead);
        if (evt.message) item.appendChild(el("div", "timeline-msg", eventText(task, evt)));
        const prettyPayload = formatPayloadJson(evt.payload_json);
        if (prettyPayload) item.appendChild(el("pre", "timeline-payload", prettyPayload));
        timeline.appendChild(item);
      }
      evtSec.appendChild(timeline);
    }
    dom.detailContent.appendChild(evtSec);
    state.lastRenderedDetailTaskId = id;
    dom.popupBody.scrollTop = savedScrollTop;
    restoreFocus();
  }

  PAGES.activity = {
    size: "page", node: "view-tasks", tip: "tipActivity", marks: ["tasks"],
    title: function () { return t("navActivity"); },
    draw: function () { renderTaskList(); }
  };

  /* `arg`: the number of a task. Each task is a page of its own, so Back leads to the one before. */
  PAGES.details = {
    size: "page", node: "pg-details", marks: ["detail"],
    title: function () { return t("pageDetails"); },
    open: function (taskId) { if (taskId !== null && taskId !== undefined) selectTask(taskId); },
    draw: function (taskId) {
      // One page back: the task of that page is shown again.
      if (taskId !== state.selectedTaskId && state.tasksById.has(taskId)) { selectTask(taskId); return; }
      renderDetail();
    }
  };

  function bindActivity() {
    bindRovingTablist(dom.tasksKpiBar);
    const flushSearchQuery = function (val) {
      if (state.searchTimer !== null) {
        window.clearTimeout(state.searchTimer);
        state.searchTimer = null;
      }
      state.searchQuery = val;
      renderTaskRowsOnly();
    };
    const scheduleSearchQuery = function () {
      if (state.searchTimer !== null) window.clearTimeout(state.searchTimer);
      state.searchTimer = window.setTimeout(function () {
        state.searchTimer = null;
        const next = dom.taskSearchInput.value;
        if (next === state.searchQuery) return;
        state.searchQuery = next;
        renderTaskRowsOnly();
      }, SEARCH_DEBOUNCE_MS);
    };
    dom.taskSearchInput.addEventListener("compositionstart", function () {
      state.searchComposing = true;
    });
    dom.taskSearchInput.addEventListener("compositionend", function () {
      state.searchComposing = false;
      // Safari Korean IME may fire `input` before `compositionend` and commit `.value` after.
      scheduleSearchQuery();
    });
    dom.taskSearchInput.addEventListener("input", function (e) {
      const val = dom.taskSearchInput.value;
      if (val === "") {
        flushSearchQuery("");
        return;
      }
      if (e.isComposing || state.searchComposing) return;
      scheduleSearchQuery();
    });
  }

