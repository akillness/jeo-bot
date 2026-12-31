  /* --- Head of the conversation, and the line above the message field --- */
  /* Everything outside the messages that says who you talk to and what waits. */
  function renderTopbar() {
    renderChatHead();
    renderWaitingLine();
    loadMissingQuestions();
    const waiting = waitingItems().length;
    document.title = (waiting > 0 ? "(" + waiting + ") " : "") + t("title");
  }

  function renderChatHead() {
    const key = currentChatKey();
    const chat = chatInfo(key);
    const name = chat ? chat.name : t("title");
    if (dom.topbarTitle.textContent !== name) dom.topbarTitle.textContent = name;
    // The name on top is a button. For a screen reader the conversation has a heading as well.
    if (dom.chatHeading.textContent !== name) dom.chatHeading.textContent = name;
    const face = JSON.stringify([chat && chat.kind, chat && chat.row, chat ? chat.faces.map(function (slug) { return [slug, (findBot(slug) || {}).avatar, botName(slug)]; }) : []]);
    if (renderedSigs.get(dom.chatFace) !== face) {
      renderedSigs.set(dom.chatFace, face);
      clearNode(dom.chatFace);
      if (chat) dom.chatFace.appendChild(makeRowFace({ kind: chat.kind === "channel" ? (chat.channel || chat.session).kind : chat.kind, faces: chat.faces }));
    }
    const status = chat ? chatStatus(key, chat) : ["", ""];
    if (dom.chatStatus.textContent !== status[0]) dom.chatStatus.textContent = status[0];
    dom.chatStatus.className = "chat-status" + status[1];
    dom.chatNameBtn.disabled = !chat;
    dom.chatNameBtn.setAttribute("aria-label", [name, status[0]].filter(Boolean).join(", "));
    dom.chatNewSessionBtn.hidden = !chat || chat.kind !== "bot";
    const waiting = waitingItems().length;
    dom.listBadge.hidden = waiting === 0;
    dom.listBadge.textContent = String(waiting);
    dom.mobileMenuBtn.setAttribute("aria-label", t("openList") + (waiting > 0 ? ", " + tf("rowWaits", { n: waiting }) : ""));
  }

  /* The second line of the head: [text, class]. */
  function chatStatus(key, chat) {
    if (waitingItems().some(function (item) { return item.key === key; })) return [t("headWaits"), " is-waiting"];
    let working = 0;
    if (chat.kind === "room") {
      const open = state.activeRoomDetail;
      working = open && open.room.id === chat.room.id ? talkingBots(open.handoffs || []).length : Number(chat.room.active_handoff_count || 0);
    } else if (key.indexOf("new:") !== 0) {
      const history = historyOf(key);
      // Bots, not messages: one bot can have several of them to answer.
      const busy = new Set();
      history.runs.forEach(function (run) {
        if (!isRunOpen(run)) return;
        const items = run.items.filter(function (item) { return item.state === "running"; });
        if (items.length === 0) busy.add(run.host_slug);
        items.forEach(function (item) { busy.add(item.worker_slug || run.host_slug); });
      });
      history.tasks.forEach(function (task) {
        if (task.state === "running" || task.state === "queued") busy.add(task.bot_slug);
      });
      working = busy.size;
    }
    if (working > 0) return [working === 1 ? t("rowWorking") : tf("headWorkingBots", { n: working }), " is-working"];
    const bot = chat.kind === "bot" ? findBot(chat.bot) : null;
    if ((bot && bot.paused) || isChatPaused(key)) return [t("rowPaused"), " is-paused"];
    if (key.indexOf("new:") === 0) return [t("newChat"), ""];
    return [chat.title, ""];
  }

  /* --- The line above the message field: one thing at a time --- */
  /* The place where a question of this chat is answered. */
  function answerPlace(item) {
    const node = threadNode(item.run ? "run:" + item.run : "turn:" + item.id);
    if (!node) return null;
    // Two parts of one run can ask at the same time: each has its own answers.
    const button = node.querySelector(item.kind === "team" ? "[data-action^='run-approve:']"
      : "[data-action^='confirm-choice:" + item.id + ":'], [data-action='confirm-cancel:" + item.id + "']");
    return button ? button.closest(".confirm-choices") || button : node;
  }

  /* -1: scrolled out above, 1: below, 0: in sight. A finger's width of it is enough. */
  function placeInThread(node) {
    const box = dom.threadScroll.getBoundingClientRect();
    const spot = node.getBoundingClientRect();
    const seen = Math.min(spot.bottom, box.bottom) - Math.max(spot.top, box.top);
    if (seen >= Math.min(36, spot.height)) return 0;
    return spot.top < box.top ? -1 : 1;
  }

  /* What stands in the line: a question of another chat, then one of this chat that cannot be seen. */
  function waitingLine() {
    const here = currentChatKey();
    const items = waitingItems().filter(function (item) { return item.kind !== "skill"; });
    const others = items.filter(function (item) { return item.key !== here; });
    const places = items.map(function (item) {
      return { item: item, node: item.key === here ? answerPlace(item) : null };
    }).filter(function (place) { return place.node; });
    const at = places.map(function (place) { return placeInThread(place.node); });
    // Those of this chat, if none can be seen.
    const unseen = at.indexOf(0) >= 0 ? 0 : places.length;
    const n = others.length + unseen;
    const words = function (item) { return { n: n, bot: botName(item.face), title: item.title }; };
    if (others.length > 0) return { text: tf(n === 1 ? "waitOne" : "waitMany", words(others[0])), button: t("look"), look: function () { lookAtWaiting(n); } };
    if (unseen === 0) return closedLine(here);
    return {
      text: at[0] < 0 ? t("waitHere") : tf("waitOne", words(places[0].item)), button: t("look"),
      look: function () { lookHere(places[0].item); }
    };
  }

  /* Nobody can write here now: that it is so, and the way back. */
  function closedLine(key) {
    const sess = (chatInfo(key) || {}).session;
    const words = { paused: ["chatPaused", "sessionResume"], archived: ["chatArchived", "sessionRestore"] }[sess ? sess.status : ""];
    if (!words) return null;
    return { text: t(words[0]), button: t(words[1]), look: function () { updateSession(sess.id, { status: "active" }); } };
  }

  function renderWaitingLine() {
    const line = waitingLine();
    const hadFocus = document.activeElement === dom.waitingLook;
    dom.waitingLine.hidden = !line;
    if (!line) {
      dom.waitingText.textContent = "";
      if (hadFocus && !isNarrow()) dom.promptInput.focus({ preventScroll: true });
      return;
    }
    if (dom.waitingText.textContent !== line.text) dom.waitingText.textContent = line.text;
    if (dom.waitingLook.textContent !== line.button) dom.waitingLook.textContent = line.button;
  }

  /* A plan can be higher than the window. Then its buttons are what is looked for. */
  function lookHere(item) {
    showMessage(item.run ? "run:" + item.run : "turn:" + item.id);
    const node = answerPlace(item);
    const card = node && node.closest(".confirm-card");
    // The question with its answers. If there is no room for both, the answers and the end of the question.
    if (card) card.scrollIntoView({ block: card.offsetHeight < dom.threadScroll.clientHeight ? "center" : "end" });
    else if (node && placeInThread(node) !== 0) node.scrollIntoView({ block: "nearest" });
  }

  /* To the question itself, when it is the only one and there is a conversation that shows it. */
  function lookAtWaiting(n) {
    const here = currentChatKey();
    const items = waitingItems().filter(function (item) { return item.kind !== "skill" && item.key !== here; });
    const chat = n === 1 && items[0].key ? chatInfo(items[0].key) : null;
    if (!chat || (chat.session && chat.session.status === "archived")) { openPopup("activity", undefined, { from: dom.waitingLook }); return; }
    openChat(items[0].key, items[0].run ? "run:" + items[0].run : "turn:" + items[0].id);
  }

  /* The server sends the newest tasks and some that wait. Only when more wait than are here, the rest
     is asked for, and once for each number. */
  async function loadMissingQuestions() {
    const count = function () {
      let here = 0;
      state.tasksById.forEach(function (task) { if (task.state === "needs_confirm") here += 1; });
      return here;
    };
    const all = state.counts.needs_confirm;
    const here = count();
    if (!state.authenticated || !state.hasTasksSnapshot || all <= here || state.askedQuestions === all + "/" + here) return;
    state.askedQuestions = all + "/" + here;
    const res = await apiFetch("/api/ui/tasks?state=needs_confirm&limit=200");
    if (!res.ok || !res.data || !Array.isArray(res.data.tasks)) return;
    res.data.tasks.forEach(function (task) { if (!state.tasksById.has(task.id)) upsertTask(task, true); });
    // A bot that cannot be read leaves its questions out: the numbers never meet, so do not ask again.
    state.askedQuestions = state.counts.needs_confirm + "/" + count();
    scheduleRender({ sidebar: true, topbar: true, chat: true, tasks: true });
  }

  function bindChatHead() {
    dom.chatNameBtn.addEventListener("click", function () { openPopup("about", undefined, { from: dom.chatNameBtn }); });
    dom.chatNewSessionBtn.addEventListener("click", function () { startNewChat(state.selectedBot); });
    dom.waitingLook.addEventListener("click", function () {
      const line = waitingLine();
      if (line) line.look();
    });

    let frame = null;
    dom.threadScroll.addEventListener("scroll", function () {
      if (frame !== null) return;
      frame = window.requestAnimationFrame(function () {
        frame = null;
        const box = dom.threadScroll;
        state.threadAtEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 96;
        renderWaitingLine();
      });
    }, { passive: true });
    // The keyboard of a phone, a longer text in the field or a chip make the conversation lower.
    if (typeof ResizeObserver === "function") {
      new ResizeObserver(function () {
        if (state.threadAtEnd && !dom.threadList.querySelector(".chat-empty")) dom.threadScroll.scrollTop = dom.threadScroll.scrollHeight;
        renderWaitingLine();
      }).observe(dom.threadScroll);
    }
    // A message that was held by a finger is drawn when the finger is lifted, after the click.
    ["pointerup", "pointercancel", "keyup", "contextmenu"].forEach(function (name) {
      document.addEventListener(name, function () {
        if (!state.threadHeld) return;
        window.setTimeout(function () { if (!state.pressedTarget) scheduleRender({ chat: true }); }, 0);
      }, true);
    });
  }
