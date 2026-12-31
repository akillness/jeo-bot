  /* --- The list "Chats": one row is a bot, a group or a Slack or Discord channel --- */
  const LIST_I18N = {
    en: {
      listTitle: "Chats",
      openList: "Open the list of chats",
      listSearch: "Search bots and messages",
      listSearchNote: "Only names and the newest messages are searched.",
      listNothing: "Nothing found.",
      listNobody: "You have no bot yet.",
      addGroup: "New group",
      addBot: "Add a bot",
      addChannel: "Connect Slack or Discord",
      rowLeads: "Leads the team",
      rowWaits: "{n} waiting for you",
      rowWorking: "working…",
      rowPaused: "paused",
      rowCannot: "Cannot answer yet",
      rowListens: "Answers new messages",
      rowSilent: "Does not listen now",
      rowGroup: "Group",
      roomGone: "This group was removed somewhere else.",
      botCreateTitle: "Your own bot",
      firstChat: "First conversation",
      aboutEarlier: "Earlier conversations",
      aboutHere: "This conversation",
      aboutAll: "Show all ({n})",
      aboutHide: "Hide older messages",
      hideOlderNote: "Nothing is deleted. They come back when JeoBts restarts.",
      aboutBot: "The bot",
      aboutGroup: "The group",
      aboutChannel: "The channel",
      aboutTeam: "Team",
      aboutTeamRole: "Its work in the team",
      aboutThread: "Conversation for one thread",
      channelCreateSession: "Open conversation"
    },
    ko: {
      listTitle: "대화",
      openList: "대화 목록 열기",
      listSearch: "봇과 메시지 검색",
      listSearchNote: "이름과 최근 메시지에서만 찾습니다.",
      listNothing: "찾은 것이 없습니다.",
      listNobody: "아직 봇이 없습니다.",
      addGroup: "새 단체 대화",
      addBot: "봇 추가",
      addChannel: "Slack · Discord 연결",
      rowLeads: "팀 대표",
      rowWaits: "확인할 일 {n}건",
      rowWorking: "작업 중…",
      rowPaused: "잠시 멈춤",
      rowCannot: "아직 답할 수 없음",
      rowListens: "새 메시지에 답하는 중",
      rowSilent: "지금은 듣지 않음",
      rowGroup: "단체 대화",
      roomGone: "이 단체 대화는 다른 곳에서 삭제되었습니다.",
      botCreateTitle: "직접 만드는 봇",
      firstChat: "첫 대화",
      aboutEarlier: "지난 대화",
      aboutHere: "이 대화",
      aboutAll: "모두 보기 ({n})",
      aboutHide: "이전 메시지 숨기기",
      hideOlderNote: "삭제되지 않습니다. JeoBts를 다시 시작하면 다시 보입니다.",
      aboutBot: "봇",
      aboutGroup: "단체 대화",
      aboutChannel: "채널",
      aboutTeam: "팀",
      aboutTeamRole: "팀에서 하는 일",
      aboutThread: "스레드 하나의 대화",
      channelCreateSession: "대화 열기"
    }
  };
  Object.assign(I18N.en, LIST_I18N.en);
  Object.assign(I18N.ko, LIST_I18N.ko);

  const STORAGE_PLACE_KEY = "jeo_ui_place";

  /* --- Which conversation is which ---
     bot:<slug>        the first conversation with a bot
     sess-...          another conversation, also the one with the bot of a channel
     room:<id>         a group
     channel:<name>    a channel you have not written to yet
     new:<slug>        a new conversation, before its first message */
  function chatKey(kind, id) {
    return kind + ":" + safeStr(id);
  }

  function currentChatKey() {
    if (state.newChat) return state.newChat.channel ? chatKey("channel", state.newChat.channel) : chatKey("new", state.newChat.bot);
    const sess = getActiveSession();
    if (sess) return sess.kind === "room" ? chatKey("room", sess.room_id) : String(sess.id);
    if (state.activeRoomDetail) return chatKey("room", state.activeRoomDetail.room.id);
    if (state.roomDetailLoadingId) return chatKey("room", state.roomDetailLoadingId);
    return state.selectedBot ? chatKey("bot", state.selectedBot) : "";
  }

  /* Name, faces and kind of a chat, or null when it is gone. `row`: its place in the list. */
  function chatInfo(key) {
    const at = safeStr(key).indexOf(":");
    const kind = at < 0 ? "" : key.slice(0, at);
    const id = at < 0 ? key : key.slice(at + 1);
    if (kind === "room") {
      const room = getRoomById(id);
      const sess = state.sessions.find(function (s) { return s.kind === "room" && String(s.room_id) === id; }) || null;
      return room ? { key: key, row: key, kind: "room", name: safeStr(room.name), title: "", faces: room.members, bot: "", room: room, session: sess, channel: null } : null;
    }
    const sess = kind ? null : getSessionById(id);
    if (kind === "channel" || (sess && sess.channel_name)) {
      const name = kind ? id : sess.channel_name;
      const channel = findChannel(name);
      if (!channel && !sess) return null;
      return {
        key: key, row: chatKey("channel", name), kind: "channel", name: kindLabel(channel ? channel.kind : sess.kind) + " #" + name,
        title: "", faces: [], bot: safeStr((sess && sess.bot_slug) || channel.bot_slug), room: null, session: sess, channel: channel
      };
    }
    const slug = sess ? sess.bot_slug : id;
    const bot = findBot(slug);
    if (!bot || (!sess && !kind)) return null;
    return { key: key, row: chatKey("bot", slug), kind: "bot", name: botName(slug), title: sess ? safeStr(sess.title) : "", faces: [slug], bot: slug, room: null, session: sess, channel: null };
  }

  /* The conversation of a task or of a run of the team, or "" when that conversation is gone. */
  function chatOf(item) {
    if (!item.session_id) return chatKey("bot", item.bot_slug || item.host_slug);
    const sess = getSessionById(item.session_id);
    if (!sess) return "";
    return sess.kind === "room" ? chatKey("room", sess.room_id) : String(sess.id);
  }

  /* The only door to a conversation. `messageId`: show this message ("turn:12" or "run:..."). */
  function openChat(key, messageId) {
    const at = safeStr(key).indexOf(":");
    const kind = at < 0 ? "" : key.slice(0, at);
    const id = at < 0 ? key : key.slice(at + 1);
    const known = kind === "channel" ? channelSession(id) : null;
    if (kind === "new") startNewChat(id);
    else if (kind === "channel" && !known) startChannelChat(id);
    else if (kind === "room") {
      const sess = state.sessions.find(function (s) { return s.kind === "room" && String(s.room_id) === id && s.status !== "archived"; });
      if (sess) openSessionInChat(sess.id);
      else openRoomInChat(id);
    } else if (kind === "bot") {
      state.newChat = null;
      state.selectedSessionId = null;
      leaveRoom();
      switchBot(id, false);
      showChat();
    } else openSessionInChat(known ? known.id : id);
    keepPlace();
    markDirty({ sidebar: true, topbar: true, chat: true, forceScrollThread: true });
    showChat(function () {
      flushRender();
      if (messageId) showMessage(messageId);
      else if (!isNarrow()) dom.promptInput.focus();
    });
  }

  function showMessage(id) {
    const node = Array.from(dom.threadList.children).find(function (turn) { return turn.getAttribute("data-node-key") === id; });
    if (node) node.scrollIntoView({ block: "center" });
    // Some questions stand above the messages. Without a card to go to, the focus must not get lost.
    const card = (node && node.querySelector(".confirm-card, .team-run"))
      || dom.chatConfirmBanner.querySelector("[data-action='confirm-card:" + id.slice(id.indexOf(":") + 1) + "']");
    (card || (isNarrow() ? dom.chatNameBtn : dom.promptInput)).focus({ preventScroll: true });
  }

  /* --- The last place --- */
  function keepPlace() {
    const key = currentChatKey();
    if (state.authenticated && key && key.indexOf("new:") !== 0) safeStorageSet(STORAGE_PLACE_KEY, JSON.stringify({ key: key }));
  }

  /* After signing in: the chat of last time, else the bot that leads the team, else the first bot. */
  function openLastPlace() {
    let key = "";
    try { key = safeStr(JSON.parse(safeStorageGet(STORAGE_PLACE_KEY) || "{}").key); } catch (_err) { key = ""; }
    if (key && chatInfo(key)) openChat(key);
    else if (teamHostSlug()) openChat(chatKey("bot", teamHostSlug()));
  }

  /* --- Rows --- */
  function newestFirst(a, b) {
    return a.at === b.at ? 0 : (a.at > b.at ? -1 : 1);
  }

  /* The messages of a bot in all its conversations that are not archived, newest first. */
  function newestOfBot(slug) {
    const open = function (item) {
      const sess = item.session_id ? getSessionById(item.session_id) : null;
      return !sess || (sess.status !== "archived" && !sess.channel_name && sess.kind !== "room");
    };
    const tasks = Array.from(state.tasksById.values()).filter(function (task) {
      return task.bot_slug === slug && !isTeamTask(task) && open(task);
    }).map(function (task) {
      return { at: safeStr(task.updated_at || task.created_at), key: chatOf(task), text: safeStr(task.result_text || task.prompt || task.title), works: task.state === "running" || task.state === "queued" };
    });
    const runs = teamRunList().filter(function (run) { return run.host_slug === slug && open(run); }).map(function (run) {
      return { at: safeStr(run.updated_at || run.created_at), key: chatOf(run), text: safeStr(run.result || run.request), works: isRunOpen(run) };
    });
    return tasks.concat(runs).sort(newestFirst);
  }

  function chatRows() {
    const waits = waitingItems();
    const host = teamHostSlug();
    const waitsIn = function (row) {
      return waits.filter(function (item) { const info = item.key ? chatInfo(item.key) : null; return info && info.row === row; });
    };
    const bots = state.bots.map(function (bot) {
      const newest = newestOfBot(bot.slug);
      const last = newest[0];
      const mine = waitsIn(chatKey("bot", bot.slug));
      const sessions = state.sessions.filter(function (s) { return s.kind === "direct" && s.bot_slug === bot.slug && s.status !== "archived"; });
      const latest = sessions.slice().sort(function (a, b) { return a.updated_at < b.updated_at ? 1 : -1; })[0];
      return {
        key: chatKey("bot", bot.slug), kind: "bot", name: botName(bot.slug), faces: [bot.slug], waits: mine.length,
        text: mine.length > 0 ? mine[0].title : (last && last.works ? t("rowWorking") : (last ? last.text : (latest ? latest.title : botDescription(bot)))),
        time: last ? last.at : (latest ? latest.updated_at : ""),
        tag: bot.slug === host ? t("rowLeads") : "", paused: Boolean(bot.paused), works: Boolean(last && last.works),
        more: sessions.map(function (s) { return s.title; }).join(" "),
        open: mine.length > 0 ? mine[0].key : (last && last.key ? last.key : chatKey("bot", bot.slug))
      };
    });
    const rooms = state.rooms.map(function (room) {
      const key = chatKey("room", room.id);
      const mine = waitsIn(key);
      const last = room.last_message;
      const members = (room.members || []).map(botName).join(", ");
      return {
        key: key, kind: "room", name: safeStr(room.name), faces: room.members || [], waits: mine.length, tag: "", paused: false, works: room.active_handoff_count > 0,
        text: mine.length > 0 ? mine[0].title : (last ? (last.sender && last.sender !== "owner" ? botName(last.sender) + ": " : "") + safeStr(last.text) : members),
        time: last ? last.created_at : "", more: members, open: key
      };
    });
    const channels = state.channels.map(function (ch) {
      const key = chatKey("channel", ch.name);
      const mine = waitsIn(key);
      const events = ch.recent_events;
      return {
        key: key, kind: ch.kind, name: kindLabel(ch.kind) + " #" + ch.name, faces: [], waits: mine.length, tag: "", paused: false, works: false,
        text: ch.problems.length > 0 ? t("rowCannot") : (mine.length > 0 ? mine[0].title : t(ch.listener && ch.listener.running ? "rowListens" : "rowSilent")),
        time: events.length > 0 ? events[0].created_at : "", more: botName(ch.bot_slug), open: key
      };
    });
    return bots.concat(rooms, channels).sort(function (a, b) {
      if ((a.waits > 0) !== (b.waits > 0)) return a.waits > 0 ? -1 : 1;
      if (a.time !== b.time) return a.time > b.time ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
  }

  /* Today the time, else the day. */
  function rowTime(raw) {
    const date = new Date(raw);
    if (!raw || Number.isNaN(date.getTime())) return "";
    const lang = state.lang === "ko" ? "ko-KR" : "en-GB";
    if (date.toDateString() === new Date().toDateString()) return date.toLocaleTimeString(lang, { hour: "2-digit", minute: "2-digit", hour12: false });
    return date.toLocaleDateString(lang, { day: "numeric", month: "short" });
  }

  function makeRowFace(row) {
    const box = el("span", "chat-row-face" + (row.faces.length > 1 ? " is-group" : ""));
    if (row.kind === "bot") box.appendChild(makeBotAvatar(row.faces[0], ""));
    else if (row.kind === "room") row.faces.slice(0, 2).forEach(function (slug) { box.appendChild(makeBotAvatar(slug, "")); });
    else {
      const mark = el("span", "chat-mark is-" + row.kind);
      mark.appendChild(makeSvgIcon("channels", ""));
      box.appendChild(mark);
    }
    box.setAttribute("aria-hidden", "true");
    return box;
  }

  function buildChatRow(row) {
    const item = el("li", "chat-row-item");
    const button = makeButton("chat:" + row.key, "", "", function () { openRow(row); });
    button.className = "chat-row" + (row.isOpen ? " is-open" : "") + (row.waits > 0 ? " is-waiting" : "");
    if (row.isOpen) button.setAttribute("aria-current", "true");
    button.setAttribute("aria-label", [
      row.name, row.kind === "room" ? t("rowGroup") : "", row.tag, row.paused ? t("rowPaused") : "",
      row.waits > 0 ? tf("rowWaits", { n: row.waits }) : "", truncate(row.text, 80), row.clock
    ].filter(Boolean).join(", "));
    button.appendChild(makeRowFace(row));
    const main = el("span", "chat-row-main");
    const top = el("span", "chat-row-top");
    top.appendChild(el("strong", "chat-row-name", row.name));
    if (row.tag) top.appendChild(el("span", "chat-row-tag", row.tag));
    if (row.paused) top.appendChild(el("span", "chat-row-tag is-paused", t("rowPaused")));
    top.appendChild(el("span", "chat-row-time", row.clock));
    main.appendChild(top);
    const under = el("span", "chat-row-under");
    under.appendChild(el("span", "chat-row-text" + (row.works && row.waits === 0 ? " is-working" : ""), truncate(row.text, 120)));
    if (row.waits > 0) under.appendChild(el("span", "chat-row-count", String(row.waits)));
    main.appendChild(under);
    button.appendChild(main);
    item.appendChild(button);
    return item;
  }

  /* The open conversation of a bot stays open, unless another one has a question. */
  function openRow(row) {
    const here = chatInfo(currentChatKey());
    openChat(here && here.row === row.key && row.waits === 0 ? currentChatKey() : row.open);
  }

  // The keys in the order of the last drawing. It does not change under a finger, the mouse or the keyboard.
  let rowOrder = [];

  function isListInUse() {
    const mouse = window.matchMedia("(hover: hover)").matches && dom.chatRows.querySelector(":hover");
    return Boolean(mouse) || dom.chatRows.contains(document.activeElement);
  }

  function renderChatRows() {
    // A row that is being pressed must not be replaced, or the click is lost.
    if (isCardHeld(dom.chatRows)) { state.dirty.sidebar = true; return; }
    const here = chatInfo(currentChatKey());
    const query = dom.listSearch.value.trim().toLowerCase();
    const all = chatRows();
    let rows = all.filter(function (row) {
      return !query || (row.name + " " + row.text + " " + row.more).toLowerCase().indexOf(query) >= 0;
    });
    if (isListInUse()) {
      const place = function (row) { const at = rowOrder.indexOf(row.key); return at < 0 ? rowOrder.length : at; };
      rows = rows.slice().sort(function (a, b) { return place(a) - place(b); });
    }
    rowOrder = rows.map(function (row) { return row.key; });
    rows.forEach(function (row) {
      row.isOpen = Boolean(here) && here.row === row.key;
      row.clock = rowTime(row.time);
    });
    if (state.bots.length === 0 && !query) rows.unshift({ key: "nobody", faces: [], owner: state.isOwner });
    reconcileChildren(dom.chatRows, rows, function (row) { return row.key; }, function (row) {
      return JSON.stringify([state.lang, row, row.faces.map(function (slug) { return (findBot(slug) || {}).avatar; })]);
    }, function (row) { return row.key === "nobody" ? buildEmptyList() : buildChatRow(row); });
    dom.listNote.hidden = !query;
    dom.listNote.textContent = t(rows.length === 0 ? "listNothing" : "listSearchNote");
    syncRowStops();
  }

  function buildEmptyList() {
    const item = el("li", "chat-list-empty");
    item.appendChild(makeArt("sleep", 140, 112));
    item.appendChild(el("p", "", t("listNobody")));
    if (state.isOwner) item.appendChild(makeButton("list-add-bot", "btn-primary btn-sm", t("addBot"), function () { openPopup("newbot"); }));
    return item;
  }

  /* A picture that only decorates. */
  function makeArt(name, width, height) {
    const img = el("img", "page-art");
    img.src = "/assets/art/" + name + ".webp";
    img.alt = "";
    img.width = width;
    img.height = height;
    img.decoding = "async";
    return img;
  }

  /* Tab stops once in the list: at the row that has the focus, else at the open one. */
  function rowButtons() {
    return Array.from(dom.chatRows.querySelectorAll(".chat-row"));
  }

  function syncRowStops(focused) {
    const rows = rowButtons();
    const active = focused || rows.find(function (row) { return row === document.activeElement; });
    const stop = active || rows.find(function (row) { return row.getAttribute("aria-current") === "true"; }) || rows[0];
    rows.forEach(function (row) { row.tabIndex = row === stop ? 0 : -1; });
  }

  function focusOpenRow() {
    const rows = rowButtons();
    const row = rows.find(function (item) { return item.tabIndex === 0; }) || rows[0];
    (row || dom.listAddBtn).focus();
  }

  function onRowKeys(e) {
    const rows = rowButtons();
    const at = rows.indexOf(document.activeElement);
    if (at < 0) return;
    const next = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: rows.length - 1 }[e.key];
    if (next === undefined) return;
    e.preventDefault();
    const row = rows[Math.min(rows.length - 1, Math.max(0, next))];
    syncRowStops(row);
    row.focus();
  }

  /* --- A menu: rows that lead somewhere --- */
  function buildMenu(rows) {
    clearNode(dom.pgMenu);
    rows.forEach(function (row) {
      const button = makeButton(row.action, "", "", row.open);
      button.className = "menu-row";
      button.appendChild(makeSvgIcon(row.icon, ""));
      button.appendChild(el("span", "", row.label));
      dom.pgMenu.appendChild(button);
    });
  }

  PAGES.add = {
    size: "menu", node: "pg-menu", marks: [],
    title: function () { return t("pageAdd"); },
    open: function () {
      const to = function (name) { return function () { openPopup(name); }; };
      buildMenu([{ action: "add-group", icon: "chat", label: t("addGroup"), open: to("newgroup") }].concat(state.isOwner ? [
        { action: "add-bot", icon: "team", label: t("addBot"), open: to("newbot") },
        { action: "add-channel", icon: "channels", label: t("addChannel"), open: to("newchannel") }
      ] : []));
    }
  };

  function bindRows() {
    bindRovingTablist(dom.sessionsFilterBar);
    dom.listAddBtn.addEventListener("click", function () { openPopup("add", undefined, { from: dom.listAddBtn }); });
    dom.listSearch.addEventListener("input", renderChatRows);
    dom.chatRows.addEventListener("keydown", onRowKeys);
    dom.chatRows.addEventListener("focusin", function () { syncRowStops(); });
  }
