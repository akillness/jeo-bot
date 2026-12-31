  /* --- Page "phone", and the line under the head when something is not normal --- */
  const PHONE_I18N = {
    en: {
      phoneLead: "Your chats, on your phone too. The bots and your files stay on this computer.",
      phoneHere: "This phone is connected to your computer. The bots and the files are there.",
      phoneSetUp: "Address, code and devices",
      phoneReconnecting: "Connecting again…",
      phoneTryNow: "Try now",
      noAiLine: "No AI is connected. The bots cannot answer yet.",
      noAiPhone: "No AI is connected. Connect one on the computer that runs JeoBts.",
      noAiConnect: "Connect an AI",
      onlyWatching: "This page only watches. Nothing starts here.",
      testMode: "Test mode: no AI is asked."
    },
    ko: {
      phoneLead: "휴대폰에서도 같은 대화를 이어 갈 수 있습니다. 봇과 파일은 이 컴퓨터에 그대로 있습니다.",
      phoneHere: "이 휴대폰은 컴퓨터에 연결되어 있습니다. 봇과 파일은 컴퓨터에 있습니다.",
      phoneSetUp: "주소 · 코드 · 기기",
      phoneReconnecting: "다시 연결하는 중…",
      phoneTryNow: "지금 다시 시도",
      noAiLine: "연결된 AI가 없습니다. 봇이 아직 답할 수 없습니다.",
      noAiPhone: "연결된 AI가 없습니다. JeoBts가 실행 중인 컴퓨터에서 연결하세요.",
      noAiConnect: "AI 연결하기",
      onlyWatching: "보기 전용입니다. 여기서는 작업이 시작되지 않습니다.",
      testMode: "시험 모드: AI에게 묻지 않습니다."
    }
  };
  Object.assign(I18N.en, PHONE_I18N.en);
  Object.assign(I18N.ko, PHONE_I18N.ko);

  /* --- #connection-line --- */
  // `shown`: a connection that comes back at once is not worth a line.
  const connection = { state: "", shown: false, timer: null };
  const CONNECTION_WAIT_MS = 2000;

  /* "" or "lost". Without an argument only the line is drawn again. */
  function setConnection(next) {
    if (next !== undefined && next !== connection.state) {
      connection.state = next;
      connection.shown = false;
      if (connection.timer !== null) window.clearTimeout(connection.timer);
      connection.timer = next ? window.setTimeout(function () {
        connection.timer = null;
        connection.shown = true;
        renderConnectionLine();
      }, CONNECTION_WAIT_MS) : null;
    }
    renderConnectionLine();
  }

  /* What is not normal, the most important first: [name, text, button, what the button does]. */
  function connectionNote() {
    if (!state.authenticated) return null;
    if (connection.state && connection.shown) return ["lost", t("phoneReconnecting"), t("phoneTryNow"), connectNow];
    // Nothing is known before the first answer of the server.
    if (state.lastOrchAt === 0) return null;
    const ex = state.executor || {};
    if (state.agents && !state.providersVaultError && !ex.dry_run && !anAiIsConnected()) {
      return state.isOwner === false ? ["no-ai", t("noAiPhone")] : ["no-ai", t("noAiLine"), t("noAiConnect"), openAiSetup];
    }
    if (!ex.enabled) return ["watching", t("onlyWatching")];
    return ex.dry_run ? ["test", t("testMode")] : null;
  }

  function renderConnectionLine() {
    const box = dom.connectionLine;
    const note = connectionNote();
    const sig = note ? note.slice(0, 3).join("|") : "";
    if ((renderedSigs.get(box) || "") === sig) return;
    renderedSigs.set(box, sig);
    const restoreFocus = captureActionFocus(box);
    clearNode(box);
    box.hidden = !note;
    if (!note) return;
    box.className = "connection-line is-" + note[0];
    box.appendChild(el("span", "connection-text", note[1]));
    if (note[2]) box.appendChild(makeButton("connection:" + note[0], "btn-ghost btn-sm", note[2], note[3]));
    restoreFocus();
  }

  function connectNow() {
    state.sseAttempt = 0;
    connectSse();
  }

  /* --- Page "phone" --- */
  function renderPhone() {
    const sig = state.lang + state.isOwner;
    if (renderedSigs.get(dom.pgPhone) === sig) return;
    renderedSigs.set(dom.pgPhone, sig);
    const restoreFocus = captureActionFocus(dom.pgPhone);
    clearNode(dom.pgPhone);
    dom.pgPhone.appendChild(makeArt("phone", 360, 203));
    dom.pgPhone.appendChild(el("p", "page-lead", t(state.isOwner ? "phoneLead" : "phoneHere")));
    const list = el("div", "link-list");
    list.appendChild(makeLinkRow("phone-hosting", t(state.isOwner ? "phoneSetUp" : "pageHosting"), "", function () { openPopup("hosting"); }));
    dom.pgPhone.appendChild(list);
    restoreFocus();
  }

  PAGES.phone = {
    size: "page", node: "pg-phone", tip: "tipPhone", marks: [],
    title: function () { return t(state.isOwner ? "navPhone" : "navThisPhone"); },
    draw: renderPhone
  };

  /* The row in the list and the key 0 already open the page. */
  function bindPhone() {
  }

