  /* The list on the left: the chats, and the three rows below them. */
  function renderSidebar() {
    leaveGoneChannel();
    renderChatRows();
    const waiting = waitingItems().length;
    setNavBadge(dom.navTasksBadge, waiting, tf("rowWaits", { n: waiting }));
    // Edits of the team that are not saved wait behind Settings.
    dom.navSettingsBadge.hidden = !(isTeamDirty() || isAnyBotDirty());
    dom.navSettingsBadge.className = "nav-badge is-dot";
    dom.navSettingsBadge.setAttribute("aria-label", t("notSaved"));
    dom.navSettingsBadge.title = t("notSaved");
  }

  /* The open chat of a channel you have not written to yet goes with its channel. Its bot stays. */
  function leaveGoneChannel() {
    const name = state.newChat && state.newChat.channel;
    if (!name || findChannel(name)) return;
    state.newChat = null;
    if (goingRow !== chatKey("channel", name)) showToast(t("aboutGone"), "warn");
    goingRow = chatKey("channel", name);
    markDirty({ topbar: true, chat: true, forceScrollThread: true });
  }

  function setNavBadge(badge, count, name) {
    badge.hidden = count === 0;
    badge.className = "nav-badge is-confirm";
    badge.textContent = String(count);
    badge.title = name;
    badge.setAttribute("aria-label", name);
  }
