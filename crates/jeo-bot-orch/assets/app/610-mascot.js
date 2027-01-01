  /* --- Coral-pink animated mascot, 1-line speech bubble, steer pills & Todos --- */
  const MASCOT_I18N = {
    en: {
      mascotIdle: "Ready",
      mascotRouting: "Routing · Jev",
      mascotThinking: "Thinking…",
      mascotResponding: "Responding…",
      mascotDone: "Done",
      mascotAlert: "Action needed",
      mascotBlocked: "Waiting · confirm needed",
      mascotListening: "Listening quietly…",
      mascotCelebrating: "Nice milestone!",
      mascotTip: "Quick tip ready",
      steerRetry: "Retry",
      steerFallback: "Fallback",
      steerSkip: "Skip",
      steerCancel: "Cancel",
      steerApplied: "Applied: {action}",
      todosTitle: "Todos",
      todosEmpty: "No todos yet.",
      todosAddPlaceholder: "Add a todo…",
      todosAddBtn: "Add",
      todosToggleDone: "Done",
      todosRemove: "Remove",
      aiLoginNow: "Login / Connect",
      aiLoginStarted: "Login started",
      aiLoginOpen: "Open sign-in link",
      aiLoginFailed: "Could not start login",
      aiLoginCmds: "Manual command",
      errAiLocalAuth: "{ai} returned 401 without a key. Check auth settings."
    },
    ko: {
      mascotIdle: "준비됨",
      mascotRouting: "라우팅 중 · Jev",
      mascotThinking: "생각 중…",
      mascotResponding: "응답 생성 중…",
      mascotDone: "완료",
      mascotAlert: "조치 필요",
      mascotBlocked: "확인 필요",
      mascotListening: "조용히 듣고 있어요…",
      mascotCelebrating: "잘 마쳤어요!",
      mascotTip: "도움이 될 팁이 있어요",
      steerRetry: "다시 시도",
      steerFallback: "대체 모델",
      steerSkip: "건너뛰기",
      steerCancel: "취소",
      steerApplied: "적용됨: {action}",
      todosTitle: "할 일",
      todosEmpty: "할 일이 없습니다.",
      todosAddPlaceholder: "할 일 추가…",
      todosAddBtn: "추가",
      todosToggleDone: "완료",
      todosRemove: "삭제",
      aiLoginNow: "로그인 / 연결",
      aiLoginStarted: "로그인 시작됨",
      aiLoginOpen: "로그인 링크 열기",
      aiLoginFailed: "로그인을 시작하지 못했습니다",
      aiLoginCmds: "직접 실행할 명령",
      errAiLocalAuth: "{ai}가 키 없이 401을 반환했습니다. 인증 설정을 확인하세요."
    }
  };
  Object.assign(I18N.en, MASCOT_I18N.en);
  Object.assign(I18N.ko, MASCOT_I18N.ko);

  const MASCOT_FRAMES = {
    idle: "/assets/mascot/mascot-idle.png",
    thinking: "/assets/mascot/mascot-thinking.png",
    responding1: "/assets/mascot/mascot-responding-1.png",
    responding2: "/assets/mascot/mascot-responding-2.png"
  };

  const mascotUi = {
    mode: "idle",
    fromBrief: false,
    frameTimer: null,
    frameToggle: false,
    line: "",
    target: null,
    todosDraft: "",
    todosLoading: false
  };

  function prefersReducedMotion() {
    return Boolean(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches);
  }

  function stopMascotFrames() {
    if (mascotUi.frameTimer !== null) {
      window.clearInterval(mascotUi.frameTimer);
      mascotUi.frameTimer = null;
    }
  }

  function mascotFrameFor(mode) {
    if (mode === "thinking" || mode === "alert") return MASCOT_FRAMES.thinking;
    if (mode === "responding") return mascotUi.frameToggle ? MASCOT_FRAMES.responding2 : MASCOT_FRAMES.responding1;
    return MASCOT_FRAMES.idle;
  }

  function renderMascot() {
    if (!dom.mascotDock || !dom.mascotImg || !dom.mascotLine || !dom.mascotActions) return;
    dom.mascotDock.setAttribute("data-mascot-state", mascotUi.mode);
    const nextSrc = mascotFrameFor(mascotUi.mode);
    if (dom.mascotImg.getAttribute("src") !== nextSrc) dom.mascotImg.setAttribute("src", nextSrc);
    const briefLine = (mascotUi.fromBrief && typeof s4dUi === "object" && s4dUi && s4dUi.brief)
      ? (state.lang === "ko" ? safeStr(s4dUi.brief.headline_ko) : safeStr(s4dUi.brief.headline_en))
      : "";
    const text = briefLine || mascotUi.line || t(
      mascotUi.mode === "alert" ? "mascotAlert"
        : (mascotUi.mode === "done" ? "mascotDone"
          : (mascotUi.mode === "thinking" ? "mascotThinking"
            : (mascotUi.mode === "responding" ? "mascotResponding"
              : (mascotUi.mode === "listening" ? "mascotListening"
                : (mascotUi.mode === "celebrating" ? "mascotCelebrating"
                  : (mascotUi.mode === "tip" ? "mascotTip" : "mascotIdle"))))))
    );
    if (dom.mascotLine.textContent !== text) dom.mascotLine.textContent = text;
    clearNode(dom.mascotActions);
    const target = mascotUi.target;
    if (dom.mascotBubble && !dom.mascotBubble.getAttribute("data-s4d-bound")) {
      dom.mascotBubble.setAttribute("data-s4d-bound", "1");
      const toggleBrief = function () {
        s4dUi.briefOpen = !s4dUi.briefOpen;
        if (s4dUi.briefOpen) loadMascotBrief();
        else renderMascotBriefPopover();
      };
      dom.mascotBubble.addEventListener("click", function (ev) {
        if (ev.target && ev.target.closest && ev.target.closest("button")) return;
        toggleBrief();
      });
      dom.mascotBubble.addEventListener("keydown", function (ev) {
        if (ev.key === "Enter" || ev.key === " ") {
          ev.preventDefault();
          toggleBrief();
        }
      });
    }
    if (mascotUi.mode !== "alert" || !state.isOwner || !target) return;
    const actions = target.kind === "agent"
      ? [["retry", "steerRetry"], ["fallback_model", "steerFallback"], ["skip_step", "steerSkip"], ["cancel", "steerCancel"]]
      : [["retry", "steerRetry"], ["fallback_model", "steerFallback"], ["cancel", "steerCancel"]];
    actions.forEach(function (pair) {
      dom.mascotActions.appendChild(makeButton(
        "mascot-steer:" + pair[0],
        pair[0] === "cancel" ? "btn-ghost btn-xs" : "btn-primary btn-xs",
        t(pair[1]),
        function () { applyMascotSteer(target, pair[0]); }
      ));
    });
  }

  function setMascot(mode, line, target) {
    const nextMode = ["idle", "listening", "celebrating", "tip", "thinking", "responding", "alert", "done"].indexOf(mode) >= 0 ? mode : "idle";
    mascotUi.mode = nextMode;
    mascotUi.fromBrief = false;
    mascotUi.line = safeStr(line);
    mascotUi.target = target || null;
    stopMascotFrames();
    if (nextMode === "responding" && !prefersReducedMotion()) {
      mascotUi.frameTimer = window.setInterval(function () {
        mascotUi.frameToggle = !mascotUi.frameToggle;
        if (dom.mascotImg) dom.mascotImg.setAttribute("src", mascotFrameFor("responding"));
      }, 280);
    } else {
      mascotUi.frameToggle = false;
    }
    renderMascot();
  }

  function formatElapsedShort(ms) {
    const n = Number(ms);
    if (!Number.isFinite(n) || n <= 0) return "";
    return " · " + (n / 1000).toFixed(1) + "s";
  }

  function handleAgentSseEvent(eventName, payload) {
    const p = payload && typeof payload === "object" ? payload : {};
    const runId = safeStr(p.run_id);
    const taskId = Number(p.task_id || 0);
    const target = runId && runId.indexOf("task-") !== 0 ? { kind: "agent", id: runId } : (taskId > 0 ? { kind: "task", id: taskId } : null);
    const speech = safeStr(p.speech);
    const elapsed = formatElapsedShort(p.elapsed_ms);
    if (eventName === "agent_step_started") {
      setMascot("thinking", (speech || t("mascotRouting")) + elapsed, target);
      return;
    }
    if (eventName === "agent_step_progress" || eventName === "agent_heartbeat") {
      const m = safeStr(p.mascot_state) || "responding";
      setMascot(m === "thinking" ? "thinking" : "responding", (speech || t("mascotResponding")) + elapsed, target);
      return;
    }
    if (eventName === "agent_tool_call") {
      const tool = safeStr(p.active_tool || p.step_name);
      setMascot("responding", (speech || tool || t("mascotResponding")) + elapsed, target);
      return;
    }
    if (eventName === "agent_blocked") {
      setMascot("alert", speech || t("mascotBlocked"), target);
      return;
    }
    if (eventName === "agent_recovery_applied") {
      setMascot(safeStr(p.mascot_state) || "thinking", speech || tf("steerApplied", { action: safeStr(p.step_name) }), target);
      return;
    }
    if (eventName === "agent_completed") {
      const failed = safeStr(p.mascot_state) === "alert";
      setMascot(failed ? "alert" : "done", (speech || t(failed ? "mascotAlert" : "mascotDone")) + elapsed, failed ? target : null);
      if (!failed) loadTodos();
      return;
    }
    if (eventName === "todo_update") {
      loadTodos();
    }
  }

  function syncMascotFromTasks() {
    let failed = null;
    let running = null;
    let waiting = null;
    state.tasksById.forEach(function (task) {
      if (task.bot_slug !== state.selectedBot) return;
      if (task.state === "running" && (!running || task.id > running.id)) running = task;
      else if (task.state === "needs_confirm" && (!waiting || task.id > waiting.id)) waiting = task;
      else if (task.state === "failed" && (!failed || task.id > failed.id)) failed = task;
    });
    if (running) {
      const step = running.stage ? knownText("taskStep_", running.stage) : t("mascotThinking");
      setMascot("responding", step + formatElapsedShort(running.latency_ms), { kind: "task", id: running.id });
    } else if (waiting) {
      setMascot("alert", t("mascotBlocked"), { kind: "task", id: waiting.id });
    } else if (failed) {
      const errLabel = failed.error_code === "timeout" ? t("errAiSlow").replace("{ai}", shortAiName(safeStr(failed.provider || "AI"))) : t("mascotAlert");
      setMascot("alert", errLabel, { kind: "task", id: failed.id });
    } else if (mascotUi.mode === "responding" || mascotUi.mode === "thinking") {
      setMascot("idle", "", null);
    }
  }

  async function applyMascotSteer(target, action) {
    if (target.kind === "task") {
      await steerTask(target.id, action);
      return;
    }
    const res = await apiFetch("/api/ui/agent/runs/" + encodeURIComponent(target.id) + "/steer", {
      method: "POST",
      body: { action: action }
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    showToast(tf("steerApplied", { action: action }), "success");
    setMascot("thinking", tf("steerApplied", { action: action }), target);
  }

  /* --- Persistent Todos inside Activity --- */
  async function loadTodos() {
    if (!state.authenticated || mascotUi.todosLoading) return;
    mascotUi.todosLoading = true;
    const res = await apiFetch("/api/ui/todos");
    mascotUi.todosLoading = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (res.ok && res.data && Array.isArray(res.data.todos)) {
      state.todos = res.data.todos;
      renderTodos();
    }
  }

  async function createTodo(title) {
    const clean = safeStr(title).trim();
    if (!clean) return;
    const res = await apiFetch("/api/ui/todos", {
      method: "POST",
      body: { title: clean, bot: state.selectedBot || "default" }
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    mascotUi.todosDraft = "";
    await loadTodos();
    setMascot("done", t("todosTitle") + " · " + clean, null);
  }

  async function toggleTodo(id) {
    const res = await apiFetch("/api/ui/todos/" + encodeURIComponent(id) + "/toggle", { method: "POST", body: {} });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    await loadTodos();
  }

  async function removeTodo(id) {
    const res = await apiFetch("/api/ui/todos/" + encodeURIComponent(id) + "/rm", { method: "POST", body: {} });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    await loadTodos();
  }

  function renderTodos() {
    if (!dom.todosList || !dom.todosSectionCount || !dom.todosSectionTitle) return;
    renderMilestonesStrip();
    dom.todosSectionTitle.textContent = t("todosTitle");
    const items = Array.isArray(state.todos) ? state.todos : [];
    const openCount = items.filter(function (item) { return item && item.state !== "done"; }).length;
    dom.todosSectionCount.textContent = String(openCount);
    clearNode(dom.todosList);

    if (state.isOwner) {
      const form = el("form", "todos-form");
      form.noValidate = true;
      const input = el("input", "text-input");
      input.type = "text";
      input.value = mascotUi.todosDraft;
      input.placeholder = t("todosAddPlaceholder");
      input.setAttribute("aria-label", t("todosAddPlaceholder"));
      input.addEventListener("input", function () { mascotUi.todosDraft = input.value; });
      const submit = el("button", "btn btn-primary btn-sm", t("todosAddBtn"));
      submit.type = "submit";
      form.appendChild(input);
      form.appendChild(submit);
      form.addEventListener("submit", function (e) {
        e.preventDefault();
        createTodo(input.value);
      });
      dom.todosList.appendChild(form);
    }

    if (items.length === 0) {
      dom.todosList.appendChild(el("p", "form-hint", t("todosEmpty")));
      return;
    }

    items.slice(0, 12).forEach(function (item) {
      const done = item.state === "done";
      const row = el("div", "todo-row" + (done ? " is-done" : ""));
      const toggle = el("input");
      toggle.type = "checkbox";
      toggle.checked = done;
      toggle.disabled = !state.isOwner;
      toggle.setAttribute("aria-label", t("todosToggleDone") + ": " + safeStr(item.title));
      toggle.addEventListener("change", function () { toggleTodo(safeStr(item.id)); });
      row.appendChild(toggle);
      row.appendChild(el("span", "todo-title", safeStr(item.title)));
      if (state.isOwner) {
        row.appendChild(makeButton("todo-rm:" + safeStr(item.id), "btn-ghost btn-xs", t("todosRemove"), function () { removeTodo(safeStr(item.id)); }));
      }
      dom.todosList.appendChild(row);
    });
  }
