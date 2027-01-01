  /* --- Texts of the pages "activity", "details", "settings", "look", "status", "ai" and those for experts --- */
  const PAGES_I18N = {
    en: {
      actWaits: "Waits for you",
      actShow: "Show",
      actAll: "All",
      actWorking: "Working",
      actInLine: "Waiting in line",
      actDone: "Done",
      actFailed: "Failed",
      actStopped: "Stopped",
      actThisBot: "This bot: {bot}",
      actTeam: "Team work",
      actCount: "{name} ({n})",
      actParts: "{done} of {n} parts",
      actOnePart: "{done} of 1 part",
      actSkill: "Skill to approve: {name}",
      actOnComputer: "On your computer: {n}",
      actStop: "Stop",
      actStopping: "Stopping…",
      actTest: "Test only",
      actNothing: "Nothing found.",
      actEmpty: "Nothing here now.",
      actNewest: "Only the newest tasks are listed here.",
      actSearched: "Only the newest tasks were searched.",
      actMissing: "The older tasks could not be loaded.",
      actAtLeast: "{name} ({n}+)",
      detLoading: "Loading…",
      detFailed: "This task could not be loaded.",
      detStopped: "Why it was stopped",
      detAgain: "Try again",
      detHowNow: "How it is done",
      detAnswer: "Answer",
      detError: "What went wrong",
      detAsked: "What you asked",
      detAskedBot: "What the bot was asked",
      detChosen: "Your choice: {choice}",
      detSteps: "Every step",
      detReply: "Reply",
      detAuto: "Automatic",
      detNumber: "Number",
      detKind: "Model setting",
      detAi: "AI",
      detThink: "Thinking",
      detThinkWhy: "Why this much thinking",
      detStep: "Step",
      detTries: "Changes to another AI",
      detTook: "Time needed",
      detSeconds: "{s} seconds",
      detMinutes: "{m} min {s} s",
      detCreated: "Asked",
      detStarted: "Started",
      detFinished: "Finished",
      detBefore: "Earlier task",
      detTestLine: "What the test said",
      setExperts: "For experts",
      aiOn: "Connected",
      aiSignIn: "Sign-in needed",
      aiMissing: "Not installed",
      aiNeedsKey: "Needs a key",
      aiNotSet: "Not set up",
      aiNotReady: "Does not answer yet",
      aiStart: "No AI yet. Open one of them and follow its steps.",
      aiLost: "The list of AIs could not be loaded.",
      aiLookAgain: "Look again",
      aiLooking: "Looking…",
      aiUseAll: "Use all connected AIs",
      aiKeyNote: "Saved only on this computer. It is never shown again.",
      aiModel: "Model",
      aiModelName: "Name of the model",
      aiOtherModel: "Other model…",
      aiKey: "Key",
      aiKeyFrom: "Where the key is",
      aiKeySaved: "Saved in JeoBts",
      aiKeyVariable: "In an environment variable",
      aiKeyNone: "No key needed",
      aiKeyPaste: "Paste the key",
      aiKeyReplace: "Paste a new key to replace it",
      aiKeyRefused: "The key was not accepted. Check it and paste it again.",
      aiNoAnswer: "There is no answer at its address.",
      aiNoVariable: "The variable {name} is not set on this computer.",
      aiSavedOnly: "Saved, but it does not work yet: ",
      aiVariable: "Name of the variable",
      aiAddress: "Address",
      aiAddressOther: "Another address (optional)",
      aiUseFor: "Use for {bot}",
      aiDefault: "Use as the default",
      aiFirst: "Default",
      aiRemoveLast: "No other AI is connected. Without it no bot can answer.",
      aiRemoveUsed: "Set to this AI: {names}. They cannot answer without it.",
      aiRemoveKey: "The saved key is deleted.",
      aiRemoveSettings: "Its settings are deleted.",
      aiAccount: "Account",
      aiAccountNow: "Signed in as",
      aiModels: "Models that can be used",
      aiVersion: "Version",
      aiNoModels: "No model can be used yet.",
      aiSystemAccount: "The account of the program itself",
      aiSwitch: "Switch",
      aiOrcaAccount: "Account in Orca",
      aiSignInHow: "Run this in the terminal on this computer. Then come back and tap Look again.",
      aiInstallHow: "Install this program on this computer first. Then run this in the terminal:",
      aiAddAccount: "Add another account in the terminal:",
      aiAddOrca: "Add an account in Orca:",
      aiCountSignedIn: "Programs with a sign-in",
      aiCountKeys: "Keys and local models",
      aiProfiles: "Profiles that are ready",
      aiOrca: "Connection to Orca",
      numbers: "Technical details",
      evBot: "Bot",
      evWantsUse: "Wants to be used",
      evWantsOut: "Wants to be removed for good",
      evGrace: "Set aside for {n} of {max} days",
      evCuaLimits: "{a} steps a minute, {s} for one task, the same one {r} times",
      jevIsOff: "JEV is not asked.",
      jevIsShadow: "JEV is asked, but its answer changes nothing.",
      jevIsAdvisory: "The answer of JEV is taken into account.",
      jevIsEnforce: "JEV can stop an action, also when it does not answer.",
      jevExcept: "Except for these. They have a mode of their own:",
      jevAsk_review: "Looking at a plan before it is done",
      jevAsk_gate_tool: "Letting a tool run",
      jevAsk_decide_action: "Acting on a screen",
      jevAsk_moderate: "Checking what a message says",
      jevAsk_route_skills: "Choosing the skills",
      jevAsk_route_model: "Choosing the AI model",
      jevAsk_route_worker: "Choosing the bot in a team",
      jevAsk_route_intent: "Routing an assistant request",
      jevAsk_rerank: "Choosing what fits from the memory",
      jevAsk_prune_context: "Leaving out old text",
      jevAsk_evaluate_run: "Judging a finished task",
      jevAsk_manage_memory: "Tidying the memory",
      jevAsk_calibrate_judge: "Checking JEV itself",
      jevUnread: "The settings of JEV cannot be read:",
      setJevExcept: "{mode}, with exceptions",
      jevModeCardTitle: "What JEV may do",
      jevModeToastUpdated: "JEV: ",
      evHeadUse: "In use",
      evNoneUsed: "No skill is in use yet.",
      evFrom_human_authored: "written by a person",
      evFrom_external_readonly: "from a skill folder",
      evFrom_auto_learned: "learned by itself",
      evState_observed: "noticed",
      evState_drafted: "being written",
      evState_linted: "read through",
      evState_sandboxed_eval: "being tested",
      evState_needs_confirm: "waits for you",
      evState_active: "in use",
      evState_stale: "hardly used",
      evState_quarantined: "set aside",
      evState_retired: "removed",
      evState_rejected: "rejected",
      evGroup: "Set aside as",
      evolveEvalD3: "Content kept",
      evTipVersion: "It goes up each time the skill is changed.",
      evTipScore: "How well the skill has worked lately. The most is 1. It falls while the skill is not used.",
      evTipSha: "A fingerprint of the content. As soon as one letter changes, it is a different one.",
      evTipGroup: "Skills that were set aside together have the same name here.",
      evTipKept: "How much of what matters is still in the skill after it was shortened.",
      evTipRating: "How good the work with this skill was in the test.",
      evTipCompared: "How much better or worse the work was in the test than before.",
      evTipReceipt: "A fingerprint of a decision. With it you can see later that nothing was changed.",
      evThings: "Things it has noted",
      evLinks: "Links between them",
      evTipThings: "For example a place, a person or a date. Experts call them entities.",
      evTipLinks: "For example: the picnic is in the park. Experts call them edges.",
      evMemoryEmpty: "The bot has not noted anything yet.",
      evMemoryFine: "Nothing looks odd.",
      evMemoryFull: "The memory is {p}% full.",
      evOdd_acyclic_type_hierarchy: "A kind of thing is, in the end, a part of itself.",
      evOdd_required_provenance: "It is not known where a link comes from.",
      evOdd_domain_range: "A link joins things of the wrong kind.",
      evOdd_disjoint_types: "A link joins things that cannot belong together.",
      evOdd_max_cardinality: "A thing has more links of one kind than it can have.",
      evOddMany: "{text} ({n} times)",
      evStateStart: "At the beginning",
      evStateBack: "Back at “{name}”",
      evStateNumber: "State {n}",
      evolveRollbackPrompt: "Go back to “{name}”? Kinds of things and links that it does not have are switched off.",
      evRollbackDo: "Yes, go back",
      evolveTypes: "Types",
      evolvePredicates: "Predicates",
      evTipTypes: "The kinds of things, for example place, person or date.",
      evTipPredicates: "The kinds of links, for example “is near” or “brings”.",
      evTipDrift: "How much the kinds have changed since the last saved state. Above the limit, no new kind is approved by itself.",
      evTipSize: "How much space the memory of all bots takes on this computer.",
      evVerdict: "Compared with before",
      evTipVerdict: "Whether everything from the state before still means the same.",
      evVerdict_unchecked: "not looked at",
      evVerdict_conservative: "means the same",
      evVerdict_non_conservative: "the meaning has changed",
      evVerdict_undecided_scan_truncated: "not clear",
      evVerdict_undecided_not_extension: "not clear",
      evAddress: "Address",
      evolveBulkheadBusy: "busy",
      evolveBulkheadIdle: "nothing to do",
      evolveCache: "Answers it remembers",
      evTipCache: "The same question is not asked twice. Its answer is taken from here.",
      evTipRtk: "RTK shortens what programs print before an AI reads it. That saves tokens.",
      evTipP2: "JEV judges finished work only when nobody waits for an answer. “Gave way”: somebody wrote just then.",
      evErrors: "{n} errors in a row",
      evWho_api: "JEV online",
      evWho_local_qev_gateway: "JEV on this computer",
      evWho_local_direct_llama: "Llama on this computer",
      evWho_gemini_decision: "Gemini",
      evWho_ollama: "Ollama",
      evWho_lm_studio: "LM Studio",
      evWho_local_bge_embed: "Comparing words (BGE)",
      evWho_local_bge_reranker: "Sorting by fit (BGE)",
      evWho_harness_subprocess: "The JEV program",
      evWho_offline_fallback: "Rules, without JEV",
      evSaid_permit: "Yes",
      evSaid_proposal_only: "Only a suggestion",
      evSaid_needs_confirm: "Ask you first",
      evSaid_reject: "No",
      evSaid_unavailable: "No answer",
      evSaid_pass: "Good",
      evSaid_needswork: "Needs work",
      evSaid_fail: "Not good",
      evLane_P0: "urgent",
      evLane_P1: "normal",
      evLane_P2: "in a quiet moment",
      evLink_closed: "works",
      evLink_open: "rests after errors",
      evLink_half_open: "is tried again",
      evolveRattleNote: "The proofs of the rules were compared with the program, but not checked by Rattle itself (rattleCompilerExecuted: false).",
      evolveCuaAllowed: "Allowed",
      evTipLimits: "A bot that wants more than this is stopped.",
      evStage: "Stopped by",
      evTier: "Risk",
      evReason: "Reason",
      evTipStage: "The rule that stopped the step, as it is called in the program.",
      evTipTier: "How dangerous the program thinks the step is.",
      evDid_screenshot: "Take a picture of the screen",
      evDid_screen_info: "Look at the size of the screen",
      evDid_wait: "Wait",
      evDid_move: "Move the mouse",
      evDid_scroll: "Scroll",
      evDid_click: "Click",
      evDid_double_click: "Double-click",
      evDid_drag: "Drag something",
      evDid_type: "Type text",
      evDid_keypress: "Press a key",
      evDid_paste: "Paste text",
      evDid_navigate: "Open an address",
      evWhyAsk: "Needs your OK first.",
      evWhyNotListed: "This step is not on the list of allowed steps.",
      evWhyTooFast: "Too many steps in one minute.",
      evWhy_opt_in: "Screen control is off.",
      evWhy_risk_policy: "It looked dangerous.",
      evWhy_tool_gate: "This bot may not use the screen.",
      evWhy_loop_guard: "The bot repeated itself, or needed too many steps.",
      evWhy_jev_p0_enforce: "JEV did not say yes.",
      evolveEmpty: "There is nothing to show yet.",
      evolveNoSkills: "This bot has no skills yet.",
      evolveNoDecisions: "JEV has not answered yet.",
      evolveNoReceipts: "No receipts yet.",
      evolveDriftHalted: "The memory has changed too much, so new kinds of notes are not approved by themselves. Look at the problems, and go back to a saved state if needed.",
      evolveOwnerConfirm: "I have looked at it myself",
      evolveOnComputer: "Decide this on the computer that runs JeoBts.",
      evolveOwnerConfirmRequired: "First tick the box that says you have looked at it.",
      evolveRollback: "Go back to this",
      evolvePending: "Waits for you",
      evolveQuarantined: "Set aside",
      evSaved: "About {k} tokens, {p}% in {n} runs",
      evolveCandidates: "{n} more suggested",
      evolveDrift: "Drift",
      evolveDriftThreshold: "Limit",
      evolveKgSize: "Size of the memory",
      evolveViolations: "What looks odd",
      evolveSnapshots: "Saved states",
      evolveBulkhead: "Right now",
      evolveBulkheadQueue: "waiting",
      evolveBreakers: "Connections",
      evolveNoBreakers: "Nothing yet. They show up after the first question to JEV.",
      evolveRtkSaved: "Saved by RTK",
      evolveP2Eval: "Checks in quiet times",
      evolveP2Ok: "done",
      evolveP2Yield: "gave way",
      evolveP2Def: "put off",
      evolveRecentDecisions: "Last answers",
      evolveReceipts: "Receipts",
      evolveColOrigin: "From",
      evolveColRev: "Version",
      evolveCuaDisabledDesc: "Off. Bots cannot use a browser or your screen. This version has nothing to click or type with.",
      evolveCuaEnabledDesc: "On. Every step that a bot wants to take is checked first. This version has nothing to click or type with, so nothing happens on your screen.",
      evolveCuaCoverage: "With a receipt",
      evolveCuaDenied: "Refused",
      evolveCuaConfirm: "Asked you first",
      evolveCuaLimits: "Limits",
      evolveDenials: "Stopped lately",
      evolveLintFindings: "What the check found",
      evolveEvalRubric: "Rating in the test",
      evolveEvalDelta: "Compared with before",
      evolveEvalPass: "Test passed",
      evolveEvalFail: "Test failed",
      evolveHashMismatch: "The file has changed since it was suggested.",
      evolveHashExpand: "Shows or hides the whole value",
      evolveToastSkillDone: "Saved: ",
      evolveToastRestored: "Back again: ",
      evolveToastRollback: "The memory went back to “{name}”.",
      providersTestBtn: "Test",
      providersToastSaved: "Saved: ",
      providersToastRemoved: "Removed: ",
      providersToastSelected: "In use now: ",
      providersToastTestOk: "It answers: ",
      providersToastTestFail: "It does not answer: ",
      providersKeyRequired: "Paste the key first, or choose another place for it.",
      providersVaultErrorTitle: "The file with your keys cannot be read",
      providersVaultErrorHint: "Repair or replace ~/.jeo-bot/credentials.json, then tap Look again. AIs with a sign-in of their own still work.",
      agentsManagedNote: "Counts at once for all chats and all work with this AI.",
      agentsOrcaNote: "Counts only for work that runs in Orca. Everything else uses the sign-in of the program itself.",
      agentsToastFound: "Connected: {names}",
      agentsToastSynced: "JeoBts now chooses among all connected AIs.",
      agentsToastSelected: "Saved.",
      agentsAccountSwitched: "Account changed.",
      stLink: "Connection to this page",
      stLive: "Connected",
      stLinking: "Connecting…",
      stLost: "Interrupted",
      stNow: "Tasks right now",
      stBots: "Bots",
      stGroups: "Groups",
      stChannels: "Channels that listen",
      stOf: "{a} of {n}",
      stPlace: "Bots work",
      stQuietPlace: "In the background",
      setAiNone: "No AI yet",
      setAiOne: "{name} is connected",
      setAiMany: "{name} and {n} more",
      setTeamOn: "On · {bot} leads {n} bots",
      setTeamOnOne: "On · {bot} leads 1 bot",
      setOff: "Off",
      setOn: "On",
      setNone: "None",
      setConnected: "{n} connected",
      setCannot: "{n} cannot answer yet",
      setRunning: "Running",
      setWatching: "Only watching",
      setTest: "Test mode",
      setWaits: "{n} waits for you",
      setQuiet: "Nothing waits",
      setFine: "No problems",
      setLookAt: "Needs a look",
      setShadow: "Watch",
      setAdvisory: "Assist",
      setEnforce: "Strict",
      loadAgain: "Load again",
      loadedAgain: "Everything is up to date.",
      lookTheme: "Colours",
      lookLayout: "Layout",
      lookLang: "Language",
      lookWide: "Roomy",
      lookTight: "Compact",
      langToggle: "한국어로 바꾸기",
      langNow: "English",
      keysTitle: "Keys",
      keysNote: "They work while no field is being written in.",
      keyList: "The list of chats",
      keyField: "Back to the conversation",
      keyBack: "One step back",
      keySend: "Send",
      keyLine: "New line",
      keyEnter: "Enter",
      keyShiftEnter: "Shift + Enter"
    },
    ko: {
      actWaits: "확인할 일",
      actShow: "보기",
      actAll: "전체",
      actWorking: "작업 중",
      actInLine: "차례를 기다림",
      actDone: "완료",
      actFailed: "실패",
      actStopped: "멈춤",
      actThisBot: "이 봇: {bot}",
      actTeam: "팀 작업",
      actCount: "{name} ({n})",
      actParts: "{n}개 중 {done}개 완료",
      actOnePart: "1개 중 {done}개 완료",
      actSkill: "승인할 스킬: {name}",
      actOnComputer: "컴퓨터에서 확인할 일: {n}건",
      actStop: "멈추기",
      actStopping: "멈추는 중…",
      actTest: "시험만",
      actNothing: "찾은 것이 없습니다.",
      actEmpty: "지금은 아무것도 없습니다.",
      actNewest: "최근 작업만 표시됩니다.",
      actSearched: "최근 작업에서만 찾았습니다.",
      actMissing: "이전 작업을 불러오지 못했습니다.",
      actAtLeast: "{name} ({n}+)",
      detLoading: "불러오는 중…",
      detFailed: "이 작업을 불러오지 못했습니다.",
      detStopped: "멈춘 이유",
      detAgain: "다시 시도",
      detHowNow: "처리 과정",
      detAnswer: "답변",
      detError: "문제가 생긴 이유",
      detAsked: "요청한 내용",
      detAskedBot: "봇이 받은 요청",
      detChosen: "내 선택: {choice}",
      detSteps: "모든 단계",
      detReply: "답장",
      detAuto: "자동",
      detNumber: "번호",
      detKind: "모델 설정",
      detAi: "AI",
      detThink: "생각하는 시간",
      detThinkWhy: "이만큼 생각한 이유",
      detStep: "단계",
      detTries: "다른 AI로 바꾼 횟수",
      detTook: "걸린 시간",
      detSeconds: "{s}초",
      detMinutes: "{m}분 {s}초",
      detCreated: "요청한 때",
      detStarted: "시작한 때",
      detFinished: "끝난 때",
      detBefore: "앞선 작업",
      detTestLine: "시험 기록",
      setExperts: "전문가용",
      aiOn: "연결됨",
      aiSignIn: "로그인 필요",
      aiMissing: "설치 안 됨",
      aiNeedsKey: "키 필요",
      aiNotSet: "설정 안 함",
      aiNotReady: "아직 응답 없음",
      aiStart: "아직 AI가 없습니다. 하나를 열어 안내대로 연결하세요.",
      aiLost: "AI 목록을 불러오지 못했습니다.",
      aiLookAgain: "다시 찾기",
      aiLooking: "찾는 중…",
      aiUseAll: "연결된 AI 모두 쓰기",
      aiKeyNote: "이 컴퓨터에만 저장되고 다시 표시되지 않습니다.",
      aiModel: "모델",
      aiModelName: "모델 이름",
      aiOtherModel: "다른 모델…",
      aiKey: "키",
      aiKeyFrom: "키가 있는 곳",
      aiKeySaved: "JeoBts에 저장",
      aiKeyVariable: "환경 변수",
      aiKeyNone: "키 없이 사용",
      aiKeyPaste: "키 붙여넣기",
      aiKeyReplace: "바꾸려면 새 키 붙여넣기",
      aiKeyRefused: "키가 맞지 않습니다. 확인하고 다시 붙여넣으세요.",
      aiNoAnswer: "이 주소에서 응답이 없습니다.",
      aiNoVariable: "이 컴퓨터에 환경 변수 {name} 값이 없습니다.",
      aiSavedOnly: "저장했지만 아직 쓸 수 없습니다: ",
      aiVariable: "환경 변수 이름",
      aiAddress: "주소",
      aiAddressOther: "다른 주소 (선택)",
      aiUseFor: "{bot} 봇에 쓰기",
      aiDefault: "기본으로 쓰기",
      aiFirst: "기본",
      aiRemoveLast: "연결된 다른 AI가 없습니다. 제거하면 어떤 봇도 답할 수 없습니다.",
      aiRemoveUsed: "이 AI로 정해 둔 곳: {names}. 제거하면 답할 수 없습니다.",
      aiRemoveKey: "저장한 키가 지워집니다.",
      aiRemoveSettings: "저장한 설정이 지워집니다.",
      aiAccount: "계정",
      aiAccountNow: "로그인한 계정",
      aiModels: "쓸 수 있는 모델",
      aiVersion: "버전",
      aiNoModels: "아직 쓸 수 있는 모델이 없습니다.",
      aiSystemAccount: "프로그램에 로그인한 계정",
      aiSwitch: "바꾸기",
      aiOrcaAccount: "Orca 계정",
      aiSignInHow: "아래 명령을 이 컴퓨터의 터미널에서 실행한 다음, 여기로 돌아와 다시 찾기를 누르세요.",
      aiInstallHow: "먼저 이 컴퓨터에 프로그램을 설치하세요. 그다음 터미널에서 실행하세요.",
      aiAddAccount: "터미널에서 계정 더 추가하기",
      aiAddOrca: "Orca에서 계정 추가하기",
      aiCountSignedIn: "로그인한 프로그램",
      aiCountKeys: "키와 로컬 모델",
      aiProfiles: "준비된 프로필",
      aiOrca: "Orca 연결",
      numbers: "기술 정보",
      evBot: "봇",
      evWantsUse: "사용 승인 요청",
      evWantsOut: "완전 삭제 요청",
      evGrace: "따로 빼 둔 지 {max}일 중 {n}일째",
      evCuaLimits: "1분에 {a}번, 작업 하나에 {s}번, 같은 동작은 {r}번",
      jevIsOff: "JEV에 묻지 않습니다.",
      jevIsShadow: "JEV에 묻기만 하고, 답은 반영하지 않습니다.",
      jevIsAdvisory: "JEV의 답을 참고합니다.",
      jevIsEnforce: "JEV가 작업을 막을 수 있습니다. JEV가 답하지 않을 때도 막습니다.",
      jevExcept: "다음 항목은 따로 정한 방식을 씁니다.",
      jevAsk_review: "실행 전에 계획 살피기",
      jevAsk_gate_tool: "도구 실행 허용하기",
      jevAsk_decide_action: "화면 조작 확인하기",
      jevAsk_moderate: "메시지 내용 살피기",
      jevAsk_route_skills: "스킬 고르기",
      jevAsk_route_model: "AI 모델 고르기",
      jevAsk_route_worker: "팀에서 봇 고르기",
      jevAsk_route_intent: "어시스턴트 요청 분류",
      jevAsk_rerank: "기억에서 맞는 내용 고르기",
      jevAsk_prune_context: "오래된 내용 덜어 내기",
      jevAsk_evaluate_run: "끝난 작업 평가하기",
      jevAsk_manage_memory: "기억 정리하기",
      jevAsk_calibrate_judge: "JEV 스스로 점검하기",
      jevUnread: "JEV 설정을 읽을 수 없습니다.",
      setJevExcept: "{mode}, 예외 있음",
      jevModeCardTitle: "JEV의 역할",
      jevModeToastUpdated: "JEV: ",
      evHeadUse: "사용 중인 스킬",
      evNoneUsed: "아직 사용 중인 스킬이 없습니다.",
      evFrom_human_authored: "사람이 씀",
      evFrom_external_readonly: "스킬 폴더에서 가져옴",
      evFrom_auto_learned: "스스로 배움",
      evState_observed: "발견됨",
      evState_drafted: "쓰는 중",
      evState_linted: "살펴봄",
      evState_sandboxed_eval: "시험 중",
      evState_needs_confirm: "확인 필요",
      evState_active: "사용 중",
      evState_stale: "거의 안 씀",
      evState_quarantined: "따로 빼 둠",
      evState_retired: "삭제됨",
      evState_rejected: "거절됨",
      evGroup: "빼 둔 묶음",
      evolveEvalD3: "남은 내용",
      evTipVersion: "스킬이 바뀔 때마다 올라갑니다.",
      evTipScore: "최근에 얼마나 잘 쓰였는지입니다. 가장 높은 값은 1이고, 쓰지 않으면 내려갑니다.",
      evTipSha: "내용의 지문입니다. 한 글자만 바뀌어도 달라집니다.",
      evTipGroup: "함께 빼 둔 스킬은 여기에 같은 이름이 나옵니다.",
      evTipKept: "줄인 뒤에도 중요한 내용이 얼마나 남았는지입니다.",
      evTipRating: "이 스킬로 한 일이 시험에서 얼마나 좋았는지입니다.",
      evTipCompared: "시험에서 이전보다 얼마나 좋아지거나 나빠졌는지입니다.",
      evTipReceipt: "결정의 지문입니다. 나중에 바뀐 것이 없는지 확인할 수 있습니다.",
      evThings: "기억한 것",
      evLinks: "서로의 관계",
      evTipThings: "예를 들면 장소, 사람, 날짜입니다. 전문 용어로는 엔티티입니다.",
      evTipLinks: "예: 소풍은 공원에서 한다. 전문 용어로는 엣지입니다.",
      evMemoryEmpty: "봇이 아직 기억해 둔 것이 없습니다.",
      evMemoryFine: "이상한 점이 없습니다.",
      evMemoryFull: "기억 공간이 {p}% 찼습니다.",
      evOdd_acyclic_type_hierarchy: "어떤 종류가 결국 자기 자신에 속해 있습니다.",
      evOdd_required_provenance: "어디에서 왔는지 알 수 없는 관계가 있습니다.",
      evOdd_domain_range: "종류가 맞지 않는 것끼리 이어져 있습니다.",
      evOdd_disjoint_types: "함께할 수 없는 것끼리 이어져 있습니다.",
      evOdd_max_cardinality: "한 가지에 같은 관계가 너무 많습니다.",
      evOddMany: "{text} ({n}건)",
      evStateStart: "처음 상태",
      evStateBack: "‘{name}’ 상태로 되돌림",
      evStateNumber: "{n}번 상태",
      evolveRollbackPrompt: "‘{name}’ 상태로 되돌릴까요? 그 상태에 없는 종류와 관계는 꺼집니다.",
      evRollbackDo: "되돌리기",
      evolveTypes: "타입",
      evolvePredicates: "술어",
      evTipTypes: "기억한 것의 종류입니다. 예: 장소, 사람, 날짜.",
      evTipPredicates: "관계의 종류입니다. 예: “가까이 있다”, “가져온다”.",
      evTipDrift: "저장된 상태에서 종류가 얼마나 바뀌었는지입니다. 한도를 넘으면 새 종류를 자동으로 승인하지 않습니다.",
      evTipSize: "모든 봇의 기억이 이 컴퓨터에서 차지하는 공간입니다.",
      evVerdict: "이전과 비교",
      evTipVerdict: "이전 상태에 있던 내용의 뜻이 그대로인지입니다.",
      evVerdict_unchecked: "확인하지 않음",
      evVerdict_conservative: "뜻이 그대로임",
      evVerdict_non_conservative: "뜻이 바뀜",
      evVerdict_undecided_scan_truncated: "알 수 없음",
      evVerdict_undecided_not_extension: "알 수 없음",
      evAddress: "주소",
      evolveBulkheadBusy: "작업 중",
      evolveBulkheadIdle: "할 일 없음",
      evolveCache: "기억해 둔 답",
      evTipCache: "같은 질문은 두 번 묻지 않고 여기서 답을 가져옵니다.",
      evTipRtk: "프로그램이 출력한 글을 AI가 읽기 전에 RTK가 줄여 토큰을 아낍니다.",
      evTipP2: "답을 기다리는 사람이 없을 때만 JEV가 끝난 작업을 평가합니다. ‘양보’는 그때 누군가 쓰기 시작했다는 뜻입니다.",
      evErrors: "연속 오류 {n}번",
      evWho_api: "온라인 JEV",
      evWho_local_qev_gateway: "이 컴퓨터의 JEV",
      evWho_local_direct_llama: "이 컴퓨터의 Llama",
      evWho_gemini_decision: "Gemini",
      evWho_ollama: "Ollama",
      evWho_lm_studio: "LM Studio",
      evWho_local_bge_embed: "단어 비교 (BGE)",
      evWho_local_bge_reranker: "맞는 순서로 정렬 (BGE)",
      evWho_harness_subprocess: "JEV 프로그램",
      evWho_offline_fallback: "JEV 없이 규칙으로",
      evSaid_permit: "허용",
      evSaid_proposal_only: "제안만",
      evSaid_needs_confirm: "먼저 물어보기",
      evSaid_reject: "거절",
      evSaid_unavailable: "응답 없음",
      evSaid_pass: "좋음",
      evSaid_needswork: "보완 필요",
      evSaid_fail: "좋지 않음",
      evLane_P0: "급한 질문",
      evLane_P1: "보통 질문",
      evLane_P2: "한가할 때",
      evLink_closed: "작동 중",
      evLink_open: "오류로 쉬는 중",
      evLink_half_open: "다시 시도 중",
      evolveRattleNote: "규칙의 증명은 프로그램과 비교만 했고 Rattle로 직접 검사하지는 않았습니다(rattleCompilerExecuted: false).",
      evolveCuaAllowed: "허용",
      evTipLimits: "이보다 많이 하려는 봇은 멈춥니다.",
      evStage: "막은 곳",
      evTier: "위험도",
      evReason: "이유",
      evTipStage: "동작을 막은 규칙입니다. 프로그램에서 쓰는 이름입니다.",
      evTipTier: "프로그램이 판단한 동작의 위험 정도입니다.",
      evDid_screenshot: "화면 사진 찍기",
      evDid_screen_info: "화면 크기 보기",
      evDid_wait: "기다리기",
      evDid_move: "마우스 옮기기",
      evDid_scroll: "스크롤",
      evDid_click: "클릭",
      evDid_double_click: "두 번 클릭",
      evDid_drag: "끌어 옮기기",
      evDid_type: "글자 입력",
      evDid_keypress: "키 누르기",
      evDid_paste: "붙여넣기",
      evDid_navigate: "주소 열기",
      evWhyAsk: "먼저 승인이 필요합니다.",
      evWhyNotListed: "허용한 동작 목록에 없습니다.",
      evWhyTooFast: "1분에 너무 많은 동작을 하려고 했습니다.",
      evWhy_opt_in: "화면 조작이 꺼져 있습니다.",
      evWhy_risk_policy: "위험해 보였습니다.",
      evWhy_tool_gate: "이 봇은 화면을 쓸 수 없습니다.",
      evWhy_loop_guard: "같은 동작을 되풀이했거나 동작이 너무 많았습니다.",
      evWhy_jev_p0_enforce: "JEV가 허용하지 않았습니다.",
      evolveEmpty: "아직 보여 드릴 내용이 없습니다.",
      evolveNoSkills: "이 봇에는 아직 스킬이 없습니다.",
      evolveNoDecisions: "아직 JEV의 답이 없습니다.",
      evolveNoReceipts: "영수증이 아직 없습니다.",
      evolveDriftHalted: "기억이 너무 많이 바뀌어 새 항목을 자동으로 승인하지 않습니다. 문제를 확인하고, 필요하면 저장된 상태로 되돌리세요.",
      evolveOwnerConfirm: "직접 확인했습니다",
      evolveOnComputer: "JeoBts가 실행 중인 컴퓨터에서 결정해 주세요.",
      evolveOwnerConfirmRequired: "먼저 ‘직접 확인했습니다’에 체크하세요.",
      evolveRollback: "이 상태로 되돌리기",
      evolvePending: "확인할 스킬",
      evolveQuarantined: "따로 빼 둔 스킬",
      evSaved: "토큰 약 {k}개, {n}번 실행에 {p}%",
      evolveCandidates: "제안 {n}개",
      evolveDrift: "변화 정도",
      evolveDriftThreshold: "한도",
      evolveKgSize: "기억의 크기",
      evolveViolations: "이상한 점",
      evolveSnapshots: "저장된 상태",
      evolveBulkhead: "지금",
      evolveBulkheadQueue: "대기",
      evolveBreakers: "연결 상태",
      evolveNoBreakers: "아직 없습니다. JEV에 처음 물은 뒤에 나타납니다.",
      evolveRtkSaved: "RTK로 줄인 양",
      evolveP2Eval: "한가할 때 하는 점검",
      evolveP2Ok: "완료",
      evolveP2Yield: "양보",
      evolveP2Def: "미룸",
      evolveRecentDecisions: "최근 답",
      evolveReceipts: "영수증",
      evolveColOrigin: "출처",
      evolveColRev: "버전",
      evolveCuaDisabledDesc: "꺼짐. 봇은 브라우저나 화면을 쓸 수 없습니다. 이 버전에는 클릭하거나 입력하는 기능이 없습니다.",
      evolveCuaEnabledDesc: "켜짐. 봇이 하려는 모든 동작을 먼저 확인합니다. 이 버전에는 클릭하거나 입력하는 기능이 없어 화면에서는 아무 일도 일어나지 않습니다.",
      evolveCuaCoverage: "영수증이 있는 요청",
      evolveCuaDenied: "거절",
      evolveCuaConfirm: "먼저 물어봄",
      evolveCuaLimits: "한도",
      evolveDenials: "최근에 막은 동작",
      evolveLintFindings: "검사에서 나온 점",
      evolveEvalRubric: "시험 점수",
      evolveEvalDelta: "이전과 비교",
      evolveEvalPass: "시험 통과",
      evolveEvalFail: "시험 실패",
      evolveHashMismatch: "제안된 뒤에 파일이 바뀌었습니다.",
      evolveHashExpand: "전체 값을 펼치거나 접습니다",
      evolveToastSkillDone: "저장됨: ",
      evolveToastRestored: "복원됨: ",
      evolveToastRollback: "기억을 ‘{name}’ 상태로 되돌렸습니다.",
      providersTestBtn: "시험",
      providersToastSaved: "저장됨: ",
      providersToastRemoved: "삭제됨: ",
      providersToastSelected: "지금 사용 중: ",
      providersToastTestOk: "응답함: ",
      providersToastTestFail: "응답 없음: ",
      providersKeyRequired: "먼저 키를 붙여넣거나 키가 있는 다른 곳을 고르세요.",
      providersVaultErrorTitle: "키를 저장한 파일을 읽을 수 없습니다",
      providersVaultErrorHint: "~/.jeo-bot/credentials.json 파일을 고치거나 바꾼 다음 다시 찾기를 누르세요. 따로 로그인한 AI는 계속 쓸 수 있습니다.",
      agentsManagedNote: "이 AI로 하는 모든 대화와 작업에 바로 적용됩니다.",
      agentsOrcaNote: "Orca에서 실행하는 작업에만 적용됩니다. 다른 작업은 프로그램에 로그인한 계정을 씁니다.",
      agentsToastFound: "연결된 AI: {names}",
      agentsToastSynced: "이제 JeoBts가 연결된 AI 중에서 알맞은 것을 고릅니다.",
      agentsToastSelected: "저장했습니다.",
      agentsAccountSwitched: "계정을 바꿨습니다.",
      stLink: "이 화면과의 연결",
      stLive: "연결됨",
      stLinking: "연결 중…",
      stLost: "끊김",
      stNow: "지금 하는 작업",
      stBots: "봇",
      stGroups: "단체 대화",
      stChannels: "듣고 있는 채널",
      stOf: "{n}개 중 {a}개",
      stPlace: "봇이 일하는 곳",
      stQuietPlace: "백그라운드",
      setAiNone: "아직 AI가 없음",
      setAiOne: "{name} 연결됨",
      setAiMany: "{name} 외 {n}개",
      setTeamOn: "켜짐 · 대표 {bot}, 봇 {n}개",
      setTeamOnOne: "켜짐 · 대표 {bot}, 봇 1개",
      setOff: "꺼짐",
      setOn: "켜짐",
      setNone: "없음",
      setConnected: "{n}개 연결됨",
      setCannot: "{n}개가 아직 답할 수 없음",
      setRunning: "실행 중",
      setWatching: "보기만 함",
      setTest: "시험 모드",
      setWaits: "확인할 일 {n}건",
      setQuiet: "확인할 일 없음",
      setFine: "문제 없음",
      setLookAt: "확인 필요",
      setShadow: "지켜보기만",
      setAdvisory: "돕기",
      setEnforce: "엄격하게",
      loadAgain: "다시 불러오기",
      loadedAgain: "최신 상태입니다.",
      lookTheme: "색",
      lookLayout: "간격",
      lookLang: "언어",
      lookWide: "넓게",
      lookTight: "좁게",
      langToggle: "Switch to English",
      langNow: "한국어",
      keysTitle: "단축키",
      keysNote: "입력란에 글을 쓰고 있지 않을 때 작동합니다.",
      keyList: "대화 목록",
      keyField: "대화로 돌아가기",
      keyBack: "한 단계 뒤로",
      keySend: "보내기",
      keyLine: "줄 바꿈",
      keyEnter: "Enter",
      keyShiftEnter: "Shift + Enter"
    }
  };
  Object.assign(I18N.en, PAGES_I18N.en);
  Object.assign(I18N.ko, PAGES_I18N.ko);

  /* --- Page "activity": what waits for you, then everything you asked for --- */
  const TASK_WORDS = {
    needs_confirm: "actWaits", running: "actWorking", queued: "actInLine", done: "actDone", failed: "actFailed", cancelled: "actStopped"
  };

  /* The page holds only the newest tasks, but the list "Show" counts all of them. The older ones of what
     is shown are asked for when it is chosen. They stay here: among the others they would also turn up in
     the chats, with holes between them. `whole`: the server has no more of them. */
  const olderTasks = { of: "", list: [], whole: false, state: "", seq: 0 };
  // The most that the server gives at once.
  const OLDER_TASKS = 200;

  function shownTasks() {
    return state.filter === "bot" ? "bot=" + encodeURIComponent(state.selectedBot) : "state=" + state.filter;
  }

  /* How many tasks the server has, and whether all of them are here. */
  function countAllTasks() {
    const c = state.counts;
    return c.queued + c.running + c.needs_confirm + c.done + c.failed + c.cancelled;
  }

  /* Are there tasks of this kind that the page does not have? */
  function isShownCut(tasks) {
    if (state.tasksById.size >= countAllTasks()) return false;
    if (state.filter === "all") return true;
    if (state.filter === "bot") return !(olderTasks.of === shownTasks() && olderTasks.whole);
    return tasks.filter(function (task) { return task.state === state.filter; }).length < state.counts[state.filter];
  }

  async function loadOlderTasks() {
    const of = shownTasks();
    if (olderTasks.of !== of) Object.assign(olderTasks, { of: of, list: [], whole: false });
    olderTasks.state = "";
    if (state.filter === "all" || state.filter === "team" || !isShownCut(activityTasks())) return;
    const seq = olderTasks.seq += 1;
    olderTasks.state = "loading";
    const res = await apiFetch("/api/ui/tasks?" + of + "&limit=" + OLDER_TASKS);
    if (seq !== olderTasks.seq) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    const list = res.ok && res.data ? res.data.tasks : null;
    olderTasks.state = Array.isArray(list) ? "" : "failed";
    if (Array.isArray(list)) Object.assign(olderTasks, { list: list, whole: list.length < OLDER_TASKS });
    if (isPage("activity")) renderTaskList();
  }

  /* The tasks of this page, newest first. What the live data says about one of them counts. */
  function activityTasks() {
    const tasks = getSortedTasks();
    const older = olderTasks.of === shownTasks() ? olderTasks.list.filter(function (task) {
      return !state.tasksById.has(task.id) && !state.goneBots.has(task.bot_slug);
    }) : [];
    return older.length === 0 ? tasks : tasks.concat(older).sort(function (a, b) { return b.id - a.id; });
  }

  /* A task that waits stands above as a card with its buttons. The list shows it only to a search. */
  function matchesFilter(task) {
    if (task.state === "needs_confirm" && !state.searchQuery.trim()) return false;
    if (state.filter === "bot") return isOfBot(task);
    return state.filter === "all" || task.state === state.filter;
  }

  function matchesSearch(task) {
    const q = state.searchQuery.trim().toLowerCase();
    if (!q) return true;
    const hay = [
      "#" + task.id,
      safeStr(task.bot_slug),
      "@" + safeStr(task.bot_slug),
      botName(task.bot_slug),
      taskTitle(task),
      safeStr(task.prompt),
      safeStr(task.provider),
      safeStr(task.model),
      safeStr(task.state),
      TASK_WORDS[task.state] ? t(TASK_WORDS[task.state]) : ""
    ].join(" ").toLowerCase();
    return hay.indexOf(q) >= 0;
  }

  /* Work of the team belongs to the bot that leads it. */
  function runsOfBot() {
    return teamRunList().filter(function (run) { return run.host_slug === state.selectedBot; });
  }

  /* The tasks of the open bot. What it did for a request that it led itself stands in the row of that one. */
  function isOfBot(task) {
    if (task.bot_slug !== state.selectedBot) return false;
    return !isTeamTask(task) || !runsOfBot().some(function (run) { return run.id === task.execution_options.delegation.run_id; });
  }

  /* What the list "Show" offers: value, name, number. The numbers count all tasks of the server. How many
     a single bot has is only known when all of them are here: `true` says that there are more. */
  function activityChoices() {
    const c = state.counts;
    const mine = activityTasks().filter(isOfBot).length + runsOfBot().length;
    const whole = state.tasksById.size >= countAllTasks() || (state.filter === "bot" && olderTasks.of === shownTasks() && olderTasks.whole);
    return [
      ["all", t("actAll"), countAllTasks()],
      ["running", t("actWorking"), c.running],
      ["queued", t("actInLine"), c.queued],
      ["done", t("actDone"), c.done],
      ["failed", t("actFailed"), c.failed],
      ["cancelled", t("actStopped"), c.cancelled],
      ["bot", tf("actThisBot", { bot: botName(state.selectedBot) }), mine, !whole],
      ["team", t("actTeam"), teamRunList().length]
    ];
  }

  /* The list stays the same control, so that it can be open while live data arrives. */
  function renderTasksKpiBar() {
    const choices = activityChoices();
    let select = dom.tasksKpiBar.querySelector("select");
    if (!select) {
      const label = el("label", "compact-label");
      select = makeSelect("task-show", choices, state.filter, function (value) {
        state.filter = value;
        loadOlderTasks();
        renderTaskRowsOnly();
      });
      select.id = "task-show";
      label.setAttribute("for", select.id);
      dom.tasksKpiBar.appendChild(label);
      dom.tasksKpiBar.appendChild(select);
    }
    const label = dom.tasksKpiBar.querySelector("label");
    if (label.textContent !== t("actShow")) label.textContent = t("actShow");
    choices.forEach(function (choice, at) {
      const option = select.options[at];
      const text = tf(choice[3] ? "actAtLeast" : "actCount", { name: choice[1], n: choice[2] });
      if (option.textContent !== text) option.textContent = text;
    });
    if (select.value !== state.filter) select.value = state.filter;
  }

  /* What a row shows, as texts. Only a row that shows something else now is built again: the list keeps
     its place while the live data comes in, and a click on it is never lost. */
  function taskRowTexts(task) {
    return {
      title: truncate(taskTitle(task) || task.prompt || t("untitledTask"), 160),
      state: task.state === "done" ? "" : (TASK_WORDS[task.state] ? t(TASK_WORDS[task.state]) : safeStr(task.state)),
      // The newest stands first, so the time says when it was asked.
      time: rowTime(task.created_at)
    };
  }

  function taskRowSig(task) {
    const bot = findBot(task.bot_slug) || {};
    return JSON.stringify([
      state.lang, taskRowTexts(task), task.state, task.dry_run, task.bot_slug, bot.avatar, bot.name, state.pendingCancel.has(task.id)
    ]);
  }

  /* One row: face, title, whose it is and how it stands, time. */
  function buildActivityRow(key, action, slug, texts, tone, open) {
    const row = el("div", "act-row" + (tone ? " is-" + tone : ""));
    row.setAttribute("role", "listitem");
    row.setAttribute("tabindex", "-1");
    row.setAttribute("data-action", key);
    const main = makeButton(action, "", "", function () { open(main); });
    main.className = "act-open";
    main.appendChild(makeBotAvatar(slug, ""));
    const text = el("span", "act-main");
    text.appendChild(el("span", "act-title", texts.title));
    const under = el("span", "act-under");
    under.appendChild(el("span", "", botName(slug)));
    if (texts.state) under.appendChild(el("span", "act-word act-state", texts.state));
    if (texts.more) under.appendChild(el("span", "act-word", texts.more));
    text.appendChild(under);
    main.appendChild(text);
    main.appendChild(el("span", "act-time", texts.time));
    row.appendChild(main);
    return row;
  }

  function buildTaskRow(task) {
    const texts = taskRowTexts(task);
    if (task.dry_run) texts.more = t("actTest");
    const row = buildActivityRow("task:" + task.id, "task-detail:" + task.id, safeStr(task.bot_slug), texts, task.state, function (button) { openInspector(task.id, button); });
    if (!isTerminalState(task.state)) row.appendChild(makeStopButton("task-cancel:", task));
    else if (task.state === "failed" && state.isOwner) {
      const steer = el("span", "act-steer");
      steer.appendChild(makeButton("act-retry:" + task.id, "btn-primary btn-xs", t("steerRetry"), function () { steerTask(task.id, "retry"); }));
      steer.appendChild(makeButton("act-fallback:" + task.id, "btn-ghost btn-xs", t("steerFallback"), function () { steerTask(task.id, "fallback_model"); }));
      row.appendChild(steer);
    }
    return row;
  }

  function makeStopButton(action, task) {
    const stopping = state.pendingCancel.has(task.id);
    return makeButton(action + task.id, "btn-danger btn-sm act-stop", t(stopping ? "actStopping" : "actStop"), function () { cancelTask(task.id); }, stopping);
  }

  /* Work of the team: how many parts are done. A tap shows all of them. */
  function runRowTexts(run) {
    const n = run.items.length;
    const done = run.items.filter(function (item) { return item.state === "done"; }).length;
    const shown = run.state === "done" && run.partial ? "partial" : (runWaits(run) ? "awaiting_approval" : run.state);
    return {
      title: truncate(run.request, 160),
      more: n > 0 ? tf(n === 1 ? "actOnePart" : "actParts", { done: done, n: n }) : "",
      state: shown === "done" ? "" : knownText("teamRun_", shown),
      time: rowTime(run.created_at)
    };
  }

  function buildRunRow(run) {
    const tone = runWaits(run) ? "needs_confirm" : (isRunOpen(run) ? "running" : run.state);
    return buildActivityRow("run-row:" + run.id, "run-open:" + run.id, run.host_slug, runRowTexts(run), tone, function (button) { openPopup("run", run.id, { from: button }); });
  }

  function runRowSig(run) {
    const bot = findBot(run.host_slug) || {};
    return JSON.stringify([state.lang, runRowTexts(run), run.state, run.host_slug, bot.avatar, bot.name]);
  }

  function matchesRunSearch(run) {
    const q = state.searchQuery.trim().toLowerCase();
    return !q || (run.request + " " + run.id + " " + botName(run.host_slug)).toLowerCase().indexOf(q) >= 0;
  }

  function makeRowNote(row) {
    const note = el("div", row.empty ? "empty-state" : "act-note", row.note);
    note.setAttribute("role", "listitem");
    return note;
  }

  function renderTaskRowsOnly() {
    const team = state.filter === "team";
    const sorted = activityTasks();
    const runs = team ? teamRunList() : (state.filter === "bot" ? runsOfBot() : []);
    const searching = Boolean(state.searchQuery.trim());
    const seenPlans = new Set();
    const tasks = team ? [] : sorted.filter(function (task) {
      if (!matchesFilter(task) || !matchesSearch(task)) return false;
      const del = task.execution_options && task.execution_options.delegation;
      if (!searching && del && del.kind === "plan" && del.run_id) {
        if (seenPlans.has(del.run_id)) return false;
        seenPlans.add(del.run_id);
      }
      return true;
    });
    const rows = tasks.map(function (task) { return { task: task, at: task.created_at }; });
    runs.filter(matchesRunSearch).forEach(function (run) {
      const at = rows.findIndex(function (row) { return row.at < run.created_at; });
      rows.splice(at < 0 ? rows.length : at, 0, { run: run, at: run.created_at });
    });
    const note = team || !isShownCut(sorted) ? "" : t({ loading: "detLoading", failed: "actMissing" }[olderTasks.state] || (searching ? "actSearched" : "actNewest"));
    if (rows.length > 0) {
      if (note) rows.push({ note: note });
    } else if (searching) rows.push({ note: [t("actNothing"), note].filter(Boolean).join(" "), empty: true });
    // What waits stands above as a card.
    else if (state.filter !== "all" || sorted.length === 0) rows.push({ note: note || t(team || sorted.length > 0 ? "actEmpty" : "emptyTasksNone"), empty: true });
    reconcileChildren(dom.taskList, rows, function (row) {
      return row.note ? "note" : (row.run ? "run:" + row.run.id : "task:" + row.task.id);
    }, function (row) {
      return row.note || (row.run ? runRowSig(row.run) : taskRowSig(row.task));
    }, function (row) {
      if (row.note) return makeRowNote(row);
      return row.run ? buildRunRow(row.run) : buildTaskRow(row.task);
    });
  }

  /* --- What waits for you: questions of tasks, plans and parts of the team, a row for each skill ---
     Returns the tasks that ask on their own. */
  function renderWaits() {
    const waits = waitingItems();
    const runs = waits.filter(function (item) { return item.kind === "team"; }).map(function (item) {
      return teamRunList().find(function (run) { return run.id === item.id; });
    }).filter(Boolean);
    // A plan is read before it starts, and the list cuts long texts.
    runs.forEach(function (run) { askWholeRun(run.id, run); });
    // The card of a run already shows the questions of its parts.
    const inRuns = new Set(runs.map(function (run) { return run.id; }));
    const tasks = waits.filter(function (item) { return item.kind === "task" && !inRuns.has(item.run); })
      .map(function (item) { return state.tasksById.get(item.id); }).filter(Boolean);
    const skills = waits.filter(function (item) { return item.kind === "skill"; });
    // A paired phone cannot approve a skill. It says so, and does not count it.
    const elsewhere = state.isOwner ? 0 : waitingSkills().length;
    dom.tasksConfirmSection.hidden = waits.length + elsewhere === 0;
    dom.confirmSectionCount.hidden = waits.length === 0;
    dom.confirmSectionCount.textContent = String(waits.length);
    const team = byId("waits-team");
    if (isTeamHeld(team)) state.dirty.team = true;
    else {
      reconcileChildren(team, runs, function (run) { return "run:" + run.id; }, function (run) { return runSig(run, "team"); }, function (run) {
        return buildRunCard(run, "team");
      });
    }
    const rows = skills.map(function (item) { return { skill: item }; }).concat(elsewhere > 0 ? [{ n: elsewhere }] : []);
    reconcileChildren(byId("waits-skills"), rows, function (row) { return row.skill ? "skill:" + row.skill.face + ":" + row.skill.id : "elsewhere"; }, function (row) {
      return JSON.stringify([state.lang, row, row.skill ? botName(row.skill.face) : ""]);
    }, function (row) {
      if (!row.skill) return el("p", "act-elsewhere", tf("actOnComputer", { n: row.n }));
      return makeLinkRow("skill-waits:" + row.skill.face + ":" + row.skill.id, tf("actSkill", { name: row.skill.id }), botName(row.skill.face), function () { openPopup("skills", row.skill.face); });
    });
    return tasks;
  }

  /* A control that is gone, because its question is answered, must not take the focus with it. */
  function keepFocusIn(part, draw) {
    const had = part.contains(document.activeElement);
    draw();
    if (!had || part.contains(document.activeElement)) return;
    const next = part.querySelector(".confirm-card, .team-run.is-waiting");
    (next || dom.popupTitle).focus({ preventScroll: true });
  }

  function renderTaskList() {
    const view = byId("view-tasks");
    keepFocusIn(view, function () {
      renderTasksKpiBar();
      syncConfirmCards(dom.tasksConfirmList, renderWaits(), false);
      renderTodos();
      renderTaskRowsOnly();
    });
  }

  /* --- Page "details": one task. The question, the answer, what was asked, and how it was done --- */
  function formatPayloadJson(raw) {
    if (raw === null || raw === undefined || raw === "") return "";
    if (typeof raw === "object") {
      try {
        const str = JSON.stringify(raw, null, 2);
        return str === "{}" || str === "[]" ? "" : str;
      } catch (_err) {
        return "";
      }
    }
    const trimmed = safeStr(raw).trim();
    if (!trimmed || trimmed === "{}" || trimmed === "[]" || trimmed === "null") return "";
    try {
      const parsed = JSON.parse(trimmed);
      if (parsed === null || typeof parsed === "undefined") return "";
      const pretty = JSON.stringify(parsed, null, 2);
      return pretty === "{}" || pretty === "[]" ? "" : pretty;
    } catch (_err) {
      return trimmed;
    }
  }

  function lastingText(ms) {
    if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) return "";
    if (ms < 60000) return tf("detSeconds", { s: (ms / 1000).toFixed(ms < 10000 ? 1 : 0) });
    return tf("detMinutes", { m: Math.floor(ms / 60000), s: Math.round((ms % 60000) / 1000) });
  }

  /* A setting as the menu of the message field calls it. A value without a name shows itself. */
  function settingText(prefix, value) {
    const word = safeStr(value);
    if (word === "auto") return t("detAuto");
    const key = prefix + word.charAt(0).toUpperCase() + word.slice(1);
    return I18N.en[key] ? t(key) : word;
  }

  function makeFacts(rows) {
    const list = el("dl", "facts");
    rows.forEach(function (row) {
      if (row[1] === null || row[1] === undefined || row[1] === "") return;
      const line = el("div", "fact");
      const name = el("dt", "");
      if (typeof row[0] === "object") name.appendChild(row[0]);
      else name.textContent = safeStr(row[0]);
      line.appendChild(name);
      const value = el("dd", "");
      if (typeof row[1] === "object") value.appendChild(row[1]);
      else value.textContent = safeStr(row[1]);
      line.appendChild(value);
      list.appendChild(line);
    });
    return list;
  }

  function taskFacts(task) {
    const before = task.parent_task_id;
    let link = "";
    if (before !== null && before !== undefined && before !== "") {
      link = makeButton("detail-parent:" + before, "", "#" + before, function () { openInspector(Number(before), link); });
      link.className = "text-link";
    }
    const wanted = settingText("think", task.requested_thinking);
    const used = settingText("think", task.effective_thinking);
    const over = isTerminalState(task.state);
    return makeFacts([
      [t("detNumber"), "#" + task.id],
      [t("detAi"), [task.model, task.provider].filter(Boolean).join(" · ")],
      [t("detKind"), settingText("model", task.mode)],
      [t("detThink"), used && wanted && used !== wanted ? wanted + " → " + used : used || wanted],
      [t("detThinkWhy"), task.thinking_note],
      [t("detStep"), !over && task.stage ? knownText("taskStep_", task.stage) : ""],
      [t("detTries"), task.fallback_count > 0 ? String(task.fallback_count) : ""],
      [t("detTook"), lastingText(task.latency_ms)],
      [t("detCreated"), formatTimestamp(task.created_at, false)],
      [t("detStarted"), task.started_at ? formatTimestamp(task.started_at, false) : ""],
      [t("detFinished"), over && (task.finished_at || task.updated_at) ? formatTimestamp(task.finished_at || task.updated_at, false) : ""],
      [t("detBefore"), link],
      [t("detTestLine"), isTestLine(safeStr(task.result_text), task.bot_slug) ? task.result_text : ""]
    ]);
  }

  function buildTimeline(task, events) {
    if (events.length === 0) return el("p", "act-note", t("detailNoEvents"));
    const list = el("ol", "timeline-list");
    events.forEach(function (evt) {
      const kind = safeStr(evt.event_kind || "event");
      const item = el("li", "timeline-item is-" + kind.replace(/[^a-z0-9_-]/gi, ""));
      const head = el("div", "timeline-head");
      head.appendChild(el("span", "timeline-kind", evt.message ? eventText(task, evt) : knownText("taskStep_", kind)));
      head.appendChild(el("span", "timeline-time", formatTimestamp(evt.created_at, true)));
      item.appendChild(head);
      const payload = formatPayloadJson(evt.payload_json);
      if (payload) item.appendChild(el("pre", "timeline-payload", payload));
      list.appendChild(item);
    });
    return list;
  }

  /* The title, unless it is only the beginning of what was asked. That stands below anyway. */
  function ownTitle(task) {
    const title = taskTitle(task);
    const start = title.replace(/(\.\.\.|…)$/, "").replace(/\s+/g, " ").trim();
    const asked = safeStr(task.prompt).replace(/\s+/g, " ").trim();
    return start && asked.indexOf(start) === 0 ? "" : truncate(title, 160);
  }

  function buildDetailHead(task) {
    const head = el("div", "det-head is-" + safeStr(task.state));
    head.appendChild(makeBotAvatar(safeStr(task.bot_slug), ""));
    const main = el("div", "act-main");
    main.appendChild(el("h3", "det-name", botName(task.bot_slug)));
    const under = el("span", "act-under");
    under.appendChild(el("span", "act-word act-state", TASK_WORDS[task.state] ? t(TASK_WORDS[task.state]) : safeStr(task.state)));
    if (task.dry_run) under.appendChild(el("span", "act-word", t("actTest")));
    under.appendChild(el("span", "act-word", rowTime(task.updated_at || task.created_at)));
    main.appendChild(under);
    head.appendChild(main);
    return head;
  }

  function makeSection(name, body) {
    const section = el("section", "det-section");
    section.appendChild(el("h4", "menu-group-title", name));
    section.appendChild(body);
    return section;
  }

  /* What the owner chose, when there was a question. */
  function chosenText(task) {
    const at = task.confirm_choice_index;
    if (at === null || at === undefined) return "";
    const label = task.confirm_choice_label || (Array.isArray(task.confirm_options) ? task.confirm_options[Number(at)] : "");
    return label ? tf("detChosen", { choice: confirmChoiceText(label) }) : "";
  }

  /* The parts of the page. Each one is built again only when it shows something else. */
  function detailParts(task) {
    const events = state.taskEventsById.get(task.id) || [];
    const waits = task.state === "needs_confirm";
    const parts = [];
    // The card of the question says who asks.
    if (!waits) parts.push({ key: "head", sig: [taskRowTexts(task), task.state, task.dry_run, findBot(task.bot_slug)], build: function () { return buildDetailHead(task); } });
    const title = waits ? "" : ownTitle(task);
    if (title) parts.push({ key: "title", sig: [title], build: function () { return el("p", "det-title", title); } });
    const answer = safeStr(task.result_text);
    if (answer) {
      parts.push({ key: "answer", sig: [answer], build: function () { return makeSection(t("detAnswer"), el("div", "msg-body det-text", isTestLine(answer, task.bot_slug) ? t("testDone") : answer)); } });
    }
    const stopped = task.state === "cancelled";
    const why = stopped ? stopReason(task.error_text) : safeStr(task.error_text);
    if (why) {
      parts.push({ key: "why", sig: [why, stopped, Boolean(state.agents)], build: function () {
        return stopped ? makeSection(t("detStopped"), el("div", "msg-body det-text", why)) : makeSection(t("detError"), makeErrorNote(why));
      } });
    }
    if (task.prompt) {
      const mine = !isTeamTask(task) && !isChannelTask(task);
      parts.push({ key: "asked", sig: [task.prompt, mine], build: function () {
        const text = el("div", "msg-body det-text", safeStr(task.prompt));
        if (!isTeamTask(task)) return makeSection(t(mine ? "detAsked" : "detAskedBot"), text);
        // The host wrote this for the bot. It is long, and the owner already sees the title.
        const fold = makeFold("asked:" + task.id, el("summary", "page-fold-head", t("detAskedBot")), "page-fold");
        fold.appendChild(text);
        return fold;
      } });
    }
    const chosen = waits ? "" : chosenText(task);
    if (chosen) parts.push({ key: "chosen", sig: [chosen], build: function () { return el("p", "act-note", chosen); } });
    parts.push({ key: "how", sig: [task], build: function () {
      const fold = makeFold("how:" + task.id, el("summary", "page-fold-head", t(isTerminalState(task.state) ? "pageRun" : "detHowNow")), "page-fold");
      fold.appendChild(taskFacts(task));
      return fold;
    } });
    parts.push({ key: "steps", sig: [events, task.confirm_question], build: function () {
      const fold = makeFold("steps:" + task.id, el("summary", "page-fold-head", t("detSteps")), "page-fold");
      fold.appendChild(buildTimeline(task, events));
      return fold;
    } });
    return parts;
  }

  /* Where the conversation of a task is, or "" when it cannot go on there. */
  function replyChat(task) {
    if (!isTerminalState(task.state) || isTeamTask(task)) return "";
    const key = chatOf(task);
    const chat = key ? chatInfo(key) : null;
    return chat && chat.kind !== "room" && !(chat.session && chat.session.status === "archived") ? key : "";
  }

  function renderDetailFoot(task) {
    const working = task.state === "running" || task.state === "queued";
    const chat = working ? "" : replyChat(task);
    const foot = byId("detail-foot");
    foot.hidden = !working && !chat;
    reconcileChildren(foot, foot.hidden ? [] : [task], function () { return working ? "stop:" + task.id : "reply:" + task.id; }, function () {
      return JSON.stringify([state.lang, state.pendingCancel.has(task.id), chat]);
    }, function () {
      if (working) return makeStopButton("detail-cancel:", task);
      return makeButton("detail-reply:" + task.id, "btn-primary", t("detReply"), function () {
        openChat(chat);
        showChat(function () { replyTo(task.id); });
      });
    });
  }

  /* The same card as in the conversation. Its button "Details" would lead to this page. */
  function renderDetailQuestion(task) {
    const box = byId("detail-question");
    syncConfirmCards(box, task && task.state === "needs_confirm" ? [task] : [], false);
    const here = box.querySelector("[data-action^='confirm-detail:']");
    if (here) here.hidden = true;
  }

  // The task that the server did not answer for.
  let detailFailed = null;

  async function loadDetail(taskId) {
    detailFailed = null;
    await selectTask(taskId);
    if (state.selectedTaskId !== taskId || taskById(taskId)) return;
    detailFailed = taskId;
    if (isPage("details")) renderDetail();
  }

  /* No task to show: it is on its way, or it could not be loaded. */
  function renderNoDetail(id) {
    const failed = id !== null && detailFailed === id;
    reconcileChildren(dom.detailEmpty, [failed], String, function () { return state.lang + failed + id; }, function () {
      const box = el("div", "det-none", t(failed ? "detFailed" : "detLoading"));
      if (failed) box.appendChild(makeButton("detail-again:" + id, "btn-ghost btn-sm", t("detAgain"), function () { loadDetail(id); renderDetail(); }));
      return box;
    });
  }

  function renderDetail() {
    const id = state.selectedTaskId;
    const task = id === null ? null : taskById(id);
    dom.detailEmpty.hidden = Boolean(task);
    dom.detailContent.hidden = !task;
    keepFocusIn(byId("pg-details"), function () {
      renderDetailQuestion(task);
      if (!task) {
        renderNoDetail(id);
        clearNode(dom.detailContent);
        byId("detail-foot").hidden = true;
        return;
      }
      reconcileChildren(dom.detailContent, detailParts(task), function (part) { return part.key + ":" + task.id; }, function (part) {
        return JSON.stringify([state.lang, part.sig]);
      }, function (part) { return part.build(); });
      renderDetailFoot(task);
    });
  }

  PAGES.activity = {
    size: "page", node: "view-tasks", tip: "tipActivity", marks: ["tasks", "team", "skills"],
    title: function () { return t("navActivity"); },
    open: function () {
      loadTeam();
      // The skills that wait.
      loadEvolveOverview();
      loadOlderTasks();
      loadTodos();
    },
    draw: function () { renderTaskList(); }
  };

  /* `arg`: the number of a task. Each task is a page of its own, so Back leads to the one before. */
  PAGES.details = {
    size: "page", node: "pg-details", marks: ["detail"],
    title: function () { return t("pageDetails"); },
    open: function (taskId) { if (taskId !== null && taskId !== undefined) loadDetail(taskId); },
    draw: function (taskId) {
      // One page back: the task of that page is shown again. Not while a page that is gone is still closing.
      const known = taskId !== null && taskId !== undefined;
      if (known && taskId !== state.selectedTaskId && popup.target === null) { loadDetail(taskId); return; }
      renderDetail();
    }
  };

  function bindActivity() {
    const view = byId("view-tasks");
    const tools = dom.taskSearchInput.parentNode;
    // What waits comes first, also for the keyboard. Then the search and the list "Show" side by side.
    view.insertBefore(dom.tasksConfirmSection, tools);
    dom.tasksKpiBar.setAttribute("role", "group");
    tools.appendChild(dom.tasksKpiBar);
    const team = el("div", "confirm-list");
    team.id = "waits-team";
    const skills = el("div", "link-list act-skills");
    skills.id = "waits-skills";
    dom.tasksConfirmSection.appendChild(team);
    dom.tasksConfirmSection.appendChild(skills);
    const question = el("div", "confirm-list");
    question.id = "detail-question";
    const foot = el("div", "det-foot");
    foot.id = "detail-foot";
    dom.detailContent.parentNode.insertBefore(question, dom.detailEmpty);
    dom.detailContent.parentNode.appendChild(foot);
    const flushSearchQuery = function (val) {
      if (state.searchTimer !== null) {
        window.clearTimeout(state.searchTimer);
        state.searchTimer = null;
      }
      state.searchQuery = val;
      renderTaskRowsOnly();
    };
    const scheduleSearchQuery = function () {
      if (state.searchTimer !== null) window.clearTimeout(state.searchTimer);
      state.searchTimer = window.setTimeout(function () {
        state.searchTimer = null;
        const next = dom.taskSearchInput.value;
        if (next === state.searchQuery) return;
        state.searchQuery = next;
        renderTaskRowsOnly();
      }, SEARCH_DEBOUNCE_MS);
    };
    dom.taskSearchInput.addEventListener("compositionstart", function () {
      state.searchComposing = true;
    });
    dom.taskSearchInput.addEventListener("compositionend", function () {
      state.searchComposing = false;
      // Safari Korean IME may fire `input` before `compositionend` and commit `.value` after.
      scheduleSearchQuery();
    });
    dom.taskSearchInput.addEventListener("input", function (e) {
      const val = dom.taskSearchInput.value;
      if (val === "") {
        flushSearchQuery("");
        return;
      }
      if (e.isComposing || state.searchComposing) return;
      scheduleSearchQuery();
    });
  }
