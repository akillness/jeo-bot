  /* --- Page "about": the chat, its earlier conversations and what belongs to it --- */
  /* A row that leads somewhere: name, a word at the end, an arrow. */
  function makeLinkRow(action, name, note, onClick) {
    const row = makeButton(action, "", "", onClick);
    row.className = "link-row";
    row.appendChild(el("span", "link-row-name", name));
    if (note) row.appendChild(el("span", "link-row-note", note));
    row.appendChild(makeSvgIcon("next", "is-sm"));
    return row;
  }

  function makeLinkList(rows) {
    const list = el("div", "link-list");
    rows.forEach(function (row) { list.appendChild(row); });
    return list;
  }

  /* A row that does something at once. It has no arrow, because it leads nowhere. */
  function makeActRow(action, label, onClick) {
    const row = makeButton(action, "", label, onClick);
    row.className = "link-row do-row";
    return row;
  }

  /* A row that takes something away. The first tap only asks, with other words on the same row. */
  function makeLossRow(action, key, label, sure, onSure) {
    const asks = state.pendingConfirmKey === key;
    const row = makeActRow(action, t(asks ? sure : label), function () {
      if (asks) onSure();
      else { state.pendingConfirmKey = key; redrawCards(); }
    });
    row.classList.add(asks ? "is-asking" : "is-loss");
    return row;
  }

  function aboutSection(title, nodes) {
    const box = el("section", "about-part");
    if (title) box.appendChild(el("h3", "menu-group-title", title));
    nodes.forEach(function (node) { box.appendChild(node); });
    return box;
  }

  /* Which chat the page is about: the open one, or the channel that was tapped on page "channels". */
  function aboutKey(arg) {
    const key = safeStr(arg) || currentChatKey();
    const sess = key.indexOf("channel:") === 0 ? channelSession(key.slice(8)) : null;
    return sess ? String(sess.id) : key;
  }

  // The row of the list that page "about" was opened for, "" once it is left.
  let aboutRow = "";
  // What is being removed on this device, or what is said to be gone. Nobody has to be told of it again.
  // The live connection may tell it before the answer to this device is here.
  let goingRow = "";

  /* The button that was pressed is not there any more: the focus goes on at `action`, or at the title. */
  function goOnAt(action) {
    if (!state.page) return;
    flushRender();
    focusAction(action);
    if (document.activeElement === document.body) dom.popupTitle.focus({ preventScroll: true });
  }

  /* What the page was about is gone. Another chat must not appear in its place. */
  function leaveAbout() {
    if (!isPage("about") || !aboutRow) return;
    aboutRow = "";
    if (topLayer().arg) backPopup();
    else closePopup();
  }

  function buildAboutHead(chat) {
    const box = el("div", "about-head");
    if (chat.kind === "bot") box.appendChild(makeBotAvatar(chat.bot, "is-about"));
    else box.appendChild(makeRowFace({ kind: chat.kind === "channel" ? (chat.channel || chat.session).kind : "room", faces: chat.faces }));
    const bot = chat.kind === "bot" ? findBot(chat.bot) : null;
    const line = el("div", "about-line");
    line.appendChild(el("strong", "about-name", chat.name));
    if (bot && bot.paused) line.appendChild(el("span", "chat-row-tag is-paused", t("rowPaused")));
    box.appendChild(line);
    const text = bot ? botDescription(bot) : (chat.kind === "channel" ? tf("aboutAnswers", { bot: botName(chat.bot) }) : "");
    if (text) box.appendChild(el("p", "about-text", text));
    return box;
  }

  function sessionsOfBot(slug) {
    return state.sessions.filter(function (s) { return s.kind === "direct" && s.bot_slug === slug && s.status !== "archived"; }).sort(lastUsedFirst);
  }

  /* The archive as it was loaded, without what was taken out of it somewhere else in the meantime. */
  function storedArchive() {
    const active = new Set(state.sessions.map(function (s) { return String(s.id); }));
    return state.archivedSessions.filter(function (s) { return !active.has(String(s.id)); });
  }

  /* How many conversations of this row are stored, with the archived ones. */
  function countEarlier(row) {
    return state.sessions.concat(storedArchive()).filter(function (s) { return rowOfSession(s) === row; }).length;
  }

  function makeAllRow(chat) {
    return makeLinkRow("about-all", t("aboutAll"), "", function () { openPopup("earlier", chat.row); });
  }

  /* The others with this bot that the page shows, and whether there are more: older or archived ones. */
  function otherSessions(chat) {
    const mine = sessionsOfBot(chat.bot);
    const others = mine.filter(function (s) { return String(s.id) !== chat.key; });
    return { shown: others.slice(0, 5), hasMore: others.length > 5 || countEarlier(chat.row) > mine.length };
  }

  /* When the first conversation was used last. It is not stored as one, so its messages have to tell. */
  function firstChatTime(slug) {
    const key = chatKey("bot", slug);
    const last = loadedMessages().find(function (item) { return item.key === key; });
    return last ? last.at : "";
  }

  function buildEarlier(chat) {
    const go = function (key) { return function () { openChat(key); }; };
    const first = makeLinkRow("about-new", t("newChat"), "", function () { startNewChat(chat.bot); });
    first.insertBefore(makeSvgIcon("pencil", "is-sm"), first.firstChild);
    const list = makeLinkList([first]);
    if (chat.key !== chatKey("bot", chat.bot)) list.appendChild(makeLinkRow("about-first", t("firstChat"), rowTime(firstChatTime(chat.bot)), go(chatKey("bot", chat.bot))));
    const others = otherSessions(chat);
    others.shown.forEach(function (s) {
      list.appendChild(makeLinkRow("about-chat:" + s.id, safeStr(s.title), rowTime(s.updated_at), go(String(s.id))));
    });
    if (others.hasMore) list.appendChild(makeAllRow(chat));
    return list;
  }

  /* The first conversation is not stored as one. Its older messages can only be hidden. */
  function buildHideOlder() {
    const row = makeActRow("about-hide", t("aboutHide"), function () { closePopup(resetChat); });
    const list = makeLinkList([row]);
    list.appendChild(explain(row, t("aboutHide"), "hideOlderNote"));
    return list;
  }

  function buildTeamRow(slug) {
    const live = teamUi.live;
    if (slug === live.host_slug) {
      const workers = ((teamUi.page || {}).config || {}).workers;
      const count = Array.isArray(workers) ? workers.filter(function (w) { return w.enabled && w.slug !== slug; }).length : 0;
      return makeLinkRow("about-team", t("aboutTeam"), count > 0 ? tf(count === 1 ? "aboutTeamOne" : "aboutTeamMany", { n: count }) : t("rowLeads"), function () { openPopup("team"); });
    }
    return makeLinkRow("about-team", t("aboutTeamRole"), "", function () {
      // Its part of the page stands open, and in sight.
      const key = "member:" + slug;
      teamUi.open.add(key);
      openPopup("team");
      loadTeam().then(function () {
        if (!isPage("team")) return;
        flushRender();
        focusAction("fold:" + key, true);
      });
    });
  }

  /* Is the bot in the team? Before the team is loaded nobody knows. */
  function isInTeam(slug) {
    const live = teamUi.live;
    if (!live || !live.enabled) return false;
    const workers = ((teamUi.page || {}).config || {}).workers;
    return slug === live.host_slug || (Array.isArray(workers) && workers.some(function (w) { return w.slug === slug; }));
  }

  /* The parts of the page from top to bottom: [name, what it was made from, how it is made]. */
  function aboutParts(chat) {
    const confirm = state.pendingConfirmKey;
    const parts = [["head", [chat.name, chat.faces.map(findBot), chat.bot], function () { return buildAboutHead(chat); }]];
    const here = function () {
      if (!chat.session) return;
      parts.push(["here", [chat.session, confirm], function () { return aboutSection(t("aboutHere"), [buildSessionCard(chat.session)]); }]);
    };
    if (chat.kind === "bot") {
      const bot = findBot(chat.bot);
      const live = teamUi.live;
      parts.push(["earlier", [chat.key, otherSessions(chat), firstChatTime(chat.bot)], function () { return aboutSection(t("aboutEarlier"), [buildEarlier(chat)]); }]);
      here();
      const history = historyOf(chat.key);
      if (chat.key === chatKey("bot", chat.bot) && history.tasks.size + history.runs.size > 0) {
        parts.push(["hide", [], function () { return aboutSection(t("aboutHere"), [buildHideOlder()]); }]);
      }
      parts.push(["bot", [bot, confirm, hasBotEdits(chat.bot), live && [live.enabled, live.host_slug, live.led_runs]], function () { return aboutSection(t("aboutBot"), [buildFleetBotCard(bot)]); }]);
      if (isInTeam(chat.bot)) {
        parts.push(["team", [live.host_slug, ((teamUi.page || {}).config || {}).workers], function () { return aboutSection("", [makeLinkList([buildTeamRow(chat.bot)])]); }]);
      }
    } else if (chat.kind === "room") {
      parts.push(["room", [chat.room, confirm, chat.room.members.map(findBot), groupWork(chat.room)], function () { return buildFleetRoomCard(chat.room); }]);
      here();
    } else {
      const ch = chat.channel;
      if (ch) parts.push(["channel", [ch, confirm, getRoomById(ch.room_id), ch.problems.length > 0 && [channelProblemText(ch.problems), isFixedInBot(ch.problems[0])]], function () { return aboutSection(t("aboutChannel"), [buildChannelCard(ch)]); }]);
      here();
    }
    // A group or a channel has one conversation. There are more when it was archived, or for single threads.
    const count = countEarlier(chat.row);
    const isThread = Boolean(chat.channel && chat.session && chat.session.external_thread_id);
    if (chat.kind !== "bot" && (isThread || count > (chat.session ? 1 : 0))) {
      parts.push(["all", [count, isThread], function () {
        const rows = isThread ? [makeLinkRow("about-main", t("aboutMain"), "", function () { openChat(chat.row); })] : [];
        return aboutSection(t("aboutEarlier"), [makeLinkList(rows.concat(count > 1 || !chat.session ? [makeAllRow(chat)] : []))]);
      }]);
    }
    return parts;
  }

  /* Is something in it being typed, chosen or pressed, or does it wait for the server? A switch keeps
     the focus after it was used, and that alone holds nothing. */
  function isAboutInUse() {
    const active = document.activeElement;
    const isOnSwitch = Boolean(active) && active.type === "checkbox" && !state.pressedTarget && dom.pgAbout.contains(active);
    return (!isOnSwitch && isCardHeld(dom.pgAbout)) || Boolean(dom.pgAbout.querySelector("[data-busy]"));
  }

  function renderAbout(arg) {
    if (isAboutInUse()) { state.dirty.page = true; return; }
    const chat = chatInfo(aboutKey(arg));
    if (!aboutRow) return;
    if (!chat || chat.row !== aboutRow) {
      // Another chat may just be opening.
      if (!chatInfo(aboutRow) && aboutRow !== goingRow) showToast(t("aboutGone"), "warn");
      leaveAbout();
      return;
    }
    reconcileChildren(dom.pgAbout, chat ? aboutParts(chat) : [], function (part) { return part[0]; }, function (part) {
      return JSON.stringify([state.lang, state.isOwner, chat.key, part[1]]);
    }, function (part) { return part[2](); });
  }

  PAGES.about = {
    size: "page", node: "pg-about", marks: ["sidebar", "sessions", "channels", "chat", "team"],
    title: function (arg) {
      const chat = chatInfo(aboutKey(arg));
      return chat ? chat.name : t("title");
    },
    open: function (arg) {
      aboutRow = (chatInfo(aboutKey(arg)) || {}).row || "";
      loadOrch();
      loadArchivedSessions();
      loadTeam();
      // What a channel needs names the AIs.
      loadProviders(false).then(function () { if (isPage("about")) scheduleRender({ page: true }); });
    },
    draw: renderAbout
  };

  function bindAbout() {
    dom.pgAbout.addEventListener("focusout", function (e) { if (isEditableElement(e.target)) flushHeldCards(); });
  }
