  /* --- Head of the conversation, and the line above the message field --- */
  /* Everything outside the messages that says who you talk to and what waits. */
  function renderTopbar() {
    renderChatHead();
    renderWaitingLine();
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
    if (chat.kind === "room") working = Number(chat.room.active_handoff_count || 0);
    else if (key.indexOf("new:") !== 0) {
      const history = historyOf(key);
      history.runs.filter(isRunOpen).forEach(function (run) {
        working += Math.max(1, run.items.filter(function (item) { return item.state === "running"; }).length);
      });
      working += history.tasks.filter(function (task) { return !isTeamTask(task) && (task.state === "running" || task.state === "queued"); }).length;
    }
    if (working > 0) return [working === 1 ? t("rowWorking") : tf("headWorkingBots", { n: working }), " is-working"];
    const bot = chat.kind === "bot" ? findBot(chat.bot) : null;
    if (bot && bot.paused) return [t("rowPaused"), " is-paused"];
    if (key.indexOf("new:") === 0) return [t("newChat"), ""];
    return [chat.title, ""];
  }

  /* Only what waits in another chat. The question of this chat stands in the conversation. */
  function renderWaitingLine() {
    const here = currentChatKey();
    const items = waitingItems().filter(function (item) { return item.kind !== "skill" && item.key !== here; });
    dom.waitingLine.hidden = items.length === 0;
    if (items.length === 0) { dom.waitingText.textContent = ""; return; }
    const words = { n: items.length, bot: botName(items[0].face), title: items[0].title };
    const text = tf(items.length === 1 ? "waitOne" : "waitMany", words);
    if (dom.waitingText.textContent !== text) dom.waitingText.textContent = text;
  }

  /* To the question itself, when there is one conversation that shows it. */
  function lookAtWaiting() {
    const here = currentChatKey();
    const items = waitingItems().filter(function (item) { return item.kind !== "skill" && item.key !== here; });
    const chat = items.length === 1 && items[0].key ? chatInfo(items[0].key) : null;
    if (!chat || (chat.session && chat.session.status === "archived")) { openPopup("activity", undefined, { from: dom.waitingLook }); return; }
    openChat(items[0].key, items[0].run ? "run:" + items[0].run : "turn:" + items[0].id);
  }

  function bindChatHead() {
    dom.chatNameBtn.addEventListener("click", function () { openPopup("about", undefined, { from: dom.chatNameBtn }); });
    dom.chatNewSessionBtn.addEventListener("click", function () { startNewChat(state.selectedBot); });
    dom.waitingLook.addEventListener("click", lookAtWaiting);
  }
