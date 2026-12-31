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

  /* How to call a bot of this room, as an example. Only the short name works, not the shown one. */
  function roomCallExample(room) {
    const members = (room && room.members) || [];
    return atBot(members[0] || "jeo");
  }

  function getActiveSession() {
    if (!state.selectedSessionId) return null;
    return getSessionById(state.selectedSessionId);
  }

  // The open session whose own mode, thinking and workspace the composer shows and edits. A new
  // conversation is stored with its first message; until then its choices are in `state.newOptions`.
  function getComposerSession() {
    if (state.newChat) return Object.assign({ id: "", kind: "direct", mode: null, thinking: null, workspace: "" }, state.newOptions);
    const s = getActiveSession();
    return s && s.kind !== "room" ? s : null;
  }

  function composerMode() {
    const sess = getComposerSession();
    if (sess) return safeStr(sess.mode);
    const bot = getSelectedBotObj();
    return bot ? safeStr(bot.execution_mode) : "";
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

  function routeBadgeText(task) {
    if (task.provider && task.model) return task.provider + "/" + task.model;
    if (task.model) return task.model;
    if (task.provider) return task.provider;
    if (task.route_summary) return truncate(task.route_summary, 28);
    return "";
  }

  function thinkingBadgeText(task) {
    const req = safeStr(task.requested_thinking);
    const eff = safeStr(task.effective_thinking);
    if (eff && req && eff !== req && req !== "auto") return req + "→" + eff;
    return eff || req;
  }

