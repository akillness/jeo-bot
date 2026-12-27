(function () {
  "use strict";

  const STORAGE_THEME_KEY = "jeo_ui_theme";
  const STORAGE_LANG_KEY = "jeo_ui_lang";
  const DEFAULT_PROFILES = ["default", "fast", "coding", "reasoning", "cheap", "local"];
  const DEFAULT_THINKING = ["auto", "off", "low", "medium", "high", "max"];
  const COMMON_PINNED_PRESETS = [
    "anthropic/claude-sonnet-4-5",
    "anthropic/claude-opus-4-6",
    "openai/gpt-5",
    "openai/gpt-4.1",
    "google/gemini-2.5-pro",
    "google/gemini-2.5-flash",
    "ollama/llama3.3"
  ];
  const CUSTOM_PINNED_VALUE = "__custom_pinned__";
  const SSE_BASE_BACKOFF_MS = 1000;
  const SSE_MAX_BACKOFF_MS = 15000;
  const TOAST_TTL_MS = 4200;

  const I18N = {
    en: {
      title: "jeo-bot — Control Dashboard",
      authTitle: "Sign in to Web UI",
      authSubtitle: "Enter the session token printed by the local server. Authentication uses an HttpOnly SameSite=Strict cookie and is never saved to browser storage.",
      authTokenLabel: "UI Access Token",
      authTokenPlaceholder: "Paste access token",
      authSubmit: "Unlock Dashboard",
      authSubmitting: "Verifying…",
      authErrEmpty: "Please enter an access token.",
      authErr401: "Invalid token (401). Check the token and try again.",
      authErr429: "Too many failed attempts (429). Please wait before retrying.",
      authErrGeneric: "Authentication failed",
      labelBot: "Bot",
      labelMode: "Mode",
      labelThinking: "Thinking",
      groupProfiles: "Router Profiles",
      groupRoutes: "Configured Routes",
      groupPresets: "Common Presets",
      groupCurrent: "Current Mode",
      customPinnedOption: "Custom pinned…",
      apply: "Apply",
      cancel: "Cancel",
      cancelling: "Cancelling…",
      customPinnedPlaceholder: "provider/model",
      customPinnedInvalid: "Enter a valid provider/model value (for example: openai/gpt-4.1).",
      execLive: "LIVE",
      execDryRun: "DRY-RUN",
      execObserver: "OBSERVER",
      execInFlight: "in flight",
      sseConnecting: "Connecting",
      sseLive: "Live",
      sseReconnecting: "Reconnecting",
      sseDisconnected: "Disconnected",
      sseAuth: "Auth required",
      langToggle: "KO",
      themeToLight: "Light",
      themeToDark: "Dark",
      signOut: "Sign out",
      sidebarTitle: "Tasks & Queue",
      statQ: "Q",
      statRun: "RUN",
      statConfirm: "CONFIRM",
      statDone: "DONE",
      statFail: "FAIL",
      statCanc: "CANC",
      filterAll: "All",
      filterActive: "Active",
      filterConfirm: "Confirm",
      filterBot: "Current Bot",
      emptyTasks: "No tasks match this filter.",
      needsConfirmTitle: "NeedsConfirm Approvals",
      needsConfirmHint: "Select a choice to continue execution:",
      confirming: "Submitting…",
      viewDetail: "Inspect",
      botAccess: "access",
      botRoute: "route",
      botThinking: "thinking",
      botMemory: "mem",
      botRouter: "router",
      botPaused: "paused",
      botCore: "core",
      botRecall: "recall",
      tabThread: "Conversation Thread",
      tabDetail: "Task Detail & Events",
      threadTitle: "Conversation",
      threadResetHint: "Showing tasks after #",
      threadEmpty: "No messages in this thread yet. Send a prompt below to start.",
      threadCountSuffix: "turns",
      youLabel: "You",
      statusQueued: "queued",
      statusRunning: "running",
      statusNeedsConfirm: "needs confirm",
      statusDone: "done",
      statusFailed: "failed",
      statusCancelled: "cancelled",
      waitingQueued: "Queued for execution…",
      waitingRunning: "Working…",
      waitingStagePrefix: "Stage: ",
      composerPlaceholder: "Send a prompt to the active bot…",
      dryRunLabel: "Dry-run",
      dryRunForced: "Dry-run (server locked)",
      requireConfirmLabel: "Require confirm",
      composerHint: "Enter to send · Shift+Enter newline",
      resetChat: "/new Reset Chat",
      send: "Send",
      sending: "Sending…",
      detailEmpty: "Select a task to inspect its metadata, output, and event timeline.",
      detailNoEvents: "No events recorded yet.",
      fieldMode: "Mode",
      fieldDryRun: "Dry-run",
      fieldRoute: "Provider / Model",
      fieldRouteSummary: "Route Summary",
      fieldReqThinking: "Requested Thinking",
      fieldEffThinking: "Effective Thinking",
      fieldStage: "Stage",
      fieldFallbacks: "Fallbacks",
      fieldLatency: "Latency",
      fieldParent: "Parent Task",
      fieldCreated: "Created",
      fieldStarted: "Started",
      fieldFinished: "Finished",
      fieldUpdated: "Updated",
      secThinkingNote: "Thinking Note",
      secConfirm: "Confirmation",
      secPrompt: "Prompt",
      secResult: "Result",
      secError: "Error",
      secEvents: "Event Timeline",
      choiceSelected: "Selected",
      yes: "yes",
      no: "no",
      toastTaskCreated: "Queued task #",
      toastTaskCancelled: "Cancelled task #",
      toastConfirmSent: "Confirmation submitted for #",
      toastConfigUpdated: "Updated bot configuration.",
      toastChatReset: "Chat thread reset after #",
      toastNeedsConfirm: "Action needed: confirm task #",
      toastSignedOut: "Signed out.",
      toastNoBot: "Select a bot before sending.",
      toastEmptyPrompt: "Enter a prompt first.",
      toastLoadFailed: "Request failed",
      networkError: "Network error — server unreachable",
      thinkingInheritPrefix: "default (",
      reasonCancelledUi: "cancelled from Web UI",
      tabEvolve: "Self-Evolving",
      evolveTitle: "Self-Evolving Control Plane",
      evolveRefresh: "Refresh",
      evolveSkillsTitle: "Skill HITL Approvals",
      evolveOntologyTitle: "Ontology Drift & Snapshots",
      evolveJevTitle: "JEV Routing Trace & RTK",
      evolveCuaTitle: "Browser / CUA Gate",
      evolveEmpty: "No self-evolving telemetry recorded yet.",
      evolveNoSkills: "No pending NeedsConfirm or quarantined skills.",
      evolveNoSnapshots: "No ontology snapshots yet.",
      evolveNoDecisions: "No recent JEV decisions.",
      evolveNoReceipts: "No Receipt v2 entries yet.",
      evolveNoDenials: "No CUA denials recorded.",
      evolveDriftHalted: "DRIFT HALTED — auto-promotion suspended. Review violations and roll back if needed.",
      evolveOwnerConfirm: "I confirm as owner (HITL)",
      evolveOwnerConfirmRequired: "Check the owner confirmation box first.",
      evolveApprove: "Approve",
      evolveReject: "Reject",
      evolveDefer: "Defer",
      evolveRestore: "Restore",
      evolveRollback: "Rollback",
      evolvePending: "Pending Confirm",
      evolveQuarantined: "Quarantined",
      evolveTypes: "Types",
      evolvePredicates: "Predicates",
      evolveEntities: "Entities",
      evolveEdges: "Edges",
      evolveDrift: "Drift",
      evolveKgSize: "kg.db Cap",
      evolveViolations: "Violations",
      evolveSnapshots: "Ring-16 Snapshots",
      evolveMode: "Mode",
      evolveBulkhead: "Bulkhead",
      evolveBreakers: "Breakers",
      evolveRtkSaved: "RTK Saved",
      evolveP2Eval: "Idle P2 Eval",
      evolveRecentDecisions: "Recent Decisions",
      evolveReceipts: "Receipt v2 Audit",
      evolveCuaEnabled: "Opt-in",
      evolveCuaDisabled: "disabled",
      evolveCuaEnabledBadge: "enabled",
      evolveCuaCoverage: "Receipt Coverage",
      evolveCuaAllowed: "Allowed",
      evolveCuaDenied: "Denied",
      evolveCuaConfirm: "Needs Confirm",
      evolveDenials: "Recent Denials",
      evolveLintFindings: "Lint",
      evolveGrace: "Grace",
      evolveEval: "Eval",
      evolveEvalPass: "PASS",
      evolveEvalFail: "FAIL",
      evolveHashMismatch: "ON-DISK HASH MISMATCH",
      evolveToastSkillDone: "Skill decision applied: ",
      evolveToastRestored: "Quarantined skill restored: ",
      evolveToastRollback: "Ontology rolled back to v",
      evolveRattleNote: "rattleCompilerExecuted: false"
    },
    ko: {
      title: "jeo-bot — 제어 대시보드",
      authTitle: "Web UI 로그인",
      authSubtitle: "로컬 서버가 출력한 세션 토큰을 입력하세요. 인증은 HttpOnly SameSite=Strict 쿠키로 유지되며 브라우저 저장소에 저장되지 않습니다.",
      authTokenLabel: "UI 액세스 토큰",
      authTokenPlaceholder: "액세스 토큰 붙여넣기",
      authSubmit: "대시보드 열기",
      authSubmitting: "확인 중…",
      authErrEmpty: "액세스 토큰을 입력해 주세요.",
      authErr401: "토큰이 올바르지 않습니다 (401). 다시 확인해 주세요.",
      authErr429: "시도 횟수가 너무 많습니다 (429). 잠시 후 다시 시도해 주세요.",
      authErrGeneric: "인증 실패",
      labelBot: "봇",
      labelMode: "모드",
      labelThinking: "사고",
      groupProfiles: "라우터 프로필",
      groupRoutes: "설정된 라우트",
      groupPresets: "기본 프리셋",
      groupCurrent: "현재 모드",
      customPinnedOption: "사용자 지정 pinned…",
      apply: "적용",
      cancel: "취소",
      cancelling: "취소 중…",
      customPinnedPlaceholder: "provider/model",
      customPinnedInvalid: "올바른 provider/model 형식을 입력하세요 (예: openai/gpt-4.1).",
      execLive: "LIVE",
      execDryRun: "DRY-RUN",
      execObserver: "OBSERVER",
      execInFlight: "실행 중",
      sseConnecting: "연결 중",
      sseLive: "실시간",
      sseReconnecting: "재연결 중",
      sseDisconnected: "연결 끊김",
      sseAuth: "인증 필요",
      langToggle: "EN",
      themeToLight: "라이트",
      themeToDark: "다크",
      signOut: "로그아웃",
      sidebarTitle: "태스크 & 큐",
      statQ: "대기",
      statRun: "실행",
      statConfirm: "승인",
      statDone: "완료",
      statFail: "실패",
      statCanc: "취소",
      filterAll: "전체",
      filterActive: "진행 중",
      filterConfirm: "승인 대기",
      filterBot: "현재 봇",
      emptyTasks: "조건에 맞는 태스크가 없습니다.",
      needsConfirmTitle: "승인 요청 (NeedsConfirm)",
      needsConfirmHint: "실행을 계속할 선택지를 클릭하세요:",
      confirming: "전송 중…",
      viewDetail: "상세",
      botAccess: "권한",
      botRoute: "라우트",
      botThinking: "사고",
      botMemory: "메모리",
      botRouter: "라우터",
      botPaused: "일시정지",
      botCore: "핵심",
      botRecall: "회상",
      tabThread: "대화 스레드",
      tabDetail: "태스크 상세 & 이벤트",
      threadTitle: "대화",
      threadResetHint: "표시 기준: #",
      threadEmpty: "아직 대화 기록이 없습니다. 아래에서 프롬프트를 보내 시작하세요.",
      threadCountSuffix: "턴",
      youLabel: "나",
      statusQueued: "대기",
      statusRunning: "실행 중",
      statusNeedsConfirm: "승인 대기",
      statusDone: "완료",
      statusFailed: "실패",
      statusCancelled: "취소됨",
      waitingQueued: "실행 대기 중…",
      waitingRunning: "처리 중…",
      waitingStagePrefix: "단계: ",
      composerPlaceholder: "활성 봇에게 프롬프트를 입력하세요…",
      dryRunLabel: "드라이런",
      dryRunForced: "드라이런 (서버 고정)",
      requireConfirmLabel: "승인 요청 포함",
      composerHint: "Enter 전송 · Shift+Enter 줄바꿈",
      resetChat: "/new 대화 초기화",
      send: "전송",
      sending: "전송 중…",
      detailEmpty: "태스크를 선택하면 메타데이터, 결과, 이벤트 타임라인을 볼 수 있습니다.",
      detailNoEvents: "기록된 이벤트가 아직 없습니다.",
      fieldMode: "모드",
      fieldDryRun: "드라이런",
      fieldRoute: "Provider / Model",
      fieldRouteSummary: "라우트 요약",
      fieldReqThinking: "요청 사고 수준",
      fieldEffThinking: "적용 사고 수준",
      fieldStage: "단계",
      fieldFallbacks: "폴백 횟수",
      fieldLatency: "지연 시간",
      fieldParent: "상위 태스크",
      fieldCreated: "생성",
      fieldStarted: "시작",
      fieldFinished: "종료",
      fieldUpdated: "갱신",
      secThinkingNote: "사고 수준 메모",
      secConfirm: "승인 정보",
      secPrompt: "프롬프트",
      secResult: "실행 결과",
      secError: "오류",
      secEvents: "이벤트 타임라인",
      choiceSelected: "선택됨",
      yes: "예",
      no: "아니오",
      toastTaskCreated: "태스크 등록 완료 #",
      toastTaskCancelled: "태스크 취소 완료 #",
      toastConfirmSent: "승인 선택 전송 #",
      toastConfigUpdated: "봇 설정이 업데이트되었습니다.",
      toastChatReset: "대화 스레드 초기화 기준 #",
      toastNeedsConfirm: "승인이 필요한 태스크 #",
      toastSignedOut: "로그아웃되었습니다.",
      toastNoBot: "먼저 봇을 선택해 주세요.",
      toastEmptyPrompt: "프롬프트를 입력해 주세요.",
      toastLoadFailed: "요청 실패",
      networkError: "네트워크 오류 — 서버에 연결할 수 없습니다",
      thinkingInheritPrefix: "기본값 (",
      reasonCancelledUi: "Web UI에서 취소됨",
      tabEvolve: "자가 진화",
      evolveTitle: "자가 진화 제어 평면",
      evolveRefresh: "새로고침",
      evolveSkillsTitle: "스킬 HITL 승인",
      evolveOntologyTitle: "온톨로지 드리프트 & 스냅샷",
      evolveJevTitle: "JEV 라우팅 추적 & RTK",
      evolveCuaTitle: "브라우저 / CUA 게이트",
      evolveEmpty: "아직 기록된 자가 진화 텔레메트리가 없습니다.",
      evolveNoSkills: "승인 대기 또는 격리된 스킬이 없습니다.",
      evolveNoSnapshots: "온톨로지 스냅샷이 아직 없습니다.",
      evolveNoDecisions: "최근 JEV 결정 기록이 없습니다.",
      evolveNoReceipts: "Receipt v2 감사 기록이 아직 없습니다.",
      evolveNoDenials: "CUA 거부 기록이 없습니다.",
      evolveDriftHalted: "드리프트 중단됨 — 자동 승격이 일시정지되었습니다. 위반 사항을 확인하고 필요 시 롤백하세요.",
      evolveOwnerConfirm: "소유자로서 직접 확인함 (HITL)",
      evolveOwnerConfirmRequired: "먼저 소유자 확인 체크박스를 선택하세요.",
      evolveApprove: "승인",
      evolveReject: "거절",
      evolveDefer: "보류",
      evolveRestore: "복원",
      evolveRollback: "롤백",
      evolvePending: "승인 대기",
      evolveQuarantined: "격리됨",
      evolveTypes: "타입",
      evolvePredicates: "술어",
      evolveEntities: "엔티티",
      evolveEdges: "엣지",
      evolveDrift: "드리프트",
      evolveKgSize: "kg.db 용량",
      evolveViolations: "불변성 위반",
      evolveSnapshots: "Ring-16 스냅샷",
      evolveMode: "모드",
      evolveBulkhead: "벌크헤드",
      evolveBreakers: "서킷 브레이커",
      evolveRtkSaved: "RTK 절감",
      evolveP2Eval: "유휴 P2 평가",
      evolveRecentDecisions: "최근 라우팅 결정",
      evolveReceipts: "Receipt v2 감사",
      evolveCuaEnabled: "옵트인",
      evolveCuaDisabled: "비활성",
      evolveCuaEnabledBadge: "활성",
      evolveCuaCoverage: "영수증 커버리지",
      evolveCuaAllowed: "허용",
      evolveCuaDenied: "거부",
      evolveCuaConfirm: "승인 필요",
      evolveDenials: "최근 거부 기록",
      evolveLintFindings: "린트",
      evolveGrace: "유예",
      evolveEval: "평가",
      evolveEvalPass: "통과",
      evolveEvalFail: "실패",
      evolveHashMismatch: "디스크 해시 불일치",
      evolveToastSkillDone: "스킬 결정 완료: ",
      evolveToastRestored: "격리 스킬 복원 완료: ",
      evolveToastRollback: "온톨로지 롤백 완료 v",
      evolveRattleNote: "rattleCompilerExecuted: false"
    }
  };

  const state = {
    lang: "en",
    theme: "dark",
    themeExplicit: false,
    authenticated: false,
    csrfToken: "",
    bots: [],
    activeBot: null,
    selectedBot: "",
    tasksById: new Map(),
    taskEventsById: new Map(),
    counts: { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 },
    router: { configured: false, strategy: "", default_profile: "", default_thinking: "", route_count: 0, routes: [] },
    executor: { enabled: false, dry_run: false, in_flight: 0 },
    evolve: null,
    evolveOwnerChecks: new Map(),
    evolveBusy: new Set(),
    thinkingLevels: DEFAULT_THINKING.slice(),
    profiles: DEFAULT_PROFILES.slice(),
    schemaVersion: 4,
    latestEventId: 0,
    filter: "all",
    activeTab: "thread",
    selectedTaskId: null,
    loadingTaskId: null,
    pendingConfirm: new Set(),
    pendingCancel: new Set(),
    notifiedConfirmIds: new Set(),
    composerBusy: false,
    customPinnedOpen: false,
    sseSource: null,
    sseStatus: "disconnected",
    sseAttempt: 0,
    sseRetryTimer: null,
    sseProbing: false,
    botSelectSig: "",
    modeSelectSig: "",
    thinkingSelectSig: ""
  };

  const dom = {
    toastContainer: document.getElementById("toast-container"),
    authOverlay: document.getElementById("auth-overlay"),
    authTitle: document.getElementById("auth-title"),
    authSubtitle: document.getElementById("auth-subtitle"),
    authForm: document.getElementById("auth-form"),
    authTokenLabel: document.getElementById("auth-token-label"),
    authTokenInput: document.getElementById("auth-token-input"),
    authError: document.getElementById("auth-error"),
    authSubmitBtn: document.getElementById("auth-submit-btn"),
    executorBadge: document.getElementById("executor-badge"),
    labelBotSelect: document.getElementById("label-bot-select"),
    botSelect: document.getElementById("bot-select"),
    labelModeSelect: document.getElementById("label-mode-select"),
    modeSelect: document.getElementById("mode-select"),
    customPinnedWrap: document.getElementById("custom-pinned-wrap"),
    customPinnedInput: document.getElementById("custom-pinned-input"),
    customPinnedApply: document.getElementById("custom-pinned-apply"),
    customPinnedCancel: document.getElementById("custom-pinned-cancel"),
    labelThinkingSelect: document.getElementById("label-thinking-select"),
    thinkingSelect: document.getElementById("thinking-select"),
    sseBadge: document.getElementById("sse-badge"),
    sseBadgeText: document.getElementById("sse-badge-text"),
    langToggle: document.getElementById("lang-toggle"),
    themeToggle: document.getElementById("theme-toggle"),
    logoutBtn: document.getElementById("logout-btn"),
    sidebarTitle: document.getElementById("sidebar-title"),
    taskTotalPill: document.getElementById("task-total-pill"),
    statLabelQueued: document.getElementById("stat-label-queued"),
    statValQueued: document.getElementById("stat-val-queued"),
    statLabelRunning: document.getElementById("stat-label-running"),
    statValRunning: document.getElementById("stat-val-running"),
    statChipConfirm: document.getElementById("stat-chip-confirm"),
    statLabelConfirm: document.getElementById("stat-label-confirm"),
    statValConfirm: document.getElementById("stat-val-confirm"),
    statLabelDone: document.getElementById("stat-label-done"),
    statValDone: document.getElementById("stat-val-done"),
    statLabelFailed: document.getElementById("stat-label-failed"),
    statValFailed: document.getElementById("stat-val-failed"),
    statLabelCancelled: document.getElementById("stat-label-cancelled"),
    statValCancelled: document.getElementById("stat-val-cancelled"),
    filterAll: document.getElementById("filter-all"),
    filterActive: document.getElementById("filter-active"),
    filterConfirm: document.getElementById("filter-confirm"),
    filterBot: document.getElementById("filter-bot"),
    taskList: document.getElementById("task-list"),
    confirmSection: document.getElementById("confirm-section"),
    confirmSectionTitle: document.getElementById("confirm-section-title"),
    confirmSectionCount: document.getElementById("confirm-section-count"),
    confirmList: document.getElementById("confirm-list"),
    botStrip: document.getElementById("bot-strip"),
    tabThread: document.getElementById("tab-thread"),
    tabThreadLabel: document.getElementById("tab-thread-label"),
    tabDetail: document.getElementById("tab-detail"),
    tabDetailLabel: document.getElementById("tab-detail-label"),
    tabDetailId: document.getElementById("tab-detail-id"),
    tabEvolve: document.getElementById("tab-evolve"),
    tabEvolveLabel: document.getElementById("tab-evolve-label"),
    tabEvolveBadge: document.getElementById("tab-evolve-badge"),
    panelsGrid: document.getElementById("panels-grid"),
    panelThread: document.getElementById("panel-thread"),
    panelDetail: document.getElementById("panel-detail"),
    panelEvolve: document.getElementById("panel-evolve"),
    evolveTitle: document.getElementById("evolve-title"),
    evolveBotPill: document.getElementById("evolve-bot-pill"),
    evolveRefreshBtn: document.getElementById("evolve-refresh-btn"),
    evolveAlertBanner: document.getElementById("evolve-alert-banner"),
    evolveSkillsTitle: document.getElementById("evolve-skills-title"),
    evolveSkillsBadge: document.getElementById("evolve-skills-badge"),
    evolveSkillsBody: document.getElementById("evolve-skills-body"),
    evolveOntologyTitle: document.getElementById("evolve-ontology-title"),
    evolveOntologyBadge: document.getElementById("evolve-ontology-badge"),
    evolveOntologyBody: document.getElementById("evolve-ontology-body"),
    evolveJevTitle: document.getElementById("evolve-jev-title"),
    evolveJevBadge: document.getElementById("evolve-jev-badge"),
    evolveJevBody: document.getElementById("evolve-jev-body"),
    evolveCuaTitle: document.getElementById("evolve-cua-title"),
    evolveCuaBadge: document.getElementById("evolve-cua-badge"),
    evolveCuaBody: document.getElementById("evolve-cua-body"),
    threadTitle: document.getElementById("thread-title"),
    threadBotPill: document.getElementById("thread-bot-pill"),
    threadMeta: document.getElementById("thread-meta"),
    threadList: document.getElementById("thread-list"),
    composerForm: document.getElementById("composer-form"),
    promptInput: document.getElementById("prompt-input"),
    dryRunWrap: document.getElementById("dry-run-wrap"),
    dryRunCheckbox: document.getElementById("dry-run-checkbox"),
    dryRunLabel: document.getElementById("dry-run-label"),
    requireConfirmCheckbox: document.getElementById("require-confirm-checkbox"),
    requireConfirmLabel: document.getElementById("require-confirm-label"),
    composerHint: document.getElementById("composer-hint"),
    resetChatBtn: document.getElementById("reset-chat-btn"),
    sendBtn: document.getElementById("send-btn"),
    detailTitle: document.getElementById("detail-title"),
    detailHeaderId: document.getElementById("detail-header-id"),
    detailEmpty: document.getElementById("detail-empty"),
    detailContent: document.getElementById("detail-content")
  };

  function t(key) {
    const dict = I18N[state.lang] || I18N.en;
    return dict[key] !== undefined ? dict[key] : (I18N.en[key] || key);
  }

  function safeStorageGet(key) {
    try {
      return window.localStorage ? window.localStorage.getItem(key) : null;
    } catch (_err) {
      return null;
    }
  }

  function safeStorageSet(key, val) {
    try {
      if (window.localStorage) {
        window.localStorage.setItem(key, val);
      }
    } catch (_err) {
      // ignore storage errors
    }
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function clearNode(node) {
    while (node.firstChild) {
      node.removeChild(node.firstChild);
    }
  }

  function safeStr(val) {
    if (val === null || val === undefined) {
      return "";
    }
    return typeof val === "string" ? val : String(val);
  }

  function truncate(str, maxLen) {
    const text = safeStr(str).replace(/\s+/g, " ").trim();
    if (text.length <= maxLen) {
      return text;
    }
    return text.slice(0, Math.max(0, maxLen - 1)) + "…";
  }

  function formatLatency(ms) {
    if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) {
      return "";
    }
    if (ms >= 1000) {
      return (ms / 1000).toFixed(ms >= 10000 ? 1 : 2) + "s";
    }
    return Math.round(ms) + "ms";
  }

  function formatTimestamp(raw, compact) {
    if (raw === null || raw === undefined || raw === "") {
      return "—";
    }
    let date = null;
    if (typeof raw === "number" && Number.isFinite(raw)) {
      date = new Date(raw < 1e12 ? raw * 1000 : raw);
    } else if (typeof raw === "string") {
      const trimmed = raw.trim();
      if (/^\d+$/.test(trimmed)) {
        const num = Number(trimmed);
        date = new Date(num < 1e12 ? num * 1000 : num);
      } else {
        date = new Date(trimmed);
      }
    }
    if (!date || Number.isNaN(date.getTime())) {
      return safeStr(raw);
    }
    const pad = function (n) { return n < 10 ? "0" + n : String(n); };
    const time = pad(date.getHours()) + ":" + pad(date.getMinutes()) + ":" + pad(date.getSeconds());
    if (compact) {
      return time;
    }
    return date.getFullYear() + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate()) + " " + time;
  }

  function isTerminalState(taskState) {
    return taskState === "done" || taskState === "failed" || taskState === "cancelled";
  }

  function statusLabel(taskState) {
    if (taskState === "queued") return t("statusQueued");
    if (taskState === "running") return t("statusRunning");
    if (taskState === "needs_confirm") return t("statusNeedsConfirm");
    if (taskState === "done") return t("statusDone");
    if (taskState === "failed") return t("statusFailed");
    if (taskState === "cancelled") return t("statusCancelled");
    return safeStr(taskState);
  }

  function makeStatusPill(taskState) {
    const safeState = ["queued", "running", "needs_confirm", "done", "failed", "cancelled"].indexOf(taskState) >= 0
      ? taskState
      : "queued";
    const pill = el("span", "status-pill status-" + safeState);
    if (safeState === "running") {
      const spin = el("span", "spinner");
      spin.setAttribute("aria-hidden", "true");
      pill.appendChild(spin);
    }
    pill.appendChild(document.createTextNode(statusLabel(safeState)));
    return pill;
  }

  function showToast(message, kind) {
    const toast = el("div", "toast" + (kind ? " is-" + kind : ""), message);
    toast.setAttribute("role", kind === "error" ? "alert" : "status");
    dom.toastContainer.appendChild(toast);
    window.setTimeout(function () {
      if (toast.parentNode) {
        toast.parentNode.removeChild(toast);
      }
    }, TOAST_TTL_MS);
  }

  function getSelectedBotObj() {
    if (!state.selectedBot) {
      return null;
    }
    for (let i = 0; i < state.bots.length; i += 1) {
      if (state.bots[i].slug === state.selectedBot) {
        return state.bots[i];
      }
    }
    return null;
  }

  function routeBadgeText(task) {
    if (task.provider && task.model) {
      return task.provider + "/" + task.model;
    }
    if (task.model) {
      return task.model;
    }
    if (task.provider) {
      return task.provider;
    }
    if (task.route_summary) {
      return truncate(task.route_summary, 28);
    }
    return "";
  }

  function thinkingBadgeText(task) {
    const req = safeStr(task.requested_thinking);
    const eff = safeStr(task.effective_thinking);
    if (eff && req && eff !== req && req !== "auto") {
      return req + "→" + eff;
    }
    return eff || req;
  }

  function applyTheme(theme, persist) {
    state.theme = theme === "light" ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", state.theme);
    if (persist) {
      state.themeExplicit = true;
      safeStorageSet(STORAGE_THEME_KEY, state.theme);
    }
    dom.themeToggle.textContent = state.theme === "dark" ? t("themeToLight") : t("themeToDark");
  }

  function initTheme() {
    const saved = safeStorageGet(STORAGE_THEME_KEY);
    if (saved === "light" || saved === "dark") {
      state.themeExplicit = true;
      applyTheme(saved, false);
    } else {
      const prefersLight = window.matchMedia && window.matchMedia("(prefers-color-scheme: light)").matches;
      applyTheme(prefersLight ? "light" : "dark", false);
    }
    if (window.matchMedia) {
      const mq = window.matchMedia("(prefers-color-scheme: light)");
      const handler = function (e) {
        if (!state.themeExplicit) {
          applyTheme(e.matches ? "light" : "dark", false);
        }
      };
      if (typeof mq.addEventListener === "function") {
        mq.addEventListener("change", handler);
      }
    }
  }

  function initLang() {
    const saved = safeStorageGet(STORAGE_LANG_KEY);
    if (saved === "ko" || saved === "en") {
      state.lang = saved;
    }
    applyStaticI18n();
  }

  function applyStaticI18n() {
    document.documentElement.lang = state.lang;
    document.title = t("title");
    dom.authTitle.textContent = t("authTitle");
    dom.authSubtitle.textContent = t("authSubtitle");
    dom.authTokenLabel.textContent = t("authTokenLabel");
    dom.authTokenInput.setAttribute("placeholder", t("authTokenPlaceholder"));
    dom.authSubmitBtn.textContent = t("authSubmit");
    dom.labelBotSelect.textContent = t("labelBot");
    dom.labelModeSelect.textContent = t("labelMode");
    dom.labelThinkingSelect.textContent = t("labelThinking");
    dom.customPinnedInput.setAttribute("placeholder", t("customPinnedPlaceholder"));
    dom.customPinnedApply.textContent = t("apply");
    dom.customPinnedCancel.textContent = t("cancel");
    dom.langToggle.textContent = t("langToggle");
    dom.themeToggle.textContent = state.theme === "dark" ? t("themeToLight") : t("themeToDark");
    dom.logoutBtn.textContent = t("signOut");
    dom.sidebarTitle.textContent = t("sidebarTitle");
    dom.statLabelQueued.textContent = t("statQ");
    dom.statLabelRunning.textContent = t("statRun");
    dom.statLabelConfirm.textContent = t("statConfirm");
    dom.statLabelDone.textContent = t("statDone");
    dom.statLabelFailed.textContent = t("statFail");
    dom.statLabelCancelled.textContent = t("statCanc");
    dom.filterAll.textContent = t("filterAll");
    dom.filterActive.textContent = t("filterActive");
    dom.filterConfirm.textContent = t("filterConfirm");
    dom.filterBot.textContent = t("filterBot");
    dom.confirmSectionTitle.textContent = t("needsConfirmTitle");
    dom.tabThreadLabel.textContent = t("tabThread");
    dom.tabDetailLabel.textContent = t("tabDetail");
    dom.tabEvolveLabel.textContent = t("tabEvolve");
    dom.evolveTitle.textContent = t("evolveTitle");
    dom.evolveRefreshBtn.textContent = t("evolveRefresh");
    dom.evolveSkillsTitle.textContent = t("evolveSkillsTitle");
    dom.evolveOntologyTitle.textContent = t("evolveOntologyTitle");
    dom.evolveJevTitle.textContent = t("evolveJevTitle");
    dom.evolveCuaTitle.textContent = t("evolveCuaTitle");
    dom.threadTitle.textContent = t("threadTitle");
    dom.promptInput.setAttribute("placeholder", t("composerPlaceholder"));
    dom.requireConfirmLabel.textContent = t("requireConfirmLabel");
    dom.composerHint.textContent = t("composerHint");
    dom.resetChatBtn.textContent = t("resetChat");
    dom.sendBtn.textContent = state.composerBusy ? t("sending") : t("send");
    dom.detailTitle.textContent = t("tabDetail");
    dom.detailEmpty.textContent = t("detailEmpty");
    updateSseBadge(state.sseStatus);
    updateExecutorUi();
    // Force select option labels to refresh on language change
    state.modeSelectSig = "";
    state.botSelectSig = "";
    syncSelectors();
  }

  function updateSseBadge(status) {
    state.sseStatus = status;
    dom.sseBadge.className = "sse-badge";
    if (status === "live") {
      dom.sseBadge.classList.add("is-live");
      dom.sseBadgeText.textContent = t("sseLive");
    } else if (status === "connecting") {
      dom.sseBadge.classList.add("is-connecting");
      dom.sseBadgeText.textContent = t("sseConnecting");
    } else if (status === "reconnecting") {
      dom.sseBadge.classList.add("is-reconnecting");
      dom.sseBadgeText.textContent = t("sseReconnecting");
    } else if (status === "auth") {
      dom.sseBadge.classList.add("is-auth");
      dom.sseBadgeText.textContent = t("sseAuth");
    } else {
      dom.sseBadge.classList.add("is-disconnected");
      dom.sseBadgeText.textContent = t("sseDisconnected");
    }
  }

  function updateExecutorUi() {
    const ex = state.executor || { enabled: false, dry_run: false, in_flight: 0 };
    dom.executorBadge.className = "badge";
    if (!ex.enabled) {
      dom.executorBadge.classList.add("badge-neutral");
      dom.executorBadge.textContent = t("execObserver");
    } else if (ex.dry_run) {
      dom.executorBadge.classList.add("badge-dry");
      dom.executorBadge.textContent = t("execDryRun");
    } else {
      dom.executorBadge.classList.add("badge-live");
      dom.executorBadge.textContent = t("execLive");
    }
    const flight = typeof ex.in_flight === "number" ? ex.in_flight : 0;
    dom.executorBadge.setAttribute("title", flight > 0 ? flight + " " + t("execInFlight") : "");

    if (ex.dry_run) {
      dom.dryRunCheckbox.checked = true;
      dom.dryRunCheckbox.disabled = true;
      dom.dryRunWrap.classList.add("is-forced");
      dom.dryRunLabel.textContent = t("dryRunForced");
    } else {
      dom.dryRunCheckbox.disabled = false;
      dom.dryRunWrap.classList.remove("is-forced");
      dom.dryRunLabel.textContent = t("dryRunLabel");
    }
  }

  async function apiFetch(path, options) {
    const opts = options || {};
    const method = (opts.method || "GET").toUpperCase();
    const headers = { Accept: "application/json" };
    if (method !== "GET" && method !== "HEAD" && path !== "/api/ui/auth" && state.csrfToken) {
      headers["X-Jeo-Csrf-Token"] = state.csrfToken;
    }
    let body = undefined;
    if (opts.body !== undefined) {
      headers["Content-Type"] = "application/json";
      body = JSON.stringify(opts.body);
    }
    let res = null;
    try {
      res = await fetch(path, {
        method: method,
        credentials: "same-origin",
        headers: headers,
        body: body
      });
    } catch (_err) {
      return { ok: false, status: 0, data: { error: t("networkError") } };
    }
    let data = null;
    try {
      const text = await res.text();
      data = text ? JSON.parse(text) : {};
    } catch (_err) {
      data = {};
    }
    return { ok: res.ok, status: res.status, data: data };
  }

  function extractErrMsg(data, status) {
    if (data && typeof data === "object") {
      if (typeof data.error === "string" && data.error) return data.error;
      if (typeof data.message === "string" && data.message) return data.message;
    }
    return t("toastLoadFailed") + " (" + status + ")";
  }

  function closeSse() {
    if (state.sseRetryTimer !== null) {
      window.clearTimeout(state.sseRetryTimer);
      state.sseRetryTimer = null;
    }
    if (state.sseSource) {
      state.sseSource.close();
      state.sseSource = null;
    }
  }

  function clearSessionData() {
    state.csrfToken = "";
    state.bots = [];
    state.activeBot = null;
    state.selectedBot = "";
    state.router = null;
    state.evolve = null;
    state.evolveOwnerChecks.clear();
    state.evolveBusy.clear();
    state.latestEventId = 0;
    state.tasksById.clear();
    state.taskEventsById.clear();
    state.selectedTaskId = null;
    state.pendingConfirm.clear();
    state.pendingCancel.clear();
    state.notifiedConfirmIds.clear();
    state.counts = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.botSelectSig = "";
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    if (dom.promptInput) {
      dom.promptInput.value = "";
    }
    renderAll();
  }

  function showAuthOverlay(errorText) {
    state.authenticated = false;
    state.csrfToken = "";
    closeSse();
    updateSseBadge("auth");
    if (errorText) {
      dom.authError.textContent = errorText;
      dom.authError.hidden = false;
    } else {
      dom.authError.textContent = "";
      dom.authError.hidden = true;
    }
    dom.authOverlay.hidden = false;
    window.setTimeout(function () {
      dom.authTokenInput.focus();
    }, 20);
  }

  function hideAuthOverlay() {
    state.authenticated = true;
    dom.authError.hidden = true;
    dom.authError.textContent = "";
    dom.authOverlay.hidden = true;
  }

  function recomputeCountsFallback() {
    const c = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.tasksById.forEach(function (task) {
      if (task && c[task.state] !== undefined) {
        c[task.state] += 1;
      }
    });
    return c;
  }

  function applyCounts(counts) {
    if (counts && typeof counts === "object") {
      state.counts = {
        queued: Number(counts.queued || 0),
        running: Number(counts.running || 0),
        needs_confirm: Number(counts.needs_confirm || 0),
        done: Number(counts.done || 0),
        failed: Number(counts.failed || 0),
        cancelled: Number(counts.cancelled || 0)
      };
    } else {
      state.counts = recomputeCountsFallback();
    }
  }

  function upsertTask(task) {
    if (!task || typeof task.id !== "number") {
      return;
    }
    state.tasksById.set(task.id, task);
  }

  function appendTaskEvent(taskId, evt) {
    if (typeof taskId !== "number" || !evt || typeof evt !== "object") {
      return;
    }
    let list = state.taskEventsById.get(taskId);
    if (!list) {
      list = [];
      state.taskEventsById.set(taskId, list);
    }
    const exists = list.some(function (item) {
      return item && evt.id !== undefined && item.id === evt.id;
    });
    if (!exists) {
      list.push(evt);
      list.sort(function (a, b) {
        return Number(a.id || 0) - Number(b.id || 0);
      });
    }
    if (typeof evt.id === "number" && evt.id > state.latestEventId) {
      state.latestEventId = evt.id;
    }
  }

  function applySnapshot(payload, replaceTasks) {
    if (!payload || typeof payload !== "object") {
      return;
    }
    if (Array.isArray(payload.bots)) {
      state.bots = payload.bots.slice();
    }
    if (typeof payload.active_bot === "string") {
      state.activeBot = payload.active_bot;
    }
    if (payload.router && typeof payload.router === "object") {
      state.router = payload.router;
    }
    if (payload.executor && typeof payload.executor === "object") {
      state.executor = payload.executor;
    }
    if (Array.isArray(payload.thinking_levels) && payload.thinking_levels.length > 0) {
      state.thinkingLevels = payload.thinking_levels.slice();
    }
    if (Array.isArray(payload.profiles) && payload.profiles.length > 0) {
      state.profiles = payload.profiles.slice();
    }
    if (typeof payload.schema_version === "number") {
      state.schemaVersion = payload.schema_version;
    }
    if (typeof payload.csrf_token === "string" && payload.csrf_token) {
      state.csrfToken = payload.csrf_token;
    }
    if (payload.evolve && typeof payload.evolve === "object") {
      if (!state.selectedBot || !payload.evolve.bot || payload.evolve.bot === state.selectedBot) {
        state.evolve = payload.evolve;
      }
    }
    if (typeof payload.latest_event_id === "number" && payload.latest_event_id > state.latestEventId) {
      state.latestEventId = payload.latest_event_id;
    }
    if (Array.isArray(payload.tasks)) {
      if (replaceTasks) {
        state.tasksById.clear();
      }
      for (let i = 0; i < payload.tasks.length; i += 1) {
        upsertTask(payload.tasks[i]);
      }
    }
    if (payload.counts) {
      applyCounts(payload.counts);
    } else if (Array.isArray(payload.tasks)) {
      applyCounts(null);
    }

    const validSelected = state.bots.some(function (b) { return b.slug === state.selectedBot; });
    if (!validSelected) {
      if (state.activeBot && state.bots.some(function (b) { return b.slug === state.activeBot; })) {
        state.selectedBot = state.activeBot;
      } else if (state.bots.length > 0) {
        state.selectedBot = state.bots[0].slug;
      } else {
        state.selectedBot = "";
      }
    }
    updateExecutorUi();
    syncSelectors();
    renderAll();
  }

  function syncSelectors() {
    // Bot select
    const botSig = state.lang + "|" + state.bots.map(function (b) {
      return b.slug + ":" + safeStr(b.name) + ":" + (b.paused ? "1" : "0");
    }).join(",");
    if (botSig !== state.botSelectSig) {
      state.botSelectSig = botSig;
      clearNode(dom.botSelect);
      for (let i = 0; i < state.bots.length; i += 1) {
        const b = state.bots[i];
        const label = (b.name && b.name !== b.slug) ? b.name + " (@" + b.slug + ")" : "@" + b.slug;
        const opt = el("option", "", b.paused ? label + " [" + t("botPaused") + "]" : label);
        opt.value = b.slug;
        dom.botSelect.appendChild(opt);
      }
    }
    if (state.selectedBot && dom.botSelect.value !== state.selectedBot) {
      dom.botSelect.value = state.selectedBot;
    }

    const bot = getSelectedBotObj();
    const currentMode = bot ? safeStr(bot.execution_mode) : "";

    // Mode select
    const profiles = state.profiles.length > 0 ? state.profiles : DEFAULT_PROFILES;
    const routes = (state.router && Array.isArray(state.router.routes))
      ? state.router.routes.filter(function (r) { return r && r.enabled !== false && r.provider && r.model; })
      : [];
    const modeSig = state.lang + "|" + profiles.join(",") + "|" +
      routes.map(function (r) { return r.provider + "/" + r.model + ":" + safeStr(r.cost_tier); }).join(",") +
      "|" + currentMode;

    if (modeSig !== state.modeSelectSig) {
      state.modeSelectSig = modeSig;
      clearNode(dom.modeSelect);
      const seen = new Set();

      const grpProfiles = el("optgroup");
      grpProfiles.setAttribute("label", t("groupProfiles"));
      for (let i = 0; i < profiles.length; i += 1) {
        const val = "router:" + profiles[i];
        if (!seen.has(val)) {
          seen.add(val);
          const opt = el("option", "", val);
          opt.value = val;
          grpProfiles.appendChild(opt);
        }
      }
      dom.modeSelect.appendChild(grpProfiles);

      if (routes.length > 0) {
        const grpRoutes = el("optgroup");
        grpRoutes.setAttribute("label", t("groupRoutes"));
        for (let i = 0; i < routes.length; i += 1) {
          const r = routes[i];
          const val = "pinned:" + r.provider + "/" + r.model;
          if (!seen.has(val)) {
            seen.add(val);
            const suffix = r.cost_tier ? " (" + r.cost_tier + ")" : "";
            const opt = el("option", "", val + suffix);
            opt.value = val;
            grpRoutes.appendChild(opt);
          }
        }
        dom.modeSelect.appendChild(grpRoutes);
      }

      const grpPresets = el("optgroup");
      grpPresets.setAttribute("label", t("groupPresets"));
      let presetAdded = 0;
      for (let i = 0; i < COMMON_PINNED_PRESETS.length; i += 1) {
        const val = "pinned:" + COMMON_PINNED_PRESETS[i];
        if (!seen.has(val)) {
          seen.add(val);
          const opt = el("option", "", val);
          opt.value = val;
          grpPresets.appendChild(opt);
          presetAdded += 1;
        }
      }
      if (presetAdded > 0) {
        dom.modeSelect.appendChild(grpPresets);
      }

      if (currentMode && !seen.has(currentMode)) {
        const grpCurrent = el("optgroup");
        grpCurrent.setAttribute("label", t("groupCurrent"));
        const opt = el("option", "", currentMode);
        opt.value = currentMode;
        grpCurrent.appendChild(opt);
        dom.modeSelect.appendChild(grpCurrent);
      }

      const customOpt = el("option", "", t("customPinnedOption"));
      customOpt.value = CUSTOM_PINNED_VALUE;
      dom.modeSelect.appendChild(customOpt);
    }

    if (!state.customPinnedOpen && currentMode) {
      dom.modeSelect.value = currentMode;
    }

    // Thinking select
    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const inheritedLevel = (bot && !bot.thinking && bot.effective_thinking)
      ? bot.effective_thinking
      : ((state.router && state.router.default_thinking) ? state.router.default_thinking : "auto");
    const thinkSig = state.lang + "|" + inheritedLevel + "|" + levels.join(",");
    if (thinkSig !== state.thinkingSelectSig) {
      state.thinkingSelectSig = thinkSig;
      clearNode(dom.thinkingSelect);
      const inheritOpt = el("option", "", t("thinkingInheritPrefix") + inheritedLevel + ")");
      inheritOpt.value = "";
      dom.thinkingSelect.appendChild(inheritOpt);
      for (let i = 0; i < levels.length; i += 1) {
        const opt = el("option", "", levels[i]);
        opt.value = levels[i];
        dom.thinkingSelect.appendChild(opt);
      }
    }
    const botThinking = bot && bot.thinking ? bot.thinking : "";
    dom.thinkingSelect.value = botThinking;
    if (bot && bot.effective_thinking) {
      dom.thinkingSelect.setAttribute(
        "title",
        t("botThinking") + ": " + bot.effective_thinking + (bot.thinking_source ? " (" + bot.thinking_source + ")" : "")
      );
    } else {
      dom.thinkingSelect.removeAttribute("title");
    }

    dom.botSelect.disabled = state.bots.length === 0;
    dom.modeSelect.disabled = !bot;
    dom.thinkingSelect.disabled = !bot;
    dom.resetChatBtn.disabled = !bot;
  }

  function renderCounts() {
    const c = state.counts;
    const total = c.queued + c.running + c.needs_confirm + c.done + c.failed + c.cancelled;
    dom.taskTotalPill.textContent = String(total);
    dom.statValQueued.textContent = String(c.queued);
    dom.statValRunning.textContent = String(c.running);
    dom.statValConfirm.textContent = String(c.needs_confirm);
    dom.statValDone.textContent = String(c.done);
    dom.statValFailed.textContent = String(c.failed);
    dom.statValCancelled.textContent = String(c.cancelled);

    const toggleNonZero = function (selector, val) {
      const node = document.querySelector(selector);
      if (node) {
        node.classList.toggle("is-nonzero", val > 0);
      }
    };
    toggleNonZero('[data-stat="queued"]', c.queued);
    toggleNonZero('[data-stat="running"]', c.running);
    toggleNonZero('[data-stat="needs_confirm"]', c.needs_confirm);
    toggleNonZero('[data-stat="done"]', c.done);
    toggleNonZero('[data-stat="failed"]', c.failed);
    toggleNonZero('[data-stat="cancelled"]', c.cancelled);
  }

  function getSortedTasks() {
    const list = [];
    state.tasksById.forEach(function (task) {
      list.push(task);
    });
    list.sort(function (a, b) {
      return Number(b.id || 0) - Number(a.id || 0);
    });
    return list;
  }

  function matchesFilter(task) {
    if (state.filter === "active") {
      return task.state === "queued" || task.state === "running" || task.state === "needs_confirm";
    }
    if (state.filter === "confirm") {
      return task.state === "needs_confirm";
    }
    if (state.filter === "bot") {
      return task.bot_slug === state.selectedBot;
    }
    return true;
  }

  function renderTaskList() {
    const tasks = getSortedTasks().filter(matchesFilter);
    clearNode(dom.taskList);
    if (tasks.length === 0) {
      dom.taskList.appendChild(el("div", "empty-state", t("emptyTasks")));
      return;
    }

    for (let i = 0; i < tasks.length; i += 1) {
      const task = tasks[i];
      const card = el("div", "task-card");
      card.setAttribute("role", "listitem");
      if (task.id === state.selectedTaskId) {
        card.classList.add("is-selected");
      }
      if (task.state === "needs_confirm") {
        card.classList.add("is-needs-confirm");
      } else if (task.state === "running") {
        card.classList.add("is-running");
      } else if (task.state === "failed") {
        card.classList.add("is-failed");
      }

      const top = el("div", "task-card-top");
      const idGroup = el("div", "task-card-id-group");
      idGroup.appendChild(el("span", "task-id", "#" + task.id));
      idGroup.appendChild(makeStatusPill(task.state));
      top.appendChild(idGroup);
      top.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
      card.appendChild(top);

      const titleText = truncate(task.title || task.prompt || "(untitled)", 92);
      card.appendChild(el("div", "task-card-title", titleText));

      const meta = el("div", "task-card-meta");
      if (task.dry_run) {
        meta.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      }
      const routeText = routeBadgeText(task);
      if (routeText) {
        const routePill = el("span", "meta-pill", truncate(routeText, 30));
        routePill.setAttribute("title", safeStr(task.route_summary || routeText));
        meta.appendChild(routePill);
      }
      const thinkText = thinkingBadgeText(task);
      if (thinkText) {
        const tp = el("span", "meta-pill is-thinking", thinkText);
        if (task.thinking_note) {
          tp.setAttribute("title", task.thinking_note);
        }
        meta.appendChild(tp);
      }
      if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
        meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
      }
      const latText = formatLatency(task.latency_ms);
      if (latText) {
        meta.appendChild(el("span", "meta-pill is-latency", latText));
      }
      if (meta.childNodes.length > 0) {
        card.appendChild(meta);
      }

      const footer = el("div", "task-card-footer");
      footer.appendChild(el("span", "task-time", formatTimestamp(task.updated_at || task.created_at, true)));
      if (!isTerminalState(task.state)) {
        const isPending = state.pendingCancel.has(task.id);
        const cancelBtn = el("button", "btn btn-danger btn-xs", isPending ? t("cancelling") : t("cancel"));
        cancelBtn.type = "button";
        cancelBtn.disabled = isPending;
        cancelBtn.addEventListener("click", function (e) {
          e.stopPropagation();
          cancelTask(task.id);
        });
        footer.appendChild(cancelBtn);
      }
      card.appendChild(footer);

      card.addEventListener("click", function () {
        selectTask(task.id, true);
      });
      dom.taskList.appendChild(card);
    }
  }

  function renderConfirmCards() {
    const pending = getSortedTasks().filter(function (task) {
      return task.state === "needs_confirm";
    });
    if (pending.length === 0) {
      dom.confirmSection.hidden = true;
      clearNode(dom.confirmList);
      return;
    }
    dom.confirmSection.hidden = false;
    dom.confirmSectionCount.textContent = String(pending.length);
    clearNode(dom.confirmList);

    for (let i = 0; i < pending.length; i += 1) {
      const task = pending[i];
      const card = el("div", "confirm-card");

      const head = el("div", "confirm-card-head");
      const idLine = el("div", "confirm-card-idline");
      idLine.appendChild(el("span", "task-id", "#" + task.id));
      idLine.appendChild(makeStatusPill("needs_confirm"));
      idLine.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
      if (task.dry_run) {
        idLine.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      }
      head.appendChild(idLine);

      const headActions = el("div", "topbar-actions");
      const inspectBtn = el("button", "btn btn-ghost btn-xs", t("viewDetail"));
      inspectBtn.type = "button";
      inspectBtn.addEventListener("click", function () {
        selectTask(task.id, true);
      });
      headActions.appendChild(inspectBtn);

      const isCancelling = state.pendingCancel.has(task.id);
      const cancelBtn = el("button", "btn btn-danger btn-xs", isCancelling ? t("cancelling") : t("cancel"));
      cancelBtn.type = "button";
      cancelBtn.disabled = isCancelling;
      cancelBtn.addEventListener("click", function () {
        cancelTask(task.id);
      });
      headActions.appendChild(cancelBtn);
      head.appendChild(headActions);
      card.appendChild(head);

      const question = task.confirm_question || t("needsConfirmHint");
      card.appendChild(el("div", "confirm-question", question));

      if (task.title || task.prompt) {
        card.appendChild(el("div", "confirm-context", truncate(task.title || task.prompt, 140)));
      }

      const choicesWrap = el("div", "confirm-choices");
      const options = Array.isArray(task.confirm_options) ? task.confirm_options : [];
      const busy = state.pendingConfirm.has(task.id);
      for (let idx = 0; idx < options.length; idx += 1) {
        const label = safeStr(options[idx]);
        const btn = el("button", "confirm-choice-btn");
        btn.type = "button";
        btn.disabled = busy;
        btn.appendChild(el("span", "choice-idx", "[" + idx + "]"));
        btn.appendChild(document.createTextNode(busy ? t("confirming") : label));
        btn.addEventListener("click", (function (taskId, choiceIndex) {
          return function () {
            confirmTask(taskId, choiceIndex);
          };
        })(task.id, idx));
        choicesWrap.appendChild(btn);
      }
      card.appendChild(choicesWrap);
      dom.confirmList.appendChild(card);
    }
  }

  function renderBotStrip() {
    clearNode(dom.botStrip);
    const bot = getSelectedBotObj();
    if (!bot) {
      dom.botStrip.hidden = true;
      return;
    }
    dom.botStrip.hidden = false;
    dom.botStrip.appendChild(el("span", "bot-strip-name", (bot.name || bot.slug) + " (@" + bot.slug + ")"));
    if (bot.description) {
      const desc = el("span", "bot-strip-desc", bot.description);
      desc.setAttribute("title", bot.description);
      dom.botStrip.appendChild(desc);
    }
    if (bot.paused) {
      dom.botStrip.appendChild(el("span", "meta-pill is-paused", t("botPaused")));
    }

    const items = el("div", "bot-strip-items");
    if (bot.access_mode) {
      items.appendChild(el("span", "meta-pill", t("botAccess") + ": " + bot.access_mode));
    }
    if (bot.provider || bot.model) {
      const routeVal = [bot.provider, bot.model].filter(Boolean).join("/");
      items.appendChild(el("span", "meta-pill", t("botRoute") + ": " + routeVal));
    }
    if (bot.effective_thinking) {
      const thSrc = bot.thinking_source ? " (" + bot.thinking_source + ")" : "";
      items.appendChild(el("span", "meta-pill is-thinking", t("botThinking") + ": " + bot.effective_thinking + thSrc));
    }
    if (bot.memory_core_lines !== undefined || bot.memory_recall_entries !== undefined) {
      items.appendChild(el(
        "span",
        "meta-pill",
        t("botMemory") + ": " + Number(bot.memory_core_lines || 0) + " " + t("botCore") +
        " / " + Number(bot.memory_recall_entries || 0) + " " + t("botRecall")
      ));
    }
    if (state.router && state.router.configured) {
      const rText = state.router.strategy + " · " + Number(state.router.route_count || 0);
      items.appendChild(el("span", "meta-pill", t("botRouter") + ": " + rText));
    }
    dom.botStrip.appendChild(items);
  }

  function renderThread(forceScrollBottom) {
    const bot = getSelectedBotObj();
    const listEl = dom.threadList;
    const prevScrollGap = listEl.scrollHeight - listEl.scrollTop - listEl.clientHeight;
    const wasNearBottom = prevScrollGap < 72;

    if (!bot) {
      dom.threadBotPill.hidden = true;
      dom.threadMeta.textContent = "";
      clearNode(listEl);
      listEl.appendChild(el("div", "empty-state", t("toastNoBot")));
      return;
    }

    dom.threadBotPill.hidden = false;
    dom.threadBotPill.textContent = "@" + bot.slug;
    const resetAfter = Number(bot.reset_after_task_id || 0);

    const turns = [];
    state.tasksById.forEach(function (task) {
      if (task.bot_slug === bot.slug && Number(task.id || 0) > resetAfter) {
        turns.push(task);
      }
    });
    turns.sort(function (a, b) {
      return Number(a.id || 0) - Number(b.id || 0);
    });

    const metaParts = [turns.length + " " + t("threadCountSuffix")];
    if (resetAfter > 0) {
      metaParts.push(t("threadResetHint") + resetAfter);
    }
    dom.threadMeta.textContent = metaParts.join(" · ");

    clearNode(listEl);
    if (turns.length === 0) {
      listEl.appendChild(el("div", "empty-state", t("threadEmpty")));
      return;
    }

    for (let i = 0; i < turns.length; i += 1) {
      const task = turns[i];
      const turn = el("div", "thread-turn");

      // User prompt bubble
      const userRow = el("div", "msg-row is-user");
      const userBubble = el("div", "msg-bubble");
      const userHead = el("div", "msg-head");
      userHead.appendChild(el("span", "msg-author", t("youLabel")));
      userHead.appendChild(el("span", "task-id", "#" + task.id));
      userHead.appendChild(el("span", "task-time", formatTimestamp(task.created_at, true)));
      userBubble.appendChild(userHead);
      userBubble.appendChild(el("div", "msg-body", safeStr(task.prompt || task.title)));
      userRow.appendChild(userBubble);
      turn.appendChild(userRow);

      // Assistant bubble
      const botRow = el("div", "msg-row is-assistant" + (task.id === state.selectedTaskId ? " is-selected" : ""));
      const botBubble = el("div", "msg-bubble");
      const botHead = el("div", "msg-head");
      botHead.appendChild(el("span", "msg-author", "@" + task.bot_slug));
      botHead.appendChild(makeStatusPill(task.state));
      if (task.dry_run) {
        botHead.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      }
      botBubble.appendChild(botHead);

      if (task.result_text) {
        botBubble.appendChild(el("div", "msg-body", safeStr(task.result_text)));
      } else if (task.state === "queued") {
        botBubble.appendChild(el("div", "msg-body is-muted", t("waitingQueued")));
      } else if (task.state === "running") {
        const msg = task.stage ? t("waitingStagePrefix") + task.stage : t("waitingRunning");
        botBubble.appendChild(el("div", "msg-body is-muted", msg));
      } else if (task.state === "cancelled" && !task.error_text) {
        botBubble.appendChild(el("div", "msg-body is-muted", t("statusCancelled")));
      }

      if (task.state === "needs_confirm") {
        const cNote = el("div", "msg-confirm-note", task.confirm_question || t("needsConfirmHint"));
        botBubble.appendChild(cNote);
      }

      if (task.error_text) {
        botBubble.appendChild(el("div", "msg-error", safeStr(task.error_text)));
      }

      const meta = el("div", "msg-meta");
      const routeText = routeBadgeText(task);
      if (routeText) {
        meta.appendChild(el("span", "meta-pill", truncate(routeText, 38)));
      }
      const thinkText = thinkingBadgeText(task);
      if (thinkText) {
        meta.appendChild(el("span", "meta-pill is-thinking", thinkText));
      }
      if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
        meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
      }
      const latText = formatLatency(task.latency_ms);
      if (latText) {
        meta.appendChild(el("span", "meta-pill is-latency", latText));
      }
      if (meta.childNodes.length > 0) {
        botBubble.appendChild(meta);
      }

      botBubble.addEventListener("click", (function (taskId) {
        return function () {
          selectTask(taskId, true);
        };
      })(task.id));
      botRow.appendChild(botBubble);
      turn.appendChild(botRow);
      listEl.appendChild(turn);
    }

    if (forceScrollBottom || wasNearBottom) {
      window.requestAnimationFrame(function () {
        listEl.scrollTop = listEl.scrollHeight;
      });
    }
  }

  function addKv(grid, label, value, asButtonHandler) {
    if (value === null || value === undefined || value === "") {
      return;
    }
    const card = el("div", "kv-card");
    card.appendChild(el("span", "kv-label", label));
    if (asButtonHandler) {
      const btn = el("button", "kv-link", safeStr(value));
      btn.type = "button";
      btn.addEventListener("click", asButtonHandler);
      card.appendChild(btn);
    } else {
      card.appendChild(el("span", "kv-value", safeStr(value)));
    }
    grid.appendChild(card);
  }

  function formatPayloadJson(raw) {
    if (raw === null || raw === undefined || raw === "") {
      return "";
    }
    if (typeof raw === "object") {
      try {
        const str = JSON.stringify(raw, null, 2);
        return str === "{}" || str === "[]" ? "" : str;
      } catch (_err) {
        return "";
      }
    }
    const trimmed = safeStr(raw).trim();
    if (!trimmed || trimmed === "{}" || trimmed === "[]" || trimmed === "null") {
      return "";
    }
    try {
      const parsed = JSON.parse(trimmed);
      if (parsed === null || typeof parsed === "undefined") {
        return "";
      }
      const pretty = JSON.stringify(parsed, null, 2);
      return pretty === "{}" || pretty === "[]" ? "" : pretty;
    } catch (_err) {
      return trimmed;
    }
  }

  function renderDetail() {
    const id = state.selectedTaskId;
    if (id === null || !state.tasksById.has(id)) {
      dom.tabDetailId.hidden = true;
      dom.detailHeaderId.textContent = "";
      dom.detailEmpty.hidden = false;
      dom.detailContent.hidden = true;
      clearNode(dom.detailContent);
      return;
    }

    const task = state.tasksById.get(id);
    dom.tabDetailId.hidden = false;
    dom.tabDetailId.textContent = "#" + task.id;
    dom.detailHeaderId.textContent = "#" + task.id + " · @" + safeStr(task.bot_slug);
    dom.detailEmpty.hidden = true;
    dom.detailContent.hidden = false;
    clearNode(dom.detailContent);

    // Header
    const head = el("div", "detail-head");
    const headMain = el("div", "detail-head-main");
    const badges = el("div", "detail-head-badges");
    badges.appendChild(el("span", "task-id", "#" + task.id));
    badges.appendChild(makeStatusPill(task.state));
    badges.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) {
      badges.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    }
    if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
      badges.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
    }
    headMain.appendChild(badges);
    headMain.appendChild(el("h3", "detail-heading", safeStr(task.title || truncate(task.prompt, 120))));
    head.appendChild(headMain);

    if (!isTerminalState(task.state)) {
      const pending = state.pendingCancel.has(task.id);
      const cancelBtn = el("button", "btn btn-danger btn-sm", pending ? t("cancelling") : t("cancel"));
      cancelBtn.type = "button";
      cancelBtn.disabled = pending;
      cancelBtn.addEventListener("click", function () {
        cancelTask(task.id);
      });
      head.appendChild(cancelBtn);
    }
    dom.detailContent.appendChild(head);

    // Metadata KV Grid
    const grid = el("div", "detail-grid");
    addKv(grid, t("fieldMode"), task.mode);
    addKv(grid, t("fieldDryRun"), task.dry_run ? t("yes") : t("no"));
    addKv(grid, t("fieldRoute"), [task.provider, task.model].filter(Boolean).join("/") || "—");
    addKv(grid, t("fieldRouteSummary"), task.route_summary);
    addKv(grid, t("fieldReqThinking"), task.requested_thinking);
    addKv(grid, t("fieldEffThinking"), task.effective_thinking);
    addKv(grid, t("fieldStage"), task.stage);
    if (typeof task.fallback_count === "number") {
      addKv(grid, t("fieldFallbacks"), String(task.fallback_count));
    }
    const latText = formatLatency(task.latency_ms);
    if (latText) {
      addKv(grid, t("fieldLatency"), latText);
    }
    if (task.parent_task_id !== null && task.parent_task_id !== undefined && task.parent_task_id !== "") {
      const parentId = Number(task.parent_task_id);
      const hasParent = Number.isFinite(parentId) && state.tasksById.has(parentId);
      addKv(grid, t("fieldParent"), "#" + task.parent_task_id, hasParent ? function () {
        selectTask(parentId, false);
      } : null);
    }
    addKv(grid, t("fieldCreated"), formatTimestamp(task.created_at, false));
    if (task.started_at) {
      addKv(grid, t("fieldStarted"), formatTimestamp(task.started_at, false));
    }
    if (task.finished_at) {
      addKv(grid, t("fieldFinished"), formatTimestamp(task.finished_at, false));
    } else if (task.updated_at) {
      addKv(grid, t("fieldUpdated"), formatTimestamp(task.updated_at, false));
    }
    dom.detailContent.appendChild(grid);

    if (task.thinking_note) {
      const noteSec = el("div", "detail-section");
      noteSec.appendChild(el("h4", "detail-section-title", t("secThinkingNote")));
      noteSec.appendChild(el("div", "detail-note", safeStr(task.thinking_note)));
      dom.detailContent.appendChild(noteSec);
    }

    if (task.confirm_question || (Array.isArray(task.confirm_options) && task.confirm_options.length > 0)) {
      const cSec = el("div", "detail-section");
      cSec.appendChild(el("h4", "detail-section-title", t("secConfirm")));
      const cBox = el("div", "detail-confirm-box");
      if (task.confirm_question) {
        cBox.appendChild(el("div", "confirm-question", safeStr(task.confirm_question)));
      }
      if (task.state === "needs_confirm" && Array.isArray(task.confirm_options) && task.confirm_options.length > 0) {
        const busy = state.pendingConfirm.has(task.id);
        const choices = el("div", "confirm-choices");
        for (let i = 0; i < task.confirm_options.length; i += 1) {
          const btn = el("button", "confirm-choice-btn");
          btn.type = "button";
          btn.disabled = busy;
          btn.appendChild(el("span", "choice-idx", "[" + i + "]"));
          btn.appendChild(document.createTextNode(busy ? t("confirming") : safeStr(task.confirm_options[i])));
          btn.addEventListener("click", (function (taskId, choiceIndex) {
            return function () {
              confirmTask(taskId, choiceIndex);
            };
          })(task.id, i));
          choices.appendChild(btn);
        }
        cBox.appendChild(choices);
      } else if (task.confirm_choice_index !== null && task.confirm_choice_index !== undefined) {
        const label = task.confirm_choice_label ||
          (Array.isArray(task.confirm_options) ? task.confirm_options[task.confirm_choice_index] : "");
        cBox.appendChild(el(
          "div",
          "msg-body",
          t("choiceSelected") + ": [" + task.confirm_choice_index + "] " + safeStr(label)
        ));
      }
      cSec.appendChild(cBox);
      dom.detailContent.appendChild(cSec);
    }

    // Prompt
    const promptSec = el("div", "detail-section");
    promptSec.appendChild(el("h4", "detail-section-title", t("secPrompt")));
    promptSec.appendChild(el("pre", "code-block is-text", safeStr(task.prompt)));
    dom.detailContent.appendChild(promptSec);

    // Result
    if (task.result_text) {
      const resSec = el("div", "detail-section");
      resSec.appendChild(el("h4", "detail-section-title", t("secResult")));
      resSec.appendChild(el("pre", "code-block is-text", safeStr(task.result_text)));
      dom.detailContent.appendChild(resSec);
    }

    // Error
    if (task.error_text) {
      const errSec = el("div", "detail-section");
      errSec.appendChild(el("h4", "detail-section-title", t("secError")));
      errSec.appendChild(el("pre", "code-block is-error", safeStr(task.error_text)));
      dom.detailContent.appendChild(errSec);
    }

    // Event timeline
    const evtSec = el("div", "detail-section");
    evtSec.appendChild(el("h4", "detail-section-title", t("secEvents")));
    const events = state.taskEventsById.get(task.id) || [];
    if (events.length === 0) {
      evtSec.appendChild(el("div", "empty-state", t("detailNoEvents")));
    } else {
      const timeline = el("div", "timeline-list");
      for (let i = 0; i < events.length; i += 1) {
        const evt = events[i];
        const kind = safeStr(evt.event_kind || "event");
        const item = el("div", "timeline-item is-" + kind.replace(/[^a-z0-9_-]/gi, ""));
        const tHead = el("div", "timeline-head");
        const tLeft = el("div", "timeline-head-left");
        tLeft.appendChild(el("span", "timeline-kind", kind));
        if (evt.stage) {
          tLeft.appendChild(el("span", "meta-pill", evt.stage));
        }
        tHead.appendChild(tLeft);
        tHead.appendChild(el("span", "timeline-time", formatTimestamp(evt.created_at, false)));
        item.appendChild(tHead);
        if (evt.message) {
          item.appendChild(el("div", "timeline-msg", safeStr(evt.message)));
        }
        const prettyPayload = formatPayloadJson(evt.payload_json);
        if (prettyPayload) {
          item.appendChild(el("pre", "timeline-payload", prettyPayload));
        }
        timeline.appendChild(item);
      }
      evtSec.appendChild(timeline);
    }
    dom.detailContent.appendChild(evtSec);
  }

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (n >= 1024 * 1024) return (n / (1024 * 1024)).toFixed(2) + " MiB";
    if (n >= 1024) return (n / 1024).toFixed(1) + " KiB";
    return n + " B";
  }

  function addEvolveKv(grid, label, value) {
    const card = el("div", "kv-card");
    card.appendChild(el("span", "kv-label", label));
    card.appendChild(el("span", "kv-value", safeStr(value)));
    grid.appendChild(card);
  }

  function renderEvolve() {
    const ev = state.evolve;
    if (!ev || ev.error) {
      dom.tabEvolveBadge.hidden = true;
      dom.evolveAlertBanner.hidden = !ev || !ev.error;
      if (ev && ev.error) {
        dom.evolveAlertBanner.textContent = safeStr(ev.error);
      }
      dom.evolveBotPill.hidden = true;
      clearNode(dom.evolveSkillsBody);
      clearNode(dom.evolveOntologyBody);
      clearNode(dom.evolveJevBody);
      clearNode(dom.evolveCuaBody);
      dom.evolveSkillsBody.appendChild(el("div", "empty-state", t("evolveEmpty")));
      dom.evolveOntologyBody.appendChild(el("div", "empty-state", t("evolveEmpty")));
      dom.evolveJevBody.appendChild(el("div", "empty-state", t("evolveEmpty")));
      dom.evolveCuaBody.appendChild(el("div", "empty-state", t("evolveEmpty")));
      return;
    }

    const botLabel = ev.bot ? "@" + safeStr(ev.bot) : "";
    dom.evolveBotPill.hidden = !botLabel;
    dom.evolveBotPill.textContent = botLabel;

    const skills = ev.skills || { pending_confirm: [], quarantined: [], all_skills: [] };
    const pending = Array.isArray(skills.pending_confirm) ? skills.pending_confirm : [];
    const quarantined = Array.isArray(skills.quarantined) ? skills.quarantined : [];
    const onto = ev.ontology || {};
    const drift = onto.drift || {};
    const storage = onto.kg_storage || {};
    const jev = ev.jev || {};
    const cua = ev.cua || {};

    const alertCount = pending.length + (drift.drift_halted ? 1 : 0);
    dom.tabEvolveBadge.hidden = alertCount === 0;
    dom.tabEvolveBadge.textContent = String(alertCount);

    if (drift.drift_halted) {
      dom.evolveAlertBanner.hidden = false;
      dom.evolveAlertBanner.textContent = t("evolveDriftHalted") + " (" + Number(drift.drift_score || 0).toFixed(3) + ")";
    } else {
      dom.evolveAlertBanner.hidden = true;
      dom.evolveAlertBanner.textContent = "";
    }

    // 1. Skill HITL Approvals
    dom.evolveSkillsBadge.textContent = String(pending.length);
    dom.evolveSkillsBadge.className = "badge " + (pending.length > 0 ? "badge-confirm" : "badge-neutral");
    clearNode(dom.evolveSkillsBody);
    if (pending.length === 0 && quarantined.length === 0) {
      dom.evolveSkillsBody.appendChild(el("div", "empty-state", t("evolveNoSkills")));
    } else {
      if (pending.length > 0) {
        dom.evolveSkillsBody.appendChild(el("h4", "evolve-subhead", t("evolvePending")));
        for (let i = 0; i < pending.length; i += 1) {
          const cardData = pending[i];
          const rec = cardData.record || {};
          const insp = cardData.inspection || {};
          const evalRun = cardData.eval || null;
          const checkPrefix = "decision:" + safeStr(rec.bot_slug) + ":" + safeStr(rec.name) + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) {
              state.evolveOwnerChecks.delete(k);
            }
          });
          const item = el("div", "evolve-item is-confirm");
          const top = el("div", "evolve-item-row");
          top.appendChild(el("strong", "", safeStr(rec.name)));
          top.appendChild(el("span", "meta-pill", safeStr(rec.confirm_intent || "needs_confirm")));
          if (evalRun && typeof evalRun.passed === "boolean") {
            top.appendChild(el("span", "badge " + (evalRun.passed ? "badge-live" : "badge-confirm"), evalRun.passed ? t("evolveEvalPass") : t("evolveEvalFail")));
          }
          item.appendChild(top);

          item.appendChild(el("div", "evolve-hash", "sha256: " + safeStr(rec.content_sha256)));
          if (insp.on_disk_sha256 && insp.on_disk_sha256 !== rec.content_sha256) {
            item.appendChild(el("span", "badge badge-confirm", t("evolveHashMismatch")));
          }
          const lintCount = Array.isArray(insp.lint_findings) ? insp.lint_findings.length : 0;
          const metaLine = [
            t("evolveLintFindings") + ": " + lintCount,
            t("evolveGrace") + ": " + Number(cardData.quarantine_grace_days_elapsed || 0) + "/" + Number(cardData.quarantine_grace_min_days || 14) + "d"
          ];
          if (evalRun) {
            metaLine.push(
              t("evolveEval") + ": D3=" + Number(evalRun.d3_stage2_preserved_bps || 0) + "bps rubric=" +
              Number(evalRun.rubric_score_bps || 0) + "bps delta=" + Number(evalRun.comparative_delta_bps || 0) + "bps"
            );
          }
          item.appendChild(el("div", "task-card-title", metaLine.join(" · ")));
          if (evalRun && evalRun.jev_receipt_sha256) {
            item.appendChild(el("div", "evolve-hash", "receipt: " + safeStr(evalRun.jev_receipt_sha256)));
          }

          const cbLabel = el("label", "checkbox-label");
          const cb = el("input");
          cb.type = "checkbox";
          cb.checked = Boolean(state.evolveOwnerChecks.get(checkKey));
          cb.addEventListener("change", (function (k, box) {
            return function () { state.evolveOwnerChecks.set(k, box.checked); };
          })(checkKey, cb));
          cbLabel.appendChild(cb);
          cbLabel.appendChild(el("span", "", t("evolveOwnerConfirm")));
          item.appendChild(cbLabel);

          const actions = el("div", "evolve-actions");
          const busy = state.evolveBusy.has(checkKey);
          [["approve", "evolveApprove", "btn-primary"], ["reject", "evolveReject", "btn-danger"], ["defer", "evolveDefer", "btn-ghost"]].forEach(function (spec) {
            const btn = el("button", "btn " + spec[2] + " btn-xs", t(spec[1]));
            btn.type = "button";
            btn.disabled = busy;
            btn.addEventListener("click", (function (bSlug, sName, sha, act, k) {
              return function () { submitSkillDecision(bSlug, sName, sha, act, k); };
            })(safeStr(rec.bot_slug), safeStr(rec.name), safeStr(rec.content_sha256), spec[0], checkKey));
            actions.appendChild(btn);
          });
          item.appendChild(actions);
          dom.evolveSkillsBody.appendChild(item);
        }
      }

      if (quarantined.length > 0) {
        dom.evolveSkillsBody.appendChild(el("h4", "evolve-subhead", t("evolveQuarantined")));
        for (let i = 0; i < quarantined.length; i += 1) {
          const q = quarantined[i];
          const rec = q.record || {};
          const batchId = safeStr(rec.quarantine_batch_id);
          const checkPrefix = "restore:" + safeStr(rec.bot_slug) + ":" + batchId + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) {
              state.evolveOwnerChecks.delete(k);
            }
          });
          const item = el("div", "evolve-item");
          const top = el("div", "evolve-item-row");
          top.appendChild(el("strong", "", safeStr(rec.name)));
          top.appendChild(el("span", "meta-pill", batchId || "quarantined"));
          item.appendChild(top);
          item.appendChild(el("div", "evolve-hash", "sha256: " + safeStr(rec.content_sha256)));
          const cbLabel = el("label", "checkbox-label");
          const cb = el("input");
          cb.type = "checkbox";
          cb.checked = Boolean(state.evolveOwnerChecks.get(checkKey));
          cb.addEventListener("change", (function (k, box) {
            return function () { state.evolveOwnerChecks.set(k, box.checked); };
          })(checkKey, cb));
          cbLabel.appendChild(cb);
          cbLabel.appendChild(el("span", "", t("evolveOwnerConfirm")));
          item.appendChild(cbLabel);

          const btn = el("button", "btn btn-primary btn-xs", t("evolveRestore"));
          btn.type = "button";
          btn.disabled = !batchId || state.evolveBusy.has(checkKey);
          btn.addEventListener("click", (function (bSlug, bId, sha, k) {
            return function () { submitSkillRestore(bSlug, bId, sha, k); };
          })(safeStr(rec.bot_slug), batchId, safeStr(rec.content_sha256), checkKey));
          item.appendChild(btn);
          dom.evolveSkillsBody.appendChild(item);
        }
      }
    }

    // 2. Ontology Drift & Snapshots
    dom.evolveOntologyBadge.textContent = "v" + Number(storage.schema_version || 1);
    dom.evolveOntologyBadge.className = "badge " + (drift.drift_halted ? "badge-confirm" : "badge-neutral");
    clearNode(dom.evolveOntologyBody);
    const ontoGrid = el("div", "evolve-kv-grid");
    addEvolveKv(ontoGrid, t("evolveTypes"), Number(drift.active_types || 0));
    addEvolveKv(ontoGrid, t("evolvePredicates"), Number(drift.active_predicates || 0));
    addEvolveKv(ontoGrid, t("evolveEntities"), Number(drift.entities || 0));
    addEvolveKv(ontoGrid, t("evolveEdges"), Number(drift.relations || 0));
    addEvolveKv(ontoGrid, t("evolveDrift"), Number(drift.drift_score || 0).toFixed(3));
    addEvolveKv(ontoGrid, t("evolveKgSize"), formatBytes(storage.total_bytes) + " / " + formatBytes(storage.max_bytes || 268435456));
    dom.evolveOntologyBody.appendChild(ontoGrid);

    const pct = Math.max(0, Math.min(100, Number(storage.usage_percent || 0)));
    const bar = el("div", "evolve-progress");
    const fill = el("div", "evolve-progress-fill" + (pct >= 90 ? " is-danger" : (pct >= 80 ? " is-warn" : "")));
    fill.style.width = pct.toFixed(1) + "%";
    bar.appendChild(fill);
    dom.evolveOntologyBody.appendChild(bar);

    const violations = Array.isArray(drift.violations) ? drift.violations : [];
    if (violations.length > 0) {
      dom.evolveOntologyBody.appendChild(el("h4", "evolve-subhead", t("evolveViolations") + " (" + violations.length + ")"));
      for (let i = 0; i < violations.length; i += 1) {
        dom.evolveOntologyBody.appendChild(el("div", "evolve-item is-deny", safeStr(violations[i].kind) + ": " + safeStr(violations[i].detail)));
      }
    }

    dom.evolveOntologyBody.appendChild(el("h4", "evolve-subhead", t("evolveSnapshots")));
    const snaps = Array.isArray(drift.snapshots) ? drift.snapshots : [];
    if (snaps.length === 0) {
      dom.evolveOntologyBody.appendChild(el("div", "empty-state", t("evolveNoSnapshots")));
    } else {
      const snapList = el("div", "evolve-list");
      for (let i = 0; i < snaps.length; i += 1) {
        const s = snaps[i];
        const row = el("div", "evolve-item");
        const top = el("div", "evolve-item-row");
        top.appendChild(el("strong", "", "v" + s.version + " · " + safeStr(s.label)));
        const rKey = "rollback:" + safeStr(ev.bot) + ":" + s.version;
        const rbBtn = el("button", "btn btn-ghost btn-xs", t("evolveRollback"));
        rbBtn.type = "button";
        rbBtn.disabled = state.evolveBusy.has(rKey);
        rbBtn.addEventListener("click", (function (bSlug, ver, k) {
          return function () { submitOntologyRollback(bSlug, ver, k); };
        })(safeStr(ev.bot || state.selectedBot), Number(s.version), rKey));
        top.appendChild(rbBtn);
        row.appendChild(top);
        row.appendChild(el("div", "evolve-hash", safeStr(s.schema_hash) + " · drift=" + Number(s.drift_score || 0).toFixed(3)));
        snapList.appendChild(row);
      }
      dom.evolveOntologyBody.appendChild(snapList);
    }

    // 3. JEV Routing Trace & RTK
    dom.evolveJevBadge.textContent = safeStr(jev.mode || "off");
    dom.evolveJevBadge.className = "badge " + (jev.mode && jev.mode !== "off" ? "badge-live" : "badge-neutral");
    clearNode(dom.evolveJevBody);
    const rtk = jev.rtk || {};
    const p2 = jev.p2_eval || {};
    const jevGrid = el("div", "evolve-kv-grid");
    addEvolveKv(jevGrid, t("evolveMode"), jev.mode || "off");
    addEvolveKv(jevGrid, t("evolveBulkhead"), (jev.bulkhead_in_flight ? "busy" : "idle") + " (q=" + Number(jev.bulkhead_high_waiters || 0) + ")");
    const breakers = Array.isArray(jev.breakers) ? jev.breakers : [];
    const breakerSummary = breakers.length === 0 ? "0" : breakers.map(function (b) {
      return safeStr(b.backend) + ":" + safeStr(b.state || "closed") + "(" + Number(b.consecutive_failures || 0) + ")";
    }).join(", ");
    addEvolveKv(jevGrid, t("evolveBreakers"), breakerSummary);
    addEvolveKv(jevGrid, t("evolveRtkSaved"), formatBytes(rtk.total_omitted_bytes) + " (~" + Number(rtk.estimated_tokens_saved || 0) + "t)");
    addEvolveKv(jevGrid, t("evolveP2Eval"), "ok=" + Number(p2.completed || 0) + " yield=" + Number(p2.yielded_busy || 0) + " def=" + Number(p2.deferred || 0));
    dom.evolveJevBody.appendChild(jevGrid);

    const decisions = Array.isArray(jev.recent_decisions) ? jev.recent_decisions : [];
    dom.evolveJevBody.appendChild(el("h4", "evolve-subhead", t("evolveRecentDecisions")));
    if (decisions.length === 0) {
      dom.evolveJevBody.appendChild(el("div", "empty-state", t("evolveNoDecisions")));
    } else {
      const decList = el("div", "evolve-list");
      for (let i = 0; i < Math.min(decisions.length, 10); i += 1) {
        const d = decisions[i];
        const row = el("div", "evolve-item");
        row.appendChild(el("div", "evolve-item-row", safeStr(d.op || "jev") + " [" + safeStr(d.lane || "P1") + "] → " + safeStr(d.backend || "fallback") + " · " + safeStr(d.verdict || "") + " (" + Number(d.latency_ms || 0) + "ms)"));
        if (d.receipt_sha256) {
          row.appendChild(el("div", "evolve-hash", safeStr(d.receipt_sha256)));
        }
        decList.appendChild(row);
      }
      dom.evolveJevBody.appendChild(decList);
    }

    const receipts = Array.isArray(jev.receipt_entries) ? jev.receipt_entries : [];
    dom.evolveJevBody.appendChild(el("h4", "evolve-subhead", t("evolveReceipts") + " (" + receipts.length + ")"));
    if (receipts.length === 0) {
      dom.evolveJevBody.appendChild(el("div", "empty-state", t("evolveNoReceipts")));
    } else {
      const rList = el("div", "evolve-list");
      for (let i = 0; i < Math.min(receipts.length, 8); i += 1) {
        const r = receipts[i];
        const detail = r.detail || {};
        const row = el("div", "evolve-item");
        row.appendChild(el("div", "", safeStr(r.action) + " · " + safeStr(detail.backend || "") + " · " + safeStr(detail.verdict || "")));
        if (detail.receipt_sha256) {
          row.appendChild(el("div", "evolve-hash", safeStr(detail.receipt_sha256)));
        }
        rList.appendChild(row);
      }
      dom.evolveJevBody.appendChild(rList);
    }
    dom.evolveJevBody.appendChild(el("div", "evolve-hash", t("evolveRattleNote")));

    // 4. Browser / CUA Gate
    dom.evolveCuaBadge.textContent = cua.enabled ? t("evolveCuaEnabledBadge") : t("evolveCuaDisabled");
    dom.evolveCuaBadge.className = "badge " + (cua.enabled ? "badge-live" : "badge-neutral");
    clearNode(dom.evolveCuaBody);
    const cuaGrid = el("div", "evolve-kv-grid");
    addEvolveKv(cuaGrid, t("evolveCuaEnabled"), cua.enabled ? t("yes") : t("no"));
    const cuaCovLabel = (cua.receipt_coverage_pct === null || cua.receipt_coverage_pct === undefined)
      ? (Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0) + " (n/a)")
      : (Number(cua.receipt_coverage_pct) + "%");
    addEvolveKv(cuaGrid, t("evolveCuaCoverage"), cuaCovLabel);
    addEvolveKv(cuaGrid, t("evolveCuaAllowed"), Number(cua.allowed_count || 0));
    addEvolveKv(cuaGrid, t("evolveCuaDenied"), Number(cua.denied_count || 0));
    addEvolveKv(cuaGrid, t("evolveCuaConfirm"), Number(cua.needs_confirm_count || 0));
    dom.evolveCuaBody.appendChild(cuaGrid);

    const denials = Array.isArray(cua.recent_denials) ? cua.recent_denials : [];
    dom.evolveCuaBody.appendChild(el("h4", "evolve-subhead", t("evolveDenials")));
    if (denials.length === 0) {
      dom.evolveCuaBody.appendChild(el("div", "empty-state", t("evolveNoDenials")));
    } else {
      const dList = el("div", "evolve-list");
      for (let i = 0; i < Math.min(denials.length, 10); i += 1) {
        const d = denials[i];
        const row = el("div", "evolve-item is-deny");
        row.appendChild(el("div", "", safeStr(d.action) + " · stage=" + safeStr(d.stage) + " · " + safeStr(d.reason)));
        if (d.receipt_sha256) {
          row.appendChild(el("div", "evolve-hash", safeStr(d.receipt_sha256)));
        }
        dList.appendChild(row);
      }
      dom.evolveCuaBody.appendChild(dList);
    }
  }

  async function loadEvolveOverview() {
    const query = state.selectedBot ? "?bot=" + encodeURIComponent(state.selectedBot) : "";
    const res = await apiFetch("/api/ui/evolve/overview" + query);
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    state.evolve = res.data;
    renderEvolve();
  }

  async function submitSkillDecision(botSlug, skillName, expectedSha, action, key) {
    if (!state.evolveOwnerChecks.get(key)) {
      showToast(t("evolveOwnerConfirmRequired"), "warn");
      return;
    }
    if (state.evolveBusy.has(key)) {
      return;
    }
    state.evolveBusy.add(key);
    renderEvolve();
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/decision", {
        method: "POST",
        body: {
          bot: botSlug,
          skill: skillName,
          action: action,
          owner_confirmed: true,
          expected_content_sha256: expectedSha
        }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderEvolve();
      return;
    }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastSkillDone") + skillName + " (" + action + ")", "success");
    await loadEvolveOverview();
  }

  async function submitSkillRestore(botSlug, batchId, expectedSha, key) {
    if (!state.evolveOwnerChecks.get(key)) {
      showToast(t("evolveOwnerConfirmRequired"), "warn");
      return;
    }
    if (state.evolveBusy.has(key)) {
      return;
    }
    state.evolveBusy.add(key);
    renderEvolve();
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/restore", {
        method: "POST",
        body: {
          bot: botSlug,
          batch_id: batchId,
          owner_confirmed: true,
          expected_content_sha256: expectedSha
        }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderEvolve();
      return;
    }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastRestored") + batchId, "success");
    await loadEvolveOverview();
  }

  async function submitOntologyRollback(botSlug, version, key) {
    if (state.evolveBusy.has(key)) {
      return;
    }
    state.evolveBusy.add(key);
    renderEvolve();
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/ontology/rollback", {
        method: "POST",
        body: { bot: botSlug, version: version }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderEvolve();
      return;
    }
    showToast(t("evolveToastRollback") + version, "success");
    await loadEvolveOverview();
  }

  function renderAll(forceScrollThread) {
    renderCounts();
    renderTaskList();
    renderConfirmCards();
    renderBotStrip();
    renderThread(forceScrollThread === true);
    renderDetail();
    renderEvolve();
  }

  function setActiveTab(tab) {
    state.activeTab = tab === "detail" ? "detail" : (tab === "evolve" ? "evolve" : "thread");
    const isThread = state.activeTab === "thread";
    const isDetail = state.activeTab === "detail";
    const isEvolve = state.activeTab === "evolve";
    dom.tabThread.classList.toggle("is-active", isThread);
    dom.tabThread.setAttribute("aria-selected", isThread ? "true" : "false");
    dom.tabDetail.classList.toggle("is-active", isDetail);
    dom.tabDetail.setAttribute("aria-selected", isDetail ? "true" : "false");
    dom.tabEvolve.classList.toggle("is-active", isEvolve);
    dom.tabEvolve.setAttribute("aria-selected", isEvolve ? "true" : "false");
    dom.panelsGrid.classList.toggle("is-evolve-mode", isEvolve);
    dom.panelThread.classList.toggle("is-active-panel", isThread);
    dom.panelDetail.classList.toggle("is-active-panel", isDetail);
    dom.panelEvolve.classList.toggle("is-active-panel", isEvolve);
    dom.panelEvolve.hidden = !isEvolve;
    if (isEvolve && state.authenticated) {
      loadEvolveOverview();
    }
  }

  async function selectTask(taskId, maybeSwitchTab) {
    state.selectedTaskId = taskId;
    if (maybeSwitchTab && window.innerWidth < 1360) {
      setActiveTab("detail");
    }
    renderTaskList();
    renderThread(false);
    renderDetail();

    state.loadingTaskId = taskId;
    const res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)));
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    if (res.data && res.data.task) {
      upsertTask(res.data.task);
    }
    if (res.data && Array.isArray(res.data.events)) {
      state.taskEventsById.set(taskId, res.data.events);
    }
    if (state.selectedTaskId === taskId) {
      renderTaskList();
      renderConfirmCards();
      renderThread(false);
      renderDetail();
    }
  }

  async function confirmTask(taskId, choiceIndex) {
    if (state.pendingConfirm.has(taskId)) {
      return;
    }
    state.pendingConfirm.add(taskId);
    renderConfirmCards();
    renderDetail();

    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/confirm", {
        method: "POST",
        body: { choice_index: choiceIndex }
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.pendingConfirm.delete(taskId);
    }

    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderConfirmCards();
      renderDetail();
      return;
    }
    if (res.data && res.data.task) {
      upsertTask(res.data.task);
    }
    applyCounts(null);
    showToast(t("toastConfirmSent") + taskId, "success");
    renderAll(false);
    if (state.selectedTaskId === taskId) {
      selectTask(taskId, false);
    }
  }

  async function cancelTask(taskId) {
    if (state.pendingCancel.has(taskId)) {
      return;
    }
    state.pendingCancel.add(taskId);
    renderTaskList();
    renderConfirmCards();
    renderDetail();

    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/cancel", {
        method: "POST",
        body: { reason: "cancelled from Web UI" }
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.pendingCancel.delete(taskId);
    }

    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderTaskList();
      renderConfirmCards();
      renderDetail();
      return;
    }
    if (res.data && res.data.task) {
      upsertTask(res.data.task);
    }
    applyCounts(null);
    showToast(t("toastTaskCancelled") + taskId, "success");
    renderAll(false);
  }

  async function updateBotConfig(patch) {
    const bot = getSelectedBotObj();
    if (!bot) {
      return false;
    }
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(bot.slug) + "/config", {
      method: "POST",
      body: patch
    });
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return false;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      syncSelectors();
      return false;
    }
    const data = res.data || {};
    if (data.bot && typeof data.bot === "object") {
      for (let i = 0; i < state.bots.length; i += 1) {
        if (state.bots[i].slug === bot.slug) {
          state.bots[i] = data.bot;
          break;
        }
      }
    } else {
      if (data.execution_mode !== undefined) bot.execution_mode = data.execution_mode;
      if (data.effective_thinking !== undefined) bot.effective_thinking = data.effective_thinking;
      if (data.thinking_source !== undefined) bot.thinking_source = data.thinking_source;
      if (patch.thinking !== undefined) bot.thinking = patch.thinking;
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderBotStrip();
    showToast(t("toastConfigUpdated"), "success");
    return true;
  }

  async function resetChat() {
    const bot = getSelectedBotObj();
    if (!bot) {
      return;
    }
    dom.resetChatBtn.disabled = true;
    let res = null;
    try {
      res = await apiFetch("/api/ui/bots/" + encodeURIComponent(bot.slug) + "/reset-chat", {
        method: "POST",
        body: {}
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      dom.resetChatBtn.disabled = !getSelectedBotObj();
    }

    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    const resetId = res.data && res.data.reset_after_task_id !== undefined
      ? Number(res.data.reset_after_task_id)
      : 0;
    bot.reset_after_task_id = resetId;
    renderThread(false);
    showToast(t("toastChatReset") + resetId, "success");
  }

  async function submitPrompt() {
    if (state.composerBusy) {
      return;
    }
    const bot = getSelectedBotObj();
    if (!bot) {
      showToast(t("toastNoBot"), "warn");
      return;
    }
    const prompt = dom.promptInput.value.trim();
    if (!prompt) {
      showToast(t("toastEmptyPrompt"), "warn");
      return;
    }

    const payload = {
      bot: bot.slug,
      prompt: prompt,
      dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked)
    };
    const selectedThinking = dom.thinkingSelect.value;
    if (selectedThinking) {
      payload.thinking = selectedThinking;
    }
    const modeVal = state.customPinnedOpen ? safeStr(bot.execution_mode) : dom.modeSelect.value;
    if (modeVal && modeVal !== CUSTOM_PINNED_VALUE && modeVal !== "auto") {
      payload.mode = modeVal;
    }
    if (dom.requireConfirmCheckbox.checked) {
      payload.require_confirm = true;
    }

    state.composerBusy = true;
    dom.sendBtn.disabled = true;
    dom.sendBtn.textContent = t("sending");

    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks", {
        method: "POST",
        body: payload
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.composerBusy = false;
      dom.sendBtn.disabled = false;
      dom.sendBtn.textContent = t("send");
    }

    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    dom.promptInput.value = "";
    if (res.data && res.data.task) {
      const task = res.data.task;
      upsertTask(task);
      state.selectedTaskId = task.id;
      applyCounts(null);
      showToast(t("toastTaskCreated") + task.id, "success");
    }
    if (window.innerWidth < 1360) {
      setActiveTab("thread");
    }
    renderAll(true);
    dom.promptInput.focus();
  }

  function openCustomPinned() {
    state.customPinnedOpen = true;
    const bot = getSelectedBotObj();
    const cur = bot ? safeStr(bot.execution_mode) : "";
    dom.customPinnedInput.value = cur.indexOf("pinned:") === 0 ? cur.slice(7) : "";
    dom.customPinnedWrap.hidden = false;
    dom.customPinnedInput.focus();
  }

  function closeCustomPinned() {
    state.customPinnedOpen = false;
    dom.customPinnedWrap.hidden = true;
    const bot = getSelectedBotObj();
    if (bot && bot.execution_mode) {
      dom.modeSelect.value = bot.execution_mode;
    }
  }

  async function applyCustomPinned() {
    let raw = dom.customPinnedInput.value.trim();
    if (raw.indexOf("pinned:") === 0) {
      raw = raw.slice(7).trim();
    }
    const slashIdx = raw.indexOf("/");
    if (!raw || /\s/.test(raw) || slashIdx <= 0 || slashIdx >= raw.length - 1) {
      showToast(t("customPinnedInvalid"), "warn");
      dom.customPinnedInput.focus();
      return;
    }
    dom.customPinnedApply.disabled = true;
    let ok = false;
    try {
      ok = await updateBotConfig({ mode: "pinned:" + raw });
    } finally {
      dom.customPinnedApply.disabled = false;
    }
    if (ok) {
      state.customPinnedOpen = false;
      dom.customPinnedWrap.hidden = true;
    }
  }

  function handleSseJson(eventName, rawData) {
    let payload = null;
    try {
      payload = JSON.parse(rawData);
    } catch (_err) {
      return;
    }
    if (eventName === "snapshot") {
      applySnapshot(payload, true);
      return;
    }
    if (eventName === "task_update" || eventName === "needs_confirm") {
      if (payload.task) {
        upsertTask(payload.task);
      }
      if (payload.task && payload.event) {
        appendTaskEvent(payload.task.id, payload.event);
      }
      if (payload.counts) {
        applyCounts(payload.counts);
      } else {
        applyCounts(null);
      }
      if (eventName === "needs_confirm" && payload.task && !state.notifiedConfirmIds.has(payload.task.id)) {
        state.notifiedConfirmIds.add(payload.task.id);
        showToast(t("toastNeedsConfirm") + payload.task.id, "warn");
      }
      renderAll(false);
      return;
    }
    if (eventName === "bot_update") {
      applySnapshot(payload, false);
      return;
    }
    if (eventName === "evolve_update") {
      if (state.selectedBot && payload && payload.bot !== state.selectedBot) {
        return;
      }
      state.evolve = payload;
      renderEvolve();
      return;
    }
    if (eventName === "ping") {
      if (state.sseStatus !== "live") {
        updateSseBadge("live");
      }
    }
  }

  function scheduleSseReconnect() {
    if (!state.authenticated || state.sseRetryTimer !== null) {
      return;
    }
    const exp = Math.min(SSE_MAX_BACKOFF_MS, SSE_BASE_BACKOFF_MS * Math.pow(2, state.sseAttempt));
    const jitter = Math.floor(Math.random() * 400);
    state.sseAttempt += 1;
    state.sseRetryTimer = window.setTimeout(function () {
      state.sseRetryTimer = null;
      if (state.authenticated) {
        connectSse();
      }
    }, exp + jitter);
  }

  async function probeStateAfterSseError() {
    if (state.sseProbing || !state.authenticated) {
      return;
    }
    state.sseProbing = true;
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401 || res.status === 403) {
        if (res.status === 401) {
          showAuthOverlay(t("authErr401"));
        } else {
          updateSseBadge("disconnected");
        }
        return;
      }
      if (res.ok && res.data) {
        applySnapshot(res.data, false);
      }
      scheduleSseReconnect();
    } catch (_err) {
      scheduleSseReconnect();
    } finally {
      state.sseProbing = false;
    }
  }

  function connectSse() {
    closeSse();
    if (!state.authenticated) {
      return;
    }
    updateSseBadge(state.sseAttempt > 0 ? "reconnecting" : "connecting");
    const sseUrl = state.selectedBot
      ? ("/api/ui/events?bot=" + encodeURIComponent(state.selectedBot))
      : "/api/ui/events";
    const source = new EventSource(sseUrl);
    state.sseSource = source;

    source.addEventListener("open", function () {
      state.sseAttempt = 0;
      updateSseBadge("live");
    });

    ["snapshot", "task_update", "needs_confirm", "bot_update", "evolve_update", "ping"].forEach(function (evtName) {
      source.addEventListener(evtName, function (e) {
        if (typeof e.data === "string") {
          handleSseJson(evtName, e.data);
        }
      });
    });

    source.addEventListener("error", function () {
      if (state.sseSource !== source) {
        return;
      }
      source.close();
      state.sseSource = null;
      updateSseBadge("reconnecting");
      probeStateAfterSseError();
    });
  }

  async function loadTasksInitial() {
    const res = await apiFetch("/api/ui/tasks?limit=150");
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return false;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return true;
    }
    if (res.data && Array.isArray(res.data.tasks)) {
      state.tasksById.clear();
      for (let i = 0; i < res.data.tasks.length; i += 1) {
        upsertTask(res.data.tasks[i]);
      }
    }
    if (res.data && res.data.counts) {
      applyCounts(res.data.counts);
    }
    renderAll(true);
    return true;
  }

  async function bootstrapSession() {
    updateSseBadge("connecting");
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) {
        showAuthOverlay("");
        return;
      }
      if (!res.ok) {
        showToast(extractErrMsg(res.data, res.status), "error");
        updateSseBadge("disconnected");
        return;
      }
      hideAuthOverlay();
      applySnapshot(res.data, false);
      const ok = await loadTasksInitial();
      if (ok && state.authenticated) {
        connectSse();
      }
    } catch (_err) {
      updateSseBadge("disconnected");
      showToast(t("toastLoadFailed"), "error");
    }
  }

  function setFilter(nextFilter) {
    state.filter = nextFilter;
    const pills = [
      [dom.filterAll, "all"],
      [dom.filterActive, "active"],
      [dom.filterConfirm, "confirm"],
      [dom.filterBot, "bot"]
    ];
    for (let i = 0; i < pills.length; i += 1) {
      const node = pills[i][0];
      const active = pills[i][1] === nextFilter;
      node.classList.toggle("is-active", active);
      node.setAttribute("aria-selected", active ? "true" : "false");
    }
    renderTaskList();
  }

  function bindEvents() {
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
        const res = await apiFetch("/api/ui/auth", {
          method: "POST",
          body: { token: token }
        });
        if (res.ok) {
          if (res.data && typeof res.data.csrf_token === "string" && res.data.csrf_token) {
            state.csrfToken = res.data.csrf_token;
          }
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
      try {
        await apiFetch("/api/ui/logout", { method: "POST", body: {} });
      } catch (_err) {
        // proceed to clear local UI state regardless
      } finally {
        dom.logoutBtn.disabled = false;
      }
      clearSessionData();
      showAuthOverlay("");
      showToast(t("toastSignedOut"), "success");
    });

    dom.botSelect.addEventListener("change", function () {
      state.selectedBot = dom.botSelect.value;
      closeCustomPinned();
      state.modeSelectSig = "";
      syncSelectors();
      renderBotStrip();
      renderTaskList();
      renderThread(true);
      if (state.authenticated) {
        connectSse();
      }
      if (state.activeTab === "evolve" && state.authenticated) {
        loadEvolveOverview();
      }
    });

    dom.modeSelect.addEventListener("change", function () {
      const val = dom.modeSelect.value;
      if (val === CUSTOM_PINNED_VALUE) {
        openCustomPinned();
        return;
      }
      state.customPinnedOpen = false;
      dom.customPinnedWrap.hidden = true;
      if (val) {
        updateBotConfig({ mode: val });
      }
    });

    dom.customPinnedApply.addEventListener("click", applyCustomPinned);
    dom.customPinnedCancel.addEventListener("click", closeCustomPinned);
    dom.customPinnedInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) {
        return;
      }
      if (e.key === "Enter") {
        e.preventDefault();
        applyCustomPinned();
      } else if (e.key === "Escape") {
        e.preventDefault();
        closeCustomPinned();
      }
    });

    dom.thinkingSelect.addEventListener("change", function () {
      const val = dom.thinkingSelect.value;
      updateBotConfig({ thinking: val ? val : null });
    });

    dom.langToggle.addEventListener("click", function () {
      state.lang = state.lang === "en" ? "ko" : "en";
      safeStorageSet(STORAGE_LANG_KEY, state.lang);
      applyStaticI18n();
      renderAll(false);
    });

    dom.themeToggle.addEventListener("click", function () {
      applyTheme(state.theme === "dark" ? "light" : "dark", true);
    });

    dom.filterAll.addEventListener("click", function () { setFilter("all"); });
    dom.filterActive.addEventListener("click", function () { setFilter("active"); });
    dom.filterConfirm.addEventListener("click", function () { setFilter("confirm"); });
    dom.filterBot.addEventListener("click", function () { setFilter("bot"); });
    dom.statChipConfirm.addEventListener("click", function () { setFilter("confirm"); });

    dom.tabThread.addEventListener("click", function () { setActiveTab("thread"); });
    dom.tabDetail.addEventListener("click", function () { setActiveTab("detail"); });
    dom.tabEvolve.addEventListener("click", function () { setActiveTab("evolve"); });
    dom.evolveRefreshBtn.addEventListener("click", function () { loadEvolveOverview(); });

    dom.composerForm.addEventListener("submit", function (e) {
      e.preventDefault();
      submitPrompt();
    });

    dom.promptInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) {
        return;
      }
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        submitPrompt();
      }
    });

    dom.resetChatBtn.addEventListener("click", resetChat);
  }

  initTheme();
  initLang();
  bindEvents();
  bootstrapSession();
})();
