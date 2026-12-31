  /* ===== Devices & hosting: begin ===== */
  /* Pairing screen, installable app, and the "Devices & hosting" section. */

  const HOSTING_I18N = {
    en: {
      hostPairTitle: "Connect this device",
      hostPairSubtitle: "On the computer that runs JeoBts, open Devices & hosting and create a pairing code. Enter it here once; this device then stays signed in.",
      hostPairCodeLabel: "Pairing code",
      hostPairNameLabel: "Name of this device",
      hostPairSubmit: "Connect",
      hostPairWorking: "Connecting…",
      hostPairIosHint: "On iPhone and iPad, add this page to the Home Screen first and enter the code in the app. Safari and the app do not share the sign-in.",
      hostPairErrCode: "This code is wrong, used or expired. Create a new one and try again.",
      hostPairErrLimit: "Too many attempts. Wait a minute and try again.",
      hostUseToken: "Sign in with the access token",
      hostUsePairing: "Connect with a pairing code",
      hostSignInAgain: "Sign in again to continue on this browser.",
      hostOwnerOnly: "This change needs the computer that runs JeoBts.",
      hostNoAddress: "No public address is saved, so nobody can come in from outside. Save it on the computer that runs JeoBts.",
      hostWrongAddress: "The address of this page is not the one saved in JeoBts. Open the saved address, or save this one on the computer that runs JeoBts.",
      hostUpdated: "JeoBts was updated. Reload to use the new version.",
      hostTitle: "Devices & hosting",
      hostIntro: "Use JeoBts from your phone, tablet or another computer. It keeps running on this computer, and a private tunnel such as Tailscale makes it reachable.",
      hostOn: "Address set",
      hostOff: "This computer only",
      hostLoading: "Loading…",
      hostLoadFailed: "Could not load the hosting settings.",
      hostRemoteNote: "These settings can only be changed on the computer that runs JeoBts.",
      hostStep1: "1. Public address",
      hostAddressLabel: "Address of your tunnel",
      hostAddressHint: "Type the host name your tunnel shows, for example my-mac.example.ts.net. Leave it empty to allow this computer only.",
      hostAddressFlag: "Set by --public-origin when JeoBts was started.",
      hostTunnelHint: "With Tailscale, run this once on this computer:",
      hostSave: "Save",
      hostSaved: "Saved.",
      hostConflict: "Someone changed these settings in the meantime. They are shown again below.",
      hostErr_https: "'{field}' needs https, not http. You can also type only the host name, for example my-mac.example.ts.net.",
      hostErr_port: "The port in '{field}' must be a number from 1 to 65535.",
      hostErr_host: "'{field}' takes only a host name, with a port if you need one. Leave out paths, user names and special characters.",
      hostErr_ip: "'{field}' must be a host name. An IP address does not work.",
      hostErr_localhost: "'{field}' must not be localhost. Leave it empty to allow this computer only.",
      hostErr_days: "'{field}' must be a whole number from 1 to 90.",
      hostStep2: "2. Pair a device",
      hostPairHint: "A code works once and for 5 minutes. Scan the QR code with the new device or type the code there.",
      hostPairLocalOnly: "Without a public address, this link only opens on this computer.",
      hostNewCode: "Create pairing code",
      hostCodeLeft: "Valid for",
      hostCodeExpired: "This code has expired.",
      hostCopy: "Copy",
      hostCopyCode: "Copy code",
      hostCopyLink: "Copy link",
      hostQrLabel: "QR code with the pairing link",
      hostStep3: "Your devices",
      hostNoDevices: "No paired devices yet.",
      hostThisDevice: "this device",
      hostLastSeen: "Last used",
      hostExpires: "signed in until",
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
      hostGuideIphone1: "Open the public address in Safari.",
      hostGuideIphone2: "Tap Share, then Add to Home Screen.",
      hostGuideIphone3: "Open JeoBts from the Home Screen and enter a pairing code there.",
      hostGuideAndroid: "Android",
      hostGuideAndroid1: "Scan the QR code, or open the public address in Chrome.",
      hostGuideAndroid2: "Tap Connect to pair this device.",
      hostGuideAndroid3: "Open the Chrome menu, then Install app or Add to Home screen.",
      hostGuideMac: "Mac",
      hostGuideMac1: "Open the address in Safari and choose File, then Add to Dock. In Chrome or Edge, click the install icon in the address bar.",
      hostGuideMac2: "Open the app and enter a pairing code if it asks for one.",
      hostGuideWindows: "Windows",
      hostGuideWindows1: "Open the address in Edge or Chrome.",
      hostGuideWindows2: "Click the install icon in the address bar.",
      hostGuideWindows3: "Open the app and enter a pairing code if it asks for one."
    },
    ko: {
      hostPairTitle: "이 기기 연결하기",
      hostPairSubtitle: "JeoBts가 실행 중인 컴퓨터에서 '기기와 호스팅'을 열고 연결 코드를 만드세요. 여기에 한 번만 입력하면 이 기기는 계속 로그인 상태로 유지됩니다.",
      hostPairCodeLabel: "연결 코드",
      hostPairNameLabel: "이 기기의 이름",
      hostPairSubmit: "연결",
      hostPairWorking: "연결 중…",
      hostPairIosHint: "iPhone과 iPad에서는 먼저 이 페이지를 홈 화면에 추가한 뒤, 추가된 앱에서 코드를 입력하세요. Safari와 앱은 로그인을 공유하지 않습니다.",
      hostPairErrCode: "코드가 틀렸거나 이미 사용했거나 만료되었습니다. 새 코드를 만들어 다시 시도하세요.",
      hostPairErrLimit: "시도 횟수가 너무 많습니다. 1분 뒤에 다시 시도하세요.",
      hostUseToken: "액세스 토큰으로 로그인",
      hostUsePairing: "연결 코드로 연결",
      hostSignInAgain: "이 브라우저에서 계속하려면 다시 로그인하세요.",
      hostOwnerOnly: "이 변경은 JeoBts가 실행 중인 컴퓨터에서만 할 수 있습니다.",
      hostNoAddress: "저장된 공개 주소가 없어서 외부에서 접속할 수 없습니다. JeoBts가 실행 중인 컴퓨터에서 공개 주소를 저장하세요.",
      hostWrongAddress: "이 페이지의 주소가 JeoBts에 저장된 주소와 다릅니다. 저장된 주소로 열거나, JeoBts가 실행 중인 컴퓨터에서 이 주소를 저장하세요.",
      hostUpdated: "JeoBts가 업데이트되었습니다. 새로고침하면 새 버전을 사용합니다.",
      hostTitle: "기기와 호스팅",
      hostIntro: "휴대폰, 태블릿, 다른 컴퓨터에서 JeoBts를 사용하세요. JeoBts는 이 컴퓨터에서 계속 실행되고, Tailscale 같은 비공개 터널로 접속합니다.",
      hostOn: "주소 설정됨",
      hostOff: "이 컴퓨터만",
      hostLoading: "불러오는 중…",
      hostLoadFailed: "호스팅 설정을 불러오지 못했습니다.",
      hostRemoteNote: "이 설정은 JeoBts가 실행 중인 컴퓨터에서만 바꿀 수 있습니다.",
      hostStep1: "1. 공개 주소",
      hostAddressLabel: "터널 주소",
      hostAddressHint: "터널이 알려 주는 호스트 이름을 입력하세요. 예: my-mac.example.ts.net. 비워 두면 이 컴퓨터에서만 접속할 수 있습니다.",
      hostAddressFlag: "JeoBts를 시작할 때 --public-origin으로 지정한 주소입니다.",
      hostTunnelHint: "Tailscale을 쓴다면 이 컴퓨터에서 한 번 실행하세요:",
      hostSave: "저장",
      hostSaved: "저장했습니다.",
      hostConflict: "그사이 다른 곳에서 설정이 바뀌었습니다. 바뀐 설정을 아래에 다시 표시했습니다.",
      hostErr_https: "'{field}'에는 http가 아니라 https 주소가 필요합니다. my-mac.example.ts.net처럼 호스트 이름만 입력해도 됩니다.",
      hostErr_port: "'{field}'의 포트는 1에서 65535 사이의 숫자여야 합니다.",
      hostErr_host: "'{field}'에는 호스트 이름만 입력하세요. 필요하면 포트를 붙일 수 있습니다. 경로, 사용자 이름, 특수 문자는 쓸 수 없습니다.",
      hostErr_ip: "'{field}'에는 IP 주소를 쓸 수 없습니다. 호스트 이름을 입력하세요.",
      hostErr_localhost: "'{field}'에는 localhost를 쓸 수 없습니다. 비워 두면 이 컴퓨터에서만 접속할 수 있습니다.",
      hostErr_days: "'{field}'에는 1에서 90 사이의 정수를 입력하세요.",
      hostStep2: "2. 기기 연결",
      hostPairHint: "코드는 5분 동안 한 번만 쓸 수 있습니다. 새 기기로 QR 코드를 스캔하거나 코드를 직접 입력하세요.",
      hostPairLocalOnly: "공개 주소가 없으면 이 링크는 이 컴퓨터에서만 열립니다.",
      hostNewCode: "연결 코드 만들기",
      hostCodeLeft: "남은 시간",
      hostCodeExpired: "만료된 코드입니다.",
      hostCopy: "복사",
      hostCopyCode: "코드 복사",
      hostCopyLink: "링크 복사",
      hostQrLabel: "연결 링크가 담긴 QR 코드",
      hostStep3: "내 기기",
      hostNoDevices: "아직 연결된 기기가 없습니다.",
      hostThisDevice: "이 기기",
      hostLastSeen: "마지막 사용",
      hostExpires: "로그인 유지 기한",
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
      hostGuideIphone1: "Safari에서 공개 주소를 엽니다.",
      hostGuideIphone2: "공유를 누르고 홈 화면에 추가를 선택합니다.",
      hostGuideIphone3: "홈 화면에서 JeoBts를 열고 거기에 연결 코드를 입력합니다.",
      hostGuideAndroid: "Android",
      hostGuideAndroid1: "QR 코드를 스캔하거나 Chrome에서 공개 주소를 엽니다.",
      hostGuideAndroid2: "연결을 눌러 기기를 연결합니다.",
      hostGuideAndroid3: "Chrome 메뉴에서 앱 설치 또는 홈 화면에 추가를 선택합니다.",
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
    busy: false,
    fetchSeq: 0,
    pair: null,
    pairTimer: null,
    addressDraft: null,
    revokeAsk: null,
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

  /* --- QR code: begin (byte mode, level L, versions 1 to 6) --- */
  function qrMultiply(x, y) {
    let z = 0;
    for (let i = 7; i >= 0; i -= 1) z = ((z << 1) ^ ((z >>> 7) * 0x11d)) ^ (((y >>> i) & 1) * x);
    return z;
  }

  function qrErrorCodes(data, count) {
    const divisor = new Array(count).fill(0);
    divisor[count - 1] = 1;
    let root = 1;
    for (let i = 0; i < count; i += 1) {
      for (let j = 0; j < count; j += 1) {
        divisor[j] = qrMultiply(divisor[j], root) ^ (j + 1 < count ? divisor[j + 1] : 0);
      }
      root = qrMultiply(root, 2);
    }
    const rest = new Array(count).fill(0);
    data.forEach(function (byte) {
      const factor = byte ^ rest.shift();
      rest.push(0);
      for (let i = 0; i < count; i += 1) rest[i] ^= qrMultiply(divisor[i], factor);
    });
    return rest;
  }

  /* Rows of 0 and 1, or null when the text is longer than 134 bytes. */
  function qrMatrix(text) {
    const bytes = Array.from(new TextEncoder().encode(text));
    // Data bytes per block, error bytes per block, blocks.
    const specs = [[19, 7, 1], [34, 10, 1], [55, 15, 1], [80, 20, 1], [108, 26, 1], [68, 18, 2]];
    const index = specs.findIndex(function (s) { return bytes.length <= s[0] * s[2] - 2; });
    if (index < 0) return null;
    const perBlock = specs[index][0];
    const errorLen = specs[index][1];
    const blocks = specs[index][2];
    const size = 21 + 4 * index;

    const bits = [];
    const put = function (value, length) {
      for (let i = length - 1; i >= 0; i -= 1) bits.push((value >>> i) & 1);
    };
    put(4, 4);
    put(bytes.length, 8);
    bytes.forEach(function (b) { put(b, 8); });
    put(0, 4);
    const data = [];
    for (let i = 0; i < bits.length; i += 8) data.push(parseInt(bits.slice(i, i + 8).join(""), 2));
    for (let pad = 0xec; data.length < perBlock * blocks; pad ^= 0xfd) data.push(pad);

    const parts = [];
    for (let b = 0; b < blocks; b += 1) parts.push(data.slice(b * perBlock, (b + 1) * perBlock));
    const errors = parts.map(function (part) { return qrErrorCodes(part, errorLen); });
    const stream = [];
    for (let i = 0; i < perBlock; i += 1) parts.forEach(function (part) { stream.push(part[i]); });
    for (let i = 0; i < errorLen; i += 1) errors.forEach(function (part) { stream.push(part[i]); });

    const grid = [];
    const fixed = [];
    for (let y = 0; y < size; y += 1) {
      grid.push(new Array(size).fill(0));
      fixed.push(new Array(size).fill(false));
    }
    const set = function (x, y, dark) {
      if (x < 0 || y < 0 || x >= size || y >= size) return;
      grid[y][x] = dark ? 1 : 0;
      fixed[y][x] = true;
    };
    const square = function (cx, cy, radius, light) {
      for (let dy = -radius; dy <= radius; dy += 1) {
        for (let dx = -radius; dx <= radius; dx += 1) {
          set(cx + dx, cy + dy, light.indexOf(Math.max(Math.abs(dx), Math.abs(dy))) < 0);
        }
      }
    };
    const format = function (mask) {
      let rest = 8 | mask;
      for (let i = 0; i < 10; i += 1) rest = (rest << 1) ^ ((rest >>> 9) * 0x537);
      const code = (((8 | mask) << 10) | rest) ^ 0x5412;
      const bit = function (i) { return (code >>> i) & 1; };
      for (let i = 0; i < 15; i += 1) {
        if (i < 8) set(8, i < 6 ? i : i + 1, bit(i));
        else set(i < 9 ? 7 : 14 - i, 8, bit(i));
        if (i < 8) set(size - 1 - i, 8, bit(i));
        else set(8, size - 15 + i, bit(i));
      }
      set(8, size - 8, 1);
    };
    for (let i = 0; i < size; i += 1) {
      set(6, i, i % 2 === 0);
      set(i, 6, i % 2 === 0);
    }
    square(3, 3, 4, [2, 4]);
    square(size - 4, 3, 4, [2, 4]);
    square(3, size - 4, 4, [2, 4]);
    if (index > 0) square(size - 7, size - 7, 2, [1]);
    format(0);

    let at = 0;
    for (let right = size - 1; right >= 1; right -= 2) {
      if (right === 6) right = 5;
      for (let step = 0; step < size; step += 1) {
        const y = ((right + 1) & 2) === 0 ? size - 1 - step : step;
        for (let x = right; x > right - 2; x -= 1) {
          if (fixed[y][x]) continue;
          if (at < stream.length * 8) grid[y][x] = (stream[at >>> 3] >>> (7 - (at & 7))) & 1;
          at += 1;
        }
      }
    }

    const masks = [
      function (x, y) { return (x + y) % 2; },
      function (x, y) { return y % 2; },
      function (x) { return x % 3; },
      function (x, y) { return (x + y) % 3; },
      function (x, y) { return (Math.floor(x / 3) + Math.floor(y / 2)) % 2; },
      function (x, y) { return ((x * y) % 2) + ((x * y) % 3); },
      function (x, y) { return (((x * y) % 2) + ((x * y) % 3)) % 2; },
      function (x, y) { return (((x + y) % 2) + ((x * y) % 3)) % 2; }
    ];
    const applyMask = function (mask) {
      for (let y = 0; y < size; y += 1) {
        for (let x = 0; x < size; x += 1) {
          if (!fixed[y][x] && masks[mask](x, y) === 0) grid[y][x] ^= 1;
        }
      }
    };
    // Every mask is valid; the one with the fewest long runs and blocks scans best.
    const penalty = function () {
      let sum = 0;
      for (let y = 0; y < size; y += 1) {
        for (let x = 0; x < size; x += 1) {
          const v = grid[y][x];
          if (x > 3 && v === grid[y][x - 1] && v === grid[y][x - 2] && v === grid[y][x - 3] && v === grid[y][x - 4]) sum += 1;
          if (y > 3 && v === grid[y - 1][x] && v === grid[y - 2][x] && v === grid[y - 3][x] && v === grid[y - 4][x]) sum += 1;
          if (x > 0 && y > 0 && v === grid[y][x - 1] && v === grid[y - 1][x] && v === grid[y - 1][x - 1]) sum += 3;
        }
      }
      return sum;
    };
    let best = 0;
    let bestPenalty = Infinity;
    for (let mask = 0; mask < 8; mask += 1) {
      applyMask(mask);
      format(mask);
      const score = penalty();
      if (score < bestPenalty) { best = mask; bestPenalty = score; }
      applyMask(mask);
    }
    applyMask(best);
    format(best);
    return grid;
  }
  /* --- QR code: end --- */

  function makeQrSvg(text) {
    const grid = qrMatrix(text);
    if (!grid) return null;
    const quiet = 4;
    const side = grid.length + quiet * 2;
    let path = "";
    grid.forEach(function (row, y) {
      row.forEach(function (dark, x) {
        if (dark) path += "M" + (x + quiet) + " " + (y + quiet) + "h1v1h-1z";
      });
    });
    const svg = svgEl("svg", { viewBox: "0 0 " + side + " " + side, class: "hosting-qr", role: "img", "aria-label": t("hostQrLabel") });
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

  /* --- Pairing screen --- */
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

  function takePairCodeFromAddress() {
    const match = /^#pair=([A-Za-z0-9-]{1,32})$/.exec(window.location.hash);
    if (!match) return;
    window.history.replaceState(null, "", window.location.pathname);
    hostingUi.usePairing = true;
    hostingUi.pairCode.value = match[1];
    if (!dom.authOverlay.hidden) switchSignInForm();
  }

  /* Only the form changes: another tab may be signed in, so the stored token stays. */
  function switchSignInForm() {
    applyPairingScreen();
    dom.authError.hidden = true;
    hostingUi.pairError.hidden = true;
    focusSignIn();
  }

  function applyPairingScreen() {
    const pairing = hostingUi.usePairing;
    const standalone = window.navigator.standalone === true || window.matchMedia("(display-mode: standalone)").matches;
    const iosBrowser = !standalone && ["iPhone", "iPad"].indexOf(guessDeviceName()) >= 0;
    dom.authForm.hidden = pairing;
    hostingUi.pairForm.hidden = !pairing;
    dom.authTitle.textContent = t(pairing ? "hostPairTitle" : "authTitle");
    dom.authSubtitle.textContent = t(pairing ? "hostPairSubtitle" : "authSubtitle");
    byId("pair-code-label").textContent = t("hostPairCodeLabel");
    byId("pair-name-label").textContent = t("hostPairNameLabel");
    byId("pair-ios-hint").textContent = t("hostPairIosHint");
    byId("pair-ios-hint").hidden = !iosBrowser;
    hostingUi.pairSubmit.textContent = t("hostPairSubmit");
    hostingUi.modeToggle.textContent = t(pairing ? "hostUseToken" : "hostUsePairing");
  }

  function focusSignIn() {
    if (!hostingUi.usePairing) dom.authTokenInput.focus();
    else if (hostingUi.pairCode.value) hostingUi.pairSubmit.focus();
    else hostingUi.pairCode.focus();
  }

  async function submitPairing(e) {
    e.preventDefault();
    hostingUi.pairError.hidden = true;
    hostingUi.pairSubmit.disabled = true;
    hostingUi.pairSubmit.textContent = t("hostPairWorking");
    const res = await apiFetch("/api/ui/pair", {
      method: "POST",
      body: { code: hostingUi.pairCode.value.trim(), label: hostingUi.pairName.value.trim() }
    });
    hostingUi.pairSubmit.disabled = false;
    hostingUi.pairSubmit.textContent = t("hostPairSubmit");
    if (res.ok && res.data && res.data.csrf_token) {
      hostingUi.pairCode.value = "";
      storeCsrfToken(res.data.csrf_token);
      hideAuthOverlay();
      await bootstrapSession();
      return;
    }
    const key = res.status === 401 ? "hostPairErrCode" : res.status === 429 ? "hostPairErrLimit" : "";
    hostingUi.pairError.textContent = key ? t(key) : extractErrMsg(res.data, res.status);
    hostingUi.pairError.hidden = false;
    hostingUi.pairCode.focus();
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
    renderHosting();
    if (isPage("channels")) renderChannelsView();
  }

  function openHostingAddress() {
    openPopup("hosting");
    const field = byId("hosting-address");
    if (field) field.focus();
  }

  function clearHosting() {
    hostingUi.fetchSeq += 1;
    hostingUi.data = null;
    hostingUi.failed = false;
    hostingUi.addressDraft = null;
    hostingUi.revokeAsk = null;
    dropPairCode();
    renderHosting();
  }

  function dropPairCode() {
    if (hostingUi.pairTimer !== null) window.clearInterval(hostingUi.pairTimer);
    hostingUi.pairTimer = null;
    hostingUi.pair = null;
  }

  async function postHosting(path, body) {
    if (hostingUi.busy) return null;
    hostingUi.busy = true;
    const res = await apiFetch("/api/ui/hosting" + path, { method: "POST", body: body });
    hostingUi.busy = false;
    if (res.ok) return res.data;
    if (res.status === 409) {
      showToast(t("hostConflict"), "warn");
      hostingUi.addressDraft = null;
    } else if (state.authenticated) {
      const why = "hostErr_" + safeStr(res.data && res.data.reason);
      const field = t(why === "hostErr_days" ? "hostTtlLabel" : "hostAddressLabel");
      showToast(HOSTING_I18N.en[why] ? tf(why, { field: field }) : safeStr((res.data && res.data.message) || extractErrMsg(res.data, res.status)), "error");
    }
    loadHosting();
    return null;
  }

  async function saveHosting(change) {
    const body = Object.assign({ expected_updated_at: hostingUi.data.config.updated_at }, change);
    const data = await postHosting("/config", body);
    if (!data) return;
    hostingUi.data = data;
    if (change.public_origin !== undefined) {
      hostingUi.addressDraft = null;
      dropPairCode();
    }
    showToast(t("hostSaved"), "success");
    renderHosting();
  }

  async function createPairCode() {
    const data = await postHosting("/pair-code", {});
    if (!data) return;
    dropPairCode();
    hostingUi.pair = { code: data.code, url: data.url, isPublic: data.is_public, endsAt: Date.now() + data.expires_in_secs * 1000 };
    hostingUi.pairTimer = window.setInterval(tickPairCode, 1000);
    renderHosting();
  }

  /* Once a second: the countdown, and whether the new device has arrived. */
  function tickPairCode() {
    const left = Math.max(0, Math.ceil((hostingUi.pair.endsAt - Date.now()) / 1000));
    const clock = byId("hosting-pair-left");
    if (clock) clock.textContent = formatPairLeft(left);
    if (left === 0) {
      window.clearInterval(hostingUi.pairTimer);
      hostingUi.pairTimer = null;
      renderHosting();
    } else if (left % 5 === 0 && isPage("hosting") && !document.hidden) {
      watchForNewDevice();
    }
  }

  async function watchForNewDevice() {
    const before = hostingUi.data ? hostingUi.data.devices.length : 0;
    const res = await apiFetch("/api/ui/hosting");
    if (!res.ok || !hostingUi.data || !hostingUi.pair || res.data.devices.length <= before) return;
    hostingUi.data = res.data;
    dropPairCode();
    renderHosting();
  }

  function formatPairLeft(seconds) {
    const rest = seconds % 60;
    return t("hostCodeLeft") + " " + Math.floor(seconds / 60) + ":" + (rest < 10 ? "0" : "") + rest;
  }

  async function revokeDevice(id) {
    if (hostingUi.revokeAsk !== id) {
      hostingUi.revokeAsk = id;
      renderHosting();
      return;
    }
    hostingUi.revokeAsk = null;
    const data = await postHosting("/devices/" + encodeURIComponent(id) + "/revoke", {});
    if (!data) return;
    showToast(t("hostRevoked"), "success");
    loadHosting();
  }

  function hostingButton(key, className, onClick) {
    const btn = el("button", "btn btn-sm " + className, t(key));
    btn.type = "button";
    btn.id = "hosting-" + key; // renderHosting() puts the focus back by id
    btn.addEventListener("click", onClick);
    return btn;
  }

  function hostingCommand(command) {
    const row = el("div", "hosting-command");
    row.appendChild(el("code", "", command));
    const copy = hostingButton("hostCopy", "btn-ghost", function () { copyText(command); });
    copy.id = "hosting-copy-" + command.split(" ")[0];
    copy.setAttribute("aria-label", t("hostCopy") + ": " + command);
    row.appendChild(copy);
    return row;
  }

  function renderHostingAddress(card, data) {
    card.appendChild(el("h4", "section-label", t("hostStep1")));
    const form = el("form", "hosting-form");
    const label = el("label", "field-label", t("hostAddressLabel"));
    label.setAttribute("for", "hosting-address");
    const input = el("input", "text-input");
    input.id = "hosting-address";
    input.type = "text";
    input.autocomplete = "off";
    input.spellcheck = false;
    input.setAttribute("autocapitalize", "none");
    input.setAttribute("inputmode", "url");
    input.setAttribute("placeholder", "my-mac.example.ts.net");
    input.setAttribute("aria-describedby", "hosting-address-hint");
    const saved = safeStr(data.public_origin).replace(/^https:\/\//, "");
    const byFlag = data.public_origin_source === "flag";
    input.value = hostingUi.addressDraft !== null ? hostingUi.addressDraft : saved;
    input.disabled = byFlag;
    input.addEventListener("input", function () { hostingUi.addressDraft = input.value; });
    const row = el("div", "hosting-input-row");
    row.appendChild(input);
    if (!byFlag) {
      const save = el("button", "btn btn-sm btn-primary", t("hostSave"));
      save.type = "submit";
      save.id = "hosting-save";
      row.appendChild(save);
    }
    const hint = el("p", "form-hint", t(byFlag ? "hostAddressFlag" : "hostAddressHint"));
    hint.id = "hosting-address-hint";
    form.appendChild(label);
    form.appendChild(row);
    form.appendChild(hint);
    form.addEventListener("submit", function (e) {
      e.preventDefault();
      const typed = input.value.trim();
      const full = /\/\//.test(typed) ? typed : "https:" + "//" + typed;
      saveHosting({ public_origin: typed ? full : null });
    });
    card.appendChild(form);
    card.appendChild(el("p", "form-hint", t("hostTunnelHint")));
    card.appendChild(hostingCommand("tailscale serve --bg " + safeStr(data.bound).split(":").pop()));
  }

  function renderHostingPairing(card) {
    const pair = hostingUi.pair;
    card.appendChild(el("h4", "section-label", t("hostStep2")));
    card.appendChild(el("p", "form-hint", t("hostPairHint")));
    const left = pair ? Math.max(0, Math.ceil((pair.endsAt - Date.now()) / 1000)) : 0;
    if (pair && left > 0) {
      const box = el("div", "hosting-pair");
      const qr = pair.isPublic ? makeQrSvg(pair.url) : null;
      if (qr) box.appendChild(qr);
      const side = el("div", "hosting-pair-info");
      side.appendChild(el("div", "hosting-code", pair.code));
      const clock = el("p", "form-hint", formatPairLeft(left));
      clock.id = "hosting-pair-left";
      side.appendChild(clock);
      const link = el("code", "hosting-link", pair.url);
      side.appendChild(link);
      const actions = el("div", "hosting-actions");
      actions.appendChild(hostingButton("hostCopyCode", "btn-ghost", function () { copyText(pair.code); }));
      actions.appendChild(hostingButton("hostCopyLink", "btn-ghost", function () { copyText(pair.url); }));
      side.appendChild(actions);
      box.appendChild(side);
      card.appendChild(box);
      if (!pair.isPublic) card.appendChild(el("div", "alert-banner is-warn", t("hostPairLocalOnly")));
    } else if (pair) {
      card.appendChild(el("p", "form-hint", t("hostCodeExpired")));
    }
    const actions = el("div", "hosting-actions");
    actions.appendChild(hostingButton("hostNewCode", pair && left > 0 ? "btn-ghost" : "btn-primary", createPairCode));
    card.appendChild(actions);
  }

  function renderHostingDevices(card, data) {
    card.appendChild(el("h4", "section-label", t("hostStep3")));
    if (data.devices.length === 0) card.appendChild(el("p", "form-hint", t("hostNoDevices")));
    const list = el("ul", "hosting-devices");
    data.devices.forEach(function (device) {
      const row = el("li", "hosting-device");
      const info = el("div", "hosting-device-info");
      const name = el("div", "hosting-device-name", device.label);
      if (device.id === data.current_device_id) name.appendChild(el("span", "meta-pill", t("hostThisDevice")));
      info.appendChild(name);
      info.appendChild(el("p", "form-hint", t("hostLastSeen") + " " + formatTimestamp(device.last_seen_at) + " · " + t("hostExpires") + " " + formatTimestamp(device.expires_at).slice(0, 10)));
      row.appendChild(info);
      const sure = hostingUi.revokeAsk === device.id;
      const remove = hostingButton(sure ? "hostRevokeSure" : "hostRevoke", sure ? "btn-danger" : "btn-ghost", function () { revokeDevice(device.id); });
      remove.id = "hosting-revoke-" + device.id;
      remove.setAttribute("aria-label", t(sure ? "hostRevokeSure" : "hostRevoke") + ": " + device.label);
      row.appendChild(remove);
      list.appendChild(row);
    });
    if (data.devices.length > 0) card.appendChild(list);
    if (!data.can_manage) return;
    const wrap = el("div", "hosting-input-row");
    const label = el("label", "field-label", t("hostTtlLabel"));
    label.setAttribute("for", "hosting-ttl");
    const ttl = el("input", "text-input hosting-ttl");
    ttl.id = "hosting-ttl";
    ttl.type = "number";
    ttl.min = "1";
    ttl.max = "90";
    ttl.value = String(data.config.device_ttl_days);
    ttl.addEventListener("change", function () { saveHosting({ device_ttl_days: Number(ttl.value) }); });
    wrap.appendChild(label);
    wrap.appendChild(ttl);
    card.appendChild(wrap);
  }

  function renderHostingBackground(card, data) {
    card.appendChild(el("h4", "section-label", t("hostBackground")));
    [["run_schedules", "hostSchedules"], ["resume_channels", "hostChannels"]].forEach(function (item) {
      const label = el("label", "checkbox-label hosting-switch");
      const box = el("input");
      box.type = "checkbox";
      box.id = "hosting-" + item[0];
      box.checked = data.config[item[0]] === true;
      box.addEventListener("change", function () {
        const change = {};
        change[item[0]] = box.checked;
        saveHosting(change);
      });
      label.appendChild(box);
      label.appendChild(el("span", "", t(item[1])));
      card.appendChild(label);
    });
    const service = data.service || {};
    card.appendChild(el("h4", "section-label", t("hostService")));
    if (!service.supported) {
      card.appendChild(el("p", "form-hint", t("hostServiceUnsupported")));
    } else if (service.running_as_service) {
      card.appendChild(el("p", "form-hint", t("hostServiceRunning")));
      card.appendChild(hostingCommand(service.status_command));
    } else {
      card.appendChild(el("p", "form-hint", t(service.installed ? "hostServiceInstalled" : "hostServiceMissing")));
      card.appendChild(hostingCommand(service.installed ? service.start_command : service.install_command));
    }
  }

  function renderHostingGuide(card) {
    card.appendChild(el("h4", "section-label", t("hostGuide")));
    if (hostingUi.installPrompt) {
      const actions = el("div", "hosting-actions");
      actions.appendChild(hostingButton("hostInstallNow", "btn-primary", function () {
        const prompt = hostingUi.installPrompt;
        hostingUi.installPrompt = null;
        prompt.prompt();
        renderHosting();
      }));
      card.appendChild(actions);
    }
    [["hostGuideIphone", 3], ["hostGuideAndroid", 3], ["hostGuideMac", 2], ["hostGuideWindows", 3]].forEach(function (item) {
      const details = el("details", "hosting-guide");
      details.open = hostingUi.openGuide === item[0];
      details.appendChild(el("summary", "", t(item[0])));
      const steps = el("ol");
      for (let i = 1; i <= item[1]; i += 1) steps.appendChild(el("li", "", t(item[0] + i)));
      details.appendChild(steps);
      details.addEventListener("toggle", function () {
        if (details.open) hostingUi.openGuide = item[0];
        else if (hostingUi.openGuide === item[0]) hostingUi.openGuide = "";
      });
      card.appendChild(details);
    });
  }

  function renderHosting() {
    const active = document.activeElement;
    const focused = active && hostingUi.section.contains(active) ? active.id : "";
    clearNode(hostingUi.section);
    if (!state.authenticated) return;
    const data = hostingUi.data;
    const card = el("section", "glass-card hosting-card");
    card.setAttribute("aria-labelledby", "hosting-title");
    const head = el("div", "card-head");
    const title = el("h3", "card-title", t("hostTitle"));
    title.id = "hosting-title";
    head.appendChild(title);
    card.appendChild(head);
    hostingUi.section.appendChild(card);
    if (!data) {
      card.appendChild(el("p", "form-hint", t(hostingUi.failed ? "hostLoadFailed" : "hostLoading")));
      return;
    }
    head.appendChild(el("span", "badge " + (data.public_origin ? "badge-live" : "badge-neutral"), t(data.public_origin ? "hostOn" : "hostOff")));
    card.appendChild(el("p", "form-hint", t(data.can_manage ? "hostIntro" : "hostRemoteNote")));
    if (data.can_manage) {
      renderHostingAddress(card, data);
      renderHostingPairing(card);
    }
    renderHostingDevices(card, data);
    if (data.can_manage) renderHostingBackground(card, data);
    renderHostingGuide(card);
    const again = focused ? byId(focused) : null;
    if (again) again.focus();
  }

  PAGES.hosting = {
    size: "page", node: "pg-hosting",
    title: function () { return t("pageHosting"); },
    open: function () { loadHosting(); },
    draw: function () { /* renderHosting() draws it when an answer arrives and with every click in it. */ }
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
      renderHosting();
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

