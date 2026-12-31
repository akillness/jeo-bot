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

  function aboutSection(title, nodes) {
    const box = el("section", "about-part");
    if (title) box.appendChild(el("h3", "menu-group-title", title));
    nodes.forEach(function (node) { box.appendChild(node); });
    return box;
  }

  function buildAboutHead(chat) {
    const box = el("div", "about-head");
    if (chat.kind === "bot") box.appendChild(makeBotAvatar(chat.bot, "is-about"));
    else box.appendChild(makeRowFace({ kind: chat.kind === "channel" ? (chat.channel || chat.session).kind : "room", faces: chat.faces }));
    box.appendChild(el("strong", "about-name", chat.name));
    const bot = chat.kind === "bot" ? findBot(chat.bot) : null;
    const text = bot ? botDescription(bot) : (chat.kind === "room" ? chat.faces.map(botName).join(", ") : botName(chat.bot));
    if (text) box.appendChild(el("p", "about-text", text));
    return box;
  }

  function sessionsOfBot(slug) {
    return state.sessions.filter(function (s) { return s.kind === "direct" && s.bot_slug === slug && s.status !== "archived"; })
      .sort(function (a, b) { return a.updated_at < b.updated_at ? 1 : -1; });
  }

  /* How many conversations of this row are stored, with the archived ones. */
  function countEarlier(row) {
    const active = state.sessions.filter(function (s) { return s.status !== "archived"; });
    return active.concat(state.archivedSessions).filter(function (s) { return rowOfSession(s) === row; }).length;
  }

  function makeAllRow(chat) {
    return makeLinkRow("about-all", tf("aboutAll", { n: countEarlier(chat.row) }), "", function () { openPopup("earlier", chat.row); });
  }

  function buildEarlier(chat) {
    const all = sessionsOfBot(chat.bot);
    const go = function (key) { return function () { openChat(key); }; };
    const list = el("div", "link-list");
    list.appendChild(makeLinkRow("about-new", t("newChat"), "", function () { startNewChat(chat.bot); }));
    if (chat.key !== chatKey("bot", chat.bot)) list.appendChild(makeLinkRow("about-first", t("firstChat"), "", go(chatKey("bot", chat.bot))));
    all.filter(function (s) { return String(s.id) !== chat.key; }).slice(0, 5).forEach(function (s) {
      list.appendChild(makeLinkRow("about-chat:" + s.id, safeStr(s.title), rowTime(s.updated_at), go(String(s.id))));
    });
    if (countEarlier(chat.row) > 0) list.appendChild(makeAllRow(chat));
    return list;
  }

  /* The first conversation is not stored as one. Its older messages can only be hidden. */
  function buildHideOlder() {
    const box = el("div", "glass-card");
    const note = el("p", "form-hint", t("hideOlderNote"));
    const button = makeButton("about-hide", "btn-ghost btn-sm", t("aboutHide"), function () { closePopup(resetChat); });
    note.id = "about-hide-note";
    button.setAttribute("aria-describedby", note.id);
    box.appendChild(button);
    box.appendChild(note);
    return box;
  }

  /* The parts of the page from top to bottom: [name, what it was made from, how it is made]. */
  function aboutParts(chat) {
    const confirm = state.pendingConfirmKey;
    const parts = [["head", [chat.name, chat.faces.map(findBot), chat.bot], function () { return buildAboutHead(chat); }]];
    const here = function () {
      if (!chat.session) return;
      parts.push(["here", [chat.session, confirm, state.bots.length, state.rooms], function () { return aboutSection(t("aboutHere"), [buildSessionCard(chat.session)]); }]);
    };
    if (chat.kind === "bot") {
      const bot = findBot(chat.bot);
      const live = teamUi.live;
      parts.push(["earlier", [chat.key, sessionsOfBot(chat.bot), countEarlier(chat.row)], function () { return aboutSection(t("aboutEarlier"), [buildEarlier(chat)]); }]);
      here();
      const history = historyOf(chat.key);
      if (chat.key === chatKey("bot", chat.bot) && history.tasks.size + history.runs.size > 0) {
        parts.push(["hide", [], function () { return aboutSection(t("aboutHere"), [buildHideOlder()]); }]);
      }
      parts.push(["bot", [bot, confirm, hasBotEdits(chat.bot), live && [live.enabled, live.host_slug, live.led_runs]], function () { return aboutSection(t("aboutBot"), [buildFleetBotCard(bot)]); }]);
      if (live && live.enabled) {
        const leads = chat.bot === live.host_slug;
        parts.push(["team", [leads], function () {
          const row = makeLinkRow("about-team", t(leads ? "aboutTeam" : "aboutTeamRole"), leads ? t("rowLeads") : "", function () { openPopup("team"); });
          return aboutSection("", [makeLinkList([row])]);
        }]);
      }
    } else if (chat.kind === "room") {
      parts.push(["room", [chat.room, confirm], function () { return aboutSection(t("aboutGroup"), [buildFleetRoomCard(chat.room)]); }]);
      here();
    } else {
      const ch = chat.channel;
      if (ch) {
        parts.push(["channel", [ch, confirm, state.expandedChannelAudit.has(ch.name)], function () { return aboutSection(t("aboutChannel"), [buildChannelCard(ch)]); }]);
        if (state.isOwner) {
          parts.push(["thread", [ch.name], function () {
            const row = makeLinkRow("about-thread", t("aboutThread"), "", function () { openPopup("thread", ch.name); });
            return aboutSection("", [makeLinkList([row])]);
          }]);
        }
      }
      here();
    }
    // A group or a channel has one conversation. When it was archived there are more.
    const count = countEarlier(chat.row);
    if (chat.kind !== "bot" && count > (chat.session ? 1 : 0)) parts.push(["all", [count], function () { return aboutSection(t("aboutEarlier"), [makeLinkList([makeAllRow(chat)])]); }]);
    return parts;
  }

  function renderAbout() {
    // A field in it is being edited, or something in it is being pressed.
    if (isCardHeld(dom.pgAbout) || dom.pgAbout.querySelector("[data-busy]")) { state.dirty.page = true; return; }
    const chat = chatInfo(currentChatKey());
    reconcileChildren(dom.pgAbout, chat ? aboutParts(chat) : [], function (part) { return part[0]; }, function (part) {
      return JSON.stringify([state.lang, state.isOwner, chat.key, part[1]]);
    }, function (part) { return part[2](); });
  }

  PAGES.about = {
    size: "page", node: "pg-about", marks: ["sidebar", "sessions", "channels", "team"],
    title: function () {
      const chat = chatInfo(currentChatKey());
      return chat ? chat.name : t("title");
    },
    open: function () {
      loadOrch();
      loadArchivedSessions();
    },
    draw: renderAbout
  };

  function bindAbout() {
    dom.pgAbout.addEventListener("focusout", function (e) { if (isEditableElement(e.target)) flushHeldCards(); });
  }
