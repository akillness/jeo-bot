  function getSelectedBotObj() {
    if (!state.selectedBot) return null;
    for (let i = 0; i < state.bots.length; i += 1) {
      if (state.bots[i].slug === state.selectedBot) return state.bots[i];
    }
    return null;
  }

  function getSessionById(id) {
    if (!id) return null;
    for (let i = 0; i < state.sessions.length; i += 1) {
      if (String(state.sessions[i].id) === String(id)) return state.sessions[i];
    }
    // The orch payload leaves archived sessions out; they are only in their own list.
    for (let i = 0; i < state.archivedSessions.length; i += 1) {
      if (String(state.archivedSessions[i].id) === String(id)) return state.archivedSessions[i];
    }
    return null;
  }

  function getRoomById(id) {
    if (!id) return null;
    for (let i = 0; i < state.rooms.length; i += 1) {
      if (String(state.rooms[i].id) === String(id)) return state.rooms[i];
    }
    return null;
  }

  /* How to call a bot of this room, as an example. The short name belongs to one bot only. */
  function roomCallExample(room) {
    const members = (room && room.members) || [];
    return atBot(members[0] || "jeo");
  }

  /* The names that more than one of these bots has, as [name, short names]. In a group such a name calls
     nobody. A name that is also the short name of one of them calls that one. */
  function sharedNames(slugs) {
    const found = new Map();
    slugs.forEach(function (slug) {
      const name = botName(slug).trim();
      const key = name.toLowerCase();
      if (slugs.indexOf(key) >= 0) return;
      if (!found.has(key)) found.set(key, [name, []]);
      found.get(key)[1].push(slug);
    });
    return Array.from(found.values()).filter(function (one) { return one[1].length > 1; });
  }

  function sharedNameText(names) {
    return names.map(function (one) { return tf("sameName", { name: one[0], bots: one[1].map(atBot).join(", ") }); }).join(" ");
  }

  /* The name of a bot among others: with its short name when another one is called the same. */
  function nameAmong(slug, slugs) {
    const name = botName(slug);
    const isShared = slugs.some(function (other) { return other !== slug && botName(other).trim().toLowerCase() === name.trim().toLowerCase(); });
    return isShared ? name + " " + atBot(slug) : name;
  }

  function getActiveSession() {
    if (!state.selectedSessionId) return null;
    return getSessionById(state.selectedSessionId);
  }

  // The open session whose own folder the message field shows. A new conversation has none yet.
  function getComposerSession() {
    const s = getActiveSession();
    return s && s.kind !== "room" ? s : null;
  }

  // Forget the open room and any load still in flight for it.
  function leaveRoom() {
    state.activeRoomDetail = null;
    state.roomFetchSeq += 1;
    state.roomDetailLoadingId = null;
  }

  // Refetch the room Chat shows now, which may no longer be the one an earlier request was for. One that
  // could not be loaded gets another try.
  function reloadActiveRoom() {
    const s = getActiveSession();
    const rid = (s && s.kind === "room" && s.room_id) || (!s && state.activeRoomDetail && state.activeRoomDetail.room && state.activeRoomDetail.room.id) ||
      (!s && isGroupFailed() && state.roomDetailLoadingId);
    return rid ? loadRoomDetail(rid) : Promise.resolve();
  }
