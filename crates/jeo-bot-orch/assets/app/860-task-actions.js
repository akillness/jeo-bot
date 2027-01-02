  /* Task Actions */
  function dropGoneTask(taskId) {
    dropTask(taskId);
    dropStoredTask(taskId);
  }

  async function selectTask(taskId) {
    state.selectedTaskId = taskId;
    const seq = ++state.taskDetailFetchSeq;
    markDirty({ detail: isPage("details"), tasks: true, chat: true });
    flushRender();
    const res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)));
    if (seq !== state.taskDetailFetchSeq || state.selectedTaskId !== taskId) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      if (isTaskGone(res)) { dropGoneTask(taskId); renderAll(false); }
      return;
    }
    if (res.data && res.data.task) upsertTask(res.data.task);
    if (res.data && Array.isArray(res.data.events)) state.taskEventsById.set(taskId, res.data.events);
    scheduleRender({ detail: isPage("details"), tasks: true, chat: true });
  }

  async function confirmTask(taskId, choiceIndex) {
    if (state.pendingConfirm.has(taskId)) return;
    state.pendingConfirm.add(taskId);
    markDirty({ chat: true, tasks: true, detail: true });
    flushRender();
    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/confirm", {
        method: "POST",
        body: { choice_index: choiceIndex }
      });
    } finally {
      state.pendingConfirm.delete(taskId);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      const isLate = res.status === 409 && /'needs_confirm'|already confirmed/.test(safeStr(res.data && res.data.error));
      if (isLate) showToast(t("confirmLate"), "warn");
      else showToast(extractErrMsg(res.data, res.status), "error");
      if (isTaskGone(res)) dropGoneTask(taskId);
      renderAll(false);
      return;
    }
    if (res.data && res.data.task) upsertTask(res.data.task);
    renderAll(false);
    if (state.selectedTaskId === taskId) selectTask(taskId);
  }

  async function cancelTask(taskId) {
    if (state.pendingCancel.has(taskId)) return;
    state.pendingCancel.add(taskId);
    markDirty({ chat: true, tasks: true, detail: true });
    flushRender();
    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/cancel", {
        method: "POST",
        // The server keeps it for ever, also when the page speaks another language later. See stopReason().
        body: { reason: "cancelled from Web UI" }
      });
    } finally {
      state.pendingCancel.delete(taskId);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      if (isTaskGone(res)) dropGoneTask(taskId);
      renderAll(false);
      return;
    }
    if (res.data && res.data.task) upsertTask(res.data.task);
    // In the conversation the word stands at the message, which is read by itself.
    if (state.page) say(t("stStopped"));
    renderAll(false);
  }

  async function steerTask(taskId, action) {
    const res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/steer", {
      method: "POST",
      body: { action: action }
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      if (isTaskGone(res)) dropGoneTask(taskId);
      renderAll(false);
      return;
    }
    if (res.data && res.data.task) upsertTask(res.data.task);
    showToast(tf("steerApplied", { action: action }), "success");
    syncMascotFromTasks();
    renderAll(false);
  }

