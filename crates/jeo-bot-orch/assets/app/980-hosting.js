  /* ===== Devices & hosting: begin ===== */
  /* Signing in, the installable app, and the page "hosting" with the other ways to connect. */

  const HOSTING_I18N = {
    en: {
      hostPairTitle: "Connect this {device}",
      hostPairSubtitle: "Type the code that your computer shows. This device then stays signed in.",
      hostPairCodeLabel: "Pairing code",
      hostPairNameLabel: "Name of this device",
      hostPairSubmit: "Connect",
      hostPairWorking: "Connecting…",
      hostPairIosHint: "On iPhone and iPad, add this page to the Home Screen first and enter the code in the app. Safari and the app do not share the sign-in.",
      hostPairErrCode: "This code is wrong, used or expired. Make a new one and try again.",
      hostPairErrLimit: "Too many attempts. Wait a minute and try again.",
      hostUseToken: "Sign in with the access token",
      hostUsePairing: "Connect with a pairing code",
      hostSignInAgain: "Sign in again to continue on this browser.",
      hostOwnerOnly: "This change needs the computer that runs JeoBts.",
      hostNoAddress: "Phone access is switched off, so nobody can come in from outside. On the computer that runs JeoBts, open \"Use on your phone\" in the list.",
      hostWrongAddress: "The address of this page is not the one saved in JeoBts. On the computer that runs JeoBts, open \"Use on your phone\" in the list and scan the code there.",
      hostUpdated: "JeoBts was updated. Reload to use the new version.",
      hostIntro: "For another tunnel than Tailscale, for devices without a camera, and for everything about running in the background.",
      hostLoading: "Loading…",
      hostLoadFailed: "The devices and addresses could not be loaded.",
      hostRemoteNote: "These settings can only be changed on the computer that runs JeoBts.",
      hostStep1: "Your own address",
      hostAddressLabel: "Address of your tunnel",
      hostAddressHint: "Type the host name your tunnel shows, for example my-mac.example.ts.net. Leave it empty to allow this computer only.",
      hostAddressFlag: "Set by --public-origin when JeoBts was started.",
      hostEndsPhone: "Phone access through Tailscale is on. Another address here switches it off.",
      hostTunnelHint: "Your tunnel has to lead to JeoBts on this computer. With Tailscale by hand:",
      hostSave: "Save",
      hostSaved: "Saved.",
      hostConflict: "Someone changed these settings in the meantime. They are shown again below.",
      hostErr_https: "'{field}' needs https, not http. You can also type only the host name, for example my-mac.example.ts.net.",
      hostErr_port: "The port in '{field}' must be a number from 1 to 65535.",
      hostErr_host: "'{field}' takes only a host name, with a port if you need one. Leave out paths, user names and special characters.",
      hostErr_ip: "'{field}' must be a host name. An IP address does not work.",
      hostErr_localhost: "'{field}' must not be localhost. Leave it empty to allow this computer only.",
      hostErr_days: "'{field}' must be a whole number from 1 to 90.",
      hostStep2: "Connect a device",
      hostPairHint: "A code works once and for 5 minutes. Scan it with the new device, or open the address there and type the code.",
      hostPairLocalOnly: "Without an address, this link only opens on this computer.",
      hostNewCode: "Create pairing code",
      hostCodeLeft: "Valid for {time}",
      hostCodeExpired: "This code has expired.",
      hostCopy: "Copy",
      hostCopyCode: "Copy code",
      hostCopyLink: "Copy link",
      hostLastSeen: "Last used {time}",
      hostExpires: "signed in until {date}",
      hostRevoke: "Remove",
      hostRevokeSure: "Remove for good",
      hostRevoked: "Device removed. It is signed out everywhere.",
      hostTtlLabel: "Days a new device stays signed in",
      hostBackground: "Background work",
      hostSchedules: "Run scheduled jobs while JeoBts is open",
      hostChannels: "Listen to the same channels again after a restart",
      hostService: "Keep JeoBts running",
      hostServiceRunning: "This is the background service. It starts by itself when you log in.",
      hostServiceInstalled: "The background service is installed, but this window was started by hand. To use the service, close this one and run:",
      hostServiceMissing: "To start JeoBts by itself at every login, close this one and run:",
      hostServiceUnsupported: "Background services are not available on this system.",
      hostGuide: "Install as an app",
      hostInstallNow: "Install on this device",
      hostGuideIphone: "iPhone and iPad",
      hostGuideIphone1: "Scan the code with the camera and choose \"Put it on the home screen\".",
      hostGuideIphone2: "Tap Share, then Add to Home Screen.",
      hostGuideIphone3: "Open JeoBts from the Home Screen and tap \"Paste code\".",
      hostGuideAndroid: "Android",
      hostGuideAndroid1: "Scan the code with the camera. The phone connects by itself.",
      hostGuideAndroid2: "Tap Install when JeoBts asks, or open the Chrome menu and choose Install app or Add to Home screen.",
      hostGuideMac: "Mac",
      hostGuideMac1: "Open the address in Safari and choose File, then Add to Dock. In Chrome or Edge, click the install icon in the address bar.",
      hostGuideMac2: "Open the app and enter a pairing code if it asks for one.",
      hostGuideWindows: "Windows",
      hostGuideWindows1: "Open the address in Edge or Chrome.",
      hostGuideWindows2: "Click the install icon in the address bar.",
      hostGuideWindows3: "Open the app and enter a pairing code if it asks for one."
    },
    ko: {
      hostPairTitle: "이 {device} 연결하기",
      hostPairSubtitle: "컴퓨터에 나오는 코드를 입력하세요. 그러면 이 기기는 로그인 상태로 유지됩니다.",
      hostPairCodeLabel: "연결 코드",
      hostPairNameLabel: "이 기기의 이름",
      hostPairSubmit: "연결",
      hostPairWorking: "연결 중…",
      hostPairIosHint: "iPhone과 iPad에서는 먼저 이 페이지를 홈 화면에 추가한 뒤, 추가된 앱에서 코드를 입력하세요. Safari와 앱은 로그인을 공유하지 않습니다.",
      hostPairErrCode: "코드가 틀렸거나 이미 사용했거나 만료되었습니다. 새 코드를 만들어 다시 시도하세요.",
      hostPairErrLimit: "시도 횟수가 너무 많습니다. 1분 뒤에 다시 시도하세요.",
      hostUseToken: "접속 토큰으로 로그인",
      hostUsePairing: "연결 코드로 연결",
      hostSignInAgain: "이 브라우저에서 계속하려면 다시 로그인하세요.",
      hostOwnerOnly: "이 변경은 JeoBts가 실행 중인 컴퓨터에서만 할 수 있습니다.",
      hostNoAddress: "휴대폰 접속이 꺼져 있어서 외부에서 접속할 수 없습니다. JeoBts가 실행 중인 컴퓨터의 대화 목록에서 '휴대폰에서 쓰기'를 여세요.",
      hostWrongAddress: "이 페이지의 주소가 JeoBts에 저장된 주소와 다릅니다. JeoBts가 실행 중인 컴퓨터의 대화 목록에서 '휴대폰에서 쓰기'를 열고 거기 나오는 코드를 스캔하세요.",
      hostUpdated: "JeoBts가 업데이트되었습니다. 새로고침하면 새 버전을 사용합니다.",
      hostIntro: "Tailscale이 아닌 다른 터널을 쓰거나, 카메라가 없는 기기를 연결하거나, 백그라운드 실행을 설정할 때 여기를 사용하세요.",
      hostLoading: "불러오는 중…",
      hostLoadFailed: "기기와 주소를 불러오지 못했습니다.",
      hostRemoteNote: "이 설정은 JeoBts가 실행 중인 컴퓨터에서만 바꿀 수 있습니다.",
      hostStep1: "직접 정한 주소",
      hostAddressLabel: "터널 주소",
      hostAddressHint: "터널이 알려 주는 호스트 이름을 입력하세요. 예: my-mac.example.ts.net. 비워 두면 이 컴퓨터에서만 접속할 수 있습니다.",
      hostAddressFlag: "JeoBts를 시작할 때 --public-origin으로 지정한 주소입니다.",
      hostEndsPhone: "지금은 Tailscale로 휴대폰 접속이 켜져 있습니다. 여기서 다른 주소를 저장하면 꺼집니다.",
      hostTunnelHint: "터널이 이 컴퓨터의 JeoBts로 연결되어야 합니다. Tailscale을 직접 설정하려면:",
      hostSave: "저장",
      hostSaved: "저장했습니다.",
      hostConflict: "그사이 다른 곳에서 설정이 바뀌었습니다. 바뀐 설정을 아래에 다시 표시했습니다.",
      hostErr_https: "'{field}'에는 http가 아니라 https 주소가 필요합니다. my-mac.example.ts.net처럼 호스트 이름만 입력해도 됩니다.",
      hostErr_port: "'{field}'의 포트는 1에서 65535 사이의 숫자여야 합니다.",
      hostErr_host: "'{field}'에는 호스트 이름만 입력하세요. 필요하면 포트를 붙일 수 있습니다. 경로, 사용자 이름, 특수 문자는 쓸 수 없습니다.",
      hostErr_ip: "'{field}'에는 IP 주소를 쓸 수 없습니다. 호스트 이름을 입력하세요.",
      hostErr_localhost: "'{field}'에는 localhost를 쓸 수 없습니다. 비워 두면 이 컴퓨터에서만 접속할 수 있습니다.",
      hostErr_days: "'{field}'에는 1에서 90 사이의 정수를 입력하세요.",
      hostStep2: "기기 연결",
      hostPairHint: "코드는 5분 동안 한 번만 쓸 수 있습니다. 새 기기로 스캔하거나, 그 기기에서 주소를 열고 코드를 입력하세요.",
      hostPairLocalOnly: "주소가 없으면 이 링크는 이 컴퓨터에서만 열립니다.",
      hostNewCode: "연결 코드 만들기",
      hostCodeLeft: "남은 시간 {time}",
      hostCodeExpired: "만료된 코드입니다.",
      hostCopy: "복사",
      hostCopyCode: "코드 복사",
      hostCopyLink: "링크 복사",
      hostLastSeen: "마지막 사용 {time}",
      hostExpires: "로그인 유지 기한 {date}",
      hostRevoke: "제거",
      hostRevokeSure: "정말 제거",
      hostRevoked: "기기를 제거했습니다. 그 기기에서는 즉시 로그아웃됩니다.",
      hostTtlLabel: "새 기기의 로그인 유지 일수",
      hostBackground: "백그라운드 작업",
      hostSchedules: "JeoBts가 켜져 있는 동안 예약 작업 실행",
      hostChannels: "다시 시작한 뒤에도 같은 채널을 계속 수신",
      hostService: "JeoBts 계속 켜 두기",
      hostServiceRunning: "백그라운드 서비스로 실행 중입니다. 로그인하면 자동으로 시작됩니다.",
      hostServiceInstalled: "백그라운드 서비스가 설치되어 있지만 지금은 직접 실행한 상태입니다. 서비스를 쓰려면 지금 실행을 끝내고 다음을 실행하세요:",
      hostServiceMissing: "로그인할 때마다 자동으로 시작하려면 지금 실행을 끝내고 다음을 실행하세요:",
      hostServiceUnsupported: "이 시스템에서는 백그라운드 서비스를 쓸 수 없습니다.",
      hostGuide: "앱으로 설치",
      hostInstallNow: "이 기기에 설치",
      hostGuideIphone: "iPhone과 iPad",
      hostGuideIphone1: "카메라로 코드를 스캔하고 '홈 화면에 추가'를 고릅니다.",
      hostGuideIphone2: "공유를 누르고 홈 화면에 추가를 선택합니다.",
      hostGuideIphone3: "홈 화면에서 JeoBts를 열고 '코드 붙여넣기'를 누릅니다.",
      hostGuideAndroid: "Android",
      hostGuideAndroid1: "카메라로 코드를 스캔합니다. 휴대폰이 자동으로 연결됩니다.",
      hostGuideAndroid2: "JeoBts가 물으면 설치를 누르거나, Chrome 메뉴에서 앱 설치 또는 홈 화면에 추가를 선택합니다.",
      hostGuideMac: "Mac",
      hostGuideMac1: "Safari에서 주소를 열고 파일 메뉴의 Dock에 추가를 선택합니다. Chrome이나 Edge에서는 주소창의 설치 아이콘을 누릅니다.",
      hostGuideMac2: "앱을 열고 연결 코드를 물으면 입력합니다.",
      hostGuideWindows: "Windows",
      hostGuideWindows1: "Edge나 Chrome에서 주소를 엽니다.",
      hostGuideWindows2: "주소창의 설치 아이콘을 누릅니다.",
      hostGuideWindows3: "앱을 열고 연결 코드를 물으면 입력합니다."
    }
  };
  Object.assign(I18N.en, HOSTING_I18N.en);
  Object.assign(I18N.ko, HOSTING_I18N.ko);

  const hostingUi = {
    data: null,
    failed: false,
    busy: null,
    fetchSeq: 0,
    pair: null,
    making: false,
    pairTimer: null,
    arrived: "",
    addressDraft: null,
    wantsAddress: false,
    revokeAsk: null,
    askedAt: 0,
    tries: 0,
    openGuide: "",
    installPrompt: null,
    usePairing: false,
    section: byId("hosting-section"),
    pairForm: byId("pair-form"),
    pairCode: byId("pair-code-input"),
    pairName: byId("pair-name-input"),
    pairError: byId("pair-error"),
    pairSubmit: byId("pair-submit-btn"),
    modeToggle: byId("auth-mode-toggle")
  };

  /* The server sends the QR code as rows of 0 and 1. Always black on white, with its white border:
     nothing else can be scanned everywhere. */
  function makeQrSvg(rows, labelKey) {
    const quiet = 4;
    const side = rows.length + quiet * 2;
    let path = "";
    rows.forEach(function (row, y) {
      Array.from(row).forEach(function (dark, x) {
        if (dark === "1") path += "M" + (x + quiet) + " " + (y + quiet) + "h1v1h-1z";
      });
    });
    const svg = svgEl("svg", { viewBox: "0 0 " + side + " " + side, class: "qr", role: "img", "aria-label": t(labelKey), "shape-rendering": "crispEdges" });
    svg.appendChild(svgEl("rect", { width: side, height: side, fill: "#ffffff" }));
    svg.appendChild(svgEl("path", { d: path, fill: "#000000" }));
    return svg;
  }

  /* --- CSRF token: given out only when signing in, shared by the tabs of this address --- */
  function readCsrfToken() {
    return safeStorageGet(STORAGE_CSRF_KEY) || state.csrfToken;
  }

  function storeCsrfToken(token) {
    state.csrfToken = token;
    if (token) {
      safeStorageSet(STORAGE_CSRF_KEY, token);
      return;
    }
    try { window.localStorage.removeItem(STORAGE_CSRF_KEY); } catch (_err) { /* storage is off */ }
  }

  /* --- What this device is --- */
  function isLocalAddress() {
    return ["127.0.0.1", "localhost", "[::1]"].indexOf(window.location.hostname) >= 0;
  }

  function guessDeviceName() {
    const ua = navigator.userAgent;
    if (/iPhone/.test(ua)) return "iPhone";
    if (/iPad/.test(ua) || (/Macintosh/.test(ua) && navigator.maxTouchPoints > 1)) return "iPad";
    if (/Android/.test(ua)) return "Android";
    if (/Windows/.test(ua)) return "Windows";
    if (/Macintosh/.test(ua)) return "Mac";
    return "";
  }

  function isIos() {
    return ["iPhone", "iPad"].indexOf(guessDeviceName()) >= 0;
  }

  /* Opened from the home screen or the dock, not in a tab. */
  function isInstalled() {
    return window.navigator.standalone === true || window.matchMedia("(display-mode: standalone)").matches;
  }

  /* "Connect this iPhone", "Connect this device". */
  function deviceWord() {
    const name = guessDeviceName();
    return isIos() ? name : t(name === "Android" ? "phoneWordPhone" : "phoneWordDevice");
  }

  /* --- Signing in: one card with several screens ---
     `token` and `code` are the two forms. The others stand in `more`: `connecting` with the code of a
     scanned link, `ios` and `steps` on an iPhone, `wait` while the computer does not answer.
     `code`: from the link and not used yet. `sent`: the code that went out. `open`: the chat that came
     with it. `why`: the key of the reason that is shown at the form. `here`: this iPhone uses Safari. */
  const signIn = { screen: "", code: "", sent: "", open: "", why: "", here: false, tries: 0, copied: false, more: null, note: null, sig: "" };

  function takePairCodeFromAddress() {
    const match = /^#pair=([A-Za-z0-9-]{1,32})$/.exec(window.location.hash);
    if (!match) return;
    window.history.replaceState(null, "", window.location.pathname);
    // Whoever is signed in is connected already. The code stays good for another device.
    if (state.authenticated) return;
    signIn.code = match[1];
    hostingUi.usePairing = true;
    if (dom.authOverlay.hidden || net.starting) showSignIn("connecting");
    else useLinkCode();
  }

  function showSignIn(screen) {
    const fresh = signIn.screen !== screen || dom.authOverlay.hidden;
    signIn.screen = screen;
    dom.authOverlay.hidden = false;
    applyPairingScreen();
    if (!fresh) return;
    syncModalInert();
    window.setTimeout(focusSignIn, 20);
  }

  /* The server knows nobody here: with the code of a link the device connects, else somebody has to
     sign in. On an iPhone the app and Safari have separate sign-ins, so the owner chooses first. */
  function askToSignIn(hadToken) {
    if (signIn.code) { useLinkCode(); return; }
    if (signIn.sent) {
      const code = signIn.sent;
      signIn.sent = "";
      hostingUi.usePairing = true;
      showAuthOverlay("");
      hostingUi.pairCode.value = code;
      showPairError("phoneMaybeUsed");
      return;
    }
    showAuthOverlay(hadToken && !isLocalAddress() ? deviceText("phoneRemoved") : "");
  }

  function useLinkCode() {
    if (isIos() && !isInstalled() && !signIn.here) { showSignIn("ios"); return; }
    showSignIn("connecting");
    // A page that was loaded ahead, or in a tab nobody looks at, must not use the code up.
    if (document.visibilityState === "visible") connectWithCode(signIn.code, hostingUi.pairName.value.trim());
  }

  /* A code goes out once. Whether it was used although no answer came, the server says: see bootstrapSession(). */
  async function connectWithCode(code, name) {
    signIn.code = "";
    signIn.why = "";
    const res = await apiFetch("/api/ui/pair", { method: "POST", limit: PAIR_WAIT_MS, body: { code: code, label: name || guessDeviceName() } });
    if (res.ok && res.data && res.data.csrf_token) {
      hostingUi.pairCode.value = "";
      signIn.sent = "";
      signIn.open = safeStr(res.data.open && res.data.open.key);
      storeCsrfToken(res.data.csrf_token);
      await bootstrapSession();
      return true;
    }
    const own = safeStr(res.data && res.data.error);
    if (res.status === 0) signIn.sent = code;
    // Nobody has looked at the code: it is still good.
    else if (own === "too_many_connections" || (!own && [403, 502, 503, 504].indexOf(res.status) >= 0)) signIn.code = code;
    if (!signIn.code && !signIn.sent) { showCodeForm(res); return false; }
    showSignIn("connecting");
    if (signIn.sent) { bootstrapSession(); return false; }
    // Not in a loop: each time a little later.
    net.starting = true;
    loseConnection();
    tellWhy(whyLost(res), extractErrMsg(res.data, res.status));
    net.attempt = signIn.tries;
    signIn.tries += 1;
    scheduleSseReconnect();
    return false;
  }

  /* The code was refused: the form for typing one, with the reason. */
  function showCodeForm(res) {
    hostingUi.usePairing = true;
    showSignIn("code");
    const key = res.status === 401 ? "hostPairErrCode" : (res.status === 429 ? "hostPairErrLimit" : "");
    showPairError(key || extractErrMsg(res.data, res.status));
  }

  /* `key`: the key of a text, or what the server said. */
  function showPairError(key) {
    signIn.why = key;
    hostingUi.pairError.hidden = !key;
    hostingUi.pairError.textContent = key ? t(key) : "";
  }

  /* Only the form changes: another tab may be signed in, so the stored token stays. */
  function switchSignInForm() {
    signIn.screen = hostingUi.usePairing ? "code" : "token";
    dom.authError.hidden = true;
    showPairError("");
    applyPairingScreen();
    focusSignIn();
  }

  function applyPairingScreen() {
    const screen = signIn.screen || (hostingUi.usePairing ? "code" : "token");
    const isForm = screen === "token" || screen === "code";
    const iosApp = isIos() && isInstalled();
    dom.authOverlay.setAttribute("data-screen", screen);
    dom.authForm.hidden = screen !== "token";
    hostingUi.pairForm.hidden = screen !== "code";
    hostingUi.modeToggle.hidden = !isForm;
    if (dom.authTitle.textContent !== signInTitle(screen)) dom.authTitle.textContent = signInTitle(screen);
    // That the session has ended is said first, not below the fields.
    const ended = screen === "code" && Boolean(signIn.why) && signIn.why === deviceKey("phoneRemoved");
    dom.authSubtitle.textContent = isForm ? t(ended ? signIn.why : (screen === "code" ? "hostPairSubtitle" : "authSubtitle")) : "";
    dom.authSubtitle.hidden = !isForm;
    byId("pair-code-label").textContent = t(iosApp ? "phoneOrType" : "hostPairCodeLabel");
    byId("pair-name-label").textContent = t("hostPairNameLabel");
    byId("pair-ios-hint").textContent = t("hostPairIosHint");
    byId("pair-ios-hint").hidden = !isIos() || iosApp || signIn.here;
    if (!hostingUi.pairSubmit.disabled) hostingUi.pairSubmit.textContent = t("hostPairSubmit");
    hostingUi.pairSubmit.classList.toggle("btn-primary", !iosApp);
    hostingUi.pairSubmit.classList.toggle("btn-ghost", iosApp);
    hostingUi.modeToggle.textContent = t(screen === "code" ? "hostUseToken" : "hostUsePairing");
    if (signIn.why) showPairError(signIn.why);
    if (ended) hostingUi.pairError.hidden = true;
    // The pictures are only loaded when somebody sees them.
    if (!dom.authOverlay.hidden) drawSignIn(screen);
  }

  function signInTitle(screen) {
    if (screen === "code") return tf("hostPairTitle", { device: deviceWord() });
    if (screen === "connecting") return tf(deviceKey("phoneConnecting"), { name: window.location.hostname.split(".")[0] });
    if (screen === "ios") return tf("phoneIosTitle", { device: guessDeviceName() });
    if (screen === "steps") return t("phoneIosStepsTitle");
    // The same sentences as in the line under the head.
    if (screen === "wait") return connectionWords();
    return t("authTitle");
  }

  /* What a screen has besides the two forms. */
  function drawSignIn(screen) {
    if (!signIn.more) {
      dom.authTitle.tabIndex = -1;
      dom.authTitle.setAttribute("aria-live", "polite");
      dom.authTitle.setAttribute("aria-describedby", "auth-subtitle");
      const line = el("div", "auth-title-line");
      dom.authTitle.parentNode.insertBefore(line, dom.authTitle);
      line.appendChild(dom.authTitle);
      signIn.tip = el("span", "auth-title-tip");
      line.appendChild(signIn.tip);
      signIn.more = el("div", "sign-in-more");
      dom.authSubtitle.parentNode.insertBefore(signIn.more, dom.authSubtitle.nextSibling);
      signIn.note = el("p", "form-hint");
      signIn.note.id = "pair-no-code";
      // What is wrong with the code stands below the code, not below the name of the device.
      hostingUi.pairCode.setAttribute("aria-describedby", "pair-error pair-no-code");
      hostingUi.pairForm.insertBefore(signIn.note, hostingUi.pairCode.nextSibling);
      hostingUi.pairForm.insertBefore(hostingUi.pairError, signIn.note);
    }
    signIn.note.textContent = t("phoneNoCode");
    const sig = [state.lang, screen, signIn.code, signIn.copied, isIos() && isInstalled()].join("|");
    if (signIn.sig === sig) return;
    signIn.sig = sig;
    const box = signIn.more;
    const restoreFocus = captureActionFocus(box);
    clearNode(dom.authLogoSlot);
    dom.authLogoSlot.appendChild(screen === "wait" ? makeArt("sleep", 140, 112) : makeArt("hello", 120, 135));
    clearNode(box);
    clearNode(signIn.tip);
    const add = function (action, className, key, run) { box.appendChild(makeButton(action, "auth-submit " + className, t(key), run)); };
    if (screen === "wait") add("sign-in:try", "btn-primary", "phoneTryNow", connectNow);
    if (screen === "code" && isIos() && isInstalled()) add("sign-in:paste", "btn-primary", "phonePaste", pasteCode);
    if (screen === "ios") {
      add("sign-in:home", "btn-primary", "phoneIosApp", goToHomeScreen);
      add("sign-in:here", "btn-ghost", "phoneIosHere", openHere);
      box.appendChild(el("p", "sign-in-note", t("phoneSoon")));
      signIn.tip.appendChild(infoDot(signInTitle(screen), "phoneIosTip"));
    }
    if (screen === "steps") {
      box.appendChild(makeHomeSteps(["phoneIosStep1", "phoneIosStep2", "phoneIosStep3"]));
      box.appendChild(el("p", "sign-in-note", t(signIn.copied ? "phoneCodeCopied" : "phoneCodeHere")));
      const row = el("div", "sign-in-code");
      row.appendChild(el("code", "phone-code", signIn.code));
      row.appendChild(makeButton("sign-in:copy", "btn-ghost btn-sm", t("hostCopy"), copyCode));
      box.appendChild(row);
      box.appendChild(el("p", "sign-in-note", t("phoneSoon")));
      add("sign-in:here", "btn-ghost", "phoneIosHere", openHere);
    }
    restoreFocus();
  }

  /* Numbered steps. The share sign of Safari stands beside its name. */
  function makeHomeSteps(keys) {
    const list = el("ol", "phone-steps");
    keys.forEach(function (key) {
      const item = el("li", "", t(key));
      if (key === "phoneIosStep1") item.appendChild(makeShareIcon());
      list.appendChild(item);
    });
    return list;
  }

  function makeShareIcon() {
    const svg = svgEl("svg", { viewBox: "0 0 24 24", fill: "none", stroke: "currentColor", "stroke-width": "1.9", "stroke-linecap": "round", "stroke-linejoin": "round", "aria-hidden": "true", class: "svg-icon" });
    svg.appendChild(svgEl("path", { d: "M12 15V3m-4 4 4-4 4 4M7 11H5v10h14V11h-2" }));
    return svg;
  }

  function goToHomeScreen() {
    copyCode();
    showSignIn("steps");
  }

  /* A code that was only copied is still good: it is for the app on the home screen. */
  function copyCode() {
    if (!navigator.clipboard || !navigator.clipboard.writeText) return;
    navigator.clipboard.writeText(signIn.code).then(function () {
      signIn.copied = true;
      say(t("phoneCodeCopied") + " " + signIn.code);
      applyPairingScreen();
    }, function () { /* it stands there and can be selected */ });
  }

  function openHere() {
    const code = signIn.code;
    signIn.here = true;
    showSignIn("connecting");
    connectWithCode(code, hostingUi.pairName.value.trim());
  }

  /* Takes a code, or the whole link with it. Without leave to read, the code can be typed. */
  async function pasteCode() {
    let text = "";
    try { text = await navigator.clipboard.readText(); } catch (_err) { text = ""; }
    const found = /(?:#pair=|^)\s*([A-Za-z0-9]{5}-?[A-Za-z0-9]{5})\s*$/.exec(text.trim());
    if (!found) {
      showPairError(text ? "phoneNotACode" : "phonePasteOff");
      hostingUi.pairCode.focus();
      return;
    }
    hostingUi.pairCode.value = found[1].toUpperCase();
    submitPairing();
  }

  /* A screen without a field is read from its title on. So is a form on a phone: the keyboard would
     cover half of it. */
  function focusSignIn() {
    if (dom.authOverlay.hidden) return;
    const isForm = signIn.screen === "token" || signIn.screen === "code";
    if (!isForm || window.matchMedia("(pointer: coarse)").matches) dom.authTitle.focus();
    else if (signIn.screen === "token") dom.authTokenInput.focus();
    else if (hostingUi.pairCode.value) hostingUi.pairSubmit.focus();
    else hostingUi.pairCode.focus();
  }

  async function submitPairing(e) {
    if (e) e.preventDefault();
    const code = hostingUi.pairCode.value.trim();
    if (!code || hostingUi.pairSubmit.disabled) return;
    showPairError("");
    hostingUi.pairSubmit.disabled = true;
    hostingUi.pairSubmit.textContent = t("hostPairWorking");
    try { await connectWithCode(code, hostingUi.pairName.value.trim()); }
    finally {
      hostingUi.pairSubmit.disabled = false;
      hostingUi.pairSubmit.textContent = t("hostPairSubmit");
    }
  }

  /* After signing in: the chat that came with the code, else where this device was last. */
  async function openFirstPlace() {
    const key = signIn.open;
    signIn.open = "";
    if (key) {
      safeStorageSet(STORAGE_PLACE_KEY, JSON.stringify({ key: key }));
      // The first answer of the server has the bots only: groups and stored conversations come with this one.
      if (!chatInfo(key)) await loadOrch().catch(function () {});
      if (!state.authenticated) return;
    }
    openLastPlace();
  }

  /* --- Page "hosting" --- */
  async function loadHosting() {
    hostingUi.fetchSeq += 1;
    const seq = hostingUi.fetchSeq;
    const res = await apiFetch("/api/ui/hosting");
    if (seq !== hostingUi.fetchSeq) return;
    if (res.status === 401) { showAuthOverlay(t("hostSignInAgain")); return; }
    hostingUi.failed = !res.ok;
    if (res.ok) hostingUi.data = res.data;
    redrawHosting();
  }

  function redrawHosting() {
    if (!isPage("hosting") && !isPage("phone") && !isPage("channels")) return;
    state.dirty.page = true;
    flushRender();
  }

  function openHostingAddress() {
    hostingUi.wantsAddress = true;
    openPopup("hosting");
    focusAddress();
  }

  /* The field comes with the answer of the server. */
  function focusAddress() {
    const field = byId("hosting-address");
    if (!hostingUi.wantsAddress || !field) return;
    hostingUi.wantsAddress = false;
    field.focus();
  }

  function clearHosting() {
    hostingUi.fetchSeq += 1;
    hostingUi.data = null;
    hostingUi.failed = false;
    hostingUi.addressDraft = null;
    hostingUi.wantsAddress = false;
    hostingUi.revokeAsk = null;
    dropPairCode();
    clearPhone();
    clearNode(hostingUi.section);
  }

  function dropPairCode() {
    if (hostingUi.pairTimer !== null) window.clearInterval(hostingUi.pairTimer);
    hostingUi.pairTimer = null;
    hostingUi.pair = null;
  }

  /* One change after the other. What is pressed while another one is on its way waits for it: a device
     that was not removed, or a switch that only looks switched on, would be worse than the wait.
     `makeBody` runs when it is its turn, so it knows what the one before has changed. */
  async function postHosting(path, makeBody) {
    while (hostingUi.busy) await hostingUi.busy;
    if (!state.authenticated) return null;
    const turn = apiFetch("/api/ui/hosting" + path, { method: "POST", body: makeBody() });
    hostingUi.busy = turn;
    const res = await turn;
    hostingUi.busy = null;
    if (res.ok) {
      if (path === "/config") {
        hostingUi.fetchSeq += 1;
        hostingUi.data = res.data;
      }
      return res.data;
    }
    // The address is saved all the same. Only the entry for the old one is still in Tailscale.
    if (res.data && res.data.error === "phone_entry_left") {
      hostingUi.busy = loadHosting();
      await hostingUi.busy;
      hostingUi.busy = null;
      return { left: res.data.command };
    }
    // Whatever was switched on the page has to go back.
    hostingUi.tries += 1;
    if (res.status === 401) { showAuthOverlay(t("hostSignInAgain")); return null; }
    if (res.data && res.data.error === "conflict") {
      showToast(t("hostConflict"), "warn");
      hostingUi.addressDraft = null;
    } else if (state.authenticated) {
      const why = "hostErr_" + safeStr(res.data && res.data.reason);
      const field = t(why === "hostErr_days" ? "hostTtlLabel" : "hostAddressLabel");
      showToast(HOSTING_I18N.en[why] ? tf(why, { field: field }) : hostingRefusal(res), "error");
    }
    loadHosting();
    return null;
  }

  /* Known codes have words of the page; what the server says in English is the last resort. */
  function hostingRefusal(res) {
    const data = res.data || {};
    const known = data.error && PHONE_I18N.en["phoneErr_" + data.error];
    return known || !data.message ? extractErrMsg(data, res.status) : safeStr(data.message);
  }

  async function saveHosting(change) {
    const data = await postHosting("/config", function () {
      return Object.assign({ expected_updated_at: hostingUi.data ? hostingUi.data.config.updated_at : null }, change);
    });
    if (!data) return;
    if (change.public_origin !== undefined) {
      hostingUi.addressDraft = null;
      phoneUi.left = data.left ? { command: data.left, failed: true } : null;
      dropPairCode();
      dropPhoneCode();
    }
    showToast(t("hostSaved"), "success");
    redrawHosting();
  }

  /* A new code, with the chat that is open here: the device goes on there. Null: refused, and said so. */
  async function askPairCode() {
    const key = currentChatKey().replace(/^new:/, "bot:");
    const data = await postHosting("/pair-code", function () { return key && key.indexOf("channel:") !== 0 ? { open: { key: key } } : {}; });
    if (!data) return null;
    return { code: data.code, url: data.url, qr: data.qr, isPublic: data.is_public, endsAt: Date.now() + data.expires_in_secs * 1000 };
  }

  async function createPairCode() {
    if (hostingUi.making) return;
    hostingUi.making = true;
    const before = new Set((hostingUi.data ? hostingUi.data.devices : []).map(function (device) { return device.id; }));
    const pair = await askPairCode();
    hostingUi.making = false;
    if (!pair) return;
    dropPairCode();
    hostingUi.arrived = "";
    hostingUi.pair = Object.assign(pair, { before: before });
    hostingUi.pairTimer = window.setInterval(tickPairCode, 1000);
    redrawHosting();
  }

  function secondsLeft(pair) {
    return Math.max(0, Math.ceil((pair.endsAt - Date.now()) / 1000));
  }

  function formatPairLeft(seconds) {
    const rest = seconds % 60;
    return Math.floor(seconds / 60) + ":" + (rest < 10 ? "0" : "") + rest;
  }

  /* Once a second: the countdown, and whether the new device has arrived. */
  function tickPairCode() {
    const left = secondsLeft(hostingUi.pair);
    const clock = byId("hosting-pair-left");
    if (clock) clock.textContent = tf("hostCodeLeft", { time: formatPairLeft(left) });
    if (left === 0) {
      window.clearInterval(hostingUi.pairTimer);
      hostingUi.pairTimer = null;
      redrawHosting();
    } else if (left % 5 === 0 && isPage("hosting") && !document.hidden) {
      watchForNewDevice();
    }
  }

  async function watchForNewDevice() {
    const pair = hostingUi.pair;
    const res = await apiFetch("/api/ui/hosting");
    if (!res.ok || !pair || hostingUi.pair !== pair) return;
    const fresh = res.data.devices.find(function (device) { return !pair.before.has(device.id); });
    if (!fresh) return;
    hostingUi.data = res.data;
    hostingUi.arrived = fresh.label;
    dropPairCode();
    redrawHosting();
    say(tf("phone_connected_title", { device: fresh.label }));
  }

  /* Asks once more at the same place, then removes the device. */
  async function revokeDevice(id) {
    if (hostingUi.revokeAsk !== id) {
      hostingUi.revokeAsk = id;
      hostingUi.askedAt = Date.now();
      redrawHosting();
      return;
    }
    // The second click of a double click is no answer.
    if (Date.now() - hostingUi.askedAt < 400) return;
    hostingUi.revokeAsk = null;
    const own = hostingUi.data && hostingUi.data.current_device_id === id;
    const data = await postHosting("/devices/" + encodeURIComponent(id) + "/revoke", function () { return {}; });
    if (!data) return;
    if (own) { clearSessionData(); showAuthOverlay(""); }
    if (phoneUi.arrived && phoneUi.arrived.id === id) phoneUi.arrived = null;
    showToast(t("hostRevoked"), "success");
    if (!own) loadHosting();
  }

  function makeHostCommand(command) {
    const row = el("div", "command-row");
    row.appendChild(el("code", "", command));
    const copy = makeButton("copy:" + command, "btn-ghost btn-sm", t("hostCopy"), function () { copyText(command); });
    copy.setAttribute("aria-label", t("hostCopy") + ": " + command);
    row.appendChild(copy);
    return row;
  }

  /* A switch has nothing typed in it: it has to show at once what the server took. */
  function isBlockHeld(node) {
    const active = document.activeElement;
    if (holdsBubble(node)) return true;
    return active && active.type === "checkbox" && node.contains(active) && !node.contains(state.pressedTarget) ? false : isCardHeld(node);
  }

  /* The parts of a page, each drawn again only when what it shows has changed, and never while a field
     in it is edited, something in it is pressed or its bubble is read. `block`: {key, sig, build}.
     When the control with the focus is gone, `fallback` takes it: else a keyboard would start over. */
  function drawBlocks(box, blocks, fallback) {
    const had = box.contains(document.activeElement);
    const held = new Map();
    Array.from(box.children).forEach(function (node) {
      if (isBlockHeld(node)) held.set(node.getAttribute("data-node-key"), renderedSigs.get(node));
    });
    let late = false;
    reconcileChildren(box, blocks, function (block) { return block.key; }, function (block) {
      const sig = state.lang + "|" + block.sig;
      if (!held.has(block.key) || held.get(block.key) === sig) return sig;
      late = true;
      return held.get(block.key);
    }, function (block) { return block.build(); });
    if (late) state.dirty.page = true;
    if (had && fallback && !box.contains(document.activeElement)) fallback.focus({ preventScroll: true });
  }

  function hostingPart(titleKey, nodes) {
    const part = el("section", "hosting-part");
    part.appendChild(el("h3", "menu-group-title", t(titleKey)));
    nodes.forEach(function (node) { if (node) part.appendChild(node); });
    return part;
  }

  function buildAddress(data) {
    const byFlag = data.public_origin_source === "flag";
    const saved = safeStr(data.public_origin).replace(/^https:\/\//, "");
    const input = el("input", "text-input");
    input.id = "hosting-address";
    input.type = "text";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.setAttribute("autocapitalize", "none");
    input.setAttribute("inputmode", "url");
    input.setAttribute("placeholder", "my-mac.example.ts.net");
    input.setAttribute("data-action", "hosting:address");
    input.value = hostingUi.addressDraft !== null ? hostingUi.addressDraft : saved;
    input.disabled = byFlag;
    input.addEventListener("input", function () { hostingUi.addressDraft = input.value; });
    const form = el("form", "hosting-form");
    form.appendChild(makeField(t("hostAddressLabel"), input, byFlag ? t("hostAddressFlag") : "hostAddressHint"));
    if (!byFlag) {
      const save = makeButton("hosting:save", "btn-primary btn-sm", t("hostSave"));
      save.type = "submit";
      form.appendChild(save);
    }
    form.addEventListener("submit", function (e) {
      e.preventDefault();
      const typed = input.value.trim();
      const full = /\/\//.test(typed) ? typed : "https:" + "//" + typed;
      saveHosting({ public_origin: typed ? full : null });
    });
    const ends = el("p", "form-hint", t("hostEndsPhone"));
    ends.id = "hosting-ends-phone";
    return hostingPart("hostStep1", [
      form,
      byFlag ? null : ends,
      el("p", "form-hint", t("hostTunnelHint")),
      makeHostCommand("tailscale serve --bg " + safeStr(data.bound).split(":").pop())
    ]);
  }

  function buildPairing(pair) {
    const nodes = [el("p", "form-hint", t("hostPairHint"))];
    const left = pair ? secondsLeft(pair) : 0;
    if (hostingUi.arrived) nodes.push(el("p", "hosting-arrived", tf("phone_connected_title", { device: hostingUi.arrived })));
    if (left > 0) {
      const box = el("div", "code-box");
      if (pair.isPublic && pair.qr) box.appendChild(makeQrSvg(pair.qr, "phoneQrLabel"));
      const side = el("div", "code-side");
      side.appendChild(el("code", "phone-code", pair.code));
      const clock = el("p", "form-hint", tf("hostCodeLeft", { time: formatPairLeft(left) }));
      clock.id = "hosting-pair-left";
      side.appendChild(clock);
      side.appendChild(el("code", "code-link", pair.url.split("#")[0]));
      const actions = el("div", "hosting-actions");
      actions.appendChild(makeButton("copy:code", "btn-ghost btn-sm", t("hostCopyCode"), function () { copyText(pair.code); }));
      actions.appendChild(makeButton("copy:link", "btn-ghost btn-sm", t("hostCopyLink"), function () { copyText(pair.url); }));
      side.appendChild(actions);
      box.appendChild(side);
      nodes.push(box);
      if (!pair.isPublic) nodes.push(el("p", "alert-banner is-warn", t("hostPairLocalOnly")));
    } else if (pair) nodes.push(el("p", "form-hint", t("hostCodeExpired")));
    const make = el("div", "hosting-actions");
    make.appendChild(makeButton("hosting:code", (left > 0 ? "btn-ghost" : "btn-primary") + " btn-sm", t(left > 0 ? "phoneNewCode" : "hostNewCode"), createPairCode));
    nodes.push(make);
    return hostingPart("hostStep2", nodes);
  }

  function buildDays(data) {
    const days = el("input", "text-input hosting-days");
    days.id = "hosting-ttl";
    days.type = "number";
    days.min = "1";
    days.max = "90";
    days.value = String(data.config.device_ttl_days);
    days.setAttribute("data-action", "hosting:days");
    days.addEventListener("change", function () { saveHosting({ device_ttl_days: Number(days.value) }); });
    const box = el("section", "hosting-part");
    box.appendChild(makeField(t("hostTtlLabel"), days));
    return box;
  }

  /* What goes on by itself: "run_schedules" here, "resume_channels" on the page of the channels. */
  function makeKeepSwitch(name, key) {
    return makeSwitch("hosting:" + name, t(key), "", hostingUi.data.config[name] === true, function (on) {
      const change = {};
      change[name] = on;
      saveHosting(change);
    });
  }

  /* Whether JeoBts goes on without its terminal window, and the command for it. */
  function serviceNodes(service) {
    if (!service || !service.supported) return [el("p", "form-hint", t("hostServiceUnsupported"))];
    if (service.running_as_service) return [el("p", "form-hint", t("hostServiceRunning")), makeHostCommand(service.status_command)];
    return [
      el("p", "form-hint", t(service.installed ? "hostServiceInstalled" : "hostServiceMissing")),
      makeHostCommand(service.installed ? service.start_command : service.install_command)
    ];
  }

  function buildGuides() {
    const nodes = [];
    if (hostingUi.installPrompt) nodes.push(makeButton("hosting:install", "btn-primary btn-sm", t("hostInstallNow"), installApp));
    [["hostGuideIphone", 3], ["hostGuideAndroid", 2], ["hostGuideMac", 2], ["hostGuideWindows", 3]].forEach(function (item) {
      const details = el("details", "hosting-guide");
      details.open = hostingUi.openGuide === item[0];
      const summary = el("summary", "", t(item[0]));
      summary.setAttribute("data-action", "hosting:" + item[0]);
      details.appendChild(summary);
      const steps = el("ol", "phone-steps");
      for (let i = 1; i <= item[1]; i += 1) steps.appendChild(el("li", "", t(item[0] + i)));
      details.appendChild(steps);
      details.addEventListener("toggle", function () {
        if (details.open) hostingUi.openGuide = item[0];
        else if (hostingUi.openGuide === item[0]) hostingUi.openGuide = "";
      });
      nodes.push(details);
    });
    return hostingPart("hostGuide", nodes);
  }

  function installApp() {
    const prompt = hostingUi.installPrompt;
    if (!prompt) return;
    hostingUi.installPrompt = null;
    prompt.prompt();
    redrawHosting();
    renderInstallAsk();
  }

  function renderHosting() {
    if (!state.authenticated) { clearNode(hostingUi.section); return; }
    const data = hostingUi.data;
    const blocks = [];
    const add = function (key, sig, build) { blocks.push({ key: key, sig: sig, build: build }); };
    const intro = !data ? (hostingUi.failed ? "hostLoadFailed" : "hostLoading") : (data.can_manage ? "hostIntro" : "hostRemoteNote");
    add("intro", intro, function () { return el("p", "page-lead", t(intro)); });
    if (data && data.can_manage) {
      const pair = hostingUi.pair;
      addLeft(add);
      add("address", [data.public_origin, data.public_origin_source].join("|"), function () { return buildAddress(data); });
      add("pairing", [pair ? pair.code : "", Boolean(pair) && secondsLeft(pair) > 0, hostingUi.arrived].join("|"), function () { return buildPairing(pair); });
      add("days", data.config.device_ttl_days + "|" + hostingUi.tries, function () { return buildDays(data); });
      add("background", [data.config.run_schedules, hostingUi.tries].join("|"), function () { return hostingPart("hostBackground", [makeKeepSwitch("run_schedules", "hostSchedules")]); });
      add("service", JSON.stringify(data.service), function () { return hostingPart("hostService", serviceNodes(data.service)); });
    }
    if (data) add("guides", Boolean(hostingUi.installPrompt), buildGuides);
    drawBlocks(hostingUi.section, blocks, dom.popupTitle);
    // Also while the address above it is being typed.
    const ends = byId("hosting-ends-phone");
    if (ends) ends.hidden = !(data && data.config.phone);
    focusAddress();
  }

  PAGES.hosting = {
    size: "page", node: "pg-hosting",
    title: function () { return t("pageHosting"); },
    open: function () { hostingUi.arrived = ""; loadHosting(); },
    draw: renderHosting
  };

  function initHosting() {
    hostingUi.usePairing = !isLocalAddress();
    hostingUi.pairName.value = guessDeviceName();
    hostingUi.pairForm.addEventListener("submit", submitPairing);
    hostingUi.modeToggle.addEventListener("click", function () {
      hostingUi.usePairing = !hostingUi.usePairing;
      switchSignInForm();
    });
    takePairCodeFromAddress();
    window.addEventListener("hashchange", takePairCodeFromAddress);
    window.addEventListener("beforeinstallprompt", function (e) {
      e.preventDefault();
      hostingUi.installPrompt = e;
      redrawHosting();
      renderInstallAsk();
    });
    if (!("serviceWorker" in navigator) || !window.isSecureContext) return;
    const hadWorker = Boolean(navigator.serviceWorker.controller);
    navigator.serviceWorker.register("/sw.js").catch(function () { /* the page works without it */ });
    navigator.serviceWorker.addEventListener("controllerchange", function () {
      if (hadWorker) showToast(t("hostUpdated"), "success");
    });
  }
  /* ===== Devices & hosting: end ===== */

  function bindSignIn() {
    dom.authForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      const token = dom.authTokenInput.value.trim();
      dom.authTokenInput.value = "";
      if (!token) {
        dom.authError.textContent = t("authErrEmpty");
        dom.authError.hidden = false;
        dom.authTokenInput.focus();
        return;
      }
      dom.authSubmitBtn.disabled = true;
      dom.authSubmitBtn.textContent = t("authSubmitting");
      dom.authError.hidden = true;
      try {
        const res = await apiFetch("/api/ui/auth", { method: "POST", body: { token: token } });
        if (res.ok) {
          if (res.data && typeof res.data.csrf_token === "string" && res.data.csrf_token) storeCsrfToken(res.data.csrf_token);
          hideAuthOverlay();
          await bootstrapSession();
        } else if (res.status === 401) {
          dom.authError.textContent = t("authErr401");
          dom.authError.hidden = false;
          dom.authTokenInput.focus();
        } else if (res.status === 429) {
          dom.authError.textContent = t("authErr429");
          dom.authError.hidden = false;
        } else {
          dom.authError.textContent = extractErrMsg(res.data, res.status);
          dom.authError.hidden = false;
        }
      } catch (_err) {
        dom.authError.textContent = t("authErrGeneric");
        dom.authError.hidden = false;
      } finally {
        dom.authSubmitBtn.disabled = false;
        dom.authSubmitBtn.textContent = t("authSubmit");
      }
    });

    dom.logoutBtn.addEventListener("click", async function () {
      dom.logoutBtn.disabled = true;
      try { await apiFetch("/api/ui/logout", { method: "POST", body: {} }); }
      finally { dom.logoutBtn.disabled = false; }
      clearSessionData();
      showAuthOverlay("");
      showToast(t("toastSignedOut"), "success");
    });
  }

