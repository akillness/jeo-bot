(function () {
  "use strict";

  const SVG_NS = "http://www.w3.org/2000/svg";
  const STORAGE_CSRF_KEY = "jeo_ui_csrf";
  const STORAGE_THEME_KEY = "jeo_ui_theme";
  const STORAGE_DESIGN_KEY = "jeo_ui_design";
  const STORAGE_LANG_KEY = "jeo_ui_lang";
  const STORAGE_START_KEY = "jeo_ui_first_steps";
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
  const SSE_WATCHDOG_MS = 35000;
  const TOAST_TTL_MS = 4200;
  const MAX_VISIBLE_TOASTS = 4;
  const STALE_AFTER_MS = 3000;
  const SEARCH_DEBOUNCE_MS = 120;
  const MAX_TERMINAL_TASKS = 500;
  const VIEWS = ["sessions", "channels", "chat", "tasks", "jev", "skills", "ontology", "cua", "team"];
  const SESSION_FILTERS = ["all", "direct", "discord", "slack", "room", "archived"];
  const JEV_MODES = ["off", "shadow", "advisory", "enforce"];

  const I18N = {
    en: {
      title: "JeoBts — Control Dashboard",
      authTitle: "Sign in to Web UI",
      authSubtitle: "Enter the access token of this JeoBts. The terminal shows it when JeoBts starts. If you started it with your own token file or variable, use that token. This browser then stays signed in with a cookie; the token itself is not saved.",
      authTokenLabel: "UI Access Token",
      authTokenPlaceholder: "Paste access token",
      authSubmit: "Unlock Dashboard",
      authSubmitting: "Verifying…",
      authErrEmpty: "Please enter an access token.",
      authErr401: "Invalid token (401). Check the token and try again.",
      authErr429: "Too many failed attempts (429). Please wait before retrying.",
      authErrGeneric: "Authentication failed",
      groupBots: "Bots",
      groupActiveSessions: "Active Sessions",
      groupOrchestrator: "Orchestrator",
      groupEvolve: "Self-Evolving & JEV",
      navSessions: "Bot Sessions",
      navChannels: "Discord & Slack",
      navChat: "Chat & Rooms",
      navTasks: "Tasks & Queue",
      navJev: "Providers & JEV",
      navSkills: "Skills HITL",
      navOntology: "Knowledge & Ontology",
      navCua: "Browser & CUA Gate",
      mobSessions: "Sessions",
      mobChannels: "Channels",
      mobChat: "Chat",
      mobTasks: "Tasks",
      mobMore: "More",
      themeLight: "Light",
      themeDark: "Dark",
      themeAuto: "Auto",
      designFramed: "Framed",
      designCompact: "Compact",
      langToggle: "KO",
      signOut: "Sign out",
      needsYou: "Needs you",
      refresh: "Refresh",
      openNav: "Open navigation",
      closeNav: "Close navigation",
      closeInspector: "Close inspector",
      inspectorTitle: "Task Inspector",
      ariaMainNav: "Main menu",
      ariaMobileNav: "Bottom menu",
      ariaMoreNav: "More pages",
      ariaPages: "Pages",
      ariaPickBot: "Choose a bot",
      ariaSwitchBot: "Switch to another bot",
      ariaBotSummary: "Settings of the chosen bot",
      ariaNewSession: "New session",
      ariaTheme: "Light or dark",
      ariaDensity: "Change the layout density",
      ariaLang: "Switch language",
      ariaSessionFilter: "Filter sessions",
      ariaTaskFilter: "Filter tasks",
      ariaSearchTasks: "Search tasks",
      ariaChannelKind: "Kind of channel",
      ariaOpenChat: "Open session or room",
      ariaMode: "Mode and model",
      ariaCustomPinned: "Provider and model to pin",
      ariaThinking: "Thinking level",
      botAddBtn: "+ Bot",
      botCreateTitle: "New Bot",
      botNamePlaceholder: "Display name",
      botSlugPlaceholder: "slug (optional)",
      botSlugErr_taken: "Another bot already uses this slug. Type a different one, or leave this field empty to get a free one.",
      botSlugErr_invalid: "Use only small letters a-z, digits and single dashes between them, 48 characters at most.",
      botDescPlaceholder: "Description (optional)",
      botAccessLabel: "Access Mode",
      botAccessHint: "Full access mode is CLI-only for safety.",
      botProviderPlaceholder: "provider (opt)",
      botModelPlaceholder: "model (opt)",
      botCreateSubmit: "Create",
      botPause: "Pause",
      botResume: "Resume",
      botRemove: "Remove",
      botConfirmRemove: "Delete it and its memory",
      botRemoveHost: "This bot is the host of the team. Deleting it turns the team off.",
      botRemoveRun: "This bot has led team work: 1 team run and its answer will be deleted.",
      botRemoveRuns: "This bot has led team work: {n} team runs and their answers will be deleted.",
      botPaused: "paused",
      botCore: "core",
      botRecall: "recall",
      botToastCreated: "Created bot @",
      botToastPaused: "Paused bot @",
      botToastResumed: "Resumed bot @",
      botToastRemoved: "Removed bot @",
      sidebarSessionsEmpty: "No active sessions yet.",
      viewSessionsSubtitle: "Coordinate direct sessions, Discord/Slack threads, bots fleet, and multi-bot rooms.",
      viewChannelsSubtitle: "Connect channels via server environment variable names, inspect webhook ingress, and run live polling loops.",
      viewTasksSubtitle: "Monitor queued, running, completed, and pending confirmation tasks across bots.",
      viewJevSubtitle: "Manage OAuth/API providers, live JEV mode switching, circuit breakers, Receipt v2, and RTK savings.",
      viewSkillsSubtitle: "Owner-gated promotion, retirement, and quarantine recovery with SHA-256 verification.",
      viewOntologySubtitle: "kg.db schema drift monitoring, storage capacity, invariant checks, and Ring-16 snapshots.",
      viewCuaSubtitle: "Fail-closed opt-in execution guardrails, Receipt v2 coverage, and denial audit trail.",
      kpiBackend: "Backend",
      kpiAvailable: "available",
      kpiUnavailable: "unavailable",
      kpiBots: "Bots",
      kpiListeners: "Active Listeners",
      kpiChannels: "{n} ch",
      kpiRooms: "Rooms",
      kpiExecutor: "Executor",
      newSessionBtn: "+ New Session",
      createSessionTitle: "Create Session",
      createSessionSubmit: "Create Session",
      scTitle: "Title",
      scKind: "Kind",
      scBot: "Bot",
      scChannel: "Connected Channel",
      scThread: "External Thread ID (optional)",
      scMode: "Mode (optional)",
      scThinking: "Thinking (optional)",
      scWorkspace: "Workspace (optional)",
      scRoom: "Room",
      scRoomNewOpt: "+ Create new room…",
      scMembers: "New Room Members",
      scMaxHops: "Max Hops",
      scMaxTurns: "Max Turns",
      scNoChannelOpt: "(none)",
      kindDirect: "Direct",
      kindDiscord: "Discord",
      kindSlack: "Slack",
      kindRoom: "Room",
      scKind_direct: "Direct (one bot)",
      scKind_room: "Room (several bots)",
      filterArchived: "Archived",
      sessionsEmpty: "No sessions match this filter.",
      startTitle: "Get started",
      startSubtitle: "Three steps to your first answer.",
      startHide: "Hide these steps",
      startStep: "Step {n}",
      startStepDone: "Step {n}, done",
      startAi: "Connect an AI",
      startAiHint: "Sign in to an agent on this computer or enter an API key. Your bots use it to answer.",
      startAiBtn: "Choose an AI",
      startBots: "Add the starter bots",
      startBotsHint: "Choose bots on the Team page, turn on \"{team}\" and save.",
      startBotsBtn: "Choose bots",
      startOwnBot: "Add a bot",
      startTalk: "Talk to {name}",
      startTalkHint: "Write what you need, like in any chat.",
      startTalkBtn: "Open the chat",
      startHostName: "Jeo",
      sessionsNone: "No sessions yet. You can chat without one. A session keeps one topic, a room or a channel together.",
      sessionsEmptyCta: "Create First Session",
      sessionOpen: "Open chat",
      sessionTasks: "{n} tasks",
      sessionStatus_active: "active",
      sessionStatus_paused: "paused",
      sessionStatus_archived: "archived",
      sessionSave: "Save",
      sessionWrite_direct: "Write to the bot…",
      sessionWrite_room: "Write to the room. Call a bot, like {bot}…",
      sessionWrite_channel: "Text for the channel or for the bot…",
      sessionDispatchBtn: "Send",
      sessionPostBtn: "Post to channel",
      sessionPostHint: "Your text appears in the channel as it is. The bot is not asked.",
      sessionAskBtn: "Ask the bot",
      sessionAskHint: "Opens the chat with your text. The answer stays in JeoBts and is not posted.",
      sessionPollOnceBtn: "Answer new messages",
      sessionPollOnceHint: "Fetches the new messages of the channel once. The bot answers them in the channel. The first time, it only marks where to start.",
      sessionPause: "Pause",
      sessionResume: "Resume",
      sessionArchive: "Archive",
      sessionRestore: "Restore",
      sessionDelete: "Delete",
      sessionConfirmDelete: "Confirm Delete",
      sessionToastCreated: "Created session: ",
      sessionToastUpdated: "Updated session.",
      sessionToastDeleted: "Deleted session.",
      sessionToastDispatched: "Posted to the channel. The bot was not asked.",
      sessionToastPolled: "Channel checked. Messages the bot handled: {done}, skipped: {skipped}.",
      sessionToastFirstPoll: "Ready. Older messages get no answer. Press this again to answer the ones that arrive from now on.",
      channelToastDry: "Test run: nothing was posted to the channel.",
      sessionRoomMembersErr: "Select at least one bot member for the new room.",
      fleetBotsTitle: "Bots Fleet",
      fleetBotsSubtitle: "Create, pause, resume, or remove registered local bots.",
      fleetBotsEmpty: "No bots registered yet.",
      fleetRoomsTitle: "Multi-Bot Rooms",
      fleetRoomsSubtitle: "Shared rooms with @mention handoffs, hop/turn budgets, and atomic stop.",
      roomCreateBtn: "+ Create Room",
      roomCreateTitle: "Create Multi-Bot Room",
      roomCreateSubmit: "Create Room",
      rcName: "Room Name",
      rcMembers: "Members",
      roomsEmpty: "No multi-bot rooms yet.",
      roomOpen: "Open Room",
      roomStop: "Stop Room",
      roomRemove: "Remove",
      roomConfirmRemove: "Delete it and its messages",
      roomToastCreated: "Created room: ",
      roomToastStopped: "Stopped room handoffs.",
      roomToastRemoved: "Removed room.",
      roomToastPosted: "Posted message to room.",
      roomToastNobody: "Posted, but nobody answers, because no bot was called. Write for example {bot}.",
      roomMessagesLabel: "msgs",
      roomHandoffsLabel: "handoffs",
      roomActiveLabel: "active",
      roomBudgetLabel: "Handoff Budget",
      roomLimits: "hops {hops} / turns {turns}",
      roomUsed: "{hops} hops · {turns} turns",
      roomHop: "hop {n}",
      roomEmpty: "No messages in this room yet. Write @ and the short name of a bot below, like {bot}. Only bots you call answer.",
      roomComposerPlaceholder: "Write to the room. Call a bot to get an answer, like {bot}…",
      roomSendBtn: "Send to Room",
      roomMentionHint: "Click to insert mention:",
      chatSessionNewBtn: "+ Session",
      chatNoSessionOpt: "Direct Bot Thread (un-sessioned)",
      chatOptionsToggle: "Options",
      chatOptionsHide: "Hide Options",
      connectChannelBtn: "+ Connect Discord / Slack",
      channelCreateTitle: "Connect Channel",
      channelEditTitle: "Edit Channel",
      channelSaveBtn: "Save Channel",
      channelSecurityNote: "Raw tokens and secrets are never stored in the dashboard. Enter server environment variable names only.",
      ccName: "Connection Name",
      ccBot: "Bot",
      ccRoom: "Room (optional)",
      ccChannelId: "Channel ID (optional)",
      ccWebhookEnv: "Webhook Env Var",
      ccTokenEnv: "Bot Token Env Var",
      ccPubkeyEnv: "Ed25519 Public Key Env Var",
      ccSigningEnv: "Signing Secret Env Var",
      ccAllowedChannels: "Allowed channels (webhooks only)",
      ccAllowedChannelsPlaceholder: "id, id (empty = the channel ID)",
      ccAllowedUsers: "Allowed users",
      ccAllowedUsersPlaceholder: "id, id (empty = everyone)",
      ccRequireMention: "Answer only messages with an @mention (of anyone)",
      ingressTitle: "Webhook Ingress Endpoints",
      ingressSubtitle: "Enter these addresses in the developer portal of Slack or Discord. Polling works without them.",
      ingressLocalOnly: "Slack and Discord cannot reach these addresses yet, because they only work on this computer. Set a public address first.",
      ingressSetAddress: "Set a public address",
      ingressSlackSig: "HMAC-SHA256 verified",
      ingressDiscordSig: "Ed25519 verified",
      channelsEmpty: "No Discord or Slack channels connected yet.",
      envWebhook: "Webhook",
      envToken: "Token",
      envSigning: "Signing Secret",
      envPubkey: "Public Key",
      envReady: "Ready",
      envMissing: "Missing",
      envUnset: "Unset",
      pollRunning: "POLLING",
      pollIdle: "IDLE",
      pollIntervalLabel: "Interval (s)",
      pollStart: "Start Polling",
      pollStop: "Stop Polling",
      pollDryRun: "Dry-run",
      pollStatPolls: "polls",
      pollStatFetched: "fetched",
      pollStatDispatched: "dispatched",
      pollStatReplied: "replied",
      pollStatErrors: "errors",
      pollLastAt: "Last poll",
      pollLastErr: "Last error",
      channelResetCursor: "Reset Cursor",
      channelEdit: "Edit",
      channelTest: "Post a test message",
      channelSendPlaceholder: "Post a message to the channel as it is…",
      channelSendBtn: "Post to channel",
      channelCreateSession: "Create Session",
      channelRemove: "Remove",
      channelConfirmRemove: "Confirm Remove",
      channelAuditToggle: "Recent Events & Audit",
      channelAuditEmpty: "No recent events or audit entries.",
      channelRecentEvents: "Recent Events",
      channelRecentAudit: "Recent Audit",
      channelToastSaved: "Saved channel: ",
      channelToastUpdated: "Updated channel: ",
      channelToastRemoved: "Removed channel: ",
      channelToastTested: "Test message posted: ",
      channelToastSent: "Posted to the channel. The bot was not asked.",
      channelToastPollStart: "Started polling: ",
      channelToastPollStop: "Stopped polling: ",
      channelToastCursorReset: "Reset cursor for ",
      channelProblem_agent_not_allowed: "{bot} cannot answer in this channel. It is set to {agents}, which can read files on this computer, so strangers may not use it.",
      channelProblem_routes_not_allowed: "{bot} cannot answer in this channel. The agents it can use ({agents}) can read files on this computer, so strangers may not use them.",
      channelProblem_no_routes: "{bot} cannot answer in this channel. It is set to the router, and the router has no AI to choose from.",
      channelProblem_webhook_needs_ai: "{bot} cannot answer webhook messages of this channel yet, because webhooks need a bot with a fixed AI. Polling works without it.",
      channelProblem_no_provider: "{bot} cannot answer in this channel yet, because no AI is connected.",
      channelProblemAlso: "Also not ready here: {bots}.",
      channelChoose: "Choose {ais} for this bot.",
      channelConnect: "Connect Claude, Pi, Jeo or an API provider.",
      channelAllowedAis: "Claude, Pi, Jeo or an API provider",
      channelFixBot: "Edit bot",
      channelFixAi: "Connect an AI",
      jevModeCardTitle: "Live JEV Runtime Mode",
      jevModeCardSubtitle: "Applies to all bots at once. The team has a JEV switch of its own.",
      jevModeToastUpdated: "JEV mode set to ",
      labelMode: "Mode",
      labelThinking: "Thinking",
      defaultOption: "default",
      groupProfiles: "Router Profiles",
      groupAgents: "OAuth Models [OAuth]",
      groupApiModels: "API & Local Models [API/Local]",
      groupRoutes: "Configured Routes",
      groupPresets: "Common Presets",
      groupCurrent: "Current Mode",
      customPinnedOption: "Custom pinned…",
      apply: "Apply",
      cancel: "Cancel",
      cancelling: "Cancelling…",
      confirmAction: "Confirm",
      save: "Save",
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
      summaryAccess: "Access",
      summaryRoute: "Route",
      summaryThinking: "Thinking",
      summaryMemory: "Memory",
      summaryRouter: "Router",
      searchPlaceholder: "Search tasks, #id, @bot…",
      filterAll: "All",
      filterNeedsConfirm: "Needs you",
      filterRunning: "Running",
      filterQueued: "Queued",
      filterDone: "Done",
      filterFailed: "Failed",
      filterCancelled: "Cancelled",
      filterBot: "Current Bot",
      emptyTasks: "No tasks match the active filter or search.",
      emptyTasksNone: "No tasks yet. What you ask a bot shows up here.",
      needsConfirmTitle: "Needs you — Pending Decisions",
      needsConfirmHint: "Select a choice (1-based, matching CLI tasks confirm):",
      inlineConfirmMorePrefix: "+",
      inlineConfirmMoreSuffix: " more pending → Tasks",
      confirming: "Submitting…",
      confirmAsk_coding: "May {bot} change files for this task?",
      confirmAsk_run: "May {bot} do this task?",
      confirmAsk_risky: "This task names something that is hard to undo: “{risky}”. How should {bot} go on?",
      confirmAgent: "Agent: {agent} · Model: {model}",
      confirmAgentLater: "the coding agent that is signed in when it starts",
      confirmModelOwn: "the default of the agent",
      confirmFolder: "Folder: {folder}",
      confirmTitle: "Task: {title}",
      confirmFromChannel: "Contains text from people in a Slack or Discord channel.",
      confirmAfterChannel: "The conversation before it contains text from people in a Slack or Discord channel.",
      confirmFromBots: "Contains text from {bots}.",
      confirmOptProceed: "Proceed as requested",
      confirmOptDryRun: "Run read-only / dry-run instead",
      confirmOptCancel: "Cancel task",
      viewDetail: "Inspect",
      replyTurn: "Reply",
      parentContinuing: "Continuing from #",
      parentClearAria: "Start a fresh turn without parent context",
      threadResetHint: "Showing tasks after #",
      threadEmpty: "No messages in this thread yet. Send a prompt below to start.",
      threadCountSuffix: "turns",
      youLabel: "You",
      channelAuthor: "Someone in Slack or Discord",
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
      composerPlaceholderChannel: "Ask {bot}. The answer stays here and is not posted to the channel…",
      composerPlaceholderHost: "Ask {bot} for anything. Bigger jobs are shared with the team…",
      dryRunLabel: "Dry-run",
      dryRunForced: "Dry-run (server locked)",
      requireConfirmLabel: "Require confirm",
      composerHint: "Enter to send · Shift+Enter newline",
      resetChat: "/new Reset",
      send: "Send",
      sending: "Sending…",
      untitledTask: "(untitled)",
      detailEmpty: "Select Inspect on any task or turn to view metadata, output, and event timeline.",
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
      taskStep_queued: "queued",
      taskStep_started: "started",
      taskStep_stage: "stage",
      taskStep_running: "running",
      taskStep_assembling_prompt: "assembling prompt",
      taskStep_route_selected: "route selected",
      taskStep_routed: "routed",
      taskStep_fallback: "fallback",
      taskStep_calling_provider: "calling provider",
      taskStep_working: "working",
      taskStep_finalizing: "finalizing",
      taskStep_awaiting_confirm: "awaiting confirm",
      taskStep_needs_confirm: "needs confirm",
      taskStep_confirmed: "confirmed",
      taskStep_completed: "completed",
      taskStep_done: "done",
      taskStep_failed: "failed",
      taskStep_failure: "failure",
      taskStep_cancelled: "cancelled",
      taskStep_recovered: "recovered",
      eventQueued: "Task queued: {text}",
      eventStarted: "Task claimed for execution",
      eventPrompt: "Assembling prompt and recall memory for {text}",
      eventRoute: "Selected {text}",
      eventFallback: "Fallback: {text}",
      eventCalling: "calling {text}",
      eventFinalizing: "Finalizing response and recording audit trail",
      eventCompleted: "Task completed",
      eventConfirmed: "Confirmed: {text}",
      eventCancelled: "Cancelled: {text}",
      taskTitle_Plan: "Plan: {text}",
      taskTitle_Summary: "Summary: {text}",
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
      toastNoBot: "Add a bot first.",
      chatNoBot: "You have no bot to talk to yet.",
      toastEmptyPrompt: "Enter a prompt first.",
      toastLoadFailed: "Request failed",
      taskGone: "This task does not exist any more. Its bot may have been removed.",
      toastNoPending: "No pending confirmations right now.",
      networkError: "Network error — server unreachable",
      thinkingInheritPrefix: "default (",
      reasonCancelledUi: "cancelled from Web UI",
      evolveEmpty: "No self-evolving telemetry recorded yet.",
      evolveNoSkills: "No pending NeedsConfirm or quarantined skills.",
      evolveNoSnapshots: "No ontology snapshots yet.",
      evolveNoDecisions: "No recent in-process JEV decisions recorded yet.",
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
      evolveRollbackPromptPrefix: "Confirm rollback to v",
      evolveRollbackPromptSuffix: "? Current types and predicates not in this snapshot will be deprecated.",
      evolvePending: "Pending Approvals",
      evolveQuarantined: "Quarantined Recovery",
      evolveAllSkills: "Registered Skills",
      evolveActiveSuffix: "active",
      evolveTypes: "Types",
      evolveCandidates: "+{n} cand",
      evolvePredicates: "Predicates",
      evolveEntities: "Entities",
      evolveEdges: "Edges",
      evolveDrift: "Drift Score",
      evolveDriftThreshold: "Threshold",
      evolveKgSize: "kg.db Capacity",
      evolveViolations: "Invariant Violations",
      evolveSnapshots: "Ring-16 Snapshots",
      evolveMode: "JEV Mode",
      evolveBulkhead: "Bulkhead",
      evolveBulkheadBusy: "busy",
      evolveBulkheadIdle: "idle",
      evolveBulkheadQueue: "waiters",
      evolveCache: "Cache",
      evolveBreakers: "Circuit Breakers",
      evolveNoBreakers: "No live breaker telemetry yet (triggers after first in-process JEV call).",
      evolveBreakerErrs: "err",
      evolveRtkSaved: "RTK Saved",
      evolveRtkRuns: "runs",
      evolveRtkTokens: "est. tokens",
      evolveP2Eval: "Idle P2 Eval",
      evolveP2Ok: "completed",
      evolveP2Yield: "yielded",
      evolveP2Def: "deferred",
      evolveRecentDecisions: "Recent Routing Decisions",
      evolveReceipts: "Receipt v2 Audit",
      evolveColOp: "Operation",
      evolveColLane: "Lane",
      evolveColBackend: "Backend",
      evolveColVerdict: "Verdict",
      evolveColLatency: "Latency",
      evolveColReceipt: "Receipt",
      evolveColSkill: "Skill",
      evolveColState: "State",
      evolveColOrigin: "Origin",
      evolveColRev: "Rev",
      evolveColScore: "Score",
      evolveCuaDisabledHero: "DISABLED (Opt-in Required)",
      evolveCuaDisabledDesc: "Browser and OS GUI execution stays fail-closed unless cua.enabled = true is explicitly configured. No external GUI driver ships in this build.",
      evolveCuaEnabledHero: "ENABLED (Policy-Gated)",
      evolveCuaEnabledDesc: "Every request passes the risk rules, the loop guard and the receipt log. This build has no driver for a browser or screen, so nothing is clicked for real.",
      evolveCuaDisabled: "disabled",
      evolveCuaEnabledBadge: "enabled",
      evolveCuaCoverage: "Receipt v2 Coverage",
      evolveCuaAllowed: "Allowed",
      evolveCuaDenied: "Denied",
      evolveCuaConfirm: "Needs Confirm",
      evolveCuaLimits: "Guardrails",
      evolveDenials: "Recent Denials",
      evolveLintFindings: "Lint Findings",
      evolveGrace: "Quarantine Grace",
      evolveEvalD3: "D3 Stage-2 Preserved",
      evolveEvalRubric: "Rubric Score",
      evolveEvalDelta: "Comparative Delta",
      evolveEvalPass: "PASS",
      evolveEvalFail: "FAIL",
      evolveHashSha: "SHA-256",
      evolveHashReceipt: "Receipt",
      evolveHashMismatch: "ON-DISK HASH MISMATCH",
      evolveHashExpand: "Click to expand or collapse full hash",
      evolveToastSkillDone: "Skill decision applied: ",
      evolveToastRestored: "Quarantined skill restored: ",
      evolveToastRollback: "Ontology rolled back to v",
      evolveRattleNote: "rattleCompilerExecuted: false (macOS arm64 static parity check only)",
      agentsSectionTitle: "Connect an AI",
      agentsSectionSubtitle: "Sign in to an agent on this computer, or enter an API key or a local model. Keys are saved only on this computer and are not shown again.",
      agentsRefreshBtn: "Refresh Providers",
      agentsSyncBtn: "Sync to Router",
      agentsRefreshing: "Refreshing…",
      agentsSyncing: "Syncing…",
      agentsLoading: "Checking OAuth CLI sessions and API providers…",
      agentsEmpty: "No CLI agent status available yet.",
      providersOauthSubhead: "OAuth CLI Providers",
      providersApiSubhead: "API & Local Providers",
      providersOauthBadge: "OAuth",
      providersApiBadge: "API",
      providersLocalBadge: "Local",
      providersConfigured: "Configured",
      providersStoredKeyBadge: "Stored Key (0600)",
      providersEnvReadyBadge: "Env Ready",
      providersNotConfigured: "Not configured",
      providersSummaryOauth: "OAuth ready",
      providersSummaryApi: "API/Local ready",
      providersAuthSourceLabel: "Auth source",
      providersAuthStoredKey: "Stored API Key (0600 vault)",
      providersAuthEnvVar: "Environment Variable",
      providersAuthLocal: "Local loopback (no key)",
      providersAuthLocalOption: "Local (keyless)",
      providersApiKeyLabel: "API Key (masked; never echoed)",
      providersApiKeyPlaceholder: "Enter API key to save securely…",
      providersApiKeyReplacePlaceholder: "Stored key set — enter new key to replace…",
      providersEnvVarLabel: "Env var name",
      providersModelLabel: "Model ID (curated or custom)",
      providersModelCustomPlaceholder: "Custom model ID…",
      providersBaseUrlLabel: "Base URL (optional, SSRF-validated)",
      providersSaveBtn: "Save",
      providersTestBtn: "Test Saved",
      providersTesting: "Testing…",
      providersUseBotBtn: "Use for the selected bot",
      providersSetPrimaryBtn: "Set Primary",
      providersRemoveBtn: "Remove",
      providersSaving: "Saving…",
      providersRemoving: "Removing…",
      providersToastSaved: "Saved provider configuration: ",
      providersToastRemoved: "Removed provider configuration: ",
      providersToastSelected: "Selected provider/model: ",
      providersToastTestOk: "Provider OK: ",
      providersToastTestFail: "Provider test failed: ",
      providersKeyRequired: "Enter an API key or switch to Environment Variable mode.",
      providersVaultErrorTitle: "Credentials vault error",
      providersVaultErrorHint: "Repair or replace ~/.jeo-bot/credentials.json, then click Refresh. OAuth CLI agents remain available below.",
      providersVaultErrorBadge: "Vault error",
      agentsLoggedIn: "Logged in",
      agentsSignedOut: "Signed out",
      agentsNotInstalled: "Not installed",
      agentsModelsCount: "models",
      agentsDiscoveredTag: "discovered",
      agentsCatalogTag: "catalog",
      agentsLockedCount: "locked",
      agentsOrcaReady: "Orca Bridge",
      agentsOrcaOffline: "Orca Offline",
      agentsOrcaAccountLabel: "Orca account",
      agentsOrcaNote: "Orca selection applies to Orca launches; direct CLI requires CLI sign-in.",
      agentsManagedAccountLabel: "JeoBts managed account",
      agentsManagedNote: "Applies immediately to direct CLI chat and coding runs.",
      agentsSwitchAccountBtn: "Switch Account",
      agentsSwitchingAccount: "Switching…",
      agentsAddAccountHintLabel: "Add another isolated account (CLI)",
      agentsSystemDefault: "System default",
      agentsDirectCliBadge: "Direct CLI",
      agentsOrcaHostBadge: "Orca host",
      agentsAccountSwitched: "Managed account switched; models refreshed.",
      agentsDefaultModelLabel: "Default model",
      agentsSetDefault: "Set default",
      agentsUseNow: "Use for the selected bot",
      agentsApplyOrca: "Apply",
      agentsLoginCmdLabel: "Sign in via terminal",
      agentsOrcaAddLabel: "Add in Orca",
      agentsCopyBtn: "Copy",
      agentsCopied: "Copied to clipboard.",
      agentsCopyFallback: "Copy manually: ",
      agentsReadyProfiles: "Ready profiles",
      agentsToastRefreshed: "Agent login status refreshed.",
      agentsToastSynced: "Synced logged-in agents to router.json.",
      agentsToastSelected: "Updated agent selection.",
      agentsNoModelsReady: "No unlocked models yet.",
      agentsSummaryAvailable: "models ready",
      roleSwitchAria: "Composer execution role",
      roleChat: "Chat",
      roleCoding: "Coding Agent",
      codingWorkspaceLabel: "Workspace",
      codingWorkspacePlaceholder: "/path/to/project",
      codingModeHint: "A run that may change files waits for your choice first: run it, only show the plan, or cancel.",
      codingComposerPlaceholder: "Describe the coding task to run in the workspace…",
      codingSend: "Run Code",
      codingRunning: "Submitting…",
      codingPlanTitle: "Coding Agent Dry-Run Plan",
      codingPlanClose: "Dismiss",
      codingPlanWorkspace: "Workspace",
      codingPlanRoute: "Agent / Model",
      codingPlanThinking: "Thinking",
      codingPlanCmd: "Command Preview",
      codingPlanReceipt: "Receipt v2",
      codingNeedsConfirmToast: "Coding run queued for confirmation #",
      codingDryRunToast: "Dry-run coding plan ready.",
      codingWorkspaceRequired: "Enter a coding workspace path first.",
      sessionArchivedReadOnly: "This session is archived. Restore it to send messages.",
      codingDoneToast: "Coding run finished."
    },
    ko: {
      title: "JeoBts — 제어 대시보드",
      authTitle: "Web UI 로그인",
      authSubtitle: "이 JeoBts의 접속 토큰을 입력하세요. 토큰은 JeoBts를 시작할 때 터미널에 표시됩니다. 토큰 파일이나 환경 변수로 시작했다면 그 토큰을 쓰세요. 로그인은 쿠키로 유지되며, 토큰은 브라우저에 저장되지 않습니다.",
      authTokenLabel: "UI 액세스 토큰",
      authTokenPlaceholder: "액세스 토큰 붙여넣기",
      authSubmit: "대시보드 열기",
      authSubmitting: "확인 중…",
      authErrEmpty: "액세스 토큰을 입력해 주세요.",
      authErr401: "토큰이 올바르지 않습니다 (401). 다시 확인해 주세요.",
      authErr429: "시도 횟수가 너무 많습니다 (429). 잠시 후 다시 시도해 주세요.",
      authErrGeneric: "인증 실패",
      groupBots: "봇 목록",
      groupActiveSessions: "활성 세션",
      groupOrchestrator: "오케스트레이터",
      groupEvolve: "자가진화 · JEV",
      navSessions: "세션 · 오케스트레이터",
      navChannels: "Discord · Slack",
      navChat: "대화 · 룸",
      navTasks: "작업 · 확인함",
      navJev: "프로바이더 · JEV",
      navSkills: "스킬 승인",
      navOntology: "지식 · 온톨로지",
      navCua: "브라우저 · CUA",
      mobSessions: "세션",
      mobChannels: "채널",
      mobChat: "대화",
      mobTasks: "작업",
      mobMore: "더보기",
      themeLight: "라이트",
      themeDark: "다크",
      themeAuto: "자동",
      designFramed: "프레임",
      designCompact: "컴팩트",
      langToggle: "EN",
      signOut: "로그아웃",
      needsYou: "승인 대기",
      refresh: "새로고침",
      openNav: "내비게이션 열기",
      closeNav: "내비게이션 닫기",
      closeInspector: "상세 패널 닫기",
      inspectorTitle: "작업 상세",
      ariaMainNav: "주 메뉴",
      ariaMobileNav: "하단 메뉴",
      ariaMoreNav: "화면 더보기",
      ariaPages: "화면",
      ariaPickBot: "봇 고르기",
      ariaSwitchBot: "다른 봇으로 바꾸기",
      ariaBotSummary: "선택한 봇의 설정",
      ariaNewSession: "새 세션",
      ariaTheme: "밝은 화면 또는 어두운 화면",
      ariaDensity: "화면 간격 바꾸기",
      ariaLang: "언어 바꾸기",
      ariaSessionFilter: "세션 필터",
      ariaTaskFilter: "작업 필터",
      ariaSearchTasks: "작업 검색",
      ariaChannelKind: "채널 종류",
      ariaOpenChat: "열린 세션 또는 룸",
      ariaMode: "모드와 모델",
      ariaCustomPinned: "직접 고정할 프로바이더와 모델",
      ariaThinking: "사고 수준",
      botAddBtn: "+ 봇",
      botCreateTitle: "새 봇 만들기",
      botNamePlaceholder: "표시 이름",
      botSlugPlaceholder: "슬러그 (선택)",
      botSlugErr_taken: "다른 봇이 이미 쓰고 있는 슬러그입니다. 다른 슬러그를 입력하세요. 이 칸을 비워 두면 자동으로 정해집니다.",
      botSlugErr_invalid: "영문 소문자와 숫자만 쓰고, 그 사이에 하이픈(-)을 하나씩 넣을 수 있습니다. 최대 48자입니다.",
      botDescPlaceholder: "설명 (선택)",
      botAccessLabel: "권한 모드",
      botAccessHint: "보안상 full 권한 모드는 CLI 전용입니다.",
      botProviderPlaceholder: "프로바이더 (선택)",
      botModelPlaceholder: "모델 (선택)",
      botCreateSubmit: "생성",
      botPause: "일시정지",
      botResume: "재개",
      botRemove: "제거",
      botConfirmRemove: "봇과 기억 모두 삭제",
      botRemoveHost: "이 봇은 팀의 대표 봇입니다. 삭제하면 팀이 꺼집니다.",
      botRemoveRun: "이 봇이 이끈 팀 실행 기록 1개와 그 답변도 함께 삭제됩니다.",
      botRemoveRuns: "이 봇이 이끈 팀 실행 기록 {n}개와 그 답변도 함께 삭제됩니다.",
      botPaused: "일시정지",
      botCore: "핵심",
      botRecall: "회상",
      botToastCreated: "봇 생성 완료 @",
      botToastPaused: "봇 일시정지 @",
      botToastResumed: "봇 재개 @",
      botToastRemoved: "봇 제거 완료 @",
      sidebarSessionsEmpty: "활성 세션이 아직 없습니다.",
      viewSessionsSubtitle: "직접 세션, Discord/Slack 스레드, 봇 플릿, 멀티봇 룸을 한곳에서 조율합니다.",
      viewChannelsSubtitle: "서버 환경 변수 이름만으로 채널을 연결하고, 웹훅 인그레스 및 실시간 폴링 루프를 제어합니다.",
      viewTasksSubtitle: "모든 봇의 대기·실행·완료 및 승인 대기 작업을 한눈에 확인하고 필터링합니다.",
      viewJevSubtitle: "OAuth/API 프로바이더, 실시간 JEV 모드 전환, 서킷 브레이커, Receipt v2 및 RTK 절감량입니다.",
      viewSkillsSubtitle: "SHA-256 해시 검증 기반 소유자 HITL 승인, 은퇴 및 격리 스킬 복원 화면입니다.",
      viewOntologySubtitle: "kg.db 스키마 드리프트, 용량 한도, 불변성 위반 및 Ring-16 스냅샷을 관리합니다.",
      viewCuaSubtitle: "기본 비활성 fail-closed 옵트인 게이트, 영수증 커버리지 및 거부 감사 기록입니다.",
      kpiBackend: "백엔드",
      kpiAvailable: "사용 가능",
      kpiUnavailable: "사용 불가",
      kpiBots: "봇 수",
      kpiListeners: "활성 리스너",
      kpiChannels: "채널 {n}개",
      kpiRooms: "멀티봇 룸",
      kpiExecutor: "실행기",
      newSessionBtn: "+ 새 세션",
      createSessionTitle: "세션 생성",
      createSessionSubmit: "세션 생성",
      scTitle: "제목",
      scKind: "유형",
      scBot: "봇",
      scChannel: "연결된 채널",
      scThread: "외부 스레드 ID (선택)",
      scMode: "모드 (선택)",
      scThinking: "사고 수준 (선택)",
      scWorkspace: "워크스페이스 (선택)",
      scRoom: "룸",
      scRoomNewOpt: "+ 새 룸 만들기…",
      scMembers: "새 룸 참여 봇",
      scMaxHops: "최대 홉",
      scMaxTurns: "최대 턴",
      scNoChannelOpt: "(없음)",
      kindDirect: "직접",
      kindDiscord: "Discord",
      kindSlack: "Slack",
      kindRoom: "룸",
      scKind_direct: "직접 (봇 하나)",
      scKind_room: "룸 (여러 봇)",
      filterArchived: "보관됨",
      sessionsEmpty: "이 필터에 해당하는 세션이 없습니다.",
      startTitle: "시작하기",
      startSubtitle: "세 단계면 첫 답을 받을 수 있습니다.",
      startHide: "이 안내 숨기기",
      startStep: "{n}단계",
      startStepDone: "{n}단계, 완료",
      startAi: "AI 연결하기",
      startAiHint: "이 컴퓨터의 에이전트에 로그인하거나 API 키를 입력합니다. 봇은 이 AI로 답합니다.",
      startAiBtn: "AI 고르기",
      startBots: "기본 봇 추가하기",
      startBotsHint: "팀 페이지에서 봇을 고르고 '{team}' 스위치를 켠 다음 저장합니다.",
      startBotsBtn: "봇 고르기",
      startOwnBot: "봇 추가하기",
      startTalk: "{name}에게 말 걸기",
      startTalkHint: "필요한 일을 채팅하듯이 적으면 됩니다.",
      startTalkBtn: "채팅 열기",
      startHostName: "제오",
      sessionsNone: "아직 세션이 없습니다. 세션 없이도 대화할 수 있습니다. 세션은 한 가지 주제, 룸, 채널의 대화를 한데 모아 둡니다.",
      sessionsEmptyCta: "첫 세션 만들기",
      sessionOpen: "대화 열기",
      sessionTasks: "작업 {n}개",
      sessionStatus_active: "활성",
      sessionStatus_paused: "일시정지",
      sessionStatus_archived: "보관됨",
      sessionSave: "저장",
      sessionWrite_direct: "봇에게 보낼 메시지…",
      sessionWrite_room: "룸에 보낼 메시지. {bot}처럼 봇을 부르세요…",
      sessionWrite_channel: "채널에 올리거나 봇에게 물을 내용…",
      sessionDispatchBtn: "전송",
      sessionPostBtn: "채널에 올리기",
      sessionPostHint: "입력한 글이 채널에 그대로 올라갑니다. 봇에게는 묻지 않습니다.",
      sessionAskBtn: "봇에게 묻기",
      sessionAskHint: "입력한 글을 가지고 대화 화면을 엽니다. 답변은 JeoBts에만 남고 채널에 올라가지 않습니다.",
      sessionPollOnceBtn: "새 메시지에 답하기",
      sessionPollOnceHint: "채널의 새 메시지를 한 번 가져옵니다. 봇이 채널에서 답합니다. 처음에는 어디서부터 답할지만 정합니다.",
      sessionPause: "일시정지",
      sessionResume: "재개",
      sessionArchive: "보관",
      sessionRestore: "복원",
      sessionDelete: "삭제",
      sessionConfirmDelete: "삭제 확인",
      sessionToastCreated: "세션 생성 완료: ",
      sessionToastUpdated: "세션 업데이트 완료.",
      sessionToastDeleted: "세션 삭제 완료.",
      sessionToastDispatched: "채널에 올렸습니다. 봇에게는 묻지 않았습니다.",
      sessionToastPolled: "채널을 확인했습니다. 봇이 처리한 메시지 {done}개, 건너뛴 메시지 {skipped}개입니다.",
      sessionToastFirstPoll: "준비했습니다. 지난 메시지에는 답하지 않습니다. 이제부터 오는 메시지는 이 버튼을 다시 누르면 봇이 답합니다.",
      channelToastDry: "테스트 실행이라 채널에 아무것도 올리지 않았습니다.",
      sessionRoomMembersErr: "새 룸에 참여할 봇을 최소 1개 선택하세요.",
      fleetBotsTitle: "봇 플릿",
      fleetBotsSubtitle: "로컬에 등록된 봇을 생성·일시정지·재개·제거합니다.",
      fleetBotsEmpty: "등록된 봇이 아직 없습니다.",
      fleetRoomsTitle: "멀티봇 룸",
      fleetRoomsSubtitle: "@멘션 핸드오프, 홉/턴 예산, 즉시 정지가 적용되는 공용 룸입니다.",
      roomCreateBtn: "+ 룸 만들기",
      roomCreateTitle: "멀티봇 룸 생성",
      roomCreateSubmit: "룸 생성",
      rcName: "룸 이름",
      rcMembers: "참여 봇",
      roomsEmpty: "아직 멀티봇 룸이 없습니다.",
      roomOpen: "룸 열기",
      roomStop: "룸 정지",
      roomRemove: "제거",
      roomConfirmRemove: "룸과 메시지 모두 삭제",
      roomToastCreated: "룸 생성 완료: ",
      roomToastStopped: "룸 핸드오프를 정지했습니다.",
      roomToastRemoved: "룸 제거 완료.",
      roomToastPosted: "룸에 메시지를 전송했습니다.",
      roomToastNobody: "올렸지만 부른 봇이 없어 아무도 답하지 않습니다. 예를 들어 {bot}처럼 쓰세요.",
      roomMessagesLabel: "메시지",
      roomHandoffsLabel: "핸드오프",
      roomActiveLabel: "진행 중",
      roomBudgetLabel: "핸드오프 예산",
      roomLimits: "홉 {hops} / 턴 {turns}",
      roomUsed: "홉 {hops} · 턴 {turns}",
      roomHop: "홉 {n}",
      roomEmpty: "아직 룸 메시지가 없습니다. 아래에 {bot}처럼 @와 봇의 짧은 이름을 쓰세요. 부른 봇만 답합니다.",
      roomComposerPlaceholder: "룸에 메시지 보내기. 답을 받으려면 {bot}처럼 봇을 부르세요…",
      roomSendBtn: "룸에 전송",
      roomMentionHint: "클릭하여 멘션 삽입:",
      chatSessionNewBtn: "+ 세션",
      chatNoSessionOpt: "직접 봇 스레드 (세션 미지정)",
      chatOptionsToggle: "옵션",
      chatOptionsHide: "옵션 접기",
      connectChannelBtn: "+ Discord / Slack 연결",
      channelCreateTitle: "채널 연결",
      channelEditTitle: "채널 수정",
      channelSaveBtn: "채널 저장",
      channelSecurityNote: "원문 토큰·시크릿은 대시보드에 저장되지 않습니다. 서버 환경 변수 이름만 입력하세요.",
      ccName: "연결 이름",
      ccBot: "봇",
      ccRoom: "룸 (선택)",
      ccChannelId: "채널 ID (선택)",
      ccWebhookEnv: "Webhook 환경 변수",
      ccTokenEnv: "Bot Token 환경 변수",
      ccPubkeyEnv: "Ed25519 공개키 환경 변수",
      ccSigningEnv: "Signing Secret 환경 변수",
      ccAllowedChannels: "허용 채널 (웹훅 전용)",
      ccAllowedChannelsPlaceholder: "ID, ID (비우면 위의 채널 ID)",
      ccAllowedUsers: "허용 사용자",
      ccAllowedUsersPlaceholder: "ID, ID (비우면 모두)",
      ccRequireMention: "@멘션이 있는 메시지에만 답하기 (누구를 멘션하든)",
      ingressTitle: "웹훅 인그레스 엔드포인트",
      ingressSubtitle: "Slack이나 Discord 개발자 포털에 이 주소를 입력하세요. 폴링만 쓸 때는 필요하지 않습니다.",
      ingressLocalOnly: "이 주소는 이 컴퓨터에서만 열리므로 Slack과 Discord가 아직 접속할 수 없습니다. 공개 주소를 먼저 설정하세요.",
      ingressSetAddress: "공개 주소 설정",
      ingressSlackSig: "HMAC-SHA256 검증",
      ingressDiscordSig: "Ed25519 검증",
      channelsEmpty: "연결된 Discord 또는 Slack 채널이 아직 없습니다.",
      envWebhook: "웹훅",
      envToken: "토큰",
      envSigning: "Signing Secret",
      envPubkey: "공개키",
      envReady: "준비됨",
      envMissing: "누락",
      envUnset: "미지정",
      pollRunning: "폴링 중",
      pollIdle: "대기",
      pollIntervalLabel: "주기 (초)",
      pollStart: "폴링 시작",
      pollStop: "폴링 중지",
      pollDryRun: "드라이런",
      pollStatPolls: "폴링",
      pollStatFetched: "수신",
      pollStatDispatched: "디스패치",
      pollStatReplied: "응답",
      pollStatErrors: "오류",
      pollLastAt: "최근 폴링",
      pollLastErr: "최근 오류",
      channelResetCursor: "커서 초기화",
      channelEdit: "수정",
      channelTest: "테스트 메시지 올리기",
      channelSendPlaceholder: "채널에 그대로 올릴 메시지…",
      channelSendBtn: "채널에 올리기",
      channelCreateSession: "세션 생성",
      channelRemove: "제거",
      channelConfirmRemove: "제거 확인",
      channelAuditToggle: "최근 이벤트 · 감사 로그",
      channelAuditEmpty: "최근 이벤트 또는 감사 로그가 없습니다.",
      channelRecentEvents: "최근 이벤트",
      channelRecentAudit: "최근 감사 로그",
      channelToastSaved: "채널 저장 완료: ",
      channelToastUpdated: "채널 수정 완료: ",
      channelToastRemoved: "채널 제거 완료: ",
      channelToastTested: "테스트 메시지를 올렸습니다: ",
      channelToastSent: "채널에 올렸습니다. 봇에게는 묻지 않았습니다.",
      channelToastPollStart: "폴링 시작: ",
      channelToastPollStop: "폴링 중지: ",
      channelToastCursorReset: "커서 초기화 완료: ",
      channelProblem_agent_not_allowed: "{bot} 봇은 이 채널에서 답할 수 없습니다. 지정된 {agents}는 이 컴퓨터의 파일을 읽을 수 있어 외부 사람이 쓸 수 없습니다.",
      channelProblem_routes_not_allowed: "{bot} 봇은 이 채널에서 답할 수 없습니다. 쓸 수 있는 에이전트({agents})가 모두 이 컴퓨터의 파일을 읽을 수 있어 외부 사람이 쓸 수 없습니다.",
      channelProblem_no_routes: "{bot} 봇은 이 채널에서 답할 수 없습니다. 라우터를 쓰도록 설정되어 있는데 라우터에 고를 AI가 없습니다.",
      channelProblem_webhook_needs_ai: "{bot} 봇은 아직 이 채널의 웹훅 메시지에 답할 수 없습니다. 웹훅에는 AI가 정해진 봇이 필요합니다. 폴링은 그대로 쓸 수 있습니다.",
      channelProblem_no_provider: "연결된 AI가 없어 {bot} 봇이 아직 이 채널에서 답할 수 없습니다.",
      channelProblemAlso: "여기서 아직 답할 수 없는 다른 봇: {bots}.",
      channelChoose: "이 봇이 쓸 AI를 고르세요: {ais}.",
      channelConnect: "Claude, Pi, Jeo 또는 API 프로바이더를 연결하세요.",
      channelAllowedAis: "Claude, Pi, Jeo 또는 API 프로바이더",
      channelFixBot: "봇 편집",
      channelFixAi: "AI 연결",
      jevModeCardTitle: "실시간 JEV 런타임 모드",
      jevModeCardSubtitle: "모든 봇에 바로 적용됩니다. 팀에는 JEV 스위치가 따로 있습니다.",
      jevModeToastUpdated: "JEV 모드 변경 완료: ",
      labelMode: "모드",
      labelThinking: "사고",
      defaultOption: "기본값",
      groupProfiles: "라우터 프로필",
      groupAgents: "OAuth 모델 [OAuth]",
      groupApiModels: "API · 로컬 모델 [API/로컬]",
      groupRoutes: "설정된 라우트",
      groupPresets: "기본 프리셋",
      groupCurrent: "현재 모드",
      customPinnedOption: "사용자 지정 pinned…",
      apply: "적용",
      cancel: "취소",
      cancelling: "취소 중…",
      confirmAction: "확인",
      save: "저장",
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
      summaryAccess: "권한",
      summaryRoute: "라우트",
      summaryThinking: "사고",
      summaryMemory: "메모리",
      summaryRouter: "라우터",
      searchPlaceholder: "작업, #id, @bot 검색…",
      filterAll: "전체",
      filterNeedsConfirm: "승인 대기",
      filterRunning: "실행 중",
      filterQueued: "대기",
      filterDone: "완료",
      filterFailed: "실패",
      filterCancelled: "취소됨",
      filterBot: "현재 봇",
      emptyTasks: "현재 필터 또는 검색 조건에 맞는 작업이 없습니다.",
      emptyTasksNone: "아직 작업이 없습니다. 봇에게 부탁한 일이 여기에 나타납니다.",
      needsConfirmTitle: "승인 대기 — 결정 필요",
      needsConfirmHint: "선택지를 고르세요 (CLI tasks confirm과 동일한 1부터 시작하는 번호):",
      inlineConfirmMorePrefix: "외 ",
      inlineConfirmMoreSuffix: "건 승인 대기 → 작업함",
      confirming: "전송 중…",
      confirmAsk_coding: "{bot} 봇이 이 작업을 하면서 파일을 바꿔도 될까요?",
      confirmAsk_run: "{bot} 봇이 이 작업을 해도 될까요?",
      confirmAsk_risky: "이 작업에는 되돌리기 어려운 내용이 있습니다: “{risky}”. {bot} 봇이 어떻게 진행할까요?",
      confirmAgent: "에이전트: {agent} · 모델: {model}",
      confirmAgentLater: "시작할 때 로그인되어 있는 코딩 에이전트",
      confirmModelOwn: "에이전트의 기본 모델",
      confirmFolder: "폴더: {folder}",
      confirmTitle: "작업: {title}",
      confirmFromChannel: "Slack이나 Discord 채널에서 다른 사람이 쓴 글이 들어 있습니다.",
      confirmAfterChannel: "앞선 대화에 Slack이나 Discord 채널에서 다른 사람이 쓴 글이 들어 있습니다.",
      confirmFromBots: "다른 봇이 쓴 글이 들어 있습니다: {bots}",
      confirmOptProceed: "요청대로 진행",
      confirmOptDryRun: "파일은 바꾸지 않고 시험 실행",
      confirmOptCancel: "이 작업만 취소",
      viewDetail: "상세",
      replyTurn: "이어가기",
      parentContinuing: "이전 턴에서 이어감 #",
      parentClearAria: "상위 작업 연결 해제하고 새 턴 시작",
      threadResetHint: "표시 기준: #",
      threadEmpty: "아직 대화 기록이 없습니다. 아래에서 프롬프트를 보내 시작하세요.",
      threadCountSuffix: "턴",
      youLabel: "나",
      channelAuthor: "Slack·Discord 사용자",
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
      composerPlaceholderChannel: "{bot}에게 물어보세요. 답변은 여기에만 남고 채널에 올라가지 않습니다…",
      composerPlaceholderHost: "{bot}에게 무엇이든 부탁하세요. 큰일은 팀에 나눠 맡겨요…",
      dryRunLabel: "드라이런",
      dryRunForced: "드라이런 (서버 고정)",
      requireConfirmLabel: "승인 요청 포함",
      composerHint: "Enter 전송 · Shift+Enter 줄바꿈",
      resetChat: "/new 초기화",
      send: "전송",
      sending: "전송 중…",
      untitledTask: "(제목 없음)",
      detailEmpty: "작업이나 턴에서 상세 버튼을 누르면 메타데이터, 결과, 이벤트 타임라인이 표시됩니다.",
      detailNoEvents: "기록된 이벤트가 아직 없습니다.",
      fieldMode: "모드",
      fieldDryRun: "드라이런",
      fieldRoute: "프로바이더 / 모델",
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
      taskStep_queued: "대기열에 등록",
      taskStep_started: "시작",
      taskStep_stage: "단계",
      taskStep_running: "실행 중",
      taskStep_assembling_prompt: "요청 준비",
      taskStep_route_selected: "모델 선택",
      taskStep_routed: "모델 선택",
      taskStep_fallback: "다른 모델로 전환",
      taskStep_calling_provider: "AI 호출",
      taskStep_working: "작업 중",
      taskStep_finalizing: "마무리",
      taskStep_awaiting_confirm: "승인 대기",
      taskStep_needs_confirm: "승인 대기",
      taskStep_confirmed: "승인됨",
      taskStep_completed: "완료",
      taskStep_done: "완료",
      taskStep_failed: "실패",
      taskStep_failure: "실패 원인",
      taskStep_cancelled: "취소됨",
      taskStep_recovered: "복구됨",
      eventQueued: "작업을 대기열에 넣었습니다: {text}",
      eventStarted: "작업을 시작했습니다.",
      eventPrompt: "{text}에게 보낼 요청과 기억을 준비합니다.",
      eventRoute: "선택한 모델: {text}",
      eventFallback: "다른 모델로 바꿉니다: {text}",
      eventCalling: "AI를 호출합니다: {text}",
      eventFinalizing: "답변을 정리하고 기록합니다.",
      eventCompleted: "작업이 끝났습니다.",
      eventConfirmed: "승인함: {text}",
      eventCancelled: "취소함: {text}",
      taskTitle_Plan: "계획: {text}",
      taskTitle_Summary: "요약: {text}",
      choiceSelected: "선택됨",
      yes: "예",
      no: "아니오",
      toastTaskCreated: "작업 등록 완료 #",
      toastTaskCancelled: "작업 취소 완료 #",
      toastConfirmSent: "승인 선택 전송 #",
      toastConfigUpdated: "봇 설정이 업데이트되었습니다.",
      toastChatReset: "대화 스레드 초기화 기준 #",
      toastNeedsConfirm: "승인이 필요한 작업 #",
      toastSignedOut: "로그아웃되었습니다.",
      toastNoBot: "먼저 봇을 추가해 주세요.",
      chatNoBot: "아직 대화할 봇이 없습니다.",
      toastEmptyPrompt: "프롬프트를 입력해 주세요.",
      toastLoadFailed: "요청 실패",
      taskGone: "이 작업은 더 이상 없습니다. 봇이 삭제되었을 수 있습니다.",
      toastNoPending: "현재 승인 대기 항목이 없습니다.",
      networkError: "네트워크 오류 — 서버에 연결할 수 없습니다",
      thinkingInheritPrefix: "기본값 (",
      reasonCancelledUi: "Web UI에서 취소됨",
      evolveEmpty: "아직 기록된 자가진화 텔레메트리가 없습니다.",
      evolveNoSkills: "승인 대기 또는 격리된 스킬이 없습니다.",
      evolveNoSnapshots: "온톨로지 스냅샷이 아직 없습니다.",
      evolveNoDecisions: "최근 프로세스 내 JEV 결정 기록이 아직 없습니다.",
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
      evolveRollbackPromptPrefix: "정말 v",
      evolveRollbackPromptSuffix: " 스냅샷으로 롤백할까요? 이 스냅샷에 없는 타입·술어는 비활성화됩니다.",
      evolvePending: "승인 대기 카드",
      evolveQuarantined: "격리 복원 대상",
      evolveAllSkills: "등록된 스킬 목록",
      evolveActiveSuffix: "활성",
      evolveTypes: "타입",
      evolveCandidates: "후보 +{n}",
      evolvePredicates: "술어",
      evolveEntities: "엔티티",
      evolveEdges: "엣지",
      evolveDrift: "드리프트 점수",
      evolveDriftThreshold: "임계치",
      evolveKgSize: "kg.db 용량",
      evolveViolations: "불변성 위반",
      evolveSnapshots: "Ring-16 스냅샷",
      evolveMode: "JEV 모드",
      evolveBulkhead: "벌크헤드",
      evolveBulkheadBusy: "실행 중",
      evolveBulkheadIdle: "유휴",
      evolveBulkheadQueue: "대기",
      evolveCache: "캐시",
      evolveBreakers: "서킷 브레이커",
      evolveNoBreakers: "실시간 브레이커 상태가 아직 없습니다 (프로세스 내 첫 JEV 호출 후 표시).",
      evolveBreakerErrs: "오류",
      evolveRtkSaved: "RTK 절감",
      evolveRtkRuns: "회 압축",
      evolveRtkTokens: "추정 토큰",
      evolveP2Eval: "유휴 P2 평가",
      evolveP2Ok: "완료",
      evolveP2Yield: "양보",
      evolveP2Def: "보류",
      evolveRecentDecisions: "최근 라우팅 결정",
      evolveReceipts: "Receipt v2 감사",
      evolveColOp: "연산",
      evolveColLane: "레인",
      evolveColBackend: "백엔드",
      evolveColVerdict: "판정",
      evolveColLatency: "지연",
      evolveColReceipt: "영수증",
      evolveColSkill: "스킬",
      evolveColState: "상태",
      evolveColOrigin: "출처",
      evolveColRev: "리비전",
      evolveColScore: "점수",
      evolveCuaDisabledHero: "비활성 (옵트인 필수)",
      evolveCuaDisabledDesc: "cua.enabled = true를 명시하기 전까지 브라우저 및 OS GUI 실행은 fail-closed로 차단됩니다. 이 빌드에는 외부 GUI 드라이버가 포함되지 않습니다.",
      evolveCuaEnabledHero: "활성 (정책 게이트 적용)",
      evolveCuaEnabledDesc: "모든 요청은 위험 규칙, 반복 방지, 영수증 기록을 거칩니다. 이 빌드에는 브라우저나 화면을 조작하는 드라이버가 없어 실제로 클릭하지는 않습니다.",
      evolveCuaDisabled: "비활성",
      evolveCuaEnabledBadge: "활성",
      evolveCuaCoverage: "영수증 커버리지",
      evolveCuaAllowed: "허용",
      evolveCuaDenied: "거부",
      evolveCuaConfirm: "승인 필요",
      evolveCuaLimits: "가드레일",
      evolveDenials: "최근 거부 기록",
      evolveLintFindings: "린트 검출",
      evolveGrace: "격리 유예",
      evolveEvalD3: "D3 Stage-2 보존율",
      evolveEvalRubric: "루브릭 점수",
      evolveEvalDelta: "비교 델타",
      evolveEvalPass: "통과",
      evolveEvalFail: "실패",
      evolveHashSha: "SHA-256",
      evolveHashReceipt: "영수증",
      evolveHashMismatch: "디스크 해시 불일치",
      evolveHashExpand: "클릭하여 전체 해시 펼치기/접기",
      evolveToastSkillDone: "스킬 결정 완료: ",
      evolveToastRestored: "격리 스킬 복원 완료: ",
      evolveToastRollback: "온톨로지 롤백 완료 v",
      evolveRattleNote: "rattleCompilerExecuted: false (macOS arm64 정적 패리티 검사만 수행)",
      agentsSectionTitle: "AI 연결하기",
      agentsSectionSubtitle: "이 컴퓨터의 에이전트에 로그인하거나 API 키 또는 로컬 모델을 입력합니다. 키는 이 컴퓨터에만 저장되고 다시 표시되지 않습니다.",
      agentsRefreshBtn: "프로바이더 새로고침",
      agentsSyncBtn: "라우터 동기화",
      agentsRefreshing: "확인 중…",
      agentsSyncing: "동기화 중…",
      agentsLoading: "OAuth CLI 세션과 API 프로바이더를 확인하는 중…",
      agentsEmpty: "표시할 CLI 에이전트 상태가 없습니다.",
      providersOauthSubhead: "OAuth CLI 프로바이더",
      providersApiSubhead: "API · 로컬 프로바이더",
      providersOauthBadge: "OAuth",
      providersApiBadge: "API",
      providersLocalBadge: "로컬",
      providersConfigured: "설정됨",
      providersStoredKeyBadge: "저장된 키 (0600)",
      providersEnvReadyBadge: "환경 변수 준비",
      providersNotConfigured: "미설정",
      providersSummaryOauth: "OAuth 준비",
      providersSummaryApi: "API/로컬 준비",
      providersAuthSourceLabel: "인증 방식",
      providersAuthStoredKey: "저장된 API 키 (0600 볼트)",
      providersAuthEnvVar: "환경 변수 이름",
      providersAuthLocal: "로컬 루프백 (키 없음)",
      providersAuthLocalOption: "로컬 (키 없음)",
      providersApiKeyLabel: "API 키 (마스킹 · 재노출 안 됨)",
      providersApiKeyPlaceholder: "안전하게 저장할 API 키 입력…",
      providersApiKeyReplacePlaceholder: "키가 저장됨 — 교체하려면 새 키 입력…",
      providersEnvVarLabel: "환경 변수 이름",
      providersModelLabel: "모델 ID (추천 또는 직접 입력)",
      providersModelCustomPlaceholder: "커스텀 모델 ID…",
      providersBaseUrlLabel: "기본 URL (선택 · SSRF 검증)",
      providersSaveBtn: "저장",
      providersTestBtn: "저장값 테스트",
      providersTesting: "테스트 중…",
      providersUseBotBtn: "선택한 봇에 사용",
      providersSetPrimaryBtn: "기본 라우트",
      providersRemoveBtn: "제거",
      providersSaving: "저장 중…",
      providersRemoving: "제거 중…",
      providersToastSaved: "프로바이더 설정 저장 완료: ",
      providersToastRemoved: "프로바이더 설정 제거 완료: ",
      providersToastSelected: "프로바이더/모델 선택 완료: ",
      providersToastTestOk: "프로바이더 정상: ",
      providersToastTestFail: "프로바이더 테스트 실패: ",
      providersKeyRequired: "API 키를 입력하거나 환경 변수 모드로 전환하세요.",
      providersVaultErrorTitle: "자격 증명 저장소 오류",
      providersVaultErrorHint: "~/.jeo-bot/credentials.json 파일을 복구하거나 교체한 뒤 새로고침을 누르세요. 아래 OAuth CLI 에이전트는 계속 사용할 수 있습니다.",
      providersVaultErrorBadge: "저장소 오류",
      agentsLoggedIn: "로그인됨",
      agentsSignedOut: "로그아웃됨",
      agentsNotInstalled: "미설치",
      agentsModelsCount: "모델",
      agentsDiscoveredTag: "탐색됨",
      agentsCatalogTag: "카탈로그",
      agentsLockedCount: "잠김",
      agentsOrcaReady: "Orca 브릿지",
      agentsOrcaOffline: "Orca 오프라인",
      agentsOrcaAccountLabel: "Orca 계정",
      agentsOrcaNote: "Orca 계정 선택은 Orca 실행에만 적용됩니다. 직접 CLI 실행은 CLI 로그인이 필요합니다.",
      agentsManagedAccountLabel: "JeoBts 관리 계정",
      agentsManagedNote: "직접 CLI 대화 및 코딩 실행에 즉시 적용됩니다.",
      agentsSwitchAccountBtn: "계정 전환",
      agentsSwitchingAccount: "전환 중…",
      agentsAddAccountHintLabel: "격리된 계정 추가 (CLI)",
      agentsSystemDefault: "시스템 기본값",
      agentsDirectCliBadge: "직접 CLI",
      agentsOrcaHostBadge: "Orca 호스트",
      agentsAccountSwitched: "관리 계정을 전환하고 모델 목록을 새로고침했습니다.",
      agentsDefaultModelLabel: "기본 모델",
      agentsSetDefault: "기본 지정",
      agentsUseNow: "선택한 봇에 사용",
      agentsApplyOrca: "적용",
      agentsLoginCmdLabel: "터미널 로그인 명령",
      agentsOrcaAddLabel: "Orca 계정 추가",
      agentsCopyBtn: "복사",
      agentsCopied: "클립보드에 복사했습니다.",
      agentsCopyFallback: "직접 복사하세요: ",
      agentsReadyProfiles: "사용 가능 프로필",
      agentsToastRefreshed: "에이전트 로그인 상태를 새로고침했습니다.",
      agentsToastSynced: "로그인된 에이전트를 router.json에 동기화했습니다.",
      agentsToastSelected: "에이전트 선택을 업데이트했습니다.",
      agentsNoModelsReady: "사용 가능한 모델이 아직 없습니다.",
      agentsSummaryAvailable: "모델 준비됨",
      roleSwitchAria: "입력기 실행 역할",
      roleChat: "대화",
      roleCoding: "코딩 에이전트",
      codingWorkspaceLabel: "워크스페이스",
      codingWorkspacePlaceholder: "/path/to/project",
      codingModeHint: "파일을 바꿀 수 있는 실행은 먼저 선택을 기다립니다: 실행, 계획만 보기, 취소.",
      codingComposerPlaceholder: "워크스페이스에서 실행할 코딩 작업을 입력하세요…",
      codingSend: "코드 실행",
      codingRunning: "전송 중…",
      codingPlanTitle: "코딩 에이전트 드라이런 계획",
      codingPlanClose: "닫기",
      codingPlanWorkspace: "워크스페이스",
      codingPlanRoute: "에이전트 / 모델",
      codingPlanThinking: "사고",
      codingPlanCmd: "명령 미리보기",
      codingPlanReceipt: "영수증 v2",
      codingNeedsConfirmToast: "승인 대기 코딩 작업 등록 #",
      codingDryRunToast: "드라이런 코딩 계획이 준비되었습니다.",
      codingWorkspaceRequired: "코딩 워크스페이스 경로를 먼저 입력하세요.",
      sessionArchivedReadOnly: "보관된 세션입니다. 메시지를 보내려면 복원하세요.",
      codingDoneToast: "코딩 작업이 완료되었습니다."
    }
  };

  const state = {
    lang: "en",
    themeMode: "light",
    resolvedTheme: "light",
    designMode: "framed",
    authenticated: false,
    csrfToken: "",
    isOwner: true,
    bots: [],
    activeBot: null,
    selectedBot: "",
    orch: null,
    backends: [],
    sessions: [],
    channels: [],
    rooms: [],
    ingressPaths: { slack: "/v1/channels/slack/events", discord: "/v1/channels/discord/interactions" },
    sessionsCount: 0,
    channelsCount: 0,
    roomsCount: 0,
    selectedSessionId: null,
    activeRoomDetail: null,
    roomDetailLoadingId: null,
    roomFetchSeq: 0,
    sessionFilter: "all",
    archivedSessions: [],
    archivedSessionsLoaded: false,
    channelCreateKind: "discord",
    editingChannelName: null,
    expandedChannelAudit: new Set(),
    channelPollDrafts: Object.create(null),
    channelDrafts: Object.create(null),
    sessionDrafts: Object.create(null),
    pendingConfirmKey: null,
    composerOptionsOpen: false,
    tasksById: new Map(),
    goneBots: new Set(),
    taskEventsById: new Map(),
    counts: { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 },
    router: { configured: false, strategy: "", default_profile: "", default_thinking: "", route_count: 0, routes: [] },
    agents: null,
    agentsBusy: false,
    apiProviders: [],
    providersBusy: false,
    providersVaultError: null,
    providerDrafts: Object.create(null),
    composerRole: "chat",
    lastCodingPlan: null,
    executor: { enabled: false, dry_run: false, in_flight: 0 },
    evolve: null,
    evolveFetchSeq: 0,
    evolveOwnerChecks: new Map(),
    evolveBusy: new Set(),
    expandedHashes: new Set(),
    pendingRollbackConfirmKey: null,
    jevModeBusy: false,
    thinkingLevels: DEFAULT_THINKING.slice(),
    profiles: DEFAULT_PROFILES.slice(),
    schemaVersion: 5,
    latestEventId: 0,
    activeView: "sessions",
    filter: "all",
    searchQuery: "",
    selectedTaskId: null,
    inspectorOpen: false,
    drawerOpen: false,
    replyParentId: null,
    parentCleared: false,
    parentClearedAfterId: 0,
    lastMaxChatCards: maxChatCards(),
    pendingConfirm: new Set(),
    pendingCancel: new Set(),
    notifiedConfirmIds: new Set(),
    composerBusy: false,
    pendingConfigPromise: Promise.resolve(),
    pendingConfigCount: 0,
    customPinnedOpen: false,
    sseSource: null,
    sseStatus: "disconnected",
    sseAttempt: 0,
    sseRetryTimer: null,
    sseWatchdogTimer: null,
    lastSseActivityAt: 0,
    sseForbidden: false,
    sseProbing: false,
    modeSelectSig: "",
    thinkingSelectSig: "",
    sessionsBarSig: "",
    formSigs: {
      botThinking: "",
      scThinking: "",
      scBot: "",
      ccBot: "",
      scChannel: "",
      scRoom: "",
      ccRoom: "",
      scMembers: "",
      rcMembers: ""
    },
    dirty: {
      sidebar: false,
      topbar: false,
      sessions: false,
      channels: false,
      chat: false,
      tasks: false,
      detail: false,
      jev: false,
      skills: false,
      ontology: false,
      cua: false,
      team: false,
      forceScrollThread: false
    },
    renderRafId: null,
    hasTasksSnapshot: false,
    orchFetchSeq: 0,
    orchInFlight: null,
    lastOrchAt: 0,
    providersFetchSeq: 0,
    providersInFlight: null,
    lastProvidersAt: 0,
    providersStale: false,
    archivedFetchSeq: 0,
    archivedInFlight: null,
    lastArchivedAt: 0,
    lastEvolveAt: 0,
    evolveInFlight: null,
    evolveInFlightBot: "",
    taskDetailFetchSeq: 0,
    lastRenderedDetailTaskId: null,
    isComposing: false,
    pressedTarget: null,
    providersRenderDeferred: false,
    searchComposing: false,
    searchTimer: null
  };

  function byId(id) {
    return document.getElementById(id);
  }

  const dom = {
    toastContainer: byId("toast-container"),
    appShell: byId("app-shell"),
    mainColumn: byId("main-column"),
    authOverlay: byId("auth-overlay"),
    authLogoSlot: byId("auth-logo-slot"),
    authTitle: byId("auth-title"),
    authSubtitle: byId("auth-subtitle"),
    authForm: byId("auth-form"),
    authTokenLabel: byId("auth-token-label"),
    authTokenInput: byId("auth-token-input"),
    authError: byId("auth-error"),
    authSubmitBtn: byId("auth-submit-btn"),
    sidebarBackdrop: byId("sidebar-backdrop"),
    navSidebar: byId("nav-sidebar"),
    brandLogoSlot: byId("brand-logo-slot"),
    executorBadge: byId("executor-badge"),
    sidebarCloseBtn: byId("sidebar-close-btn"),
    labelBotsGroup: byId("label-bots-group"),
    botsCountPill: byId("bots-count-pill"),
    botCreateToggle: byId("bot-create-toggle"),
    botCreateForm: byId("bot-create-form"),
    botCreateTitle: byId("bot-create-title"),
    botCreateCancelTop: byId("bot-create-cancel-top"),
    botCreateName: byId("bot-create-name"),
    botCreateSlug: byId("bot-create-slug"),
    botCreateDesc: byId("bot-create-desc"),
    botCreateAccessLabel: byId("bot-create-access-label"),
    botCreateAccess: byId("bot-create-access"),
    botCreateAccessHint: byId("bot-create-access-hint"),
    botCreateProvider: byId("bot-create-provider"),
    botCreateModel: byId("bot-create-model"),
    botCreateThinkingLabel: byId("bot-create-thinking-label"),
    botCreateThinking: byId("bot-create-thinking"),
    botCreateSubmit: byId("bot-create-submit"),
    botCreateCancel: byId("bot-create-cancel"),
    botSwitcher: byId("bot-switcher"),
    labelSessionsQuick: byId("label-sessions-quick"),
    sidebarSessionsCount: byId("sidebar-sessions-count"),
    sidebarSessionAdd: byId("sidebar-session-add"),
    sidebarSessionList: byId("sidebar-session-list"),
    navGroupOrchestratorLabel: byId("nav-group-orchestrator-label"),
    navGroupEvolveLabel: byId("nav-group-evolve-label"),
    navSessions: byId("nav-sessions"),
    navSessionsLabel: byId("nav-sessions-label"),
    navSessionsBadge: byId("nav-sessions-badge"),
    navChannels: byId("nav-channels"),
    navChannelsLabel: byId("nav-channels-label"),
    navChannelsBadge: byId("nav-channels-badge"),
    navChat: byId("nav-chat"),
    navChatLabel: byId("nav-chat-label"),
    navTasks: byId("nav-tasks"),
    navTasksLabel: byId("nav-tasks-label"),
    navTasksBadge: byId("nav-tasks-badge"),
    navJev: byId("nav-jev"),
    navJevLabel: byId("nav-jev-label"),
    navJevBadge: byId("nav-jev-badge"),
    navSkills: byId("nav-skills"),
    navSkillsLabel: byId("nav-skills-label"),
    navSkillsBadge: byId("nav-skills-badge"),
    navOntology: byId("nav-ontology"),
    navOntologyLabel: byId("nav-ontology-label"),
    navOntologyBadge: byId("nav-ontology-badge"),
    navCua: byId("nav-cua"),
    navCuaLabel: byId("nav-cua-label"),
    navCuaBadge: byId("nav-cua-badge"),
    navTeam: byId("nav-team"),
    sidebarBotSummary: byId("sidebar-bot-summary"),
    themeOptLight: byId("theme-opt-light"),
    themeOptDark: byId("theme-opt-dark"),
    themeOptSystem: byId("theme-opt-system"),
    designToggle: byId("design-toggle"),
    designToggleLabel: byId("design-toggle-label"),
    langToggle: byId("lang-toggle"),
    logoutBtn: byId("logout-btn"),
    logoutIcon: byId("logout-icon"),
    logoutLabel: byId("logout-label"),
    mobileMenuBtn: byId("mobile-menu-btn"),
    topbarTitle: byId("topbar-title"),
    topbarBotPill: byId("topbar-bot-pill"),
    needsYouBtn: byId("needs-you-btn"),
    needsYouLabel: byId("needs-you-label"),
    needsYouCount: byId("needs-you-count"),
    sseBadge: byId("sse-badge"),
    sseBadgeText: byId("sse-badge-text"),
    globalRefreshBtn: byId("global-refresh-btn"),
    globalRefreshIcon: byId("global-refresh-icon"),
    globalRefreshLabel: byId("global-refresh-label"),
    viewSessions: byId("view-sessions"),
    sessionsViewTitle: byId("sessions-view-title"),
    sessionsViewSubtitle: byId("sessions-view-subtitle"),
    sessionCreateToggle: byId("session-create-toggle"),
    startSteps: byId("start-steps"),
    sessionsKpiBar: byId("sessions-kpi-bar"),
    sessionCreateCard: byId("session-create-card"),
    sessionCreateTitle: byId("session-create-title"),
    sessionCreateClose: byId("session-create-close"),
    sessionCreateForm: byId("session-create-form"),
    scTitleLabel: byId("sc-title-label"),
    scTitle: byId("sc-title"),
    scKindLabel: byId("sc-kind-label"),
    scKind: byId("sc-kind"),
    scBotWrap: byId("sc-bot-wrap"),
    scBotLabel: byId("sc-bot-label"),
    scBot: byId("sc-bot"),
    scChannelWrap: byId("sc-channel-wrap"),
    scChannelLabel: byId("sc-channel-label"),
    scChannel: byId("sc-channel"),
    scThreadWrap: byId("sc-thread-wrap"),
    scThreadLabel: byId("sc-thread-label"),
    scThread: byId("sc-thread"),
    scModeLabel: byId("sc-mode-label"),
    scMode: byId("sc-mode"),
    scThinkingLabel: byId("sc-thinking-label"),
    scThinking: byId("sc-thinking"),
    scWorkspaceWrap: byId("sc-workspace-wrap"),
    scWorkspaceLabel: byId("sc-workspace-label"),
    scWorkspace: byId("sc-workspace"),
    scRoomConfig: byId("sc-room-config"),
    scRoomSelectLabel: byId("sc-room-select-label"),
    scRoomSelect: byId("sc-room-select"),
    scNewRoomFields: byId("sc-new-room-fields"),
    scMembersLabel: byId("sc-members-label"),
    scMembersChecks: byId("sc-members-checks"),
    scMaxHopsLabel: byId("sc-max-hops-label"),
    scMaxHops: byId("sc-max-hops"),
    scMaxTurnsLabel: byId("sc-max-turns-label"),
    scMaxTurns: byId("sc-max-turns"),
    sessionCreateSubmit: byId("session-create-submit"),
    sessionCreateCancel: byId("session-create-cancel"),
    sessionsFilterBar: byId("sessions-filter-bar"),
    sessionsGrid: byId("sessions-grid"),
    fleetBotsTitle: byId("fleet-bots-title"),
    fleetBotsSubtitle: byId("fleet-bots-subtitle"),
    fleetBotAddBtn: byId("fleet-bot-add-btn"),
    fleetBotsGrid: byId("fleet-bots-grid"),
    fleetRoomsTitle: byId("fleet-rooms-title"),
    fleetRoomsSubtitle: byId("fleet-rooms-subtitle"),
    roomCreateToggle: byId("room-create-toggle"),
    roomCreateCard: byId("room-create-card"),
    roomCreateTitle: byId("room-create-title"),
    roomCreateClose: byId("room-create-close"),
    roomCreateForm: byId("room-create-form"),
    rcNameLabel: byId("rc-name-label"),
    rcName: byId("rc-name"),
    rcMaxHopsLabel: byId("rc-max-hops-label"),
    rcMaxHops: byId("rc-max-hops"),
    rcMaxTurnsLabel: byId("rc-max-turns-label"),
    rcMaxTurns: byId("rc-max-turns"),
    rcMembersLabel: byId("rc-members-label"),
    rcMembersChecks: byId("rc-members-checks"),
    roomCreateSubmit: byId("room-create-submit"),
    roomCreateCancel: byId("room-create-cancel"),
    fleetRoomsGrid: byId("fleet-rooms-grid"),
    viewChannels: byId("view-channels"),
    channelsViewTitle: byId("channels-view-title"),
    channelsViewSubtitle: byId("channels-view-subtitle"),
    channelCreateToggle: byId("channel-create-toggle"),
    ingressBanner: byId("ingress-banner"),
    channelCreateCard: byId("channel-create-card"),
    channelCreateTitle: byId("channel-create-title"),
    channelCreateClose: byId("channel-create-close"),
    ccKindDiscord: byId("cc-kind-discord"),
    ccKindSlack: byId("cc-kind-slack"),
    ccSecurityNote: byId("cc-security-note"),
    channelCreateForm: byId("channel-create-form"),
    ccNameLabel: byId("cc-name-label"),
    ccName: byId("cc-name"),
    ccBotLabel: byId("cc-bot-label"),
    ccBot: byId("cc-bot"),
    ccRoomLabel: byId("cc-room-label"),
    ccRoom: byId("cc-room"),
    ccChannelIdLabel: byId("cc-channel-id-label"),
    ccChannelId: byId("cc-channel-id"),
    ccWebhookEnvLabel: byId("cc-webhook-env-label"),
    ccWebhookEnv: byId("cc-webhook-env"),
    ccTokenEnvLabel: byId("cc-token-env-label"),
    ccTokenEnv: byId("cc-token-env"),
    ccPubkeyWrap: byId("cc-pubkey-wrap"),
    ccPubkeyEnvLabel: byId("cc-pubkey-env-label"),
    ccPubkeyEnv: byId("cc-pubkey-env"),
    ccSigningWrap: byId("cc-signing-wrap"),
    ccSigningEnvLabel: byId("cc-signing-env-label"),
    ccSigningEnv: byId("cc-signing-env"),
    ccAllowedChannelsLabel: byId("cc-allowed-channels-label"),
    ccAllowedChannels: byId("cc-allowed-channels"),
    ccAllowedUsersLabel: byId("cc-allowed-users-label"),
    ccAllowedUsers: byId("cc-allowed-users"),
    ccRequireMention: byId("cc-require-mention"),
    ccRequireMentionLabel: byId("cc-require-mention-label"),
    channelCreateSubmit: byId("channel-create-submit"),
    channelCreateCancel: byId("channel-create-cancel"),
    channelsGrid: byId("channels-grid"),
    viewChat: byId("view-chat"),
    chatSessionKindPill: byId("chat-session-kind-pill"),
    chatSessionSelect: byId("chat-session-select"),
    chatNewSessionBtn: byId("chat-new-session-btn"),
    roomStatusBar: byId("room-status-bar"),
    chatConfirmBanner: byId("chat-confirm-banner"),
    threadScroll: byId("thread-scroll"),
    threadHeaderMeta: byId("thread-header-meta"),
    threadList: byId("thread-list"),
    composerForm: byId("composer-form"),
    codingPlanCard: byId("coding-plan-card"),
    composerRoleSwitch: byId("composer-role-switch"),
    roleChatBtn: byId("role-chat-btn"),
    roleCodingBtn: byId("role-coding-btn"),
    composerOptionsToggle: byId("composer-options-toggle"),
    composerOptionsPanel: byId("composer-options-panel"),
    roomMentionChips: byId("room-mention-chips"),
    codingWorkspaceBar: byId("coding-workspace-bar"),
    labelCodingWorkspace: byId("label-coding-workspace"),
    codingWorkspaceInput: byId("coding-workspace-input"),
    codingModeHint: byId("coding-mode-hint"),
    composerParentBar: byId("composer-parent-bar"),
    composerParentLabel: byId("composer-parent-label"),
    composerParentClear: byId("composer-parent-clear"),
    promptInput: byId("prompt-input"),
    composerSelectors: byId("composer-selectors"),
    labelModeSelect: byId("label-mode-select"),
    modeSelect: byId("mode-select"),
    customPinnedWrap: byId("custom-pinned-wrap"),
    customPinnedInput: byId("custom-pinned-input"),
    customPinnedApply: byId("custom-pinned-apply"),
    customPinnedCancel: byId("custom-pinned-cancel"),
    labelThinkingSelect: byId("label-thinking-select"),
    thinkingSelect: byId("thinking-select"),
    dryRunWrap: byId("dry-run-wrap"),
    dryRunCheckbox: byId("dry-run-checkbox"),
    dryRunLabel: byId("dry-run-label"),
    requireConfirmWrap: byId("require-confirm-wrap"),
    requireConfirmCheckbox: byId("require-confirm-checkbox"),
    requireConfirmLabel: byId("require-confirm-label"),
    composerHint: byId("composer-hint"),
    resetChatBtn: byId("reset-chat-btn"),
    sendBtn: byId("send-btn"),
    viewTasks: byId("view-tasks"),
    tasksViewTitle: byId("tasks-view-title"),
    tasksViewSubtitle: byId("tasks-view-subtitle"),
    taskSearchInput: byId("task-search-input"),
    taskTotalPill: byId("task-total-pill"),
    tasksKpiBar: byId("tasks-kpi-bar"),
    tasksConfirmSection: byId("tasks-confirm-section"),
    confirmSectionTitle: byId("confirm-section-title"),
    confirmSectionCount: byId("confirm-section-count"),
    tasksConfirmList: byId("tasks-confirm-list"),
    taskList: byId("task-list"),
    viewJev: byId("view-jev"),
    jevViewTitle: byId("jev-view-title"),
    jevViewSubtitle: byId("jev-view-subtitle"),
    jevModeBadge: byId("jev-mode-badge"),
    agentsRouterSection: byId("agents-router-section"),
    jevContent: byId("jev-content"),
    viewSkills: byId("view-skills"),
    skillsViewTitle: byId("skills-view-title"),
    skillsViewSubtitle: byId("skills-view-subtitle"),
    skillsBotPill: byId("skills-bot-pill"),
    skillsKpiBar: byId("skills-kpi-bar"),
    skillsContent: byId("skills-content"),
    viewOntology: byId("view-ontology"),
    ontologyViewTitle: byId("ontology-view-title"),
    ontologyViewSubtitle: byId("ontology-view-subtitle"),
    ontologyBotPill: byId("ontology-bot-pill"),
    ontologyDriftBanner: byId("ontology-drift-banner"),
    ontologyContent: byId("ontology-content"),
    viewCua: byId("view-cua"),
    cuaViewTitle: byId("cua-view-title"),
    cuaViewSubtitle: byId("cua-view-subtitle"),
    cuaStatusBadge: byId("cua-status-badge"),
    cuaContent: byId("cua-content"),
    viewTeam: byId("view-team"),
    mobNavSessions: byId("mob-nav-sessions"),
    mobNavChannels: byId("mob-nav-channels"),
    mobNavChat: byId("mob-nav-chat"),
    mobNavTasks: byId("mob-nav-tasks"),
    mobNavMore: byId("mob-nav-more"),
    mobNavSessionsLabel: byId("mob-nav-sessions-label"),
    mobNavChannelsLabel: byId("mob-nav-channels-label"),
    mobNavChatLabel: byId("mob-nav-chat-label"),
    mobNavTasksLabel: byId("mob-nav-tasks-label"),
    mobNavMoreLabel: byId("mob-nav-more-label"),
    mobTasksBadge: byId("mob-tasks-badge"),
    inspectorBackdrop: byId("inspector-backdrop"),
    inspectorDrawer: byId("inspector-drawer"),
    inspectorTitle: byId("inspector-title"),
    inspectorHeaderId: byId("inspector-header-id"),
    inspectorCloseBtn: byId("inspector-close-btn"),
    inspectorScroll: byId("inspector-scroll"),
    detailEmpty: byId("detail-empty"),
    detailContent: byId("detail-content")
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
    if (!node) return;
    while (node.firstChild) {
      node.removeChild(node.firstChild);
    }
  }

  // Signature each keyed node was last built from.
  const renderedSigs = new WeakMap();

  // Remember which `data-action` control holds focus so a rebuild of `container` can hand it back.
  function captureActionFocus(container) {
    const active = document.activeElement;
    const action = active && container.contains(active) ? active.getAttribute("data-action") : null;
    return function () {
      if (!action || container.contains(document.activeElement)) return;
      const nodes = container.querySelectorAll("[data-action]");
      for (let i = 0; i < nodes.length; i += 1) {
        if (nodes[i].getAttribute("data-action") !== action) continue;
        // A disabled control cannot take focus, so keep it on the card until the control is back.
        const target = nodes[i].disabled ? nodes[i].closest("[tabindex='-1'][data-action]") : nodes[i];
        if (target) target.focus({ preventScroll: true });
        return;
      }
    };
  }

  // A card must not be replaced while the user edits a field in it, is pressing a control in it,
  // or waits for a request it started.
  function isCardHeld(card) {
    const active = document.activeElement;
    if (active && card.contains(active) && isEditableElement(active)) return true;
    if (state.pressedTarget && card.contains(state.pressedTarget)) return true;
    return card.hasAttribute("data-busy");
  }

  // Make `container` show `items` in order. A child whose signature did not change keeps its node, so
  // focus survives and an aria-live region announces only what is new.
  function reconcileChildren(container, items, keyOf, sigOf, build) {
    const restoreFocus = captureActionFocus(container);
    const keys = items.map(keyOf);
    const wanted = new Set(keys);
    const existing = new Map();
    Array.prototype.slice.call(container.childNodes).forEach(function (node) {
      const key = node.getAttribute ? node.getAttribute("data-node-key") : null;
      if (key !== null && wanted.has(key)) existing.set(key, node);
      else container.removeChild(node);
    });
    for (let i = 0; i < items.length; i += 1) {
      const sig = sigOf(items[i]);
      const prev = existing.get(keys[i]) || null;
      let node = prev;
      if (!prev || renderedSigs.get(prev) !== sig) {
        node = build(items[i]);
        node.setAttribute("data-node-key", keys[i]);
        renderedSigs.set(node, sig);
        if (prev) container.replaceChild(node, prev);
      }
      if (container.childNodes[i] !== node) container.insertBefore(node, container.childNodes[i] || null);
    }
    restoreFocus();
  }

  function svgEl(tag, attrs) {
    const node = document.createElementNS(SVG_NS, tag);
    const keys = Object.keys(attrs || {});
    for (let i = 0; i < keys.length; i += 1) {
      node.setAttribute(keys[i], String(attrs[keys[i]]));
    }
    return node;
  }

  function makeSvgIcon(name, sizeClass) {
    const svg = svgEl("svg", {
      viewBox: "0 0 24 24",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": "1.9",
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true"
    });
    svg.setAttribute("class", sizeClass ? "svg-icon " + sizeClass : "svg-icon");
    if (name === "sessions") {
      svg.appendChild(svgEl("rect", { x: "3", y: "3", width: "7", height: "7", rx: "1.5" }));
      svg.appendChild(svgEl("rect", { x: "14", y: "3", width: "7", height: "7", rx: "1.5" }));
      svg.appendChild(svgEl("rect", { x: "3", y: "14", width: "7", height: "7", rx: "1.5" }));
      svg.appendChild(svgEl("rect", { x: "14", y: "14", width: "7", height: "7", rx: "1.5" }));
    } else if (name === "channels") {
      svg.appendChild(svgEl("path", { d: "M4 9h16M4 15h16M10 3L8 21M16 3l-2 18" }));
    } else if (name === "chat") {
      svg.appendChild(svgEl("path", { d: "M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" }));
    } else if (name === "tasks") {
      svg.appendChild(svgEl("rect", { x: "3", y: "4", width: "18", height: "16", rx: "2" }));
      svg.appendChild(svgEl("path", { d: "M8 9h8M8 13h5M8 17h3" }));
    } else if (name === "skills") {
      svg.appendChild(svgEl("path", { d: "M12 2l2.4 7.4L22 12l-7.6 2.6L12 22l-2.4-7.4L2 12l7.6-2.6z" }));
    } else if (name === "ontology") {
      svg.appendChild(svgEl("circle", { cx: "6", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "18", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "12", cy: "18", r: "3" }));
      svg.appendChild(svgEl("path", { d: "M8.8 7.4L10.8 15.2M15.2 7.4L13.2 15.2M9 6h6" }));
    } else if (name === "jev") {
      svg.appendChild(svgEl("path", { d: "M13 2L3 14h8l-1 8 10-12h-8z" }));
    } else if (name === "cua") {
      svg.appendChild(svgEl("path", { d: "M12 2l8 4v6c0 5-3.4 9.7-8 10-4.6-.3-8-5-8-10V6l8-4z" }));
      svg.appendChild(svgEl("path", { d: "M9 12l2 2 4-4" }));
    } else if (name === "team") {
      svg.appendChild(svgEl("circle", { cx: "12", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "5", cy: "17", r: "2.5" }));
      svg.appendChild(svgEl("circle", { cx: "19", cy: "17", r: "2.5" }));
      svg.appendChild(svgEl("path", { d: "M10.4 8.6L6.4 14.8M13.6 8.6l4 6.2M7.5 17h9" }));
    } else if (name === "more") {
      svg.appendChild(svgEl("circle", { cx: "5", cy: "12", r: "1.5" }));
      svg.appendChild(svgEl("circle", { cx: "12", cy: "12", r: "1.5" }));
      svg.appendChild(svgEl("circle", { cx: "19", cy: "12", r: "1.5" }));
    } else if (name === "logout") {
      svg.appendChild(svgEl("path", { d: "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" }));
      svg.appendChild(svgEl("path", { d: "M16 17l5-5-5-5M21 12H9" }));
    } else if (name === "menu") {
      svg.appendChild(svgEl("path", { d: "M4 6h16M4 12h16M4 18h16" }));
    } else if (name === "close") {
      svg.appendChild(svgEl("path", { d: "M18 6L6 18M6 6l12 12" }));
    } else if (name === "check") {
      svg.appendChild(svgEl("path", { d: "M5 12.5l4.5 4.5L19 7.5" }));
    } else if (name === "refresh") {
      svg.appendChild(svgEl("path", { d: "M21 12a9 9 0 1 1-2.64-6.36" }));
      svg.appendChild(svgEl("path", { d: "M21 3v6h-6" }));
    } else if (name === "shield") {
      svg.appendChild(svgEl("path", { d: "M12 2l8 4v6c0 5-3.4 9.7-8 10-4.6-.3-8-5-8-10V6l8-4z" }));
    }
    return svg;
  }

  function makeBrandIcon() {
    const img = el("img", "brand-icon");
    img.src = "/assets/icon.png";
    img.alt = "";
    return img;
  }

  function mountStaticIcons() {
    clearNode(dom.authLogoSlot);
    dom.authLogoSlot.appendChild(makeBrandIcon());
    clearNode(dom.brandLogoSlot);
    dom.brandLogoSlot.appendChild(makeBrandIcon());
    clearNode(dom.sidebarCloseBtn);
    dom.sidebarCloseBtn.appendChild(makeSvgIcon("close", ""));
    clearNode(dom.mobileMenuBtn);
    dom.mobileMenuBtn.appendChild(makeSvgIcon("menu", ""));
    clearNode(dom.inspectorCloseBtn);
    dom.inspectorCloseBtn.appendChild(makeSvgIcon("close", ""));
    clearNode(dom.globalRefreshIcon);
    dom.globalRefreshIcon.appendChild(makeSvgIcon("refresh", "is-sm"));
    clearNode(dom.logoutIcon);
    dom.logoutIcon.appendChild(makeSvgIcon("logout", "is-sm"));

    const iconSlots = document.querySelectorAll(".nav-item-icon[data-icon]");
    for (let i = 0; i < iconSlots.length; i += 1) {
      const slot = iconSlots[i];
      clearNode(slot);
      slot.appendChild(makeSvgIcon(slot.getAttribute("data-icon"), ""));
    }
    const mobSlots = document.querySelectorAll(".mob-nav-icon[data-mob-icon]");
    for (let i = 0; i < mobSlots.length; i += 1) {
      const slot = mobSlots[i];
      clearNode(slot);
      slot.appendChild(makeSvgIcon(slot.getAttribute("data-mob-icon"), ""));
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

  function parseCsv(val) {
    return safeStr(val)
      .split(",")
      .map(function (s) { return s.trim(); })
      .filter(Boolean);
  }

  function toCsv(val) {
    if (Array.isArray(val)) {
      return val.map(safeStr).filter(Boolean).join(", ");
    }
    return safeStr(val);
  }

  function shortHash(raw) {
    const s = safeStr(raw).trim();
    if (s.length <= 16) return s;
    return s.slice(0, 8) + "…" + s.slice(-6);
  }

  function makeHashPill(rawHash, labelPrefix) {
    const full = safeStr(rawHash).trim();
    const wrap = el("div", "hash-row");
    if (labelPrefix) {
      wrap.appendChild(el("span", "hash-label", labelPrefix));
    }
    const expanded = state.expandedHashes.has(full);
    const btn = el("button", "hash-pill" + (expanded ? " is-expanded" : ""), expanded ? full : shortHash(full));
    btn.type = "button";
    btn.setAttribute("title", full + " — " + t("evolveHashExpand"));
    btn.addEventListener("click", function () {
      if (state.expandedHashes.has(full)) state.expandedHashes.delete(full);
      else state.expandedHashes.add(full);
      scheduleRender({ jev: true, skills: true, ontology: true, cua: true });
    });
    wrap.appendChild(btn);
    return wrap;
  }

  function makeMeter(value, maxVal, toneClass, ariaLabel) {
    const bar = document.createElement("progress");
    bar.className = "meter" + (toneClass ? " " + toneClass : "");
    const maxNum = Number(maxVal || 100);
    bar.setAttribute("max", String(maxNum));
    const clamped = Math.max(0, Math.min(maxNum, Number(value || 0)));
    bar.setAttribute("value", String(clamped));
    if (ariaLabel) bar.setAttribute("aria-label", ariaLabel);
    bar.value = clamped;
    return bar;
  }

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (n >= 1024 * 1024) return (n / (1024 * 1024)).toFixed(2) + " MiB";
    if (n >= 1024) return (n / 1024).toFixed(1) + " KiB";
    return n + " B";
  }

  function formatLatency(ms) {
    if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) return "";
    if (ms >= 1000) return (ms / 1000).toFixed(ms >= 10000 ? 1 : 2) + "s";
    return Math.round(ms) + "ms";
  }

  function formatTimestamp(raw, compact) {
    if (raw === null || raw === undefined || raw === "") return "—";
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
    if (!date || Number.isNaN(date.getTime())) return safeStr(raw);
    const pad = function (n) { return n < 10 ? "0" + n : String(n); };
    const time = pad(date.getHours()) + ":" + pad(date.getMinutes()) + ":" + pad(date.getSeconds());
    if (compact) return time;
    return date.getFullYear() + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate()) + " " + time;
  }

  function botColorIndex(slug) {
    const s = safeStr(slug);
    let h = 0;
    for (let i = 0; i < s.length; i += 1) {
      h = (h * 31 + s.charCodeAt(i)) % 5;
    }
    return Math.abs(h);
  }

  function botMonogram(botOrSlug) {
    const src = typeof botOrSlug === "string"
      ? botOrSlug
      : safeStr((botOrSlug && (botOrSlug.name || botOrSlug.slug)) || "");
    // Whole characters: half of an emoji is not one.
    const chars = Array.from(src.normalize("NFC").trim());
    const words = chars.map(function (c) { return /[\p{L}\p{N}]/u.test(c) ? c : (/[\s_-]/.test(c) ? " " : ""); }).join("").split(" ").filter(Boolean);
    if (words.length === 0) return chars[0] || "JB";
    const first = Array.from(words[0]);
    return (first[0] + (words.length >= 2 ? Array.from(words[1])[0] : (first[1] || ""))).toUpperCase();
  }

  function kindLabel(kind) {
    if (kind === "discord") return t("kindDiscord");
    if (kind === "slack") return t("kindSlack");
    if (kind === "room") return t("kindRoom");
    return t("kindDirect");
  }

  function makeKindBadge(kind) {
    const k = ["direct", "discord", "slack", "room"].indexOf(kind) >= 0 ? kind : "direct";
    return el("span", "kind-badge is-" + k, kindLabel(k));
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
    const safeState = safeStr(taskState).replace(/[^a-z0-9_]/gi, "") || "queued";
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
    while (dom.toastContainer.children.length >= MAX_VISIBLE_TOASTS) {
      dom.toastContainer.removeChild(dom.toastContainer.firstChild);
    }
    const toast = el("div", "toast" + (kind ? " is-" + kind : ""), message);
    toast.setAttribute("role", kind === "error" ? "alert" : "status");
    const dismiss = function () {
      if (toast.parentNode) toast.parentNode.removeChild(toast);
    };
    toast.addEventListener("click", dismiss);
    dom.toastContainer.appendChild(toast);
    window.setTimeout(dismiss, TOAST_TTL_MS);
  }

  function copyText(text) {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(text).then(
        function () { showToast(t("agentsCopied"), "success"); },
        function () { showToast(t("agentsCopyFallback") + text, "warn"); }
      );
    } else {
      showToast(t("agentsCopyFallback") + text, "warn");
    }
  }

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

  // The open session whose own mode, thinking and workspace the composer shows and edits.
  function getComposerSession() {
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

  // Refetch the room Chat shows now, which may no longer be the one an earlier request was for.
  function reloadActiveRoom() {
    const s = getActiveSession();
    const rid = (s && s.kind === "room" && s.room_id) || (!s && state.activeRoomDetail && state.activeRoomDetail.room && state.activeRoomDetail.room.id);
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

  /* Theme (3-way: light | dark | system) & Design Mode (2-way: framed | compact) */
  function resolveTheme(mode) {
    if (mode === "dark") return "dark";
    if (mode === "light") return "light";
    const prefersDark = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches;
    return prefersDark ? "dark" : "light";
  }

  function applyThemeMode(mode, persist) {
    const next = (mode === "dark" || mode === "system") ? mode : "light";
    state.themeMode = next;
    state.resolvedTheme = resolveTheme(next);
    document.documentElement.setAttribute("data-theme", state.resolvedTheme);
    byId("meta-theme-color").setAttribute("content", state.resolvedTheme === "dark" ? "#171717" : "#ffffff");
    if (persist) safeStorageSet(STORAGE_THEME_KEY, next);
    const buttons = [
      [dom.themeOptLight, "light"],
      [dom.themeOptDark, "dark"],
      [dom.themeOptSystem, "system"]
    ];
    for (let i = 0; i < buttons.length; i += 1) {
      const active = buttons[i][1] === next;
      buttons[i][0].classList.toggle("is-active", active);
      buttons[i][0].setAttribute("aria-pressed", active ? "true" : "false");
    }
  }

  function initTheme() {
    const saved = safeStorageGet(STORAGE_THEME_KEY);
    if (saved === "light" || saved === "dark" || saved === "system") {
      applyThemeMode(saved, false);
    } else {
      applyThemeMode("light", false);
    }
    if (window.matchMedia) {
      const mq = window.matchMedia("(prefers-color-scheme: dark)");
      const handler = function () {
        if (state.themeMode === "system") {
          applyThemeMode("system", false);
        }
      };
      if (typeof mq.addEventListener === "function") mq.addEventListener("change", handler);
    }
  }

  function applyDesignMode(mode, persist) {
    const next = mode === "compact" ? "compact" : "framed";
    state.designMode = next;
    document.documentElement.setAttribute("data-design", next);
    if (persist) safeStorageSet(STORAGE_DESIGN_KEY, next);
    dom.designToggleLabel.textContent = next === "compact" ? t("designCompact") : t("designFramed");
  }

  function initDesignMode() {
    const saved = safeStorageGet(STORAGE_DESIGN_KEY);
    applyDesignMode(saved === "compact" ? "compact" : "framed", false);
  }

  function initLang() {
    const saved = safeStorageGet(STORAGE_LANG_KEY);
    const own = String(window.navigator.language || "").toLowerCase().indexOf("ko") === 0 ? "ko" : "en";
    state.lang = saved === "ko" || saved === "en" ? saved : own;
    applyStaticI18n();
  }

  function viewTitleKey(view) {
    if (view === "channels") return "navChannels";
    if (view === "chat") return "navChat";
    if (view === "tasks") return "navTasks";
    if (view === "jev") return "navJev";
    if (view === "skills") return "navSkills";
    if (view === "ontology") return "navOntology";
    if (view === "cua") return "navCua";
    if (view === "team") return "navTeam";
    return "navSessions";
  }

  /* Names for screen readers in the markup: element id and text. */
  const ARIA_LABELS = [
    ["nav-sidebar", "ariaMainNav"], ["sidebar-close-btn", "closeNav"], ["bot-create-cancel-top", "cancel"],
    ["bot-switcher", "ariaPickBot"], ["sidebar-session-add", "ariaNewSession"], ["feature-nav", "ariaPages"],
    ["sidebar-bot-summary", "ariaBotSummary"], ["theme-segmented", "ariaTheme"], ["design-toggle", "ariaDensity"],
    ["lang-toggle", "ariaLang"], ["logout-btn", "signOut"], ["mobile-menu-btn", "openNav"],
    ["topbar-bot-pill", "ariaSwitchBot"], ["global-refresh-btn", "refresh"], ["sessions-filter-bar", "ariaSessionFilter"],
    ["cc-kind-tabs", "ariaChannelKind"], ["chat-session-select", "ariaOpenChat"], ["composer-role-switch", "roleSwitchAria"],
    ["composer-parent-clear", "parentClearAria"], ["mode-select", "ariaMode"], ["custom-pinned-input", "ariaCustomPinned"],
    ["thinking-select", "ariaThinking"], ["tasks-kpi-bar", "ariaTaskFilter"], ["tasks-confirm-section", "needsConfirmTitle"],
    ["mobile-bottom-nav", "ariaMobileNav"], ["mob-nav-more", "ariaMoreNav"], ["inspector-drawer", "inspectorTitle"],
    ["inspector-close-btn", "closeInspector"]
  ];

  function applyAriaLabels() {
    ARIA_LABELS.forEach(function (item) { byId(item[0]).setAttribute("aria-label", t(item[1])); });
    byId("chat-session-select-label").textContent = t("ariaOpenChat");
    byId("prompt-input-label").textContent = t("secPrompt");
    byId("task-search-label").textContent = t("ariaSearchTasks");
    ["sessions", "channels", "chat", "tasks", "team", "jev", "skills", "ontology", "cua"].forEach(function (view) {
      const btn = byId("nav-" + view);
      btn.setAttribute("title", t(viewTitleKey(view)) + " (" + btn.getAttribute("aria-keyshortcuts") + ")");
    });
  }

  function applyStaticI18n() {
    document.documentElement.lang = state.lang;
    document.title = t("title");
    applyAriaLabels();
    applyPairingScreen();
    renderHosting();
    dom.authTokenLabel.textContent = t("authTokenLabel");
    dom.authTokenInput.setAttribute("placeholder", t("authTokenPlaceholder"));
    dom.authSubmitBtn.textContent = t("authSubmit");
    dom.labelBotsGroup.textContent = t("groupBots");
    dom.botCreateToggle.textContent = t("botAddBtn");
    dom.botCreateTitle.textContent = t("botCreateTitle");
    dom.botCreateName.setAttribute("placeholder", t("botNamePlaceholder"));
    dom.botCreateSlug.setAttribute("placeholder", t("botSlugPlaceholder"));
    dom.botCreateDesc.setAttribute("placeholder", t("botDescPlaceholder"));
    dom.botCreateAccessLabel.textContent = t("botAccessLabel");
    dom.botCreateAccessHint.textContent = t("botAccessHint");
    dom.botCreateProvider.setAttribute("placeholder", t("botProviderPlaceholder"));
    dom.botCreateModel.setAttribute("placeholder", t("botModelPlaceholder"));
    dom.botCreateThinkingLabel.textContent = t("labelThinking");
    dom.botCreateSubmit.textContent = t("botCreateSubmit");
    dom.botCreateCancel.textContent = t("cancel");
    dom.labelSessionsQuick.textContent = t("groupActiveSessions");
    dom.navGroupOrchestratorLabel.textContent = t("groupOrchestrator");
    dom.navGroupEvolveLabel.textContent = t("groupEvolve");
    dom.navSessionsLabel.textContent = t("navSessions");
    dom.navChannelsLabel.textContent = t("navChannels");
    dom.navChatLabel.textContent = t("navChat");
    dom.navTasksLabel.textContent = t("navTasks");
    dom.navJevLabel.textContent = t("navJev");
    dom.navSkillsLabel.textContent = t("navSkills");
    dom.navOntologyLabel.textContent = t("navOntology");
    dom.navCuaLabel.textContent = t("navCua");
    dom.mobNavSessionsLabel.textContent = t("mobSessions");
    dom.mobNavChannelsLabel.textContent = t("mobChannels");
    dom.mobNavChatLabel.textContent = t("mobChat");
    dom.mobNavTasksLabel.textContent = t("mobTasks");
    dom.mobNavMoreLabel.textContent = t("mobMore");
    dom.themeOptLight.textContent = t("themeLight");
    dom.themeOptDark.textContent = t("themeDark");
    dom.themeOptSystem.textContent = t("themeAuto");
    dom.designToggleLabel.textContent = state.designMode === "compact" ? t("designCompact") : t("designFramed");
    dom.langToggle.textContent = t("langToggle");
    dom.logoutLabel.textContent = t("signOut");
    dom.inspectorTitle.textContent = t("inspectorTitle");
    dom.detailEmpty.textContent = t("detailEmpty");
    dom.needsYouLabel.textContent = t("needsYou");
    dom.globalRefreshLabel.textContent = t("refresh");
    dom.sessionsViewTitle.textContent = t("navSessions");
    dom.sessionsViewSubtitle.textContent = t("viewSessionsSubtitle");
    dom.sessionCreateToggle.textContent = t("newSessionBtn");
    dom.sessionCreateTitle.textContent = t("createSessionTitle");
    dom.sessionCreateClose.textContent = t("cancel");
    dom.scTitleLabel.textContent = t("scTitle");
    dom.scKindLabel.textContent = t("scKind");
    byId("sc-kind-direct").textContent = t("scKind_direct");
    byId("sc-kind-room").textContent = t("scKind_room");
    dom.scBotLabel.textContent = t("scBot");
    dom.scChannelLabel.textContent = t("scChannel");
    dom.scThreadLabel.textContent = t("scThread");
    dom.scModeLabel.textContent = t("scMode");
    dom.scThinkingLabel.textContent = t("scThinking");
    dom.scWorkspaceLabel.textContent = t("scWorkspace");
    dom.scRoomSelectLabel.textContent = t("scRoom");
    dom.scMembersLabel.textContent = t("scMembers");
    dom.scMaxHopsLabel.textContent = t("scMaxHops");
    dom.scMaxTurnsLabel.textContent = t("scMaxTurns");
    dom.sessionCreateSubmit.textContent = t("createSessionSubmit");
    dom.sessionCreateCancel.textContent = t("cancel");
    dom.fleetBotsTitle.textContent = t("fleetBotsTitle");
    dom.fleetBotsSubtitle.textContent = t("fleetBotsSubtitle");
    dom.fleetBotAddBtn.textContent = t("botAddBtn");
    dom.fleetRoomsTitle.textContent = t("fleetRoomsTitle");
    dom.fleetRoomsSubtitle.textContent = t("fleetRoomsSubtitle");
    dom.roomCreateToggle.textContent = t("roomCreateBtn");
    dom.roomCreateTitle.textContent = t("roomCreateTitle");
    dom.roomCreateClose.textContent = t("cancel");
    dom.rcNameLabel.textContent = t("rcName");
    dom.rcMaxHopsLabel.textContent = t("scMaxHops");
    dom.rcMaxTurnsLabel.textContent = t("scMaxTurns");
    dom.rcMembersLabel.textContent = t("rcMembers");
    dom.roomCreateSubmit.textContent = t("roomCreateSubmit");
    dom.roomCreateCancel.textContent = t("cancel");
    dom.channelsViewTitle.textContent = t("navChannels");
    dom.channelsViewSubtitle.textContent = t("viewChannelsSubtitle");
    dom.channelCreateToggle.textContent = t("connectChannelBtn");
    dom.channelCreateClose.textContent = t("cancel");
    dom.ccSecurityNote.textContent = t("channelSecurityNote");
    dom.ccNameLabel.textContent = t("ccName");
    dom.ccBotLabel.textContent = t("ccBot");
    dom.ccRoomLabel.textContent = t("ccRoom");
    dom.ccChannelIdLabel.textContent = t("ccChannelId");
    dom.ccWebhookEnvLabel.textContent = t("ccWebhookEnv");
    dom.ccTokenEnvLabel.textContent = t("ccTokenEnv");
    dom.ccPubkeyEnvLabel.textContent = t("ccPubkeyEnv");
    dom.ccSigningEnvLabel.textContent = t("ccSigningEnv");
    dom.ccAllowedChannelsLabel.textContent = t("ccAllowedChannels");
    dom.ccAllowedChannels.placeholder = t("ccAllowedChannelsPlaceholder");
    dom.ccAllowedUsersLabel.textContent = t("ccAllowedUsers");
    dom.ccAllowedUsers.placeholder = t("ccAllowedUsersPlaceholder");
    dom.ccRequireMentionLabel.textContent = t("ccRequireMention");
    dom.channelCreateSubmit.textContent = t("channelSaveBtn");
    dom.channelCreateCancel.textContent = t("cancel");
    dom.chatNewSessionBtn.textContent = t("chatSessionNewBtn");
    dom.labelModeSelect.textContent = t("labelMode");
    dom.labelThinkingSelect.textContent = t("labelThinking");
    dom.customPinnedInput.setAttribute("placeholder", t("customPinnedPlaceholder"));
    dom.customPinnedApply.textContent = t("apply");
    dom.customPinnedCancel.textContent = t("cancel");
    dom.roleChatBtn.textContent = t("roleChat");
    dom.roleCodingBtn.textContent = t("roleCoding");
    dom.labelCodingWorkspace.textContent = t("codingWorkspaceLabel");
    dom.codingWorkspaceInput.setAttribute("placeholder", t("codingWorkspacePlaceholder"));
    dom.codingModeHint.textContent = t("codingModeHint");
    dom.requireConfirmLabel.textContent = t("requireConfirmLabel");
    dom.composerHint.textContent = t("composerHint");
    dom.resetChatBtn.textContent = t("resetChat");
    dom.composerOptionsToggle.textContent = state.composerOptionsOpen ? t("chatOptionsHide") : t("chatOptionsToggle");
    dom.tasksViewTitle.textContent = t("navTasks");
    dom.tasksViewSubtitle.textContent = t("viewTasksSubtitle");
    dom.taskSearchInput.setAttribute("placeholder", t("searchPlaceholder"));
    dom.confirmSectionTitle.textContent = t("needsConfirmTitle");
    dom.jevViewTitle.textContent = t("navJev");
    dom.jevViewSubtitle.textContent = t("viewJevSubtitle");
    dom.skillsViewTitle.textContent = t("navSkills");
    dom.skillsViewSubtitle.textContent = t("viewSkillsSubtitle");
    dom.ontologyViewTitle.textContent = t("navOntology");
    dom.ontologyViewSubtitle.textContent = t("viewOntologySubtitle");
    dom.cuaViewTitle.textContent = t("navCua");
    dom.cuaViewSubtitle.textContent = t("viewCuaSubtitle");
    dom.topbarTitle.textContent = t(viewTitleKey(state.activeView));
    updateSseBadge(state.sseStatus);
    updateExecutorUi();
    syncComposerRoleUi();
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    state.sessionsBarSig = "";
    resetFormSigs();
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
    if (method !== "GET" && method !== "HEAD" && path !== "/api/ui/auth" && path !== "/api/ui/pair") {
      headers["X-Jeo-Csrf-Token"] = readCsrfToken();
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
    // Another sign-in replaced this one, or its token is gone from storage.
    if (res.status === 403 && data && data.error === "invalid_or_missing_csrf_token" && state.authenticated) {
      showAuthOverlay(t("hostSignInAgain"));
    }
    return { ok: res.ok, status: res.status, data: data };
  }

  function extractErrMsg(data, status) {
    if (data && typeof data === "object") {
      if (data.error === "owner_session_required") return t("hostOwnerOnly");
      if (data.error === "public_address_not_saved") return t("hostNoAddress");
      if (data.error === "invalid_host") return t("hostWrongAddress");
      if (isTaskGone({ status: status, data: data })) return t("taskGone");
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
    if (state.sseWatchdogTimer !== null) {
      window.clearInterval(state.sseWatchdogTimer);
      state.sseWatchdogTimer = null;
    }
    if (state.sseSource) {
      state.sseSource.close();
      state.sseSource = null;
    }
  }

  function resetFormSigs() {
    state.formSigs = {
      botThinking: "",
      scThinking: "",
      scBot: "",
      ccBot: "",
      scChannel: "",
      scRoom: "",
      ccRoom: "",
      scMembers: "",
      rcMembers: ""
    };
  }

  function clearDirtyFlags() {
    const d = state.dirty;
    d.sidebar = false;
    d.topbar = false;
    d.sessions = false;
    d.channels = false;
    d.chat = false;
    d.tasks = false;
    d.detail = false;
    d.jev = false;
    d.skills = false;
    d.ontology = false;
    d.cua = false;
    d.team = false;
    d.forceScrollThread = false;
  }

  function clearSessionData() {
    if (state.renderRafId !== null && typeof window.cancelAnimationFrame === "function") {
      window.cancelAnimationFrame(state.renderRafId);
      state.renderRafId = null;
    }
    if (state.searchTimer !== null) {
      window.clearTimeout(state.searchTimer);
      state.searchTimer = null;
    }
    state.searchComposing = false;
    state.isComposing = false;
    state.providersRenderDeferred = false;
    state.lastSseActivityAt = 0;
    state.sseForbidden = false;
    clearDirtyFlags();
    state.csrfToken = "";
    state.bots = [];
    state.activeBot = null;
    state.selectedBot = "";
    state.orch = null;
    state.backends = [];
    state.sessions = [];
    state.channels = [];
    state.rooms = [];
    state.sessionsCount = 0;
    state.channelsCount = 0;
    state.roomsCount = 0;
    state.archivedSessions = [];
    state.archivedSessionsLoaded = false;
    state.hasTasksSnapshot = false;
    state.orchFetchSeq += 1;
    state.orchInFlight = null;
    state.lastOrchAt = 0;
    state.providersFetchSeq += 1;
    state.providersInFlight = null;
    state.lastProvidersAt = 0;
    state.providersStale = false;
    state.archivedFetchSeq += 1;
    state.archivedInFlight = null;
    state.lastArchivedAt = 0;
    state.lastEvolveAt = 0;
    state.evolveInFlight = null;
    state.evolveInFlightBot = "";
    state.taskDetailFetchSeq += 1;
    state.lastRenderedDetailTaskId = null;
    state.selectedSessionId = null;
    state.activeRoomDetail = null;
    state.roomFetchSeq += 1;
    state.editingChannelName = null;
    state.expandedChannelAudit.clear();
    state.channelPollDrafts = Object.create(null);
    state.channelDrafts = Object.create(null);
    state.sessionDrafts = Object.create(null);
    state.pendingConfirmKey = null;
    state.router = null;
    state.agents = null;
    state.agentsBusy = false;
    state.apiProviders = [];
    state.providersBusy = false;
    state.providersVaultError = null;
    state.providerDrafts = Object.create(null);
    state.composerRole = "chat";
    state.lastCodingPlan = null;
    state.evolve = null;
    state.evolveFetchSeq += 1;
    state.evolveOwnerChecks.clear();
    state.evolveBusy.clear();
    state.expandedHashes.clear();
    state.pendingRollbackConfirmKey = null;
    state.latestEventId = 0;
    state.tasksById.clear();
    state.taskEventsById.clear();
    state.selectedTaskId = null;
    state.inspectorOpen = false;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    state.pendingConfirm.clear();
    state.pendingCancel.clear();
    state.notifiedConfirmIds.clear();
    state.counts = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    state.sessionsBarSig = "";
    resetFormSigs();
    if (dom.promptInput) dom.promptInput.value = "";
    clearTeam();
    closeInspector();
    closeDrawer();
    renderAll(false);
  }

  function showAuthOverlay(errorText) {
    state.authenticated = false;
    storeCsrfToken("");
    clearHosting();
    applyPairingScreen();
    closeSse();
    closeBotEditor(true);
    updateSseBadge("auth");
    // A refused sign-in is reported by the forms; a reason given here means the session ended.
    hostingUi.pairError.textContent = errorText ? t("hostSignInAgain") : "";
    hostingUi.pairError.hidden = !errorText;
    if (errorText) {
      dom.authError.textContent = t("hostSignInAgain");
      dom.authError.hidden = false;
    } else {
      dom.authError.textContent = "";
      dom.authError.hidden = true;
    }
    dom.authOverlay.hidden = false;
    syncModalInert();
    window.setTimeout(focusSignIn, 20);
  }

  function hideAuthOverlay() {
    state.authenticated = true;
    state.sseForbidden = false;
    dom.authError.hidden = true;
    dom.authError.textContent = "";
    dom.authOverlay.hidden = true;
    syncModalInert();
  }

  function recomputeCountsFallback() {
    const c = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.tasksById.forEach(function (task) {
      if (task && c[task.state] !== undefined) c[task.state] += 1;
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

  function pruneTerminalTasks() {
    if (state.tasksById.size <= MAX_TERMINAL_TASKS) return;
    let terminalCount = 0;
    const evictable = [];
    state.tasksById.forEach(function (task) {
      if (!task || !isTerminalState(task.state)) return;
      terminalCount += 1;
      if (task.id !== state.selectedTaskId) evictable.push(task);
    });
    if (terminalCount <= MAX_TERMINAL_TASKS) return;
    let excess = terminalCount - MAX_TERMINAL_TASKS;
    evictable.sort(function (a, b) { return Number(a.id || 0) - Number(b.id || 0); });
    for (let i = 0; i < evictable.length && excess > 0; i += 1) {
      const tid = evictable[i].id;
      state.tasksById.delete(tid);
      state.taskEventsById.delete(tid);
      excess -= 1;
    }
  }

  function upsertTask(task, skipPrune) {
    if (!task || typeof task.id !== "number") return;
    state.tasksById.set(task.id, task);
    if (!skipPrune) pruneTerminalTasks();
  }

  /* For a task that JeoBts does not have any more. */
  function dropTask(taskId) {
    state.tasksById.delete(taskId);
    state.taskEventsById.delete(taskId);
    if (state.replyParentId === taskId) state.replyParentId = null;
    if (state.selectedTaskId !== taskId) return;
    state.selectedTaskId = null;
    closeInspector();
  }

  function isTaskGone(res) {
    return res.status === 404 && /^task[ _]not[ _]found/.test(safeStr(res.data && res.data.error));
  }

  /* The tasks of a bot go with it, also when it was removed in the terminal or on another page. */
  function setBots(bots) {
    const gone = new Set(state.bots.map(function (b) { return b.slug; }));
    bots.forEach(function (b) { gone.delete(b.slug); });
    // A bot is also missing while its file cannot be read. Its tasks come back with it.
    const back = bots.filter(function (b) { return state.goneBots.delete(b.slug); }).length > 0;
    gone.forEach(function (slug) { state.goneBots.add(slug); });
    state.bots = bots.slice();
    if (back) connectSse();
    if (gone.size === 0) return;
    Array.from(state.tasksById.values()).forEach(function (task) {
      if (gone.has(task.bot_slug)) dropTask(task.id);
    });
  }

  function appendTaskEvent(taskId, evt) {
    if (typeof taskId !== "number" || !evt || typeof evt !== "object") return;
    let list = state.taskEventsById.get(taskId);
    if (!list) {
      list = [];
      state.taskEventsById.set(taskId, list);
    }
    const exists = list.some(function (item) { return item && evt.id !== undefined && item.id === evt.id; });
    if (!exists) {
      list.push(evt);
      list.sort(function (a, b) { return Number(a.id || 0) - Number(b.id || 0); });
    }
    if (typeof evt.id === "number" && evt.id > state.latestEventId) {
      state.latestEventId = evt.id;
    }
  }

  function normalizeChannel(entry) {
    if (!entry || typeof entry !== "object") return null;
    const base = (entry.channel && typeof entry.channel === "object") ? entry.channel : entry;
    return Object.assign({}, base, {
      env_status: entry.env_status || base.env_status || {},
      cursor: entry.cursor !== undefined ? entry.cursor : (base.cursor || null),
      recent_events: Array.isArray(entry.recent_events) ? entry.recent_events : (Array.isArray(base.recent_events) ? base.recent_events : []),
      recent_audit: Array.isArray(entry.recent_audit) ? entry.recent_audit : (Array.isArray(base.recent_audit) ? base.recent_audit : []),
      listener: entry.listener || base.listener || null,
      problems: Array.isArray(entry.problems) ? entry.problems : []
    });
  }

  function formatAuditDetail(detail) {
    if (detail === null || detail === undefined || detail === "") return "";
    if (typeof detail === "string") return detail;
    try {
      return JSON.stringify(detail);
    } catch (_err) {
      return safeStr(detail);
    }
  }

  function applyOrchPayload(payload) {
    if (!payload || typeof payload !== "object") return;
    if (payload.orch && typeof payload.orch === "object") state.orch = payload.orch;
    if (Array.isArray(payload.backends)) state.backends = payload.backends.slice();
    if (Array.isArray(payload.sessions)) {
      state.sessions = payload.sessions.slice();
      state.sessionsCount = state.sessions.length;
    } else if (typeof payload.sessions_count === "number") {
      state.sessionsCount = payload.sessions_count;
    }
    if (Array.isArray(payload.channels)) {
      state.channels = payload.channels.map(normalizeChannel).filter(Boolean);
      state.channelsCount = state.channels.length;
    } else if (typeof payload.channels_count === "number") {
      state.channelsCount = payload.channels_count;
    }
    if (Array.isArray(payload.rooms)) {
      state.rooms = payload.rooms.slice();
      state.roomsCount = state.rooms.length;
    } else if (typeof payload.rooms_count === "number") {
      state.roomsCount = payload.rooms_count;
    }
    if (payload.ingress_paths && typeof payload.ingress_paths === "object") {
      state.ingressPaths = {
        slack: safeStr(payload.ingress_paths.slack || state.ingressPaths.slack),
        discord: safeStr(payload.ingress_paths.discord || state.ingressPaths.discord)
      };
    }
    if (payload.team) applyTeamLive(payload.team);
    if (state.selectedSessionId && !getSessionById(state.selectedSessionId) && Array.isArray(payload.sessions)) {
      state.selectedSessionId = null;
      leaveRoom();
    }
  }

  function applySnapshot(payload, replaceTasks) {
    if (!payload || typeof payload !== "object") return;
    if (Array.isArray(payload.bots)) setBots(payload.bots);
    if (typeof payload.active_bot === "string") state.activeBot = payload.active_bot;
    if (typeof payload.is_owner === "boolean") state.isOwner = payload.is_owner;
    if (payload.router && typeof payload.router === "object") state.router = payload.router;
    if (payload.executor && typeof payload.executor === "object") state.executor = payload.executor;
    if (Array.isArray(payload.thinking_levels) && payload.thinking_levels.length > 0) {
      state.thinkingLevels = payload.thinking_levels.slice();
    }
    if (Array.isArray(payload.profiles) && payload.profiles.length > 0) {
      state.profiles = payload.profiles.slice();
    }
    if (typeof payload.schema_version === "number") state.schemaVersion = payload.schema_version;
    if (typeof payload.csrf_token === "string" && payload.csrf_token) state.csrfToken = payload.csrf_token;
    if (payload.evolve && typeof payload.evolve === "object") {
      if (!state.selectedBot || !payload.evolve.bot || payload.evolve.bot === state.selectedBot) {
        state.evolve = payload.evolve;
        state.lastEvolveAt = Date.now();
      }
    }
    if (typeof payload.latest_event_id === "number" && payload.latest_event_id > state.latestEventId) {
      state.latestEventId = payload.latest_event_id;
    }
    if (Array.isArray(payload.tasks)) {
      state.hasTasksSnapshot = true;
      if (replaceTasks) state.tasksById.clear();
      for (let i = 0; i < payload.tasks.length; i += 1) {
        upsertTask(payload.tasks[i], true);
      }
      pruneTerminalTasks();
    }
    if (payload.counts) applyCounts(payload.counts);
    else if (Array.isArray(payload.tasks)) applyCounts(null);

    if (Array.isArray(payload.sessions) || Array.isArray(payload.channels) || Array.isArray(payload.rooms)) {
      state.lastOrchAt = Date.now();
    }
    applyOrchPayload(payload);

    const validSelected = state.bots.some(function (b) { return b.slug === state.selectedBot; });
    if (!validSelected) {
      let next = state.bots.length > 0 ? state.bots[0].slug : "";
      if (state.activeBot && state.bots.some(function (b) { return b.slug === state.activeBot; })) next = state.activeBot;
      // A bot removed by the CLI or another tab must not leave its session open or the stream on it.
      if (state.selectedBot && next) switchBot(next, false);
      else state.selectedBot = next;
    }
    updateExecutorUi();
    syncSelectors();
    syncFormOptions();
    scheduleRender({
      sidebar: true,
      topbar: true,
      sessions: true,
      channels: true,
      chat: true,
      tasks: true,
      detail: state.inspectorOpen,
      jev: true,
      skills: true,
      ontology: true,
      cua: true,
      team: true
    });
  }

  function syncFormOptions() {
    const activeEl = document.activeElement;
    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const levelsSig = levels.join("\x1f");
    const botsSig = state.bots.map(function (b) {
      return safeStr(b.slug) + "\x1e" + safeStr(b.name);
    }).join("\x1f") + "|" + safeStr(state.selectedBot);
    const channelsSig = state.channels.map(function (ch) {
      return safeStr(ch.name) + "\x1e" + safeStr(ch.kind);
    }).join("\x1f");
    const roomsSig = state.rooms.map(function (rm) {
      return safeStr(rm.id) + "\x1e" + safeStr(rm.name) + "\x1e" + (Array.isArray(rm.members) ? rm.members.join(",") : "");
    }).join("\x1f");
    const langTag = state.lang;

    const fillThinking = function (sel, sigKey, includeEmpty) {
      if (!sel || activeEl === sel) return;
      const sig = langTag + "|" + (includeEmpty ? "1" : "0") + "|" + levelsSig;
      if (state.formSigs[sigKey] === sig && sel.options.length > 0) return;
      const prev = sel.value;
      clearNode(sel);
      if (includeEmpty) {
        const empty = el("option", "", t("defaultOption"));
        empty.value = "";
        sel.appendChild(empty);
      }
      for (let i = 0; i < levels.length; i += 1) {
        const opt = el("option", "", levels[i]);
        opt.value = levels[i];
        sel.appendChild(opt);
      }
      if (prev) sel.value = prev;
      state.formSigs[sigKey] = sig;
    };
    fillThinking(dom.botCreateThinking, "botThinking", true);
    fillThinking(dom.scThinking, "scThinking", true);

    const fillBots = function (sel, sigKey) {
      if (!sel || activeEl === sel) return;
      const sig = botsSig;
      if (state.formSigs[sigKey] === sig && (sel.options.length > 0 || state.bots.length === 0)) return;
      const prev = sel.value;
      clearNode(sel);
      for (let i = 0; i < state.bots.length; i += 1) {
        const b = state.bots[i];
        const opt = el("option", "", (b.name || b.slug) + " (@" + b.slug + ")");
        opt.value = b.slug;
        sel.appendChild(opt);
      }
      if (prev && state.bots.some(function (b) { return b.slug === prev; })) sel.value = prev;
      else if (state.selectedBot) sel.value = state.selectedBot;
      state.formSigs[sigKey] = sig;
    };
    fillBots(dom.scBot, "scBot");
    fillBots(dom.ccBot, "ccBot");

    // Channel selector in session form
    const scKind = dom.scKind.value;
    if (dom.scChannel && activeEl !== dom.scChannel) {
      const scChanSig = langTag + "|" + scKind + "|" + channelsSig;
      if (state.formSigs.scChannel !== scChanSig || dom.scChannel.options.length === 0) {
        const prevChan = dom.scChannel.value;
        clearNode(dom.scChannel);
        const emptyChan = el("option", "", t("scNoChannelOpt"));
        emptyChan.value = "";
        dom.scChannel.appendChild(emptyChan);
        for (let i = 0; i < state.channels.length; i += 1) {
          const ch = state.channels[i];
          if (scKind === "discord" || scKind === "slack") {
            if (ch.kind !== scKind) continue;
          }
          const opt = el("option", "", ch.name + " (" + ch.kind + ")");
          opt.value = ch.name;
          dom.scChannel.appendChild(opt);
        }
        if (prevChan) dom.scChannel.value = prevChan;
        state.formSigs.scChannel = scChanSig;
      }
    }

    // Room selectors
    const fillRooms = function (sel, sigKey, includeNew) {
      if (!sel || activeEl === sel) return;
      const sig = langTag + "|" + (includeNew ? "1" : "0") + "|" + roomsSig;
      if (state.formSigs[sigKey] === sig && sel.options.length > 0) return;
      const prev = sel.value;
      clearNode(sel);
      const noneOpt = el("option", "", includeNew ? t("scRoomNewOpt") : t("scNoChannelOpt"));
      noneOpt.value = includeNew ? "__new__" : "";
      sel.appendChild(noneOpt);
      for (let i = 0; i < state.rooms.length; i += 1) {
        const rm = state.rooms[i];
        const opt = el("option", "", rm.name + " (" + (Array.isArray(rm.members) ? rm.members.join(", ") : "") + ")");
        opt.value = rm.id;
        sel.appendChild(opt);
      }
      if (prev) sel.value = prev;
      state.formSigs[sigKey] = sig;
    };
    fillRooms(dom.scRoomSelect, "scRoom", true);
    fillRooms(dom.ccRoom, "ccRoom", false);

    // Member checkboxes (preserve checked state)
    const renderMemberChecks = function (container, sigKey, prefix) {
      if (!container || (activeEl && container.contains(activeEl))) return;
      const sig = langTag + "|" + botsSig;
      if (state.formSigs[sigKey] === sig && container.childNodes.length > 0) return;
      const prevChecked = new Set();
      const existing = container.querySelectorAll("input[type='checkbox']");
      for (let i = 0; i < existing.length; i += 1) {
        if (existing[i].checked) prevChecked.add(existing[i].value);
      }
      clearNode(container);
      if (state.bots.length === 0) {
        container.appendChild(el("span", "form-hint", t("fleetBotsEmpty")));
        state.formSigs[sigKey] = sig;
        return;
      }
      for (let i = 0; i < state.bots.length; i += 1) {
        const b = state.bots[i];
        const lbl = el("label", "member-check-pill");
        const cb = document.createElement("input");
        cb.type = "checkbox";
        cb.value = b.slug;
        cb.name = prefix + "_members";
        cb.checked = prevChecked.has(b.slug);
        lbl.appendChild(cb);
        lbl.appendChild(el("span", "", "@" + b.slug));
        container.appendChild(lbl);
      }
      state.formSigs[sigKey] = sig;
    };
    renderMemberChecks(dom.scMembersChecks, "scMembers", "sc");
    renderMemberChecks(dom.rcMembersChecks, "rcMembers", "rc");
    syncSessionCreateKindFields();
  }

  function syncSessionCreateKindFields() {
    const kind = dom.scKind.value;
    const isRoom = kind === "room";
    const isExt = kind === "discord" || kind === "slack";
    dom.scRoomConfig.hidden = !isRoom;
    dom.scChannelWrap.hidden = !isExt;
    dom.scThreadWrap.hidden = !isExt;
    dom.scNewRoomFields.hidden = !isRoom || dom.scRoomSelect.value !== "__new__";
    dom.scBotWrap.hidden = isRoom;
  }

  function syncChannelCreateKindFields() {
    const isDiscord = state.channelCreateKind === "discord";
    dom.ccKindDiscord.classList.toggle("is-active", isDiscord);
    dom.ccKindDiscord.setAttribute("aria-pressed", isDiscord ? "true" : "false");
    dom.ccKindSlack.classList.toggle("is-active", !isDiscord);
    dom.ccKindSlack.setAttribute("aria-pressed", isDiscord ? "false" : "true");
    dom.ccPubkeyWrap.hidden = !isDiscord;
    dom.ccSigningWrap.hidden = isDiscord;
    if (!state.editingChannelName) {
      dom.ccWebhookEnv.placeholder = isDiscord ? "DISCORD_WEBHOOK_URL" : "SLACK_WEBHOOK_URL";
      dom.ccTokenEnv.placeholder = isDiscord ? "DISCORD_BOT_TOKEN" : "SLACK_BOT_TOKEN";
    }
  }

  function syncSelectors() {
    const bot = getSelectedBotObj();
    const sess = getComposerSession();
    const botMode = bot ? safeStr(bot.execution_mode) : "";
    const currentMode = composerMode();

    const profiles = state.profiles.length > 0 ? state.profiles : DEFAULT_PROFILES;
    const loggedInAgents = (state.agents && Array.isArray(state.agents.agents))
      ? state.agents.agents.filter(function (a) { return a && a.logged_in === true; })
      : [];
    const availApiProviders = Array.isArray(state.apiProviders)
      ? state.apiProviders.filter(function (p) { return p && p.available === true && p.provider; })
      : [];
    const routes = (state.router && Array.isArray(state.router.routes))
      ? state.router.routes.filter(function (r) { return r && r.enabled !== false && r.provider && r.model; })
      : [];
    const agentsModePart = loggedInAgents.map(function (a) {
      const ms = Array.isArray(a.models) ? a.models.filter(function (m) { return m && m.available; }) : [];
      return a.agent + ":" + (a.supports_chat === false ? "nc:" : "c:") + ms.map(function (m) { return m.id + "[" + safeStr(m.source) + "]"; }).join("+");
    }).join(";");
    const apiModePart = availApiProviders.map(function (p) {
      const ms = Array.isArray(p.models) ? p.models : [];
      return p.provider + ":" + safeStr(p.kind) + ":" + safeStr(p.auth_source) + ":" + ms.join("+");
    }).join(";");
    const modeSig = state.lang + "|" + state.composerRole + "|" + profiles.join(",") + "|" + agentsModePart + "|" + apiModePart + "|" +
      routes.map(function (r) { return r.provider + "/" + r.model + ":" + safeStr(r.cost_tier); }).join(",") +
      "|" + currentMode + "|" + (sess ? "session:" + botMode : "");

    if (modeSig !== state.modeSelectSig) {
      state.modeSelectSig = modeSig;
      clearNode(dom.modeSelect);
      const seen = new Set();
      if (sess) {
        const inheritMode = el("option", "", t("thinkingInheritPrefix") + (botMode || "auto") + ")");
        inheritMode.value = "";
        dom.modeSelect.appendChild(inheritMode);
      }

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

      if (loggedInAgents.length > 0) {
        const grpAgents = el("optgroup");
        grpAgents.setAttribute("label", t("groupAgents"));
        let agentOpts = 0;
        for (let i = 0; i < loggedInAgents.length; i += 1) {
          const ag = loggedInAgents[i];
          if (state.composerRole !== "coding" && ag.supports_chat === false) continue;
          const models = Array.isArray(ag.models) ? ag.models : [];
          for (let j = 0; j < models.length; j += 1) {
            const m = models[j];
            if (!m || !m.available || !m.id) continue;
            const val = "agent:" + ag.agent + "/" + m.id;
            if (!seen.has(val)) {
              seen.add(val);
              const srcTag = m.source === "discovered" ? t("agentsDiscoveredTag") : t("agentsCatalogTag");
              const opt = el("option", "", ag.agent + " / " + m.id + " [" + srcTag + "]");
              opt.value = val;
              grpAgents.appendChild(opt);
              agentOpts += 1;
            }
          }
        }
        if (agentOpts > 0) dom.modeSelect.appendChild(grpAgents);
      }

      if (availApiProviders.length > 0) {
        const grpApi = el("optgroup");
        grpApi.setAttribute("label", t("groupApiModels"));
        let apiOpts = 0;
        for (let i = 0; i < availApiProviders.length; i += 1) {
          const ap = availApiProviders[i];
          const models = Array.isArray(ap.models) && ap.models.length > 0 ? ap.models : [ap.default_model];
          const tag = ap.kind === "local" ? t("providersLocalBadge") : t("providersApiBadge");
          for (let j = 0; j < models.length; j += 1) {
            const mId = safeStr(models[j]);
            if (!mId) continue;
            const val = "pinned:" + ap.provider + "/" + mId;
            if (!seen.has(val)) {
              seen.add(val);
              const opt = el("option", "", ap.provider + " / " + mId + " [" + tag + "]");
              opt.value = val;
              grpApi.appendChild(opt);
              apiOpts += 1;
            }
          }
        }
        if (apiOpts > 0) dom.modeSelect.appendChild(grpApi);
      }

      if (routes.length > 0) {
        const grpRoutes = el("optgroup");
        grpRoutes.setAttribute("label", t("groupRoutes"));
        let routeOpts = 0;
        for (let i = 0; i < routes.length; i += 1) {
          const r = routes[i];
          if (state.composerRole !== "coding" && r.provider === "opencode-cli") continue;
          const val = "pinned:" + r.provider + "/" + r.model;
          if (!seen.has(val)) {
            seen.add(val);
            const suffix = r.cost_tier ? " (" + r.cost_tier + ")" : "";
            const opt = el("option", "", val + suffix);
            opt.value = val;
            grpRoutes.appendChild(opt);
            routeOpts += 1;
          }
        }
        if (routeOpts > 0) dom.modeSelect.appendChild(grpRoutes);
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
      if (presetAdded > 0) dom.modeSelect.appendChild(grpPresets);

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

    if (!state.customPinnedOpen && (currentMode || sess)) {
      dom.modeSelect.value = currentMode;
    }

    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const inheritedLevel = (bot && (sess || !bot.thinking) && bot.effective_thinking)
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
    const ownThinking = sess ? sess.thinking : (bot && bot.thinking);
    dom.thinkingSelect.value = ownThinking || "";
    const readOnly = Boolean(sess && sess.status === "archived");
    dom.modeSelect.disabled = !bot || readOnly;
    dom.thinkingSelect.disabled = !bot || readOnly;
    dom.resetChatBtn.disabled = !bot;
  }

  /* Modal / Drawer Focus Management */
  let lastDrawerTrigger = null;
  let lastInspectorTrigger = null;
  let lastInspectorTriggerMeta = null;

  function syncModalInert() {
    const authOpen = !dom.authOverlay.hidden;
    const isMobile = window.innerWidth < 1024;
    if (dom.appShell) dom.appShell.inert = authOpen;
    if (authOpen) return;
    if (state.inspectorOpen) {
      dom.navSidebar.inert = true;
      if (dom.mainColumn) dom.mainColumn.inert = true;
      dom.inspectorDrawer.inert = false;
    } else if (isMobile && state.drawerOpen) {
      dom.navSidebar.inert = false;
      if (dom.mainColumn) dom.mainColumn.inert = true;
      dom.inspectorDrawer.inert = true;
    } else {
      dom.navSidebar.inert = isMobile;
      if (dom.mainColumn) dom.mainColumn.inert = false;
      dom.inspectorDrawer.inert = true;
    }
  }

  function getFocusableElements(container) {
    if (!container) return [];
    const nodes = container.querySelectorAll(
      "button, [href], input, select, textarea, [tabindex]:not([tabindex=\"-1\"])"
    );
    const out = [];
    for (let i = 0; i < nodes.length; i += 1) {
      const node = nodes[i];
      if (node.disabled || node.hidden || node.closest("[hidden]")) continue;
      if (node.offsetParent !== null || node.getClientRects().length > 0) out.push(node);
    }
    return out;
  }

  function trapModalTab(e, container) {
    const items = getFocusableElements(container);
    if (items.length === 0) { e.preventDefault(); return; }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (!container.contains(active)) {
      e.preventDefault();
      (e.shiftKey ? last : first).focus();
      return;
    }
    if (e.shiftKey && active === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && active === last) { e.preventDefault(); first.focus(); }
  }

  function findInspectorTriggerFallback(meta) {
    if (!meta || meta.taskId === null || meta.taskId === undefined) return null;
    const idStr = String(meta.taskId);
    const exactBtns = document.querySelectorAll("[data-inspect-task]");
    let fallbackBtn = null;
    for (let i = 0; i < exactBtns.length; i += 1) {
      const btn = exactBtns[i];
      if (btn.getAttribute("data-inspect-task") !== idStr) continue;
      if (btn.closest("[hidden]")) continue;
      if (meta.source && btn.getAttribute("data-inspect-source") === meta.source) return btn;
      if (!fallbackBtn) fallbackBtn = btn;
    }
    return fallbackBtn;
  }

  function openDrawer() {
    lastDrawerTrigger = document.activeElement;
    state.drawerOpen = true;
    dom.navSidebar.classList.add("is-open");
    dom.sidebarBackdrop.hidden = false;
    dom.mobileMenuBtn.setAttribute("aria-expanded", "true");
    if (dom.mobNavMore) dom.mobNavMore.setAttribute("aria-expanded", "true");
    syncModalInert();
    dom.sidebarCloseBtn.focus();
  }

  function closeDrawer() {
    const wasOpen = state.drawerOpen;
    state.drawerOpen = false;
    dom.navSidebar.classList.remove("is-open");
    dom.sidebarBackdrop.hidden = true;
    dom.mobileMenuBtn.setAttribute("aria-expanded", "false");
    if (dom.mobNavMore) dom.mobNavMore.setAttribute("aria-expanded", "false");
    syncModalInert();
    if (wasOpen && lastDrawerTrigger && lastDrawerTrigger.isConnected && typeof lastDrawerTrigger.focus === "function") {
      lastDrawerTrigger.focus();
      lastDrawerTrigger = null;
    }
  }

  function openInspector(taskId, triggerEl) {
    if (!state.inspectorOpen) {
      const activeEl = triggerEl || document.activeElement;
      lastInspectorTrigger = activeEl;
      lastInspectorTriggerMeta = {
        taskId: (taskId !== undefined && taskId !== null) ? taskId : null,
        source: activeEl && activeEl.getAttribute ? activeEl.getAttribute("data-inspect-source") : "",
        view: state.activeView
      };
    }
    state.inspectorOpen = true;
    dom.inspectorDrawer.hidden = false;
    dom.inspectorBackdrop.hidden = false;
    syncModalInert();
    if (taskId !== undefined && taskId !== null) selectTask(taskId);
    else renderDetail();
    dom.inspectorCloseBtn.focus();
  }

  function closeInspector() {
    const wasOpen = state.inspectorOpen;
    const savedTrigger = lastInspectorTrigger;
    const savedMeta = lastInspectorTriggerMeta;
    lastInspectorTrigger = null;
    lastInspectorTriggerMeta = null;
    state.inspectorOpen = false;
    dom.inspectorDrawer.hidden = true;
    dom.inspectorBackdrop.hidden = true;
    syncModalInert();
    if (!wasOpen) return;
    if (savedTrigger && savedTrigger.isConnected && !savedTrigger.closest("[hidden]") && typeof savedTrigger.focus === "function") {
      savedTrigger.focus();
      return;
    }
    const fallback = findInspectorTriggerFallback(savedMeta);
    if (fallback && typeof fallback.focus === "function") fallback.focus();
  }

  function setActiveView(view) {
    const next = VIEWS.indexOf(view) >= 0 ? view : "sessions";
    state.activeView = next;
    renderTopbar();

    const paneMap = {
      sessions: dom.viewSessions,
      channels: dom.viewChannels,
      chat: dom.viewChat,
      tasks: dom.viewTasks,
      jev: dom.viewJev,
      skills: dom.viewSkills,
      ontology: dom.viewOntology,
      cua: dom.viewCua,
      team: dom.viewTeam
    };
    const navMap = {
      sessions: dom.navSessions,
      channels: dom.navChannels,
      chat: dom.navChat,
      tasks: dom.navTasks,
      jev: dom.navJev,
      skills: dom.navSkills,
      ontology: dom.navOntology,
      cua: dom.navCua,
      team: dom.navTeam
    };

    for (let i = 0; i < VIEWS.length; i += 1) {
      const k = VIEWS[i];
      const active = k === next;
      paneMap[k].hidden = !active;
      navMap[k].classList.toggle("is-active", active);
      if (active) navMap[k].setAttribute("aria-current", "page");
      else navMap[k].removeAttribute("aria-current");
    }

    const mobBtns = [dom.mobNavSessions, dom.mobNavChannels, dom.mobNavChat, dom.mobNavTasks];
    for (let i = 0; i < mobBtns.length; i += 1) {
      const mv = mobBtns[i].getAttribute("data-mob-view");
      mobBtns[i].classList.toggle("is-active", mv === next);
    }

    if (window.innerWidth < 1024) closeDrawer();
    if (next === "chat") {
      if (state.authenticated) reloadActiveRoom();
      state.dirty.chat = true;
      state.dirty.forceScrollThread = true;
    }
    if (next === "team") state.dirty.team = true;
    flushRender();
    if (!state.authenticated) return;
    if (next === "team") loadTeam();
    if (next === "sessions" || next === "channels") loadOrch();
    if (next === "skills" || next === "ontology" || next === "jev" || next === "cua") loadEvolveOverview();
    if (next === "jev" || next === "chat") loadProviders(false);
    if (next === "jev" || next === "channels") loadHosting();
  }

  function switchBot(slug, keepSession) {
    if (!slug) return;
    if (!keepSession) {
      const activeS = getActiveSession();
      if (activeS && activeS.kind !== "room" && activeS.bot_slug !== slug) {
        state.selectedSessionId = null;
        leaveRoom();
      } else if (!activeS) {
        leaveRoom();
      }
    }
    if (slug === state.selectedBot) {
      syncSelectors();
      syncCodingWorkspaceDefault();
      if (window.innerWidth < 1024) closeDrawer();
      scheduleRender({ chat: true, forceScrollThread: true });
      return;
    }
    state.selectedBot = slug;
    state.evolveFetchSeq += 1;
    state.evolveInFlight = null;
    state.evolveInFlightBot = "";
    state.lastEvolveAt = 0;
    state.evolve = null;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    state.pendingRollbackConfirmKey = null;
    closeCustomPinned();
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    syncSelectors();
    syncCodingWorkspaceDefault();
    markDirty({
      sidebar: true,
      topbar: true,
      chat: true,
      forceScrollThread: true,
      tasks: true,
      jev: true,
      skills: true,
      ontology: true,
      cua: true
    });
    flushRender();
    if (window.innerWidth < 1024) closeDrawer();
    if (state.authenticated) {
      connectSse();
    }
  }

  /* A room without a session. */
  function openRoomInChat(roomId) {
    state.selectedSessionId = null;
    setActiveView("chat");
    loadRoomDetail(roomId);
  }

  function openSessionInChat(sessionId) {
    const sess = getSessionById(sessionId);
    if (!sess) return;
    state.selectedSessionId = sess.id;
    leaveRoom();
    closeCustomPinned();
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    if (sess.kind === "room") {
      state.composerRole = "chat";
      markDirty({
        sidebar: true,
        topbar: true,
        sessions: true,
        channels: true,
        chat: true,
        forceScrollThread: true,
        tasks: true,
        jev: true,
        skills: true,
        ontology: true,
        cua: true
      });
      setActiveView("chat");
    } else {
      if (sess.bot_slug && state.bots.some(function (b) { return b.slug === sess.bot_slug; })) {
        if (state.selectedBot !== sess.bot_slug) {
          state.selectedBot = sess.bot_slug;
          state.evolveFetchSeq += 1;
          state.evolveInFlight = null;
          state.evolveInFlightBot = "";
          state.lastEvolveAt = 0;
          state.evolve = null;
          connectSse();
        }
      }
      markDirty({
        sidebar: true,
        topbar: true,
        sessions: true,
        channels: true,
        chat: true,
        forceScrollThread: true,
        tasks: true,
        jev: true,
        skills: true,
        ontology: true,
        cua: true
      });
      setActiveView("chat");
      syncSelectors();
      syncCodingWorkspaceDefault();
    }
  }

  /* Take the text of a channel session to the chat, where only the owner sees the answer. */
  function askInSession(sessionId, text) {
    openSessionInChat(sessionId);
    if (state.composerRole !== "chat") dom.roleChatBtn.click();
    if (text) {
      dom.promptInput.value = text;
      const draft = state.sessionDrafts[String(sessionId)];
      if (draft) delete draft.dispatch;
    }
    dom.promptInput.focus();
  }

  /* Orch API Calls */
  async function loadArchivedSessions(opts) {
    const force = Boolean(opts && opts.force);
    if (!force) {
      if (state.archivedInFlight) return state.archivedInFlight;
      if (state.archivedSessionsLoaded && state.lastArchivedAt > 0 && Date.now() - state.lastArchivedAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.archivedFetchSeq;
    const p = (async function () {
      const res = await apiFetch("/api/ui/sessions?include_archived=1");
      if (seq !== state.archivedFetchSeq) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
      const all = (res.data && Array.isArray(res.data.sessions)) ? res.data.sessions : [];
      state.archivedSessions = all.filter(function (s) { return s.status === "archived"; });
      state.archivedSessionsLoaded = true;
      state.lastArchivedAt = Date.now();
      scheduleRender({ sessions: true });
    })();
    state.archivedInFlight = p;
    try {
      await p;
    } finally {
      if (seq === state.archivedFetchSeq) state.archivedInFlight = null;
    }
  }

  async function loadOrch(opts) {
    const force = Boolean(opts && opts.force);
    if (!force) {
      if (state.orchInFlight) return state.orchInFlight;
      if (state.lastOrchAt > 0 && Date.now() - state.lastOrchAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.orchFetchSeq;
    const p = (async function () {
      const res = await apiFetch("/api/ui/orch");
      if (seq !== state.orchFetchSeq) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
      state.lastOrchAt = Date.now();
      applyOrchPayload(res.data);
      syncSelectors();
      syncFormOptions();
      scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, team: true });
      if (state.sessionFilter === "archived") loadArchivedSessions(force ? { force: true } : undefined);
    })();
    state.orchInFlight = p;
    try {
      await p;
    } finally {
      if (seq === state.orchFetchSeq) state.orchInFlight = null;
    }
  }

  async function createBot(e) {
    e.preventDefault();
    const name = dom.botCreateName.value.trim();
    if (!name) return;
    const payload = {
      name: name,
      access_mode: dom.botCreateAccess.value || "readonly"
    };
    const slug = dom.botCreateSlug.value.trim();
    const desc = dom.botCreateDesc.value.trim();
    const prov = dom.botCreateProvider.value.trim();
    const model = dom.botCreateModel.value.trim();
    const thinking = dom.botCreateThinking.value;
    if (slug) payload.slug = slug;
    if (desc) payload.description = desc;
    if (prov) payload.provider = prov;
    if (model) payload.model = model;
    if (thinking) payload.thinking = thinking;

    dom.botCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/bots", { method: "POST", body: payload });
    dom.botCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      const why = res.data && res.data.field === "slug" ? "botSlugErr_" + res.data.reason : "";
      if (!I18N.en[why]) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
      clearMark(dom.botCreateSlug);
      markField(dom.botCreateForm, dom.botCreateSlug, t(why));
      dom.botCreateSlug.focus();
      return;
    }
    clearMark(dom.botCreateSlug);
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    const created = res.data && res.data.bot ? res.data.bot : null;
    dom.botCreateForm.reset();
    dom.botCreateForm.hidden = true;
    dom.botCreateToggle.setAttribute("aria-expanded", "false");
    if (created && created.slug) {
      // No session or room can belong to a bot that was just created.
      state.selectedSessionId = null;
      switchBot(created.slug, false);
      showToast(t("botToastCreated") + created.slug, "success");
    }
    syncFormOptions();
    syncSelectors();
    renderAll(false);
    loadOrch({ force: true });
    // It may change files, so show the owner in which folder.
    if (created && created.access_mode === "worktree-write") openBotEditor(created.slug, "coding_workspace", true);
  }

  async function toggleBotPause(slug, paused) {
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/pause", {
      method: "POST",
      body: { paused: paused }
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    showToast(t(paused ? "botToastPaused" : "botToastResumed") + slug, "success");
    renderAll(false);
  }

  /* What the team loses with a bot: its host, and the runs the bot led, whoever is host now. */
  function teamLossText(slug) {
    const live = teamUi.live || {};
    const runs = (live.led_runs || {})[slug];
    const out = live.enabled && live.host_slug === slug ? [t("botRemoveHost")] : [];
    if (runs > 0) out.push(tf(runs === 1 ? "botRemoveRun" : "botRemoveRuns", { n: runs }));
    return out.join(" ");
  }

  async function removeBot(slug) {
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/remove", { method: "POST", body: {} });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    state.pendingConfirmKey = null;
    if (state.selectedBot === slug) {
      if (state.bots.length > 0) {
        switchBot(state.bots[0].slug, false);
      } else {
        state.selectedBot = "";
        state.selectedSessionId = null;
        leaveRoom();
        state.evolveFetchSeq += 1;
        state.evolve = null;
        connectSse();
      }
    }
    showToast(t("botToastRemoved") + slug, "success");
    syncFormOptions();
    syncSelectors();
    renderAll(false);
    loadOrch({ force: true });
  }

  async function createSession(e) {
    e.preventDefault();
    const title = dom.scTitle.value.trim();
    const kind = dom.scKind.value;
    if (!title) return;
    const payload = { title: title, kind: kind };
    if (kind === "room") {
      const selRoom = dom.scRoomSelect.value;
      if (selRoom && selRoom !== "__new__") {
        payload.room_id = selRoom;
        const roomObj = state.rooms.find(function (r) { return r && r.id === selRoom; });
        const roomLead = (roomObj && Array.isArray(roomObj.members) && roomObj.members.length > 0) ? roomObj.members[0] : "";
        const fallbackBot = roomLead || state.selectedBot || (state.bots.length > 0 ? state.bots[0].slug : "");
        if (fallbackBot) payload.bot_slug = fallbackBot;
      } else {
        const checked = [];
        const boxes = dom.scMembersChecks.querySelectorAll("input[type='checkbox']:checked");
        for (let i = 0; i < boxes.length; i += 1) checked.push(boxes[i].value);
        if (checked.length === 0) {
          showToast(t("sessionRoomMembersErr"), "warn");
          return;
        }
        payload.members = checked;
        payload.bot_slug = checked[0];
        payload.max_hops = Number(dom.scMaxHops.value || 4);
        payload.max_turns = Number(dom.scMaxTurns.value || 12);
      }
    } else {
      payload.bot_slug = dom.scBot.value || state.selectedBot;
    }
    if (kind === "discord" || kind === "slack") {
      if (dom.scChannel.value) payload.channel_name = dom.scChannel.value;
      const threadId = dom.scThread.value.trim();
      if (threadId) payload.external_thread_id = threadId;
    }
    if (dom.scMode.value.trim()) payload.mode = dom.scMode.value.trim();
    if (dom.scThinking.value) payload.thinking = dom.scThinking.value;
    if (dom.scWorkspace.value.trim()) payload.workspace = dom.scWorkspace.value.trim();

    dom.sessionCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/sessions", { method: "POST", body: payload });
    dom.sessionCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    dom.sessionCreateForm.reset();
    syncSessionCreateKindFields();
    dom.sessionCreateCard.hidden = true;
    dom.sessionCreateToggle.setAttribute("aria-expanded", "false");
    showToast(t("sessionToastCreated") + title, "success");
    await loadOrch({ force: true });
  }

  async function updateSession(sessionId, patch) {
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/update", {
      method: "POST",
      body: patch
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    const sid = String(sessionId);
    if (state.sessionDrafts[sid] && typeof state.sessionDrafts[sid].dispatch === "string" && state.sessionDrafts[sid].dispatch) {
      state.sessionDrafts[sid] = { dispatch: state.sessionDrafts[sid].dispatch };
    } else {
      delete state.sessionDrafts[sid];
    }
    showToast(t("sessionToastUpdated"), "success");
    await loadOrch({ force: true });
    return true;
  }

  async function deleteSession(sessionId) {
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/delete", {
      method: "POST",
      body: {}
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.pendingConfirmKey = null;
    delete state.sessionDrafts[String(sessionId)];
    if (String(state.selectedSessionId) === String(sessionId)) {
      state.selectedSessionId = null;
      leaveRoom();
    }
    showToast(t("sessionToastDeleted"), "success");
    await loadOrch({ force: true });
  }

  async function dispatchSession(sessionId, prompt, action) {
    const body = {
      prompt: prompt,
      action: action || "send",
      dry_run: state.executor.dry_run ? true : false
    };
    const res = await apiFetch("/api/ui/sessions/" + encodeURIComponent(String(sessionId)) + "/dispatch", {
      method: "POST",
      body: body
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    if (res.data && res.data.run) {
      keepRun(res.data.run);
      showToast(t("teamRunStarted"), "success");
    } else if (res.data && res.data.task) {
      upsertTask(res.data.task);
      applyCounts(null);
      showToast(res.data.notice || t("toastTaskCreated") + res.data.task.id, res.data.notice ? "warn" : "success");
    } else if (action === "poll_once") {
      const report = (res.data && res.data.report) || {};
      const done = tf("sessionToastPolled", { done: Number(report.messages_processed || 0), skipped: Number(report.messages_skipped || 0) });
      // A test run does not keep the place where to start.
      if (report.dry_run) showToast(t("channelToastDry") + (report.first_poll ? "" : " " + done), "warn");
      else showToast(report.first_poll ? t("sessionToastFirstPoll") : done, "success");
    } else if (res.data && res.data.room_id) {
      toastRoomPosted(res.data.room_id, res.data);
    } else {
      const dry = Boolean(res.data && res.data.result && res.data.result.dry_run);
      showToast(t(dry ? "channelToastDry" : "sessionToastDispatched"), dry ? "warn" : "success");
    }
    await loadOrch({ force: true });
    scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, tasks: true });
    return true;
  }

  async function createRoom(e) {
    e.preventDefault();
    const name = dom.rcName.value.trim();
    if (!name) return;
    const members = [];
    const boxes = dom.rcMembersChecks.querySelectorAll("input[type='checkbox']:checked");
    for (let i = 0; i < boxes.length; i += 1) members.push(boxes[i].value);
    if (members.length === 0) {
      showToast(t("sessionRoomMembersErr"), "warn");
      return;
    }
    dom.roomCreateSubmit.disabled = true;
    const res = await apiFetch("/api/ui/rooms", {
      method: "POST",
      body: {
        name: name,
        members: members,
        max_hops: Number(dom.rcMaxHops.value || 4),
        max_turns: Number(dom.rcMaxTurns.value || 12)
      }
    });
    dom.roomCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    dom.roomCreateForm.reset();
    dom.roomCreateCard.hidden = true;
    dom.roomCreateToggle.setAttribute("aria-expanded", "false");
    showToast(t("roomToastCreated") + name, "success");
    await loadOrch({ force: true });
  }

  async function loadRoomDetail(roomId) {
    const seq = ++state.roomFetchSeq;
    state.roomDetailLoadingId = String(roomId);
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)));
    if (seq !== state.roomFetchSeq) return;
    state.roomDetailLoadingId = null;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.activeRoomDetail = res.data;
    if (state.activeView === "chat") renderThread(false);
  }

  function toastRoomPosted(roomId, data) {
    const nobody = Array.isArray(data.called) && data.called.length === 0;
    if (nobody) showToast(tf("roomToastNobody", { bot: roomCallExample(getRoomById(roomId)) }), "warn");
    else showToast(t("roomToastPosted"), "success");
  }

  async function postRoomMessage(roomId, text) {
    const sess = getActiveSession();
    const body = { text: text, dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked) };
    if (sess && sess.thinking) body.thinking = sess.thinking;
    if (sess && sess.mode) body.mode = sess.mode;
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/post", {
      method: "POST",
      body: body
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    toastRoomPosted(roomId, res.data);
    await reloadActiveRoom();
    loadOrch({ force: true });
    return true;
  }

  async function stopRoom(roomId) {
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/stop", {
      method: "POST",
      body: {}
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    showToast(t("roomToastStopped"), "success");
    if (state.activeRoomDetail && state.activeRoomDetail.room && String(state.activeRoomDetail.room.id) === String(roomId)) {
      await loadRoomDetail(roomId);
    }
    await loadOrch({ force: true });
  }

  async function removeRoom(roomId) {
    const res = await apiFetch("/api/ui/rooms/" + encodeURIComponent(String(roomId)) + "/remove", {
      method: "POST",
      body: {}
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.pendingConfirmKey = null;
    if (state.activeRoomDetail && state.activeRoomDetail.room && String(state.activeRoomDetail.room.id) === String(roomId)) {
      leaveRoom();
      state.selectedSessionId = null;
    }
    showToast(t("roomToastRemoved"), "success");
    await loadOrch({ force: true });
  }

  function openChannelCreateForm(existingChannel) {
    dom.channelCreateCard.hidden = false;
    dom.channelCreateToggle.setAttribute("aria-expanded", "true");
    syncFormOptions();
    if (existingChannel) {
      state.editingChannelName = existingChannel.name;
      state.channelCreateKind = existingChannel.kind === "slack" ? "slack" : "discord";
      dom.channelCreateTitle.textContent = t("channelEditTitle") + ": " + existingChannel.name;
      dom.ccName.value = existingChannel.name;
      dom.ccName.disabled = true;
      dom.ccBot.value = existingChannel.bot_slug || state.selectedBot;
      dom.ccRoom.value = existingChannel.room_id || "";
      dom.ccChannelId.value = safeStr(existingChannel.channel_id);
      dom.ccWebhookEnv.value = safeStr(existingChannel.webhook_env);
      dom.ccTokenEnv.value = safeStr(existingChannel.token_env);
      dom.ccPubkeyEnv.value = safeStr(existingChannel.public_key_env);
      dom.ccSigningEnv.value = safeStr(existingChannel.signing_secret_env);
      dom.ccAllowedChannels.value = toCsv(existingChannel.allowed_channels);
      dom.ccAllowedUsers.value = toCsv(existingChannel.allowed_users);
      dom.ccRequireMention.checked = Boolean(existingChannel.require_mention);
    } else {
      state.editingChannelName = null;
      dom.channelCreateTitle.textContent = t("channelCreateTitle");
      dom.channelCreateForm.reset();
      dom.ccName.disabled = false;
      if (state.selectedBot) dom.ccBot.value = state.selectedBot;
    }
    syncChannelCreateKindFields();
    dom.channelCreateCard.scrollIntoView({ behavior: "smooth", block: "nearest" });
  }

  async function saveChannel(e) {
    e.preventDefault();
    const editingName = state.editingChannelName;
    const isSlack = state.channelCreateKind === "slack";
    const chIdVal = dom.ccChannelId.value.trim();
    const whVal = dom.ccWebhookEnv.value.trim();
    const tokVal = dom.ccTokenEnv.value.trim();
    const signVal = dom.ccSigningEnv.value.trim();
    const pubVal = dom.ccPubkeyEnv.value.trim();
    const payload = {
      kind: isSlack ? "slack" : "discord",
      bot_slug: dom.ccBot.value || state.selectedBot,
      allowed_channels: parseCsv(dom.ccAllowedChannels.value),
      allowed_users: parseCsv(dom.ccAllowedUsers.value),
      require_mention: Boolean(dom.ccRequireMention.checked)
    };
    if (editingName) {
      payload.room_id = dom.ccRoom.value || null;
      payload.channel_id = chIdVal || null;
      payload.webhook_env = whVal || null;
      payload.token_env = tokVal || null;
      if (isSlack) payload.signing_secret_env = signVal || null;
      else payload.public_key_env = pubVal || null;
    } else {
      if (dom.ccRoom.value) payload.room_id = dom.ccRoom.value;
      if (chIdVal) payload.channel_id = chIdVal;
      if (whVal) payload.webhook_env = whVal;
      if (tokVal) payload.token_env = tokVal;
      if (isSlack && signVal) payload.signing_secret_env = signVal;
      if (!isSlack && pubVal) payload.public_key_env = pubVal;
    }
    let path = "/api/ui/channels";
    let label = dom.ccName.value.trim();
    if (editingName) {
      path = "/api/ui/channels/" + encodeURIComponent(editingName) + "/update";
      label = editingName;
    } else {
      if (!label) return;
      payload.name = label;
    }
    dom.channelCreateSubmit.disabled = true;
    const res = await apiFetch(path, { method: "POST", body: payload });
    dom.channelCreateSubmit.disabled = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    state.editingChannelName = null;
    dom.ccName.disabled = false;
    dom.channelCreateForm.reset();
    dom.channelCreateCard.hidden = true;
    dom.channelCreateToggle.setAttribute("aria-expanded", "false");
    showToast(t(editingName ? "channelToastUpdated" : "channelToastSaved") + label, "success");
    warnAboutChannel(label, res.data && res.data.problems);
    await loadOrch({ force: true });
  }

  /* The bot itself has to be changed. Otherwise an AI has to be connected first. */
  function isFixedInBot(problem) {
    return problem.ready.length > 0 || ["no_provider", "routes_not_allowed"].indexOf(problem.code) < 0;
  }

  /* Why bots of a channel cannot answer strangers, and what to do. The first one is explained. */
  function channelProblemText(problems) {
    const first = problems[0];
    const out = [tf("channelProblem_" + first.code, { bot: botName(first.bot), agents: first.agents.join(", ") })];
    if (isFixedInBot(first)) out.push(tf("channelChoose", { ais: first.ready.join(", ") || t("channelAllowedAis") }));
    else out.push(t("channelConnect"));
    if (problems.length > 1) out.push(tf("channelProblemAlso", { bots: problems.slice(1).map(function (p) { return botName(p.bot); }).join(", ") }));
    return out.join(" ");
  }

  function warnAboutChannel(name, problems) {
    if (problems && problems.length > 0) showToast(name + ": " + channelProblemText(problems), "warn");
  }

  /* A bot got another model: the channels it answers in may have stopped or started working. */
  async function checkChannelsOf(slug) {
    const answers = function (ch) {
      const room = getRoomById(ch.room_id);
      return ch.bot_slug === slug || Boolean(room && room.members.indexOf(slug) >= 0);
    };
    if (!state.channels.some(answers)) return;
    await loadOrch({ force: true });
    state.channels.filter(answers).forEach(function (ch) {
      const own = ch.problems.filter(function (p) { return p.bot === slug; });
      warnAboutChannel(ch.name, own.concat(ch.problems.filter(function (p) { return p.bot !== slug; })));
    });
  }

  async function channelAction(name, suffix, body, okMsg) {
    const res = await apiFetch("/api/ui/channels/" + encodeURIComponent(name) + suffix, {
      method: "POST",
      body: body || {}
    });
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return false; }
    const dry = (suffix === "/send" || suffix === "/test") && Boolean(res.data && res.data.result && res.data.result.dry_run);
    showToast(dry ? t("channelToastDry") : okMsg, dry ? "warn" : "success");
    if (suffix === "/listen/start") warnAboutChannel(name, res.data && res.data.problems);
    await loadOrch({ force: true });
    return true;
  }

  async function setJevMode(mode) {
    if (state.jevModeBusy) return;
    state.jevModeBusy = true;
    renderJevView(state.evolve);
    const res = await apiFetch("/api/ui/evolve/jev/mode", {
      method: "POST",
      body: { mode: mode }
    });
    state.jevModeBusy = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderJevView(state.evolve);
      return;
    }
    if (!state.evolve) state.evolve = {};
    if (res.data && res.data.jev) state.evolve.jev = res.data.jev;
    else if (state.evolve.jev) state.evolve.jev.mode = mode;
    showToast(t("jevModeToastUpdated") + mode.toUpperCase(), "success");
    scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
  }

  /* Renderers */
  function renderSidebar() {
    dom.botsCountPill.textContent = String(state.bots.length);
    clearNode(dom.botSwitcher);

    const pendingByBot = new Map();
    state.tasksById.forEach(function (task) {
      if (task && task.state === "needs_confirm") {
        pendingByBot.set(task.bot_slug, (pendingByBot.get(task.bot_slug) || 0) + 1);
      }
    });
    const channelsByBot = new Map();
    for (let i = 0; i < state.channels.length; i += 1) {
      const ch = state.channels[i];
      if (!ch.bot_slug) continue;
      let set = channelsByBot.get(ch.bot_slug);
      if (!set) { set = new Set(); channelsByBot.set(ch.bot_slug, set); }
      set.add(ch.kind);
    }

    // The bot that leads the team comes first.
    const host = teamHostSlug();
    const bots = state.bots.filter(function (b) { return b.slug === host; })
      .concat(state.bots.filter(function (b) { return b.slug !== host; }));
    for (let i = 0; i < bots.length; i += 1) {
      const bot = bots[i];
      const selected = bot.slug === state.selectedBot;
      const btn = el("button", "bot-card" + (selected ? " is-selected" : ""));
      btn.type = "button";
      btn.setAttribute("role", "option");
      btn.setAttribute("data-bot-slug", bot.slug);
      btn.setAttribute("aria-selected", selected ? "true" : "false");

      btn.appendChild(makeBotAvatar(bot, ""));

      const body = el("div", "bot-card-body");
      const top = el("div", "bot-card-top");
      top.appendChild(el("span", "bot-card-name", bot.name || bot.slug));
      if (bot.slug === host) top.appendChild(el("span", "meta-pill", t("teamHost")));
      if (bot.paused) top.appendChild(el("span", "meta-pill is-paused", t("botPaused")));
      body.appendChild(top);
      body.appendChild(el("span", "bot-card-slug", "@" + bot.slug));
      btn.appendChild(body);

      const tags = el("div", "bot-card-tags");
      const chSet = channelsByBot.get(bot.slug);
      if (chSet && chSet.has("discord")) tags.appendChild(el("span", "channel-tag is-discord", "D"));
      if (chSet && chSet.has("slack")) tags.appendChild(el("span", "channel-tag is-slack", "S"));
      if ((pendingByBot.get(bot.slug) || 0) > 0) {
        const dot = el("span", "bot-pending-dot");
        dot.setAttribute("aria-label", t("statusNeedsConfirm"));
        tags.appendChild(dot);
      }
      if (tags.childNodes.length > 0) btn.appendChild(tags);

      btn.addEventListener("click", (function (slug) {
        return function () { switchBot(slug, false); };
      })(bot.slug));
      dom.botSwitcher.appendChild(btn);
    }

    // Active Sessions Quick-Jump
    const activeSessions = state.sessions.filter(function (s) { return s.status !== "archived"; });
    dom.sidebarSessionsCount.textContent = String(activeSessions.length);
    clearNode(dom.sidebarSessionList);
    if (activeSessions.length === 0) {
      dom.sidebarSessionList.appendChild(el("p", "sidebar-empty-hint", t("sidebarSessionsEmpty")));
    } else {
      for (let i = 0; i < Math.min(activeSessions.length, 6); i += 1) {
        const s = activeSessions[i];
        const isSel = String(state.selectedSessionId) === String(s.id) && state.activeView === "chat";
        const item = el("button", "sidebar-session-item" + (isSel ? " is-selected" : ""));
        item.type = "button";
        const dotCls = "sidebar-session-dot" + (s.status === "paused" ? " is-paused" : (" is-" + safeStr(s.kind)));
        item.appendChild(el("span", dotCls));
        item.appendChild(el("span", "sidebar-session-title", safeStr(s.title)));
        item.addEventListener("click", (function (sid) {
          return function () { openSessionInChat(sid); };
        })(s.id));
        dom.sidebarSessionList.appendChild(item);
      }
    }

    renderTeamBadge();

    // Nav Badges
    if (activeSessions.length > 0) {
      dom.navSessionsBadge.hidden = false;
      dom.navSessionsBadge.className = "nav-badge";
      dom.navSessionsBadge.textContent = String(activeSessions.length);
    } else {
      dom.navSessionsBadge.hidden = true;
    }

    const runningListeners = state.channels.filter(function (ch) { return ch.listener && ch.listener.running; }).length;
    if (runningListeners > 0) {
      dom.navChannelsBadge.hidden = false;
      dom.navChannelsBadge.className = "nav-badge is-ok";
      dom.navChannelsBadge.textContent = String(runningListeners);
    } else if (state.channels.length > 0) {
      dom.navChannelsBadge.hidden = false;
      dom.navChannelsBadge.className = "nav-badge";
      dom.navChannelsBadge.textContent = String(state.channels.length);
    } else {
      dom.navChannelsBadge.hidden = true;
    }

    const c = state.counts;
    const activeTasksCount = c.queued + c.running + c.needs_confirm;
    if (c.needs_confirm > 0) {
      dom.navTasksBadge.hidden = false;
      dom.navTasksBadge.className = "nav-badge is-confirm";
      dom.navTasksBadge.textContent = String(c.needs_confirm);
      dom.mobTasksBadge.hidden = false;
      dom.mobTasksBadge.textContent = String(c.needs_confirm);
    } else if (activeTasksCount > 0) {
      dom.navTasksBadge.hidden = false;
      dom.navTasksBadge.className = "nav-badge";
      dom.navTasksBadge.textContent = String(activeTasksCount);
      dom.mobTasksBadge.hidden = false;
      dom.mobTasksBadge.textContent = String(activeTasksCount);
    } else {
      dom.navTasksBadge.hidden = true;
      dom.mobTasksBadge.hidden = true;
    }

    const ev = state.evolve;
    const pendingSkills = (ev && ev.skills && Array.isArray(ev.skills.pending_confirm)) ? ev.skills.pending_confirm.length : 0;
    if (pendingSkills > 0) {
      dom.navSkillsBadge.hidden = false;
      dom.navSkillsBadge.className = "nav-badge is-confirm";
      dom.navSkillsBadge.textContent = String(pendingSkills);
    } else {
      dom.navSkillsBadge.hidden = true;
    }

    const onto = ev && ev.ontology ? ev.ontology : null;
    if (onto) {
      dom.navOntologyBadge.hidden = false;
      const halted = onto.drift && onto.drift.drift_halted;
      dom.navOntologyBadge.className = "nav-badge" + (halted ? " is-danger" : "");
      dom.navOntologyBadge.textContent = halted ? "HALT" : ("v" + Number((onto.drift && onto.drift.latest_version) || (onto.kg_storage && onto.kg_storage.schema_version) || 1));
    } else {
      dom.navOntologyBadge.hidden = true;
    }

    const jev = ev && ev.jev ? ev.jev : null;
    if (jev && jev.mode) {
      dom.navJevBadge.hidden = false;
      dom.navJevBadge.className = "nav-badge" + (jev.mode !== "off" ? " is-ok" : "");
      dom.navJevBadge.textContent = jev.mode;
    } else {
      dom.navJevBadge.hidden = true;
    }

    const cua = ev && ev.cua ? ev.cua : null;
    if (cua) {
      dom.navCuaBadge.hidden = false;
      dom.navCuaBadge.className = "nav-badge" + (cua.enabled ? " is-ok" : "");
      dom.navCuaBadge.textContent = cua.enabled ? "on" : "off";
    } else {
      dom.navCuaBadge.hidden = true;
    }

    clearNode(dom.sidebarBotSummary);
    const activeBot = getSelectedBotObj();
    if (!activeBot) { dom.sidebarBotSummary.hidden = true; return; }
    dom.sidebarBotSummary.hidden = false;
    const addRow = function (label, val) {
      const r = el("div", "summary-row");
      r.appendChild(el("span", "summary-key", label));
      r.appendChild(el("span", "summary-val", val));
      dom.sidebarBotSummary.appendChild(r);
    };
    if (activeBot.access_mode) addRow(t("summaryAccess"), activeBot.access_mode);
    addRow(t("summaryRoute"), truncate([activeBot.provider, activeBot.model].filter(Boolean).join("/") || "auto", 24));
    if (activeBot.effective_thinking) {
      addRow(t("summaryThinking"), activeBot.effective_thinking);
    }
    if (state.router && state.router.configured) {
      addRow(t("summaryRouter"), safeStr(state.router.strategy) + " · " + Number(state.router.route_count || 0));
    }
  }

  function renderTopbar() {
    dom.topbarTitle.textContent = t(viewTitleKey(state.activeView));
    const bot = getSelectedBotObj();
    if (bot && state.activeView !== "team") {
      dom.topbarBotPill.hidden = false;
      dom.topbarBotPill.textContent = "@" + bot.slug;
    } else {
      dom.topbarBotPill.hidden = true;
    }
    const pendingSkills = (state.evolve && state.evolve.skills && Array.isArray(state.evolve.skills.pending_confirm))
      ? state.evolve.skills.pending_confirm.length
      : 0;
    const totalNeedsYou = Number(state.counts.needs_confirm || 0) + pendingSkills + teamQuestions();
    dom.needsYouBtn.hidden = totalNeedsYou === 0;
    // On a narrow phone there is no room for both.
    dom.topbarBotPill.classList.toggle("is-beside-waiting", totalNeedsYou > 0);
    dom.needsYouCount.textContent = String(totalNeedsYou);
  }

  function makeStatCard(label, value, note, toneClass, smallValue) {
    const card = el("div", "stat-card" + (toneClass ? " " + toneClass : ""));
    card.appendChild(el("span", "stat-card-label", label));
    card.appendChild(el("span", "stat-card-value" + (smallValue ? " is-sm" : ""), safeStr(value)));
    if (note) card.appendChild(el("span", "stat-card-note", safeStr(note)));
    return card;
  }

  /* --- First steps, on top of the first page --- */
  function anAiIsConnected() {
    const agents = state.agents && Array.isArray(state.agents.agents) ? state.agents.agents : [];
    return agents.some(function (a) { return a && a.logged_in; }) ||
      state.apiProviders.some(function (p) { return p && p.available; });
  }

  /* An answer of a real AI. A dry run and the stand-in of a home without an AI do not count. */
  function hasRealAnswer() {
    return Array.from(state.tasksById.values()).some(function (task) {
      return task && task.state === "done" && !task.dry_run && task.provider !== "mock";
    });
  }

  function startSteps() {
    // The host is the bot to talk to, even before the team is switched on.
    const host = teamUi.live ? safeStr(teamUi.live.host_slug) : "";
    const bot = host && findBot(host) ? host : state.selectedBot;
    // Bots of one's own are as good as the starter bots. A chosen team still has to be switched on.
    const own = !host && state.bots.length > 0;
    return [
      { id: "ai", done: anAiIsConnected(), title: t("startAi"), hint: t("startAiHint"), button: t("startAiBtn"), open: openAiSetup },
      {
        id: "bots", done: own || Boolean(teamHostSlug()), title: t(own ? "startOwnBot" : "startBots"),
        hint: tf("startBotsHint", { team: t("teamOn") }), button: t("startBotsBtn"), open: openStarterBots
      },
      {
        id: "talk", done: hasRealAnswer(), blocked: !bot,
        title: tf("startTalk", { name: bot ? botName(bot) : t("startHostName") }),
        hint: t(bot ? "startTalkHint" : "toastNoBot"),
        button: t("startTalkBtn"),
        open: function () { openChatWith(bot); }
      }
    ];
  }

  function renderStartSteps() {
    const box = dom.startSteps;
    // Only the owner at this computer can do these steps. Hidden or done once, they stay away.
    const steps = state.isOwner && !safeStorageGet(STORAGE_START_KEY) ? startSteps() : [];
    if (steps.length > 0 && steps.every(function (s) { return s.done; })) safeStorageSet(STORAGE_START_KEY, "done");
    // The list of AIs comes a moment later: until then, step 1 alone does not open the block.
    const aiKnown = Boolean(state.agents);
    const open = steps.some(function (s) { return !s.done && (aiKnown || s.id !== "ai"); });
    const sig = open ? JSON.stringify([state.lang, aiKnown, steps]) : "";
    box.hidden = !open;
    if (box.getAttribute("data-sig") === sig) return;
    box.setAttribute("data-sig", sig);
    const restoreFocus = captureActionFocus(box);
    clearNode(box);
    if (!open) return;
    const head = el("div", "card-head");
    const copy = el("div", "");
    const title = el("h3", "card-title", t("startTitle"));
    title.id = "start-steps-title";
    copy.appendChild(title);
    copy.appendChild(el("p", "view-subtitle", t("startSubtitle")));
    head.appendChild(copy);
    head.appendChild(makeButton("start-hide", "btn-ghost btn-xs", t("startHide"), function () {
      safeStorageSet(STORAGE_START_KEY, "hidden");
      renderStartSteps();
      dom.sessionCreateToggle.focus();
    }));
    box.appendChild(head);
    const list = el("ol", "start-list");
    const next = aiKnown ? steps.find(function (s) { return !s.done; }) : null;
    steps.forEach(function (s, i) {
      const row = el("li", "start-step" + (s.done ? " is-done" : ""));
      const mark = el("span", "start-mark");
      mark.setAttribute("aria-hidden", "true");
      if (s.done) mark.appendChild(makeSvgIcon("check", "is-sm"));
      else mark.textContent = String(i + 1);
      row.appendChild(mark);
      const text = el("div", "start-text");
      text.appendChild(el("span", "sr-only", tf(s.done ? "startStepDone" : "startStep", { n: i + 1 }) + ": "));
      text.appendChild(el("strong", "", s.title));
      text.appendChild(el("span", "form-hint", s.hint));
      row.appendChild(text);
      row.appendChild(makeButton("start-" + s.id, (s === next ? "btn-primary" : "btn-ghost") + " btn-sm", s.button, s.open, s.blocked));
      list.appendChild(row);
    });
    box.appendChild(list);
    restoreFocus();
  }

  function openAiSetup() {
    setActiveView("jev");
    dom.agentsRouterSection.focus();
  }

  async function openStarterBots() {
    teamUi.open.add("starters");
    setActiveView("team");
    await loadTeam();
    if (state.activeView !== "team") return;
    renderTeamView(true);
    const cfg = teamConfig();
    focusAction(cfg.host_slug && cfg.workers.length > 0 ? "team-enabled" : "starters-add", true);
  }

  function openChatWith(slug) {
    if (slug) switchBot(slug, false);
    setActiveView("chat");
    dom.promptInput.focus();
  }

  /* Sessions & Orchestrator View */
  function renderSessionsView() {
    renderStartSteps();
    const orch = state.orch || {};
    const backendName = safeStr(orch.resolved || orch.configured || "headless");
    const backendAvail = orch.tmux_available ? t("kpiAvailable") : (backendName === "headless" ? t("kpiAvailable") : t("kpiUnavailable"));
    const listenerCount = state.channels.filter(function (ch) { return ch.listener && ch.listener.running; }).length;
    const ex = state.executor || { enabled: false, dry_run: false };
    const exLabel = !ex.enabled ? t("execObserver") : (ex.dry_run ? t("execDryRun") : t("execLive"));

    clearNode(dom.sessionsKpiBar);
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiBackend"), backendName, backendAvail, orch.tmux_available ? "is-ok" : "is-accent", true));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiBots"), state.bots.length, "", ""));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiListeners"), listenerCount, tf("kpiChannels", { n: state.channels.length }), listenerCount > 0 ? "is-ok" : ""));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiRooms"), state.rooms.length, "", state.rooms.length > 0 ? "is-accent" : ""));
    dom.sessionsKpiBar.appendChild(makeStatCard(t("kpiExecutor"), exLabel, "", ex.enabled && !ex.dry_run ? "is-ok" : "", true));

    // Filter Tabs
    const restoreTabFocus = captureActionFocus(dom.sessionsFilterBar);
    clearNode(dom.sessionsFilterBar);
    for (let i = 0; i < SESSION_FILTERS.length; i += 1) {
      const f = SESSION_FILTERS[i];
      const count = f === "archived"
        ? (state.archivedSessionsLoaded ? state.archivedSessions.length : state.sessions.filter(function (s) { return s.status === "archived"; }).length)
        : state.sessions.filter(function (s) {
          if (f === "all") return s.status !== "archived";
          return s.kind === f && s.status !== "archived";
        }).length;
      const lbl = f === "all" ? t("filterAll") : (f === "archived" ? t("filterArchived") : kindLabel(f));
      const btn = el("button", "filter-tab-btn" + (state.sessionFilter === f ? " is-active" : ""));
      btn.type = "button";
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", state.sessionFilter === f ? "true" : "false");
      btn.setAttribute("data-action", "session-filter:" + f);
      btn.appendChild(el("span", "", lbl));
      // Until the archived sessions are loaded, nobody knows how many there are.
      if (f !== "archived" || state.archivedSessionsLoaded) btn.appendChild(el("span", "filter-tab-count", String(count)));
      btn.addEventListener("click", (function (fk) {
        return function () {
          state.sessionFilter = fk;
          renderSessionsView();
          if (fk === "archived") loadArchivedSessions({ force: true });
        };
      })(f));
      dom.sessionsFilterBar.appendChild(btn);
    }
    restoreTabFocus();

    // Sessions Grid (skip replacing a held card to preserve active typing)
    const filtered = state.sessionFilter === "archived"
      ? (state.archivedSessionsLoaded ? state.archivedSessions : state.sessions.filter(function (s) { return s.status === "archived"; }))
      : state.sessions.filter(function (s) {
        if (state.sessionFilter === "all") return s.status !== "archived";
        return s.kind === state.sessionFilter && s.status !== "archived";
      });
    const restoreFocus = captureActionFocus(dom.sessionsGrid);

    if (filtered.length === 0) {
      clearNode(dom.sessionsGrid);
      const none = state.sessionFilter === "all" && state.sessions.length === 0;
      const empty = el("div", "empty-state", t(none ? "sessionsNone" : "sessionsEmpty"));
      const cta = el("button", "btn btn-primary btn-sm", t("sessionsEmptyCta"));
      cta.type = "button";
      cta.addEventListener("click", function () {
        dom.sessionCreateCard.hidden = false;
        dom.sessionCreateToggle.setAttribute("aria-expanded", "true");
        syncFormOptions();
        dom.scTitle.focus();
      });
      empty.appendChild(cta);
      dom.sessionsGrid.appendChild(empty);
    } else {
      const existingById = Object.create(null);
      const oldNodes = Array.prototype.slice.call(dom.sessionsGrid.children);
      for (let i = 0; i < oldNodes.length; i += 1) {
        const sid = oldNodes[i].getAttribute("data-session-card");
        if (sid) existingById[sid] = oldNodes[i];
        else dom.sessionsGrid.removeChild(oldNodes[i]);
      }
      const desiredIds = new Set();
      const inOrder = [];
      let held = false;
      for (let i = 0; i < filtered.length; i += 1) {
        const s = filtered[i];
        const sid = String(s.id);
        desiredIds.add(sid);
        const existing = existingById[sid] || null;
        if (existing && isCardHeld(existing)) { held = true; state.dirty.sessions = true; continue; }
        const card = buildSessionCard(s);
        if (existing) dom.sessionsGrid.replaceChild(card, existing);
        else dom.sessionsGrid.appendChild(card);
        inOrder.push(card);
      }
      Object.keys(existingById).forEach(function (sid) {
        if (!desiredIds.has(sid) && existingById[sid].parentNode === dom.sessionsGrid) {
          dom.sessionsGrid.removeChild(existingById[sid]);
        }
      });
      // New cards were added at the end. A held card stays where it is, and so do the others.
      if (!held) inOrder.forEach(function (card) { dom.sessionsGrid.appendChild(card); });
      restoreFocus();
    }

    renderFleetBots();
    renderFleetRooms();
  }

  function buildSessionCard(s) {
    const sid = String(s.id);
    const draft = state.sessionDrafts[sid] || {};
    const card = el("div", "session-card is-active-kind-" + safeStr(s.kind || "direct"));
    card.setAttribute("data-session-card", sid);

    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(makeKindBadge(s.kind));
    left.appendChild(el("span", "status-pill status-" + safeStr(s.status || "active"), knownText("sessionStatus_", s.status || "active")));
    if (s.listener && s.listener.running) {
      left.appendChild(el("span", "badge badge-live", t("pollRunning")));
    }
    if (s.pending_confirm_count > 0) {
      left.appendChild(el("span", "badge badge-confirm", s.pending_confirm_count + " " + t("needsYou")));
    }
    head.appendChild(left);
    head.appendChild(el("span", "task-time", formatTimestamp(s.updated_at || s.created_at, true)));
    card.appendChild(head);

    card.appendChild(el("h4", "session-title", safeStr(s.title)));

    const meta = el("div", "session-meta-row");
    if (s.bot_slug) meta.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(s.bot_slug)));
    if (s.channel_name) meta.appendChild(el("span", "meta-pill", "#" + safeStr(s.channel_name)));
    if (s.room && s.room.name) meta.appendChild(el("span", "meta-pill", t("kindRoom") + ": " + safeStr(s.room.name)));
    if (s.task_count > 0) meta.appendChild(el("span", "meta-pill", tf("sessionTasks", { n: s.task_count })));
    if (s.room && s.room.active_handoff_count > 0) {
      meta.appendChild(el("span", "meta-pill is-warn", s.room.active_handoff_count + " " + t("roomActiveLabel")));
    }
    card.appendChild(meta);

    // Inline Bot / Mode / Thinking controls
    const cfg = el("div", "session-config-grid");
    const botSel = el("select", "select-input input-sm");
    botSel.setAttribute("aria-label", s.title + " bot");
    for (let i = 0; i < state.bots.length; i += 1) {
      const opt = el("option", "", "@" + state.bots[i].slug);
      opt.value = state.bots[i].slug;
      if (state.bots[i].slug === (draft.bot_slug || s.bot_slug)) opt.selected = true;
      botSel.appendChild(opt);
    }
    const modeInp = el("input", "text-input input-sm mono-input");
    modeInp.type = "text";
    modeInp.placeholder = t("labelMode");
    modeInp.value = draft.mode !== undefined ? draft.mode : safeStr(s.mode);
    const thinkSel = el("select", "select-input input-sm");
    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const defOpt = el("option", "", t("defaultOption"));
    defOpt.value = "";
    thinkSel.appendChild(defOpt);
    for (let i = 0; i < levels.length; i += 1) {
      const opt = el("option", "", levels[i]);
      opt.value = levels[i];
      if (levels[i] === (draft.thinking !== undefined ? draft.thinking : safeStr(s.thinking))) opt.selected = true;
      thinkSel.appendChild(opt);
    }
    const saveDraft = function () {
      const prev = state.sessionDrafts[sid] || {};
      state.sessionDrafts[sid] = Object.assign({}, prev, {
        bot_slug: botSel.value,
        mode: modeInp.value,
        thinking: thinkSel.value
      });
    };
    botSel.addEventListener("change", saveDraft);
    modeInp.addEventListener("input", saveDraft);
    thinkSel.addEventListener("change", saveDraft);
    if (s.kind !== "room") cfg.appendChild(botSel);
    cfg.appendChild(modeInp);
    cfg.appendChild(thinkSel);
    card.appendChild(cfg);

    // Write to the bot or the room, or post in the channel
    const isChannel = s.kind === "discord" || s.kind === "slack";
    const writeLabel = tf("sessionWrite_" + (isChannel ? "channel" : (s.kind === "room" ? "room" : "direct")), { bot: roomCallExample(getRoomById(s.room_id)) });
    const dispRow = el("div", "session-dispatch-row" + (isChannel ? " is-channel" : ""));
    const dispInp = el("input", "text-input input-sm");
    dispInp.type = "text";
    dispInp.placeholder = writeLabel;
    dispInp.setAttribute("aria-label", safeStr(s.title) + " " + writeLabel);
    dispInp.value = typeof draft.dispatch === "string" ? draft.dispatch : "";
    dispInp.addEventListener("input", function () {
      const prev = state.sessionDrafts[sid] || {};
      state.sessionDrafts[sid] = Object.assign({}, prev, { dispatch: dispInp.value });
    });
    const dispBtn = el("button", "btn " + (isChannel ? "btn-ghost" : "btn-primary") + " btn-xs", t(isChannel ? "sessionPostBtn" : "sessionDispatchBtn"));
    dispBtn.type = "button";
    dispBtn.setAttribute("data-action", "session-dispatch:" + sid);
    const submitDispatch = async function () {
      if (dispBtn.disabled) return;
      const prompt = dispInp.value.trim();
      if (!prompt) { showToast(t("toastEmptyPrompt"), "warn"); return; }
      dispBtn.disabled = true;
      card.setAttribute("data-busy", "1");
      let ok = false;
      try {
        ok = await dispatchSession(s.id, prompt, "send");
      } finally {
        dispBtn.disabled = false;
        card.removeAttribute("data-busy");
        scheduleRender({ sessions: true });
      }
      if (ok) {
        dispInp.value = "";
        if (state.sessionDrafts[sid]) {
          delete state.sessionDrafts[sid].dispatch;
          if (Object.keys(state.sessionDrafts[sid]).length === 0) delete state.sessionDrafts[sid];
        }
      }
    };
    const ask = function () { askInSession(s.id, dispInp.value.trim()); };
    dispBtn.addEventListener("click", submitDispatch);
    dispInp.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key !== "Enter") return;
      e.preventDefault();
      // In a channel, Enter must not publish a question that was meant for the bot.
      if (isChannel && dispInp.value.trim()) ask();
      else submitDispatch();
    });
    dispRow.appendChild(dispInp);
    // What a button does stands below, because a touch screen shows no tooltip.
    const hints = el("div", "session-hints");
    const addButton = function (btn, hint) {
      dispRow.appendChild(btn);
      if (!hint) return;
      const line = el("p", "form-hint");
      line.id = "hint-" + hint + "-" + sid;
      line.appendChild(el("strong", "", btn.textContent + ": "));
      line.appendChild(el("span", "", t(hint)));
      hints.appendChild(line);
      btn.setAttribute("aria-describedby", line.id);
    };
    if (isChannel) addButton(makeButton("session-ask:" + sid, "btn-primary btn-xs", t("sessionAskBtn"), ask), "sessionAskHint");
    addButton(dispBtn, isChannel ? "sessionPostHint" : "");
    if (isChannel) {
      addButton(makeButton("session-poll:" + sid, "btn-ghost btn-xs", t("sessionPollOnceBtn"), function () {
        dispatchSession(s.id, "", "poll_once");
      }), "sessionPollOnceHint");
    }
    card.appendChild(dispRow);
    if (isChannel) card.appendChild(hints);

    // Actions Row
    const actions = el("div", "session-actions");
    const leftActs = el("div", "session-actions-group");
    const openBtn = el("button", "btn btn-accent btn-xs", t("sessionOpen"));
    openBtn.type = "button";
    openBtn.setAttribute("data-action", "session-open:" + sid);
    openBtn.addEventListener("click", function () { openSessionInChat(s.id); });
    leftActs.appendChild(openBtn);

    const saveBtn = el("button", "btn btn-ghost btn-xs", t("sessionSave"));
    saveBtn.type = "button";
    saveBtn.setAttribute("data-action", "session-save:" + sid);
    saveBtn.addEventListener("click", function () {
      const patch = { mode: modeInp.value.trim() || null, thinking: thinkSel.value || null };
      if (s.kind !== "room" && botSel.value) patch.bot_slug = botSel.value;
      updateSession(s.id, patch);
    });
    leftActs.appendChild(saveBtn);
    actions.appendChild(leftActs);

    const rightActs = el("div", "session-actions-group");
    if (s.status === "archived") {
      const resBtn = el("button", "btn btn-ghost btn-xs", t("sessionRestore"));
      resBtn.type = "button";
      resBtn.setAttribute("data-action", "session-restore:" + sid);
      resBtn.addEventListener("click", function () { updateSession(s.id, { status: "active" }); });
      rightActs.appendChild(resBtn);
    } else {
      const pBtn = el("button", "btn btn-ghost btn-xs", s.status === "paused" ? t("sessionResume") : t("sessionPause"));
      pBtn.type = "button";
      pBtn.setAttribute("data-action", "session-pause:" + sid);
      pBtn.addEventListener("click", function () {
        updateSession(s.id, { status: s.status === "paused" ? "active" : "paused" });
      });
      rightActs.appendChild(pBtn);
      const archBtn = el("button", "btn btn-ghost btn-xs", t("sessionArchive"));
      archBtn.type = "button";
      archBtn.setAttribute("data-action", "session-archive:" + sid);
      archBtn.addEventListener("click", function () { updateSession(s.id, { status: "archived" }); });
      rightActs.appendChild(archBtn);
    }
    const delKey = "del_session:" + sid;
    const isConfirmDel = state.pendingConfirmKey === delKey;
    const delBtn = el("button", "btn btn-danger btn-xs", isConfirmDel ? t("sessionConfirmDelete") : t("sessionDelete"));
    delBtn.type = "button";
    delBtn.setAttribute("data-action", "session-delete:" + sid);
    delBtn.addEventListener("click", function () {
      if (isConfirmDel) deleteSession(s.id);
      else { state.pendingConfirmKey = delKey; renderSessionsView(); }
    });
    rightActs.appendChild(delBtn);
    actions.appendChild(rightActs);
    card.appendChild(actions);
    return card;
  }

  function renderFleetBots() {
    if (isCardHeld(dom.fleetBotsGrid)) { state.dirty.sessions = true; return; }
    const restoreFocus = captureActionFocus(dom.fleetBotsGrid);
    clearNode(dom.fleetBotsGrid);
    if (state.bots.length === 0) {
      dom.fleetBotsGrid.appendChild(el("div", "empty-state", t("fleetBotsEmpty")));
      return;
    }
    for (let i = 0; i < state.bots.length; i += 1) {
      const b = state.bots[i];
      const card = el("div", "glass-card");
      const head = el("div", "card-head");
      const left = el("div", "confirm-card-idline");
      left.appendChild(makeBotAvatar(b, ""));
      const titles = el("div");
      titles.appendChild(el("div", "agent-name", safeStr(b.name || b.slug)));
      titles.appendChild(el("div", "mono-cell agent-slug", "@" + safeStr(b.slug)));
      left.appendChild(titles);
      head.appendChild(left);
      if (b.paused) head.appendChild(el("span", "badge badge-danger", t("botPaused")));
      card.appendChild(head);

      const meta = el("div", "session-meta-row");
      if (b.access_mode) meta.appendChild(el("span", "meta-pill", safeStr(b.access_mode)));
      const rt = [b.provider, b.model].filter(Boolean).join("/") || "auto";
      meta.appendChild(el("span", "meta-pill", truncate(rt, 28)));
      if (b.effective_thinking) meta.appendChild(el("span", "meta-pill is-thinking", safeStr(b.effective_thinking)));
      card.appendChild(meta);
      if (b.description) card.appendChild(el("div", "confirm-context", truncate(botDescription(b), 100)));

      const acts = el("div", "session-actions-group");
      const pBtn = el("button", "btn btn-ghost btn-xs", b.paused ? t("botResume") : t("botPause"));
      pBtn.type = "button";
      pBtn.setAttribute("data-action", "bot-pause:" + b.slug);
      pBtn.addEventListener("click", (function (slug, isPaused) {
        return function () { toggleBotPause(slug, !isPaused); };
      })(b.slug, Boolean(b.paused)));
      acts.appendChild(pBtn);

      acts.appendChild(makeButton("bot-edit-open:" + b.slug, "btn-ghost btn-xs", t("botEdit"), (function (slug) {
        return function () { openBotEditor(slug); };
      })(b.slug)));

      const rmKey = "del_bot:" + b.slug;
      const confirming = state.pendingConfirmKey === rmKey;
      const rmBtn = el("button", "btn btn-danger btn-xs", confirming ? t("botConfirmRemove") : t("botRemove"));
      rmBtn.type = "button";
      rmBtn.setAttribute("data-action", "bot-remove:" + b.slug);
      rmBtn.addEventListener("click", (function (slug, k, isConf) {
        return function () {
          if (isConf) removeBot(slug);
          else { state.pendingConfirmKey = k; renderFleetBots(); }
        };
      })(b.slug, rmKey, confirming));
      acts.appendChild(rmBtn);
      const loss = confirming ? teamLossText(b.slug) : "";
      if (loss) {
        const warning = el("div", "alert-banner is-warn", loss);
        warning.id = "bot-remove-loss";
        rmBtn.setAttribute("aria-describedby", warning.id);
        card.appendChild(warning);
      }
      card.appendChild(acts);
      dom.fleetBotsGrid.appendChild(card);
    }
    restoreFocus();
  }

  function renderFleetRooms() {
    if (isCardHeld(dom.fleetRoomsGrid)) { state.dirty.sessions = true; return; }
    const restoreFocus = captureActionFocus(dom.fleetRoomsGrid);
    clearNode(dom.fleetRoomsGrid);
    if (state.rooms.length === 0) {
      dom.fleetRoomsGrid.appendChild(el("div", "empty-state", t("roomsEmpty")));
      return;
    }
    for (let i = 0; i < state.rooms.length; i += 1) {
      const rm = state.rooms[i];
      const card = el("div", "glass-card");
      const head = el("div", "card-head");
      const left = el("div", "confirm-card-idline");
      left.appendChild(makeKindBadge("room"));
      left.appendChild(el("h4", "card-title", safeStr(rm.name)));
      head.appendChild(left);
      if (rm.active_handoff_count > 0) {
        head.appendChild(el("span", "badge badge-confirm", rm.active_handoff_count + " " + t("roomActiveLabel")));
      }
      card.appendChild(head);

      const meta = el("div", "session-meta-row");
      const members = Array.isArray(rm.members) ? rm.members : [];
      for (let m = 0; m < members.length; m += 1) {
        meta.appendChild(el("span", "meta-pill is-bot", "@" + members[m]));
      }
      meta.appendChild(el("span", "meta-pill", Number(rm.message_count || 0) + " " + t("roomMessagesLabel")));
      meta.appendChild(el("span", "meta-pill", Number(rm.handoff_count || 0) + " " + t("roomHandoffsLabel")));
      meta.appendChild(el("span", "meta-pill", tf("roomLimits", { hops: Number(rm.max_hops || 4), turns: Number(rm.max_turns || 8) })));
      card.appendChild(meta);

      const acts = el("div", "session-actions-group");
      const openBtn = el("button", "btn btn-accent btn-xs", t("roomOpen"));
      openBtn.type = "button";
      openBtn.setAttribute("data-action", "room-open:" + rm.id);
      openBtn.addEventListener("click", (function (room) {
        return function () {
          const matching = state.sessions.find(function (s) { return s.kind === "room" && String(s.room_id) === String(room.id); });
          if (matching) openSessionInChat(matching.id);
          else openRoomInChat(room.id);
        };
      })(rm));
      acts.appendChild(openBtn);

      const stopBtn = el("button", "btn btn-confirm btn-xs", t("roomStop"));
      stopBtn.type = "button";
      stopBtn.setAttribute("data-action", "room-stop:" + rm.id);
      stopBtn.addEventListener("click", (function (rid) {
        return function () { stopRoom(rid); };
      })(rm.id));
      acts.appendChild(stopBtn);

      const rmKey = "del_room:" + rm.id;
      const confirming = state.pendingConfirmKey === rmKey;
      const rmBtn = el("button", "btn btn-danger btn-xs", confirming ? t("roomConfirmRemove") : t("roomRemove"));
      rmBtn.type = "button";
      rmBtn.setAttribute("data-action", "room-remove:" + rm.id);
      rmBtn.addEventListener("click", (function (rid, k, isConf) {
        return function () {
          if (isConf) removeRoom(rid);
          else { state.pendingConfirmKey = k; renderFleetRooms(); }
        };
      })(rm.id, rmKey, confirming));
      acts.appendChild(rmBtn);
      card.appendChild(acts);
      dom.fleetRoomsGrid.appendChild(card);
    }
    restoreFocus();
  }

  /* Discord & Slack Channels View */
  function renderChannelsView() {
    // Dynamic Webhook Ingress Banner (zero literal schemes!)
    const restoreIngressFocus = captureActionFocus(dom.ingressBanner);
    clearNode(dom.ingressBanner);
    const iHead = el("div", "card-head");
    const iTitles = el("div");
    iTitles.appendChild(el("h3", "card-title", t("ingressTitle")));
    iTitles.appendChild(el("p", "sub-section-subtitle", t("ingressSubtitle")));
    iHead.appendChild(iTitles);
    dom.ingressBanner.appendChild(iHead);

    const grid = el("div", "ingress-grid");
    const hosting = hostingUi.data;
    const publicOrigin = safeStr(hosting && hosting.public_origin);
    const origin = publicOrigin || window.location.origin;
    if (hosting && !publicOrigin) {
      const note = el("div", "alert-banner is-info team-banner");
      note.appendChild(el("span", "", t("ingressLocalOnly")));
      note.appendChild(makeButton("ingress-address", "btn-ghost btn-xs", t("ingressSetAddress"), openHostingAddress));
      dom.ingressBanner.appendChild(note);
    }
    const makeIngressItem = function (platform, pathStr, sigLabel) {
      const item = el("div", "ingress-item");
      const h = el("div", "ingress-item-head");
      h.appendChild(makeKindBadge(platform));
      h.appendChild(el("span", "badge badge-live", sigLabel));
      item.appendChild(h);
      const url = origin + safeStr(pathStr);
      const row = el("div", "ingress-url-row");
      row.appendChild(el("code", "ingress-url-code", url));
      const cBtn = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
      cBtn.type = "button";
      cBtn.setAttribute("data-action", "ingress-copy:" + platform);
      cBtn.setAttribute("aria-label", t("agentsCopyBtn") + ": " + url);
      cBtn.addEventListener("click", function () { copyText(url); });
      row.appendChild(cBtn);
      item.appendChild(row);
      return item;
    };
    grid.appendChild(makeIngressItem("slack", state.ingressPaths.slack, t("ingressSlackSig")));
    grid.appendChild(makeIngressItem("discord", state.ingressPaths.discord, t("ingressDiscordSig")));
    dom.ingressBanner.appendChild(grid);
    restoreIngressFocus();

    // Channel Cards Grid (skip replacing a held card during SSE)
    const restoreFocus = captureActionFocus(dom.channelsGrid);

    if (state.channels.length === 0) {
      clearNode(dom.channelsGrid);
      const empty = el("div", "empty-state", t("channelsEmpty"));
      const cta = el("button", "btn btn-primary btn-sm", t("connectChannelBtn"));
      cta.type = "button";
      cta.addEventListener("click", function () { openChannelCreateForm(null); });
      empty.appendChild(cta);
      dom.channelsGrid.appendChild(empty);
      return;
    }

    const existingByName = Object.create(null);
    const oldNodes = Array.prototype.slice.call(dom.channelsGrid.children);
    for (let i = 0; i < oldNodes.length; i += 1) {
      const nm = oldNodes[i].getAttribute("data-channel-card");
      if (nm) existingByName[nm] = oldNodes[i];
      else dom.channelsGrid.removeChild(oldNodes[i]);
    }
    const desired = new Set();
    for (let i = 0; i < state.channels.length; i += 1) {
      const ch = state.channels[i];
      desired.add(ch.name);
      const existing = existingByName[ch.name] || null;
      if (existing && isCardHeld(existing)) { state.dirty.channels = true; continue; }
      const card = buildChannelCard(ch);
      if (existing) dom.channelsGrid.replaceChild(card, existing);
      else dom.channelsGrid.appendChild(card);
    }
    Object.keys(existingByName).forEach(function (nm) {
      if (!desired.has(nm) && existingByName[nm].parentNode === dom.channelsGrid) {
        dom.channelsGrid.removeChild(existingByName[nm]);
      }
    });
    restoreFocus();
  }

  function makeEnvPill(label, envName, isSet) {
    const hasName = Boolean(safeStr(envName).trim());
    let cls = "env-pill";
    let status = t("envUnset");
    if (isSet === true) { cls += " is-ready"; status = t("envReady"); }
    else if (hasName) { cls += " is-missing"; status = t("envMissing"); }
    return el("span", cls, hasName ? (label + ": " + envName + " · " + status) : (label + ": " + status));
  }

  function buildChannelCard(ch) {
    const card = el("div", "glass-card channel-card");
    card.setAttribute("data-channel-card", ch.name);

    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(makeKindBadge(ch.kind));
    left.appendChild(el("h4", "card-title", safeStr(ch.name)));
    if (ch.bot_slug) left.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(ch.bot_slug)));
    if (ch.room_id) {
      const rm = getRoomById(ch.room_id);
      left.appendChild(el("span", "meta-pill", t("kindRoom") + ": " + safeStr(rm ? rm.name : ch.room_id)));
    }
    if (ch.require_mention) left.appendChild(el("span", "meta-pill", "@mention"));
    head.appendChild(left);
    if (ch.channel_id) head.appendChild(el("span", "mono-cell agent-slug", "id: " + safeStr(ch.channel_id)));
    card.appendChild(head);

    if (ch.problems.length > 0) {
      const first = ch.problems[0];
      const note = el("div", "alert-banner is-warn team-banner");
      note.appendChild(el("span", "", channelProblemText(ch.problems)));
      // A paired device may change neither.
      if (state.isOwner) {
        const inBot = isFixedInBot(first);
        note.appendChild(makeButton("channel-fix:" + ch.name, "btn-ghost btn-xs", t(inBot ? "channelFixBot" : "channelFixAi"), function () {
          if (inBot) openBotEditor(first.bot, "mode");
          else openAiSetup();
        }));
      }
      card.appendChild(note);
    }

    // Env Readiness Matrix
    const es = ch.env_status || {};
    const envRow = el("div", "channel-env-matrix");
    envRow.appendChild(makeEnvPill(t("envWebhook"), ch.webhook_env, es.webhook_env_set));
    envRow.appendChild(makeEnvPill(t("envToken"), ch.token_env, es.token_env_set));
    if (ch.kind === "slack") {
      envRow.appendChild(makeEnvPill(t("envSigning"), ch.signing_secret_env, es.signing_secret_env_set));
    } else {
      envRow.appendChild(makeEnvPill(t("envPubkey"), ch.public_key_env, es.public_key_env_set));
    }
    card.appendChild(envRow);

    // Live Polling Box
    const listener = ch.listener || {};
    const isRunning = Boolean(listener.running);
    const pDraft = state.channelPollDrafts[ch.name] || {
      interval_secs: Number(listener.interval_secs || 15),
      dry_run: Boolean(listener.dry_run)
    };
    const pollBox = el("div", "poll-box");
    const pHead = el("div", "poll-box-head");
    const pStatus = el("div", "confirm-card-idline");
    pStatus.appendChild(el("span", "poll-dot" + (isRunning ? " is-running" : "")));
    pStatus.appendChild(el("span", "badge " + (isRunning ? "badge-live" : "badge-neutral"), isRunning ? t("pollRunning") : t("pollIdle")));
    if (ch.cursor) pStatus.appendChild(el("span", "meta-pill", "cursor: " + truncate(safeStr(ch.cursor), 18)));
    pHead.appendChild(pStatus);

    const pControls = el("div", "poll-controls");
    const intLbl = el("label", "compact-control");
    intLbl.appendChild(el("span", "compact-label", t("pollIntervalLabel")));
    const intInp = el("input", "text-input poll-interval-input");
    intInp.type = "number";
    intInp.min = "5";
    intInp.max = "3600";
    intInp.value = String(pDraft.interval_secs);
    intInp.addEventListener("input", function () {
      pDraft.interval_secs = Math.max(5, Number(intInp.value || 15));
      state.channelPollDrafts[ch.name] = pDraft;
    });
    intLbl.appendChild(intInp);
    pControls.appendChild(intLbl);

    const dryLbl = el("label", "checkbox-label");
    const dryCb = document.createElement("input");
    dryCb.type = "checkbox";
    dryCb.checked = Boolean(pDraft.dry_run);
    dryCb.addEventListener("change", function () {
      pDraft.dry_run = dryCb.checked;
      state.channelPollDrafts[ch.name] = pDraft;
    });
    dryLbl.appendChild(dryCb);
    dryLbl.appendChild(el("span", "", t("pollDryRun")));
    pControls.appendChild(dryLbl);

    if (isRunning) {
      const stopBtn = el("button", "btn btn-danger btn-xs", t("pollStop"));
      stopBtn.type = "button";
      stopBtn.setAttribute("data-action", "channel-listen:" + ch.name);
      stopBtn.addEventListener("click", function () {
        channelAction(ch.name, "/listen/stop", {}, t("channelToastPollStop") + ch.name);
      });
      pControls.appendChild(stopBtn);
    } else {
      const startBtn = el("button", "btn btn-primary btn-xs", t("pollStart"));
      startBtn.type = "button";
      startBtn.setAttribute("data-action", "channel-listen:" + ch.name);
      startBtn.addEventListener("click", function () {
        const secs = Math.max(5, Number(intInp.value || 15));
        channelAction(ch.name, "/listen/start", { interval_secs: secs, dry_run: dryCb.checked }, t("channelToastPollStart") + ch.name);
      });
      pControls.appendChild(startBtn);
    }
    pHead.appendChild(pControls);
    pollBox.appendChild(pHead);

    const counters = el("div", "poll-counters");
    counters.appendChild(el("span", "", Number(listener.polls || 0) + " " + t("pollStatPolls")));
    counters.appendChild(el("span", "", Number(listener.fetched || 0) + " " + t("pollStatFetched")));
    counters.appendChild(el("span", "", Number(listener.dispatched || 0) + " " + t("pollStatDispatched")));
    counters.appendChild(el("span", "", Number(listener.replied || 0) + " " + t("pollStatReplied")));
    counters.appendChild(el("span", "", Number(listener.poll_errors || 0) + " " + t("pollStatErrors")));
    if (listener.last_poll_at) {
      counters.appendChild(el("span", "", t("pollLastAt") + ": " + formatTimestamp(listener.last_poll_at, true)));
    }
    pollBox.appendChild(counters);
    if (listener.last_error) {
      pollBox.appendChild(el("div", "msg-error", t("pollLastErr") + ": " + safeStr(listener.last_error)));
    }
    card.appendChild(pollBox);

    // Inline Send Message
    const sendRow = el("div", "channel-send-row");
    const sendInp = el("input", "text-input input-sm");
    sendInp.type = "text";
    sendInp.placeholder = t("channelSendPlaceholder");
    sendInp.setAttribute("aria-label", safeStr(ch.name) + " " + t("channelSendPlaceholder"));
    sendInp.value = typeof state.channelDrafts[ch.name] === "string" ? state.channelDrafts[ch.name] : "";
    sendInp.addEventListener("input", function () {
      state.channelDrafts[ch.name] = sendInp.value;
    });
    const sendBtn = el("button", "btn btn-ghost btn-xs", t("channelSendBtn"));
    sendBtn.type = "button";
    sendBtn.setAttribute("data-action", "channel-send:" + ch.name);
    const submitSend = async function () {
      if (sendBtn.disabled) return;
      const txt = sendInp.value.trim();
      if (!txt) { showToast(t("toastEmptyPrompt"), "warn"); return; }
      sendBtn.disabled = true;
      card.setAttribute("data-busy", "1");
      let ok = false;
      try {
        ok = await channelAction(ch.name, "/send", { text: txt, dry_run: state.executor.dry_run ? true : false }, t("channelToastSent"));
      } finally {
        sendBtn.disabled = false;
        card.removeAttribute("data-busy");
        scheduleRender({ channels: true });
      }
      if (ok) {
        sendInp.value = "";
        delete state.channelDrafts[ch.name];
      }
    };
    sendBtn.addEventListener("click", submitSend);
    sendInp.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter") {
        e.preventDefault();
        submitSend();
      }
    });
    sendRow.appendChild(sendInp);
    sendRow.appendChild(sendBtn);
    card.appendChild(sendRow);

    // Actions Row
    const acts = el("div", "session-actions");
    const leftActs = el("div", "session-actions-group");
    const testBtn = el("button", "btn btn-ghost btn-xs", t("channelTest"));
    testBtn.type = "button";
    testBtn.setAttribute("data-action", "channel-test:" + ch.name);
    testBtn.addEventListener("click", function () {
      channelAction(ch.name, "/test", { dry_run: state.executor.dry_run ? true : false }, t("channelToastTested") + ch.name);
    });
    leftActs.appendChild(testBtn);

    const editBtn = el("button", "btn btn-ghost btn-xs", t("channelEdit"));
    editBtn.type = "button";
    editBtn.setAttribute("data-action", "channel-edit:" + ch.name);
    editBtn.addEventListener("click", function () { openChannelCreateForm(ch); });
    leftActs.appendChild(editBtn);

    const cursorBtn = el("button", "btn btn-ghost btn-xs", t("channelResetCursor"));
    cursorBtn.type = "button";
    cursorBtn.setAttribute("data-action", "channel-cursor:" + ch.name);
    cursorBtn.addEventListener("click", function () {
      channelAction(ch.name, "/reset-cursor", {}, t("channelToastCursorReset") + ch.name);
    });
    leftActs.appendChild(cursorBtn);

    const mkSessBtn = el("button", "btn btn-accent btn-xs", t("channelCreateSession"));
    mkSessBtn.type = "button";
    mkSessBtn.setAttribute("data-action", "channel-session:" + ch.name);
    mkSessBtn.addEventListener("click", async function () {
      const res = await apiFetch("/api/ui/sessions", {
        method: "POST",
        body: {
          title: ch.name + " (" + ch.kind + ")",
          kind: ch.kind,
          bot_slug: ch.bot_slug || state.selectedBot,
          channel_name: ch.name
        }
      });
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
      showToast(t("sessionToastCreated") + ch.name, "success");
      await loadOrch({ force: true });
      if (res.data && res.data.session) openSessionInChat(res.data.session.id);
    });
    leftActs.appendChild(mkSessBtn);
    acts.appendChild(leftActs);

    const rightActs = el("div", "session-actions-group");
    const expanded = state.expandedChannelAudit.has(ch.name);
    const auditBtn = el("button", "btn btn-ghost btn-xs", t("channelAuditToggle"));
    auditBtn.type = "button";
    auditBtn.setAttribute("data-action", "channel-audit:" + ch.name);
    auditBtn.addEventListener("click", function () {
      if (expanded) state.expandedChannelAudit.delete(ch.name);
      else state.expandedChannelAudit.add(ch.name);
      renderChannelsView();
    });
    rightActs.appendChild(auditBtn);

    const rmKey = "del_ch:" + ch.name;
    const confirming = state.pendingConfirmKey === rmKey;
    const rmBtn = el("button", "btn btn-danger btn-xs", confirming ? t("channelConfirmRemove") : t("channelRemove"));
    rmBtn.type = "button";
    rmBtn.setAttribute("data-action", "channel-remove:" + ch.name);
    rmBtn.addEventListener("click", function () {
      if (confirming) {
        state.pendingConfirmKey = null;
        channelAction(ch.name, "/remove", {}, t("channelToastRemoved") + ch.name);
      } else {
        state.pendingConfirmKey = rmKey;
        renderChannelsView();
      }
    });
    rightActs.appendChild(rmBtn);
    acts.appendChild(rightActs);
    card.appendChild(acts);

    if (expanded) {
      const panel = el("div", "channel-audit-panel");
      const evts = Array.isArray(ch.recent_events) ? ch.recent_events : [];
      const audits = Array.isArray(ch.recent_audit) ? ch.recent_audit : [];
      if (evts.length === 0 && audits.length === 0) {
        panel.appendChild(el("div", "form-hint", t("channelAuditEmpty")));
      } else {
        if (evts.length > 0) {
          panel.appendChild(el("span", "compact-label", t("channelRecentEvents") + " (" + evts.length + ")"));
          const eList = el("div", "audit-list");
          for (let i = 0; i < Math.min(evts.length, 8); i += 1) {
            const r = el("div", "audit-row");
            const top = el("div", "audit-row-top");
            top.appendChild(el("span", "mono-cell", safeStr(evts[i].event_id)));
            top.appendChild(el("span", "task-time", formatTimestamp(evts[i].created_at, false)));
            r.appendChild(top);
            eList.appendChild(r);
          }
          panel.appendChild(eList);
        }
        if (audits.length > 0) {
          panel.appendChild(el("span", "compact-label", t("channelRecentAudit") + " (" + audits.length + ")"));
          const aList = el("div", "audit-list");
          for (let i = 0; i < Math.min(audits.length, 8); i += 1) {
            const a = audits[i];
            const r = el("div", "audit-row");
            const top = el("div", "audit-row-top");
            top.appendChild(el("span", "mono-cell", safeStr(a.action)));
            top.appendChild(el("span", "task-time", formatTimestamp(a.created_at, false)));
            r.appendChild(top);
            if (a.detail) r.appendChild(el("div", "audit-row-reason", formatAuditDetail(a.detail)));
            aList.appendChild(r);
          }
          panel.appendChild(aList);
        }
      }
      card.appendChild(panel);
    }

    return card;
  }

  /* Chat & Multi-Bot Rooms */
  function renderChatSessionBar() {
    const activeSess = getActiveSession();
    const kind = activeSess ? safeStr(activeSess.kind) : (state.activeRoomDetail ? "room" : "direct");
    dom.chatSessionKindPill.className = "kind-badge is-" + (["direct", "discord", "slack", "room"].indexOf(kind) >= 0 ? kind : "direct");
    dom.chatSessionKindPill.textContent = kindLabel(kind);

    if (document.activeElement === dom.chatSessionSelect) return;
    const activeList = state.sessions.filter(function (s) { return s.status !== "archived"; });
    if (activeSess && activeList.indexOf(activeSess) < 0) activeList.unshift(activeSess);
    const room = !activeSess && state.activeRoomDetail ? state.activeRoomDetail.room : null;
    const sig = state.lang + "|" + safeStr(state.selectedSessionId) + "|" + JSON.stringify(room && [room.id, room.name]) + "|" + activeList.map(function (s) {
      return safeStr(s.id) + "\x1e" + safeStr(s.kind) + "\x1e" + safeStr(s.status) + "\x1e" + safeStr(s.title);
    }).join("\x1f");
    if (state.sessionsBarSig === sig && dom.chatSessionSelect.options.length > 0) return;

    clearNode(dom.chatSessionSelect);
    const noneOpt = el("option", "", t("chatNoSessionOpt"));
    noneOpt.value = "";
    dom.chatSessionSelect.appendChild(noneOpt);
    if (room) {
      const roomOpt = el("option", "", "[" + kindLabel("room") + "] " + safeStr(room.name));
      roomOpt.value = "room:" + room.id;
      dom.chatSessionSelect.appendChild(roomOpt);
    }
    for (let i = 0; i < activeList.length; i += 1) {
      const s = activeList[i];
      const tag = s.status === "archived" ? t("filterArchived") : kindLabel(s.kind);
      const opt = el("option", "", "[" + tag + "] " + safeStr(s.title));
      opt.value = String(s.id);
      if (String(state.selectedSessionId) === String(s.id)) opt.selected = true;
      dom.chatSessionSelect.appendChild(opt);
    }
    dom.chatSessionSelect.value = state.selectedSessionId ? String(state.selectedSessionId) : (room ? "room:" + room.id : "");
    state.sessionsBarSig = sig;
  }

  function getSortedTasks() {
    const list = [];
    state.tasksById.forEach(function (task) { list.push(task); });
    list.sort(function (a, b) { return Number(b.id || 0) - Number(a.id || 0); });
    return list;
  }

  function syncConfirmCards(container, tasks, compactMode) {
    reconcileChildren(container, tasks, function (task) {
      return "confirm:" + task.id;
    }, function (task) {
      return JSON.stringify([
        state.lang, compactMode, task.bot_slug, task.dry_run, task.confirm_question, task.confirm_options,
        task.title || task.prompt, state.pendingConfirm.has(task.id), state.pendingCancel.has(task.id)
      ]);
    }, function (task) {
      return buildConfirmCard(task, compactMode);
    });
  }

  /* A person in a Slack or Discord channel wrote this task. */
  function isChannelTask(task) {
    return Boolean(task.execution_options && task.execution_options.origin === "channel");
  }

  /* The question of a card in the language of the page, built from the facts of the server. A
     question without facts is shown as it is. */
  function confirmText(task) {
    const card = task.confirm_card;
    if (!card || !I18N.en["confirmAsk_" + card.kind]) return safeStr(task.confirm_question) || t("needsConfirmHint");
    const lines = [tf("confirmAsk_" + card.kind, { bot: "@" + safeStr(task.bot_slug), risky: card.risky })];
    if (card.folder) {
      lines.push(tf("confirmAgent", { agent: card.agent || t("confirmAgentLater"), model: card.model || t("confirmModelOwn") }));
      lines.push(tf("confirmFolder", { folder: card.folder }));
    }
    // Before the text itself, which may be long and written by a stranger.
    if (card.from_channel) lines.push(t(isChannelTask(task) ? "confirmFromChannel" : "confirmAfterChannel"));
    if (card.from_bots) lines.push(tf("confirmFromBots", { bots: card.from_bots.join(", ") }));
    lines.push(tf("confirmTitle", { title: card.title }));
    return lines.join("\n") + (card.text ? "\n\n" + card.text : "");
  }

  /* The choices of JeoBts are stored in English. */
  function confirmChoiceText(label) {
    const known = { "Proceed as requested": "confirmOptProceed", "Run read-only / dry-run instead": "confirmOptDryRun", "Cancel task": "confirmOptCancel" };
    return known[label] ? t(known[label]) : safeStr(label);
  }

  /* The server stores these words in English. An unknown one is shown as it is. */
  function knownText(prefix, word) {
    return I18N.en[prefix + word] ? t(prefix + word) : safeStr(word);
  }

  /* The host's own two tasks of a team run are named after the request. */
  function taskTitle(task, title) {
    const text = safeStr(title === undefined ? task.title : title);
    const own = isTeamTask(task) ? /^(Plan|Summary): ([\s\S]*)$/.exec(text) : null;
    return own ? tf("taskTitle_" + own[1], { text: own[2] }) : text;
  }

  const EVENT_TEXTS = [
    [/^Task queued: ([\s\S]*)$/, "eventQueued"], [/^Task claimed for execution$/, "eventStarted"],
    [/^Assembling prompt and recall memory for (\S+)$/, "eventPrompt"], [/^calling (.+)$/, "eventCalling"],
    [/^Selected (\S+\/.+)$/, "eventRoute"], [/^Fallback hop \d+: (.+)$/, "eventFallback"],
    [/^Finalizing response and recording audit trail$/, "eventFinalizing"], [/^Task completed$/, "eventCompleted"],
    // Older versions of JeoBts wrote the number of the answer in another way.
    [/^Confirmed (?:with answer|option) \d+: ([\s\S]*)$/, "eventConfirmed"],
    [/^Cancelled (?:with answer|via confirmation option) \d+: ([\s\S]*)$/, "eventCancelled"]
  ];

  /* A line of the history of a task in the language of the page. */
  function eventText(task, evt) {
    const text = safeStr(evt.message);
    if (evt.event_kind === "needs_confirm" && text === task.confirm_question) return confirmText(task);
    for (let i = 0; i < EVENT_TEXTS.length; i += 1) {
      const hit = EVENT_TEXTS[i][0].exec(text);
      if (!hit) continue;
      const key = EVENT_TEXTS[i][1];
      return tf(key, { text: key === "eventQueued" ? taskTitle(task, hit[1]) : confirmChoiceText(hit[1]) });
    }
    return text;
  }

  function buildConfirmCard(task, compactMode) {
    const card = el("div", "confirm-card");
    card.setAttribute("tabindex", "-1");
    card.setAttribute("data-action", "confirm-card:" + task.id);
    const head = el("div", "confirm-card-head");
    const idLine = el("div", "confirm-card-idline");
    idLine.appendChild(el("span", "task-id", "#" + task.id));
    idLine.appendChild(makeStatusPill("needs_confirm"));
    idLine.appendChild(makeBotAvatar(safeStr(task.bot_slug), "is-sm"));
    idLine.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) idLine.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    head.appendChild(idLine);

    const headActions = el("div", "msg-actions");
    const inspectBtn = el("button", "btn btn-ghost btn-xs", t("viewDetail"));
    inspectBtn.type = "button";
    inspectBtn.setAttribute("data-action", "confirm-detail:" + task.id);
    inspectBtn.setAttribute("data-inspect-task", String(task.id));
    inspectBtn.setAttribute("data-inspect-source", compactMode ? "chat-confirm" : "tasks-confirm");
    inspectBtn.addEventListener("click", function () { openInspector(task.id, inspectBtn); });
    headActions.appendChild(inspectBtn);

    const isCancelling = state.pendingCancel.has(task.id);
    const cancelBtn = el("button", "btn btn-danger btn-xs", isCancelling ? t("cancelling") : t("cancel"));
    cancelBtn.type = "button";
    cancelBtn.setAttribute("data-action", "confirm-cancel:" + task.id);
    cancelBtn.disabled = isCancelling;
    cancelBtn.addEventListener("click", function () { cancelTask(task.id); });
    headActions.appendChild(cancelBtn);
    head.appendChild(headActions);
    card.appendChild(head);

    const qText = confirmText(task);
    const text = el("div", "confirm-card-text");
    // Above the chat only this part scrolls, so that the answers below it are always in sight.
    if (compactMode) {
      text.setAttribute("tabindex", "0");
      text.setAttribute("role", "group");
      text.setAttribute("aria-label", t("secConfirm"));
      text.setAttribute("data-action", "confirm-text:" + task.id);
    }
    text.appendChild(el("div", "confirm-question", qText));
    const ctxText = truncate(task.title || task.prompt, 150);
    if (!compactMode && !task.confirm_card && ctxText && qText.toLowerCase().indexOf(ctxText.toLowerCase()) < 0) {
      text.appendChild(el("div", "confirm-context", ctxText));
    }
    appendTeamBrief(text, task);
    card.appendChild(text);

    const choicesWrap = el("div", "confirm-choices");
    const options = Array.isArray(task.confirm_options) ? task.confirm_options : [];
    const busy = state.pendingConfirm.has(task.id);
    for (let idx = 0; idx < options.length; idx += 1) {
      const label = safeStr(options[idx]);
      const isCancelOpt = options.length >= 2 && idx === options.length - 1 && /cancel|취소/i.test(label);
      const choiceClass = "confirm-choice-btn " + (idx === 0 ? "is-primary-choice" : ((isCancelOpt || (options.length >= 3 && idx === options.length - 1)) ? "is-danger-choice" : "is-neutral-choice"));
      const btn = el("button", choiceClass);
      btn.type = "button";
      btn.setAttribute("data-action", "confirm-choice:" + task.id + ":" + idx);
      btn.disabled = busy;
      btn.appendChild(el("span", "choice-idx", "[" + (idx + 1) + "]"));
      btn.appendChild(document.createTextNode(busy ? t("confirming") : confirmChoiceText(label)));
      btn.addEventListener("click", (function (taskId, choiceIndex) {
        return function () { confirmTask(taskId, choiceIndex); };
      })(task.id, idx));
      choicesWrap.appendChild(btn);
    }
    card.appendChild(choicesWrap);
    return card;
  }

  function resolveComposerParentId() {
    const bot = getSelectedBotObj();
    if (!bot) return null;
    const resetAfter = Number(bot.reset_after_task_id || 0);
    if (state.replyParentId !== null) {
      const explicitTask = state.tasksById.get(state.replyParentId);
      if (explicitTask && explicitTask.bot_slug === bot.slug && Number(explicitTask.id || 0) > resetAfter) return explicitTask.id;
      return null;
    }
    const cutoff = Math.max(resetAfter, Number(state.parentClearedAfterId || 0));
    let latest = null;
    const sess = getActiveSession();
    state.tasksById.forEach(function (task) {
      if (!task || task.bot_slug !== bot.slug || task.state !== "done" || Number(task.id || 0) <= cutoff || isTeamTask(task)) return;
      // The owner may pick such a task, but a message of theirs does not follow it by itself.
      if (isChannelTask(task)) return;
      if (sess && sess.kind !== "room" && String(task.session_id || "") !== String(sess.id)) return;
      if (!sess && task.session_id) return;
      if (!latest || Number(task.id) > Number(latest.id)) latest = task;
    });
    return latest ? latest.id : null;
  }

  function renderComposerParentBar() {
    const sess = getActiveSession();
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && state.activeRoomDetail));
    if (isRoom) {
      dom.composerParentBar.hidden = true;
      return;
    }
    const parentId = resolveComposerParentId();
    if (parentId === null) {
      dom.composerParentBar.hidden = true;
      dom.composerParentLabel.textContent = "";
      return;
    }
    dom.composerParentBar.hidden = false;
    dom.composerParentLabel.textContent = "↳ " + t("parentContinuing") + parentId;
  }

  function renderRoomThread(roomDetail, forceScrollBottom) {
    const scrollEl = dom.threadScroll;
    const prevGap = scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight;
    const wasNearBottom = prevGap < 96;

    const room = (roomDetail && roomDetail.room) || {};
    const messages = (roomDetail && Array.isArray(roomDetail.messages)) ? roomDetail.messages : [];
    const handoffs = (roomDetail && Array.isArray(roomDetail.handoffs)) ? roomDetail.handoffs : [];
    const members = Array.isArray(room.members) ? room.members : [];

    dom.chatConfirmBanner.hidden = true;
    dom.roomStatusBar.hidden = false;
    const restoreBarFocus = captureActionFocus(dom.roomStatusBar);
    clearNode(dom.roomStatusBar);

    const top = el("div", "room-status-top");
    const left = el("div", "room-status-left");
    left.appendChild(makeKindBadge("room"));
    left.appendChild(el("strong", "", safeStr(room.name || "Room")));
    for (let i = 0; i < members.length; i += 1) {
      left.appendChild(el("span", "meta-pill is-bot", "@" + members[i]));
    }
    top.appendChild(left);

    const stopBtn = el("button", "btn btn-danger btn-xs", t("roomStop"));
    stopBtn.type = "button";
    stopBtn.setAttribute("data-action", "thread-room-stop");
    stopBtn.addEventListener("click", function () { if (room.id) stopRoom(room.id); });
    top.appendChild(stopBtn);
    dom.roomStatusBar.appendChild(top);

    const budgetRow = el("div", "room-budget-row");
    const maxTurns = Number(room.max_turns || 8);
    const maxHops = Number(room.max_hops || 4);
    const usedHops = handoffs.reduce(function (acc, h) { return Math.max(acc, Number(h.hop || h.hop_count || 0)); }, 0);
    budgetRow.appendChild(el("span", "", t("roomBudgetLabel") + ": " + tf("roomUsed", { hops: usedHops + "/" + maxHops, turns: handoffs.length + "/" + maxTurns })));
    const meterWrap = el("div", "room-budget-meter");
    meterWrap.appendChild(makeMeter(handoffs.length, maxTurns, handoffs.length >= maxTurns ? "is-danger" : "is-ok", t("roomBudgetLabel")));
    budgetRow.appendChild(meterWrap);
    dom.roomStatusBar.appendChild(budgetRow);

    if (handoffs.length > 0) {
      const hRow = el("div", "room-handoff-row");
      for (let i = Math.max(0, handoffs.length - 8); i < handoffs.length; i += 1) {
        const h = handoffs[i];
        const st = safeStr(h.status || h.state || "queued").replace(/[^a-z0-9_]/gi, "");
        const target = safeStr(h.to_bot || h.target_bot || h.bot_slug || "?");
        hRow.appendChild(el("span", "status-pill status-" + st, "@" + target + ": " + st));
      }
      dom.roomStatusBar.appendChild(hRow);
    }

    restoreBarFocus();

    // Mention chips
    const restoreChipFocus = captureActionFocus(dom.roomMentionChips);
    clearNode(dom.roomMentionChips);
    dom.roomMentionChips.hidden = members.length === 0;
    if (members.length > 0) {
      dom.roomMentionChips.appendChild(el("span", "compact-label", t("roomMentionHint")));
      for (let i = 0; i < members.length; i += 1) {
        const chip = el("button", "mention-chip", "@" + members[i]);
        chip.type = "button";
        chip.setAttribute("data-action", "room-mention:" + members[i]);
        chip.addEventListener("click", (function (slug) {
          return function () {
            const cur = dom.promptInput.value;
            const sep = cur && !/\s$/.test(cur) ? " " : "";
            dom.promptInput.value = cur + sep + "@" + slug + " ";
            dom.promptInput.focus();
          };
        })(members[i]));
        dom.roomMentionChips.appendChild(chip);
      }
    }
    restoreChipFocus();

    // Thread messages
    clearNode(dom.threadHeaderMeta);
    dom.threadHeaderMeta.appendChild(el("span", "", safeStr(room.name || "Room") + " · " + members.map(function (m) { return "@" + m; }).join(", ")));
    dom.threadHeaderMeta.appendChild(el("span", "task-time", messages.length + " " + t("roomMessagesLabel")));

    if (messages.length === 0) {
      clearNode(dom.threadList);
      dom.threadList.appendChild(el("div", "empty-state", tf("roomEmpty", { bot: roomCallExample(room) })));
    } else {
      const buildRoomMessage = function (m) {
        const sender = safeStr(m.sender || m.sender_bot || m.author || m.role || "owner");
        const isUser = sender === "user" || sender === "owner" || sender === "human" || m.role === "user";
        const bodyTxt = safeStr(m.text || m.body || m.content || "");
        const seqNum = m.sequence !== undefined ? m.sequence : m.seq;
        const row = el("div", "msg-row " + (isUser ? "is-user" : "is-assistant"));
        const bubble = el("div", "msg-bubble");
        const head = el("div", "msg-head");
        head.appendChild(el("span", "msg-author", isUser ? t("youLabel") : "@" + sender));
        if (seqNum !== undefined) head.appendChild(el("span", "task-id", "#" + seqNum));
        if (!isUser && typeof m.hop === "number" && m.hop > 0) head.appendChild(el("span", "meta-pill", tf("roomHop", { n: m.hop })));
        head.appendChild(el("span", "task-time", formatTimestamp(m.created_at, true)));
        bubble.appendChild(head);
        bubble.appendChild(el("div", "msg-body", bodyTxt));
        row.appendChild(bubble);

        if (!isUser) {
          return withAvatar(sender, row);
        }
        return row;
      };
      reconcileChildren(dom.threadList, messages, function (m) {
        return "room:" + safeStr(room.id) + ":" + safeStr(m.sequence !== undefined ? m.sequence : m.seq);
      }, function (m) {
        return state.lang + "|" + formatTimestamp(m.created_at, true) + "|" + JSON.stringify(m);
      }, buildRoomMessage);
    }

    if (forceScrollBottom || wasNearBottom) {
      window.requestAnimationFrame(function () { scrollEl.scrollTop = scrollEl.scrollHeight; });
    }
  }

  /* The answers of every card shown above the conversation must fit there. */
  function maxChatCards() {
    return window.innerWidth <= 768 || window.innerHeight < 1000 ? 1 : 2;
  }

  function renderThread(forceScrollBottom) {
    renderChatSessionBar();
    const sess = getActiveSession();
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && state.activeRoomDetail));
    syncComposerRoleUi();

    if (isRoom) {
      const targetRoomId = (sess && sess.room_id) || (state.activeRoomDetail && state.activeRoomDetail.room && state.activeRoomDetail.room.id);
      if (state.activeRoomDetail && (!targetRoomId || String(state.activeRoomDetail.room.id) === String(targetRoomId))) {
        renderRoomThread(state.activeRoomDetail, forceScrollBottom);
      } else if (targetRoomId && state.roomDetailLoadingId !== String(targetRoomId)) {
        loadRoomDetail(targetRoomId);
      }
      renderComposerParentBar();
      return;
    }

    dom.roomStatusBar.hidden = true;
    dom.roomMentionChips.hidden = true;

    const bot = getSelectedBotObj();
    const scrollEl = dom.threadScroll;
    const prevGap = scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight;
    const wasNearBottom = prevGap < 96;

    const pendingForBot = getSortedTasks().filter(function (task) {
      return task.state === "needs_confirm" && (!bot || task.bot_slug === bot.slug);
    });
    const pendingOther = getSortedTasks().filter(function (task) {
      return task.state === "needs_confirm" && bot && task.bot_slug !== bot.slug;
    });
    const bannerTasks = pendingForBot.length > 0 ? pendingForBot : pendingOther;
    if (bannerTasks.length === 0) {
      clearNode(dom.chatConfirmBanner);
      dom.chatConfirmBanner.hidden = true;
    } else {
      dom.chatConfirmBanner.hidden = false;
      const restoreFocus = captureActionFocus(dom.chatConfirmBanner);
      let inner = dom.chatConfirmBanner.firstElementChild;
      if (!inner) {
        inner = el("div", "inline-confirm-inner");
        dom.chatConfirmBanner.appendChild(inner);
      }
      const maxCards = maxChatCards();
      syncConfirmCards(inner, bannerTasks.slice(0, maxCards), true);
      if (bannerTasks.length > maxCards) {
        const moreBar = el("div", "inline-confirm-more-bar");
        const remaining = bannerTasks.length - maxCards;
        const moreBtn = el("button", "btn btn-confirm btn-xs", t("inlineConfirmMorePrefix") + remaining + t("inlineConfirmMoreSuffix"));
        moreBtn.type = "button";
        moreBtn.setAttribute("data-action", "confirm-more");
        moreBtn.addEventListener("click", function () {
          state.filter = "needs_confirm";
          setActiveView("tasks");
          renderTaskList();
        });
        moreBar.appendChild(moreBtn);
        inner.appendChild(moreBar);
      }
      restoreFocus();
    }

    clearNode(dom.threadHeaderMeta);
    if (!bot) {
      clearNode(dom.threadList);
      const none = el("div", "empty-state", t("chatNoBot"));
      if (state.isOwner) none.appendChild(makeButton("chat-add-bots", "btn-primary btn-sm", t("startBots"), openStarterBots));
      dom.threadList.appendChild(none);
      renderComposerParentBar();
      return;
    }

    const resetAfter = sess ? 0 : Number(bot.reset_after_task_id || 0);
    let turns = [];
    state.tasksById.forEach(function (task) {
      if (isTeamTask(task)) return;
      if (sess) {
        if (String(task.session_id || "") !== String(sess.id)) return;
      } else {
        if (task.bot_slug !== bot.slug || task.session_id || Number(task.id || 0) <= resetAfter) return;
      }
      turns.push(task);
    });
    turns.sort(function (a, b) { return Number(a.id || 0) - Number(b.id || 0); });
    turns = withTeamRuns(turns, bot, sess, resetAfter);

    const leftText = sess
      ? safeStr(sess.title) + " · @" + safeStr(sess.bot_slug || bot.slug)
      : (bot.name || bot.slug) + " (@" + bot.slug + ")";
    const rightParts = [turns.length + " " + t("threadCountSuffix")];
    if (resetAfter > 0) rightParts.push(t("threadResetHint") + resetAfter);
    dom.threadHeaderMeta.appendChild(el("span", "", leftText));
    dom.threadHeaderMeta.appendChild(el("span", "task-time", rightParts.join(" · ")));

    if (turns.length === 0) {
      clearNode(dom.threadList);
      dom.threadList.appendChild(el("div", "empty-state", t("threadEmpty")));
      renderComposerParentBar();
      return;
    }

    const buildTurn = function (task) {
      if (isTeamRun(task)) return buildRunTurn(task);
      const turn = el("div", "thread-turn");

      const userRow = el("div", "msg-row is-user");
      const userBubble = el("div", "msg-bubble");
      const userHead = el("div", "msg-head");
      userHead.appendChild(el("span", "msg-author", t(isChannelTask(task) ? "channelAuthor" : "youLabel")));
      userHead.appendChild(el("span", "task-id", "#" + task.id));
      if (task.parent_task_id) userHead.appendChild(el("span", "meta-pill", "↳ #" + task.parent_task_id));
      userHead.appendChild(el("span", "task-time", formatTimestamp(task.created_at, true)));
      userBubble.appendChild(userHead);
      userBubble.appendChild(el("div", "msg-body", safeStr(task.prompt || task.title)));
      userRow.appendChild(userBubble);
      turn.appendChild(userRow);

      const botRow = el("div", "msg-row is-assistant" + (task.id === state.selectedTaskId ? " is-selected" : ""));
      const botBubble = el("div", "msg-bubble");
      const botHead = el("div", "msg-head");
      botHead.appendChild(el("span", "msg-author", "@" + task.bot_slug));
      botHead.appendChild(makeStatusPill(task.state));
      if (task.dry_run) botHead.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      botBubble.appendChild(botHead);

      if (task.result_text) {
        botBubble.appendChild(el("div", "msg-body", safeStr(task.result_text)));
      } else if (task.state === "queued") {
        botBubble.appendChild(el("div", "msg-body is-muted", t("waitingQueued")));
      } else if (task.state === "running") {
        botBubble.appendChild(el("div", "msg-body is-muted", task.stage ? t("waitingStagePrefix") + knownText("taskStep_", task.stage) : t("waitingRunning")));
      } else if (task.state === "cancelled" && !task.error_text) {
        botBubble.appendChild(el("div", "msg-body is-muted", t("statusCancelled")));
      }
      if (task.state === "needs_confirm") {
        botBubble.appendChild(el("div", "msg-confirm-note", confirmText(task)));
      }
      if (task.error_text) botBubble.appendChild(makeErrorNote(task.error_text));

      const footer = el("div", "msg-footer");
      const meta = el("div", "msg-meta");
      const routeText = routeBadgeText(task);
      if (routeText) meta.appendChild(el("span", "meta-pill", truncate(routeText, 38)));
      const thinkText = thinkingBadgeText(task);
      if (thinkText) meta.appendChild(el("span", "meta-pill is-thinking", thinkText));
      if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
        meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
      }
      const latText = formatLatency(task.latency_ms);
      if (latText) meta.appendChild(el("span", "meta-pill is-latency", latText));
      footer.appendChild(meta);

      const actions = el("div", "msg-actions");
      const replyBtn = el("button", "btn btn-ghost btn-xs", t("replyTurn"));
      replyBtn.type = "button";
      replyBtn.setAttribute("data-action", "turn-reply:" + task.id);
      replyBtn.addEventListener("click", (function (taskId) {
        return function () {
          state.replyParentId = taskId;
          state.parentCleared = false;
          state.parentClearedAfterId = 0;
          renderComposerParentBar();
          dom.promptInput.focus();
        };
      })(task.id));
      actions.appendChild(replyBtn);

      const inspectBtn = el("button", "btn btn-ghost btn-xs", t("viewDetail"));
      inspectBtn.type = "button";
      inspectBtn.setAttribute("data-action", "turn-detail:" + task.id);
      inspectBtn.setAttribute("data-inspect-task", String(task.id));
      inspectBtn.setAttribute("data-inspect-source", "chat");
      inspectBtn.addEventListener("click", (function (taskId, btnEl) {
        return function () { openInspector(taskId, btnEl); };
      })(task.id, inspectBtn));
      actions.appendChild(inspectBtn);
      footer.appendChild(actions);

      botBubble.appendChild(footer);
      botRow.appendChild(botBubble);
      turn.appendChild(withAvatar(safeStr(task.bot_slug), botRow));
      return turn;
    };
    reconcileChildren(dom.threadList, turns, function (task) {
      return (isTeamRun(task) ? "run:" : "turn:") + task.id;
    }, function (task) {
      if (isTeamRun(task)) return runSig(task, "chat");
      return JSON.stringify([
        state.lang, (findBot(task.bot_slug) || {}).avatar, task.id === state.selectedTaskId, task.state, task.stage, task.bot_slug, task.dry_run,
        task.parent_task_id, formatTimestamp(task.created_at, true), task.prompt || task.title,
        task.result_text, task.error_text, task.confirm_question, routeBadgeText(task),
        thinkingBadgeText(task), task.fallback_count, task.latency_ms
      ]);
    }, buildTurn);

    renderComposerParentBar();
    if (forceScrollBottom || wasNearBottom) {
      window.requestAnimationFrame(function () { scrollEl.scrollTop = scrollEl.scrollHeight; });
    }
  }

  /* Tasks & Queue View */
  function renderTasksKpiBar() {
    const c = state.counts;
    const total = c.queued + c.running + c.needs_confirm + c.done + c.failed + c.cancelled;
    const botCount = getSortedTasks().filter(function (task) { return task.bot_slug === state.selectedBot; }).length;
    dom.taskTotalPill.textContent = String(total);

    const specs = [
      ["all", t("filterAll"), total, ""],
      ["needs_confirm", t("filterNeedsConfirm"), c.needs_confirm, "is-confirm"],
      ["running", t("filterRunning"), c.running, "is-running"],
      ["queued", t("filterQueued"), c.queued, ""],
      ["done", t("filterDone"), c.done, "is-done"],
      ["failed", t("filterFailed"), c.failed, "is-failed"],
      ["cancelled", t("filterCancelled"), c.cancelled, ""],
      ["bot", t("filterBot"), botCount, ""]
    ];
    const restoreFocus = captureActionFocus(dom.tasksKpiBar);
    clearNode(dom.tasksKpiBar);
    for (let i = 0; i < specs.length; i += 1) {
      const sp = specs[i];
      const active = state.filter === sp[0];
      const cls = "kpi-filter-btn" + (sp[3] ? " " + sp[3] : "") + (sp[2] > 0 ? " is-nonzero" : "") + (active ? " is-active" : "");
      const btn = el("button", cls);
      btn.type = "button";
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", active ? "true" : "false");
      btn.setAttribute("data-action", "task-filter:" + sp[0]);
      btn.appendChild(el("span", "kpi-filter-label", sp[1]));
      btn.appendChild(el("span", "kpi-filter-val", String(sp[2])));
      btn.addEventListener("click", (function (filterKey) {
        return function () { state.filter = filterKey; renderTaskList(); };
      })(sp[0]));
      dom.tasksKpiBar.appendChild(btn);
    }
    restoreFocus();
  }

  function matchesFilter(task) {
    if (state.filter === "needs_confirm") return task.state === "needs_confirm";
    if (state.filter === "running") return task.state === "running";
    if (state.filter === "queued") return task.state === "queued";
    if (state.filter === "done") return task.state === "done";
    if (state.filter === "failed") return task.state === "failed";
    if (state.filter === "cancelled") return task.state === "cancelled";
    if (state.filter === "bot") return task.bot_slug === state.selectedBot;
    return true;
  }

  function matchesSearch(task) {
    const q = state.searchQuery.trim().toLowerCase();
    if (!q) return true;
    const hay = [
      "#" + task.id,
      safeStr(task.bot_slug),
      "@" + safeStr(task.bot_slug),
      safeStr(task.title),
      taskTitle(task),
      safeStr(task.prompt),
      safeStr(task.provider),
      safeStr(task.model),
      safeStr(task.state)
    ].join(" ").toLowerCase();
    return hay.indexOf(q) >= 0;
  }

  function renderTaskRowsOnly(allSorted) {
    const sorted = Array.isArray(allSorted) ? allSorted : getSortedTasks();
    const filtered = sorted.filter(function (task) { return matchesFilter(task) && matchesSearch(task); });
    const restoreFocus = captureActionFocus(dom.taskList);
    clearNode(dom.taskList);
    if (filtered.length === 0) {
      dom.taskList.appendChild(el("div", "empty-state", t(state.tasksById.size > 0 ? "emptyTasks" : "emptyTasksNone")));
      return;
    }

    for (let i = 0; i < filtered.length; i += 1) {
      const task = filtered[i];
      const row = el("div", "task-row");
      row.setAttribute("role", "listitem");
      if (task.id === state.selectedTaskId && state.inspectorOpen) row.classList.add("is-selected");
      if (task.state === "needs_confirm") row.classList.add("is-needs-confirm");
      else if (task.state === "running") row.classList.add("is-running");
      else if (task.state === "failed") row.classList.add("is-failed");

      const main = el("div", "task-row-main");
      const top = el("div", "task-row-top");
      top.appendChild(el("span", "task-id", "#" + task.id));
      top.appendChild(makeStatusPill(task.state));
      top.appendChild(makeBotAvatar(safeStr(task.bot_slug), "is-sm"));
      top.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
      if (task.dry_run) top.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      if (task.parent_task_id) top.appendChild(el("span", "meta-pill", "↳ #" + task.parent_task_id));
      main.appendChild(top);

      main.appendChild(el("div", "task-row-title", truncate(taskTitle(task) || task.prompt || t("untitledTask"), 120)));

      const meta = el("div", "task-row-meta");
      const routeText = routeBadgeText(task);
      if (routeText) meta.appendChild(el("span", "meta-pill", truncate(routeText, 38)));
      const thinkText = thinkingBadgeText(task);
      if (thinkText) meta.appendChild(el("span", "meta-pill is-thinking", thinkText));
      if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
        meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
      }
      const latText = formatLatency(task.latency_ms);
      if (latText) meta.appendChild(el("span", "meta-pill is-latency", latText));
      meta.appendChild(el("span", "task-time", formatTimestamp(task.updated_at || task.created_at, false)));
      main.appendChild(meta);
      row.appendChild(main);

      const side = el("div", "task-row-side");
      const inspectBtn = el("button", "btn btn-ghost btn-sm", t("viewDetail"));
      inspectBtn.type = "button";
      inspectBtn.setAttribute("data-action", "task-detail:" + task.id);
      inspectBtn.setAttribute("data-inspect-task", String(task.id));
      inspectBtn.setAttribute("data-inspect-source", "tasks");
      inspectBtn.addEventListener("click", (function (taskId, btnEl) {
        return function () { openInspector(taskId, btnEl); };
      })(task.id, inspectBtn));
      side.appendChild(inspectBtn);

      if (!isTerminalState(task.state)) {
        const isCancelling = state.pendingCancel.has(task.id);
        const cancelBtn = el("button", "btn btn-danger btn-sm", isCancelling ? t("cancelling") : t("cancel"));
        cancelBtn.type = "button";
        cancelBtn.setAttribute("data-action", "task-cancel:" + task.id);
        cancelBtn.disabled = isCancelling;
        cancelBtn.addEventListener("click", (function (taskId) {
          return function () { cancelTask(taskId); };
        })(task.id));
        side.appendChild(cancelBtn);
      }
      row.appendChild(side);
      dom.taskList.appendChild(row);
    }
    restoreFocus();
  }

  function renderTaskList() {
    renderTasksKpiBar();
    const allSorted = getSortedTasks();
    const pending = allSorted.filter(function (task) { return task.state === "needs_confirm"; });
    dom.tasksConfirmSection.hidden = pending.length === 0;
    if (pending.length > 0) dom.confirmSectionCount.textContent = String(pending.length);
    syncConfirmCards(dom.tasksConfirmList, pending, false);
    renderTaskRowsOnly(allSorted);
  }

  function addKv(grid, label, value, asButtonHandler) {
    if (value === null || value === undefined || value === "") return;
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

  function renderDetail() {
    const id = state.selectedTaskId;
    if (id === null || !state.tasksById.has(id)) {
      state.lastRenderedDetailTaskId = null;
      dom.inspectorHeaderId.textContent = "";
      dom.detailEmpty.hidden = false;
      dom.detailContent.hidden = true;
      clearNode(dom.detailContent);
      return;
    }
    const preserveScroll = state.lastRenderedDetailTaskId === id && Boolean(dom.inspectorScroll);
    const savedScrollTop = preserveScroll ? dom.inspectorScroll.scrollTop : 0;
    const task = state.tasksById.get(id);
    dom.inspectorHeaderId.textContent = "#" + task.id + " · @" + safeStr(task.bot_slug);
    dom.detailEmpty.hidden = true;
    dom.detailContent.hidden = false;
    const restoreFocus = captureActionFocus(dom.detailContent);
    clearNode(dom.detailContent);

    const head = el("div", "detail-head");
    const headMain = el("div", "detail-head-main");
    const badges = el("div", "detail-head-badges");
    badges.appendChild(el("span", "task-id", "#" + task.id));
    badges.appendChild(makeStatusPill(task.state));
    badges.appendChild(makeBotAvatar(safeStr(task.bot_slug), "is-sm"));
    badges.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) badges.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
      badges.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
    }
    headMain.appendChild(badges);
    headMain.appendChild(el("h3", "detail-heading", taskTitle(task) || truncate(task.prompt, 120)));
    head.appendChild(headMain);

    if (!isTerminalState(task.state)) {
      const pending = state.pendingCancel.has(task.id);
      const cancelBtn = el("button", "btn btn-danger btn-sm", pending ? t("cancelling") : t("cancel"));
      cancelBtn.type = "button";
      cancelBtn.setAttribute("data-action", "detail-cancel:" + task.id);
      cancelBtn.disabled = pending;
      cancelBtn.addEventListener("click", function () { cancelTask(task.id); });
      head.appendChild(cancelBtn);
    }
    dom.detailContent.appendChild(head);

    const grid = el("div", "detail-grid");
    addKv(grid, t("fieldMode"), task.mode);
    addKv(grid, t("fieldDryRun"), task.dry_run ? t("yes") : t("no"));
    addKv(grid, t("fieldRoute"), [task.provider, task.model].filter(Boolean).join("/") || "—");
    addKv(grid, t("fieldRouteSummary"), task.route_summary);
    addKv(grid, t("fieldReqThinking"), task.requested_thinking);
    addKv(grid, t("fieldEffThinking"), task.effective_thinking);
    addKv(grid, t("fieldStage"), task.stage ? knownText("taskStep_", task.stage) : "");
    if (typeof task.fallback_count === "number") addKv(grid, t("fieldFallbacks"), String(task.fallback_count));
    const latText = formatLatency(task.latency_ms);
    if (latText) addKv(grid, t("fieldLatency"), latText);
    if (task.parent_task_id !== null && task.parent_task_id !== undefined && task.parent_task_id !== "") {
      const parentId = Number(task.parent_task_id);
      const hasParent = Number.isFinite(parentId) && state.tasksById.has(parentId);
      addKv(grid, t("fieldParent"), "#" + task.parent_task_id, hasParent ? function () { openInspector(parentId); } : null);
    }
    addKv(grid, t("fieldCreated"), formatTimestamp(task.created_at, false));
    if (task.started_at) addKv(grid, t("fieldStarted"), formatTimestamp(task.started_at, false));
    if (task.finished_at) addKv(grid, t("fieldFinished"), formatTimestamp(task.finished_at, false));
    else if (task.updated_at) addKv(grid, t("fieldUpdated"), formatTimestamp(task.updated_at, false));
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
      if (task.confirm_question) cBox.appendChild(el("div", "confirm-question", confirmText(task)));
      if (task.state === "needs_confirm" && Array.isArray(task.confirm_options) && task.confirm_options.length > 0) {
        const busy = state.pendingConfirm.has(task.id);
        const choices = el("div", "confirm-choices");
        for (let i = 0; i < task.confirm_options.length; i += 1) {
          const label = safeStr(task.confirm_options[i]);
          const isCancelOpt = task.confirm_options.length >= 2 && i === task.confirm_options.length - 1 && /cancel|취소/i.test(label);
          const btn = el("button", "confirm-choice-btn " + (i === 0 ? "is-primary-choice" : (isCancelOpt ? "is-danger-choice" : "is-neutral-choice")));
          btn.type = "button";
          btn.setAttribute("data-action", "detail-choice:" + task.id + ":" + i);
          btn.disabled = busy;
          btn.appendChild(el("span", "choice-idx", "[" + (i + 1) + "]"));
          btn.appendChild(document.createTextNode(busy ? t("confirming") : confirmChoiceText(label)));
          btn.addEventListener("click", (function (taskId, choiceIndex) {
            return function () { confirmTask(taskId, choiceIndex); };
          })(task.id, i));
          choices.appendChild(btn);
        }
        cBox.appendChild(choices);
      } else if (task.confirm_choice_index !== null && task.confirm_choice_index !== undefined) {
        const idx0 = Number(task.confirm_choice_index);
        const label = task.confirm_choice_label || (Array.isArray(task.confirm_options) ? task.confirm_options[idx0] : "");
        cBox.appendChild(el("div", "msg-body", t("choiceSelected") + ": [" + (idx0 + 1) + "] " + confirmChoiceText(label)));
      }
      cSec.appendChild(cBox);
      dom.detailContent.appendChild(cSec);
    }

    const promptSec = el("div", "detail-section");
    promptSec.appendChild(el("h4", "detail-section-title", t("secPrompt")));
    promptSec.appendChild(el("pre", "code-block is-text", safeStr(task.prompt)));
    dom.detailContent.appendChild(promptSec);

    if (task.result_text) {
      const resSec = el("div", "detail-section");
      resSec.appendChild(el("h4", "detail-section-title", t("secResult")));
      resSec.appendChild(el("pre", "code-block is-text", safeStr(task.result_text)));
      dom.detailContent.appendChild(resSec);
    }
    if (task.error_text) {
      const errSec = el("div", "detail-section");
      errSec.appendChild(el("h4", "detail-section-title", t("secError")));
      errSec.appendChild(el("pre", "code-block is-error", noAiKeys(task.error_text) ? t(noAiKeys(task.error_text)[0]) : safeStr(task.error_text)));
      dom.detailContent.appendChild(errSec);
    }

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
        tLeft.appendChild(el("span", "timeline-kind", knownText("taskStep_", kind)));
        if (evt.stage) tLeft.appendChild(el("span", "meta-pill", knownText("taskStep_", evt.stage)));
        tHead.appendChild(tLeft);
        tHead.appendChild(el("span", "timeline-time", formatTimestamp(evt.created_at, false)));
        item.appendChild(tHead);
        if (evt.message) item.appendChild(el("div", "timeline-msg", eventText(task, evt)));
        const prettyPayload = formatPayloadJson(evt.payload_json);
        if (prettyPayload) item.appendChild(el("pre", "timeline-payload", prettyPayload));
        timeline.appendChild(item);
      }
      evtSec.appendChild(timeline);
    }
    dom.detailContent.appendChild(evtSec);
    state.lastRenderedDetailTaskId = id;
    if (dom.inspectorScroll) dom.inspectorScroll.scrollTop = preserveScroll ? savedScrollTop : 0;
    restoreFocus();
  }

  /* Self-Evolving Views */
  function renderSkillsView(ev) {
    clearNode(dom.skillsKpiBar);
    clearNode(dom.skillsContent);
    if (!ev || ev.error) {
      dom.skillsBotPill.hidden = true;
      dom.skillsContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }
    dom.skillsBotPill.hidden = !ev.bot;
    dom.skillsBotPill.textContent = ev.bot ? "@" + safeStr(ev.bot) : "";

    const skills = ev.skills || { pending_confirm: [], quarantined: [], all_skills: [] };
    const pending = Array.isArray(skills.pending_confirm) ? skills.pending_confirm : [];
    const quarantined = Array.isArray(skills.quarantined) ? skills.quarantined : [];
    const allSkills = Array.isArray(skills.all_skills) ? skills.all_skills : [];
    const activeCount = allSkills.filter(function (s) { return s.state === "active"; }).length;

    dom.skillsKpiBar.appendChild(makeStatCard(t("evolvePending"), pending.length, "", pending.length > 0 ? "is-confirm" : ""));
    dom.skillsKpiBar.appendChild(makeStatCard(t("evolveQuarantined"), quarantined.length, "", ""));
    dom.skillsKpiBar.appendChild(makeStatCard(t("evolveAllSkills"), allSkills.length, activeCount + " " + t("evolveActiveSuffix"), "is-accent"));

    if (pending.length === 0 && quarantined.length === 0) {
      dom.skillsContent.appendChild(el("div", "empty-state", t("evolveNoSkills")));
    } else {
      if (pending.length > 0) {
        dom.skillsContent.appendChild(el("h3", "section-label", t("evolvePending")));
        for (let i = 0; i < pending.length; i += 1) {
          const cardData = pending[i];
          const rec = cardData.record || {};
          const insp = cardData.inspection || {};
          const evalRun = cardData.eval || null;
          const checkPrefix = "decision:" + safeStr(rec.bot_slug) + ":" + safeStr(rec.name) + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) state.evolveOwnerChecks.delete(k);
          });

          const card = el("div", "glass-card is-confirm");
          const head = el("div", "card-head");
          const titleWrap = el("div", "confirm-card-idline");
          titleWrap.appendChild(el("h4", "card-title", safeStr(rec.name)));
          titleWrap.appendChild(el("span", "meta-pill", safeStr(rec.confirm_intent || "needs_confirm")));
          titleWrap.appendChild(el("span", "meta-pill", t("evolveGrace") + ": " + Number(cardData.quarantine_grace_days_elapsed || 0) + "/" + Number(cardData.quarantine_grace_min_days || 14) + "d"));
          head.appendChild(titleWrap);
          if (evalRun && typeof evalRun.passed === "boolean") {
            head.appendChild(el("span", "badge " + (evalRun.passed ? "badge-live" : "badge-danger"), evalRun.passed ? t("evolveEvalPass") : t("evolveEvalFail")));
          }
          card.appendChild(head);
          if (rec.description) card.appendChild(el("div", "confirm-context", safeStr(rec.description)));

          if (evalRun) {
            const bars = el("div", "metric-bars");
            const d3Bps = Number(evalRun.d3_stage2_preserved_bps || 0);
            const rubricBps = Number(evalRun.rubric_score_bps || 0);
            const deltaBps = Number(evalRun.comparative_delta_bps || 0);
            const makeMetric = function (lbl, valText, pctVal, tone) {
              const item = el("div", "metric-bar-item");
              const mHead = el("div", "metric-bar-head");
              mHead.appendChild(el("span", "metric-bar-label", lbl));
              mHead.appendChild(el("span", "metric-bar-val", valText));
              item.appendChild(mHead);
              item.appendChild(makeMeter(pctVal, 100, tone, lbl));
              return item;
            };
            bars.appendChild(makeMetric(t("evolveEvalD3"), (d3Bps / 100).toFixed(1) + "% (" + d3Bps + " bps)", d3Bps / 100, "is-ok"));
            bars.appendChild(makeMetric(t("evolveEvalRubric"), (rubricBps / 100).toFixed(1) + "% (" + rubricBps + " bps)", rubricBps / 100, rubricBps >= 8000 ? "is-ok" : "is-warn"));
            bars.appendChild(makeMetric(t("evolveEvalDelta"), (deltaBps >= 0 ? "+" : "") + deltaBps + " bps", Math.max(0, Math.min(100, 50 + deltaBps / 20)), deltaBps >= 0 ? "" : "is-danger"));
            card.appendChild(bars);
          }

          if (rec.content_sha256) card.appendChild(makeHashPill(rec.content_sha256, t("evolveHashSha")));
          if (evalRun && evalRun.jev_receipt_sha256) card.appendChild(makeHashPill(evalRun.jev_receipt_sha256, t("evolveHashReceipt")));
          if (insp.on_disk_sha256 && insp.on_disk_sha256 !== rec.content_sha256) {
            card.appendChild(el("span", "badge badge-danger", t("evolveHashMismatch")));
          }

          const findings = Array.isArray(insp.lint_findings) ? insp.lint_findings : [];
          if (findings.length > 0) {
            card.appendChild(el("div", "hash-label", t("evolveLintFindings") + " (" + findings.length + ")"));
            const ul = el("ul", "lint-list");
            for (let f = 0; f < findings.length; f += 1) ul.appendChild(el("li", "", safeStr(findings[f])));
            card.appendChild(ul);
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
          card.appendChild(cbLabel);

          const actions = el("div", "skill-actions");
          const busy = state.evolveBusy.has(checkKey);
          const intent = safeStr(rec.confirm_intent);
          const approveAllowed = intent === "permanent_retire"
            ? cardData.can_approve_retire !== false
            : cardData.can_approve_promote !== false;
          [["approve", "evolveApprove", "btn-primary"], ["reject", "evolveReject", "btn-danger"], ["defer", "evolveDefer", "btn-ghost"]].forEach(function (spec) {
            const btn = el("button", "btn " + spec[2] + " btn-sm", t(spec[1]));
            btn.type = "button";
            btn.disabled = busy || (spec[0] === "approve" && !approveAllowed);
            btn.addEventListener("click", (function (bSlug, sName, sha, act, k) {
              return function () { submitSkillDecision(bSlug, sName, sha, act, k); };
            })(safeStr(rec.bot_slug), safeStr(rec.name), safeStr(rec.content_sha256), spec[0], checkKey));
            actions.appendChild(btn);
          });
          card.appendChild(actions);
          dom.skillsContent.appendChild(card);
        }
      }

      if (quarantined.length > 0) {
        dom.skillsContent.appendChild(el("h3", "section-label", t("evolveQuarantined")));
        for (let i = 0; i < quarantined.length; i += 1) {
          const q = quarantined[i];
          const rec = q.record || {};
          const batchId = safeStr(rec.quarantine_batch_id);
          const checkPrefix = "restore:" + safeStr(rec.bot_slug) + ":" + batchId + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) state.evolveOwnerChecks.delete(k);
          });
          const card = el("div", "glass-card");
          const head = el("div", "card-head");
          head.appendChild(el("h4", "card-title", safeStr(rec.name)));
          head.appendChild(el("span", "meta-pill", batchId || "quarantined"));
          card.appendChild(head);
          if (rec.content_sha256) card.appendChild(makeHashPill(rec.content_sha256, t("evolveHashSha")));

          const cbLabel = el("label", "checkbox-label");
          const cb = el("input");
          cb.type = "checkbox";
          cb.checked = Boolean(state.evolveOwnerChecks.get(checkKey));
          cb.addEventListener("change", (function (k, box) {
            return function () { state.evolveOwnerChecks.set(k, box.checked); };
          })(checkKey, cb));
          cbLabel.appendChild(cb);
          cbLabel.appendChild(el("span", "", t("evolveOwnerConfirm")));
          card.appendChild(cbLabel);

          const actions = el("div", "skill-actions");
          const btn = el("button", "btn btn-primary btn-sm", t("evolveRestore"));
          btn.type = "button";
          btn.disabled = !batchId || state.evolveBusy.has(checkKey);
          btn.addEventListener("click", (function (bSlug, bId, sha, k) {
            return function () { submitSkillRestore(bSlug, bId, sha, k); };
          })(safeStr(rec.bot_slug), batchId, safeStr(rec.content_sha256), checkKey));
          actions.appendChild(btn);
          card.appendChild(actions);
          dom.skillsContent.appendChild(card);
        }
      }
    }

    if (allSkills.length > 0) {
      const invCard = el("div", "glass-card");
      invCard.appendChild(el("h3", "card-title", t("evolveAllSkills")));
      const wrap = el("div", "table-wrap");
      const table = el("table", "data-table");
      const thead = el("thead");
      const hRow = el("tr");
      [t("evolveColSkill"), t("evolveColState"), t("evolveColOrigin"), t("evolveColRev"), t("evolveColScore"), t("evolveHashSha")].forEach(function (h) {
        hRow.appendChild(el("th", "", h));
      });
      thead.appendChild(hRow);
      table.appendChild(thead);
      const tbody = el("tbody");
      for (let i = 0; i < allSkills.length; i += 1) {
        const s = allSkills[i];
        const tr = el("tr");
        tr.appendChild(el("td", "mono-cell", safeStr(s.name)));
        const stTd = el("td");
        stTd.appendChild(el("span", "badge " + (s.state === "active" ? "badge-live" : (s.state === "needs_confirm" ? "badge-confirm" : "badge-neutral")), safeStr(s.state)));
        tr.appendChild(stTd);
        tr.appendChild(el("td", "", safeStr(s.origin)));
        tr.appendChild(el("td", "mono-cell", "r" + Number(s.revision || 1)));
        tr.appendChild(el("td", "mono-cell", (Number(s.decayed_score_milli || 0) / 1000).toFixed(2)));
        const shaTd = el("td");
        if (s.content_sha256) shaTd.appendChild(makeHashPill(s.content_sha256, ""));
        tr.appendChild(shaTd);
        tbody.appendChild(tr);
      }
      table.appendChild(tbody);
      wrap.appendChild(table);
      invCard.appendChild(wrap);
      dom.skillsContent.appendChild(invCard);
    }
  }

  function renderOntologyView(ev) {
    clearNode(dom.ontologyContent);
    dom.ontologyDriftBanner.hidden = true;
    if (!ev || ev.error) {
      dom.ontologyBotPill.hidden = true;
      dom.ontologyContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }
    dom.ontologyBotPill.hidden = !ev.bot;
    dom.ontologyBotPill.textContent = ev.bot ? "@" + safeStr(ev.bot) : "";

    const onto = ev.ontology || {};
    const drift = onto.drift || {};
    const storage = onto.kg_storage || {};
    if (drift.drift_halted) {
      dom.ontologyDriftBanner.hidden = false;
      dom.ontologyDriftBanner.textContent = t("evolveDriftHalted") + " (" + Number(drift.drift_score || 0).toFixed(3) + ")";
    }

    const kpi = el("div", "kpi-grid");
    kpi.appendChild(makeStatCard(t("evolveTypes"), Number(drift.active_types || 0), tf("evolveCandidates", { n: Number(drift.candidate_types || 0) }), ""));
    kpi.appendChild(makeStatCard(t("evolvePredicates"), Number(drift.active_predicates || 0), "", ""));
    kpi.appendChild(makeStatCard(t("evolveEntities"), Number(drift.entities || 0), "", "is-accent"));
    kpi.appendChild(makeStatCard(t("evolveEdges"), Number(drift.relations || 0), "", ""));
    const driftScore = Number(drift.drift_score || 0);
    const driftThresh = Number(drift.drift_threshold || 0.25);
    kpi.appendChild(makeStatCard(t("evolveDrift"), driftScore.toFixed(3), t("evolveDriftThreshold") + " " + driftThresh.toFixed(2), drift.drift_halted ? "is-danger" : (driftScore >= driftThresh * 0.7 ? "is-confirm" : "is-ok")));
    dom.ontologyContent.appendChild(kpi);

    const capCard = el("div", "glass-card");
    const capHead = el("div", "card-head");
    capHead.appendChild(el("h3", "card-title", t("evolveKgSize")));
    const pct = Math.max(0, Math.min(100, Number(storage.usage_percent || 0)));
    capHead.appendChild(el("span", "meta-pill", formatBytes(storage.total_bytes) + " / " + formatBytes(storage.max_bytes || 268435456) + " (" + pct.toFixed(2) + "%)"));
    capCard.appendChild(capHead);
    capCard.appendChild(makeMeter(pct, 100, pct >= 90 ? "is-danger" : (pct >= 80 ? "is-warn" : "is-ok"), t("evolveKgSize")));
    dom.ontologyContent.appendChild(capCard);

    const violations = Array.isArray(drift.violations) ? drift.violations : [];
    if (violations.length > 0) {
      const vCard = el("div", "glass-card is-deny");
      vCard.appendChild(el("h3", "card-title", t("evolveViolations") + " (" + violations.length + ")"));
      const vList = el("div", "audit-list");
      for (let i = 0; i < violations.length; i += 1) {
        const row = el("div", "audit-row is-deny");
        row.appendChild(el("div", "audit-row-reason", safeStr(violations[i].kind) + ": " + safeStr(violations[i].detail)));
        vList.appendChild(row);
      }
      vCard.appendChild(vList);
      dom.ontologyContent.appendChild(vCard);
    }

    const snapCard = el("div", "glass-card");
    snapCard.appendChild(el("h3", "card-title", t("evolveSnapshots")));
    const snaps = Array.isArray(drift.snapshots) ? drift.snapshots : [];
    if (snaps.length === 0) {
      snapCard.appendChild(el("div", "empty-state", t("evolveNoSnapshots")));
    } else {
      const list = el("div", "snapshot-timeline");
      const targetBot = safeStr(ev.bot || state.selectedBot);
      for (let i = 0; i < snaps.length; i += 1) {
        const s = snaps[i];
        const ver = Number(s.version);
        const rKey = "rollback:" + targetBot + ":" + ver;
        const confirming = state.pendingRollbackConfirmKey === rKey;

        const row = el("div", "snapshot-row");
        const top = el("div", "snapshot-row-top");
        const tGroup = el("div", "snapshot-title-group");
        tGroup.appendChild(el("span", "snapshot-version", "v" + ver));
        tGroup.appendChild(el("strong", "", safeStr(s.label)));
        tGroup.appendChild(el("span", "meta-pill", t("evolveDrift") + ": " + Number(s.drift_score || 0).toFixed(3)));
        if (s.type_count !== undefined && s.predicate_count !== undefined) {
          tGroup.appendChild(el("span", "meta-pill", Number(s.type_count) + "T / " + Number(s.predicate_count) + "P"));
        }
        if (s.conservative_verdict) tGroup.appendChild(el("span", "badge badge-neutral", safeStr(s.conservative_verdict)));
        top.appendChild(tGroup);

        const rbBtn = el("button", "btn btn-confirm btn-xs", t("evolveRollback"));
        rbBtn.type = "button";
        rbBtn.disabled = state.evolveBusy.has(rKey) || confirming;
        rbBtn.addEventListener("click", (function (k) {
          return function () { state.pendingRollbackConfirmKey = k; renderOntologyView(state.evolve); };
        })(rKey));
        top.appendChild(rbBtn);
        row.appendChild(top);
        if (s.schema_hash) row.appendChild(makeHashPill(s.schema_hash, t("evolveHashSha")));

        if (confirming) {
          const confirmBox = el("div", "rollback-confirm-box");
          confirmBox.appendChild(el("span", "", t("evolveRollbackPromptPrefix") + ver + t("evolveRollbackPromptSuffix")));
          const cActions = el("div", "rollback-confirm-actions");
          const doBtn = el("button", "btn btn-danger btn-xs", t("confirmAction"));
          doBtn.type = "button";
          doBtn.disabled = state.evolveBusy.has(rKey);
          doBtn.addEventListener("click", (function (bSlug, vNum, k) {
            return function () { submitOntologyRollback(bSlug, vNum, k); };
          })(targetBot, ver, rKey));
          const cancelBtn = el("button", "btn btn-ghost btn-xs", t("cancel"));
          cancelBtn.type = "button";
          cancelBtn.addEventListener("click", function () {
            state.pendingRollbackConfirmKey = null;
            renderOntologyView(state.evolve);
          });
          cActions.appendChild(doBtn);
          cActions.appendChild(cancelBtn);
          confirmBox.appendChild(cActions);
          row.appendChild(confirmBox);
        }
        list.appendChild(row);
      }
      snapCard.appendChild(list);
    }
    dom.ontologyContent.appendChild(snapCard);
  }

  function renderJevView(ev) {
    clearNode(dom.jevContent);
    const jev = (ev && ev.jev) ? ev.jev : {};
    const mode = safeStr(jev.mode || "off");
    dom.jevModeBadge.textContent = mode;
    dom.jevModeBadge.className = "badge " + (mode !== "off" ? "badge-live" : "badge-neutral");

    // Live JEV Mode Switcher card (always interactive)
    const modeCard = el("div", "glass-card jev-mode-card");
    const modeCopy = el("div");
    modeCopy.appendChild(el("h3", "card-title", t("jevModeCardTitle")));
    modeCopy.appendChild(el("p", "sub-section-subtitle", t("jevModeCardSubtitle")));
    modeCard.appendChild(modeCopy);

    const seg = el("div", "jev-mode-segmented");
    seg.setAttribute("role", "group");
    seg.setAttribute("aria-label", t("jevModeCardTitle"));
    for (let i = 0; i < JEV_MODES.length; i += 1) {
      const m = JEV_MODES[i];
      const active = mode === m;
      const btn = el("button", "jev-mode-btn" + (active ? " is-active" : ""), m);
      btn.type = "button";
      btn.setAttribute("data-jev-mode", m);
      btn.setAttribute("aria-pressed", active ? "true" : "false");
      btn.disabled = state.jevModeBusy;
      btn.addEventListener("click", (function (targetMode) {
        return function () { setJevMode(targetMode); };
      })(m));
      seg.appendChild(btn);
    }
    modeCard.appendChild(seg);
    dom.jevContent.appendChild(modeCard);

    if (!ev || ev.error) {
      dom.jevContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }

    const rtk = jev.rtk || {};
    const p2 = jev.p2_eval || {};
    const heroes = el("div", "hero-grid");
    heroes.appendChild(makeStatCard(t("evolveMode"), mode.toUpperCase(), safeStr(jev.qev_gateway_url || ""), mode !== "off" ? "is-ok" : "", true));
    heroes.appendChild(makeStatCard(
      t("evolveRtkSaved"),
      formatBytes(rtk.total_omitted_bytes),
      "~" + Number(rtk.estimated_tokens_saved || 0).toLocaleString() + " " + t("evolveRtkTokens") + " · " + Number(rtk.savings_percent || 0) + "% (" + Number(rtk.total_runs || 0) + " " + t("evolveRtkRuns") + ")",
      "is-accent"
    ));
    heroes.appendChild(makeStatCard(
      t("evolveBulkhead"),
      jev.bulkhead_in_flight ? t("evolveBulkheadBusy") : t("evolveBulkheadIdle"),
      t("evolveBulkheadQueue") + ": " + Number(jev.bulkhead_high_waiters || 0) + " · " + t("evolveCache") + ": " + Number(jev.cache_entries || 0),
      "",
      true
    ));
    heroes.appendChild(makeStatCard(
      t("evolveP2Eval"),
      Number(p2.completed || 0) + " " + t("evolveP2Ok"),
      t("evolveP2Yield") + ": " + Number(p2.yielded_busy || 0) + " · " + t("evolveP2Def") + ": " + Number(p2.deferred || 0),
      "",
      true
    ));
    dom.jevContent.appendChild(heroes);

    const brCard = el("div", "glass-card");
    brCard.appendChild(el("h3", "card-title", t("evolveBreakers")));
    const breakers = Array.isArray(jev.breakers) ? jev.breakers : [];
    if (breakers.length === 0) {
      brCard.appendChild(el("div", "empty-state", t("evolveNoBreakers")));
    } else {
      const brRow = el("div", "breaker-row");
      for (let i = 0; i < breakers.length; i += 1) {
        const b = breakers[i];
        const st = safeStr(b.state || "closed").replace(/[^a-z_]/gi, "");
        const pill = el("div", "breaker-pill is-" + st);
        const dot = el("span", "breaker-dot");
        dot.setAttribute("aria-hidden", "true");
        pill.appendChild(dot);
        pill.appendChild(el("span", "", safeStr(b.backend) + ":"));
        pill.appendChild(el("span", "breaker-state", st));
        pill.appendChild(el("span", "breaker-fails", Number(b.consecutive_failures || 0) + " " + t("evolveBreakerErrs")));
        brRow.appendChild(pill);
      }
      brCard.appendChild(brRow);
    }
    dom.jevContent.appendChild(brCard);

    const decCard = el("div", "glass-card");
    const decisions = Array.isArray(jev.recent_decisions) ? jev.recent_decisions : [];
    decCard.appendChild(el("h3", "card-title", t("evolveRecentDecisions") + " (" + decisions.length + ")"));
    if (decisions.length === 0) {
      decCard.appendChild(el("div", "empty-state", t("evolveNoDecisions")));
    } else {
      const wrap = el("div", "table-wrap");
      const table = el("table", "data-table");
      const thead = el("thead");
      const hRow = el("tr");
      [t("evolveColOp"), t("evolveColLane"), t("evolveColBackend"), t("evolveColVerdict"), t("evolveColLatency"), t("evolveColReceipt")].forEach(function (h) {
        hRow.appendChild(el("th", "", h));
      });
      thead.appendChild(hRow);
      table.appendChild(thead);
      const tbody = el("tbody");
      for (let i = 0; i < Math.min(decisions.length, 20); i += 1) {
        const d = decisions[i];
        const tr = el("tr");
        tr.appendChild(el("td", "mono-cell", safeStr(d.op || "jev")));
        const laneTd = el("td");
        laneTd.appendChild(el("span", "meta-pill", safeStr(d.lane || "P1")));
        tr.appendChild(laneTd);
        tr.appendChild(el("td", "mono-cell", safeStr(d.backend || "offline_fallback")));
        const vText = safeStr(d.verdict || "—");
        const vTd = el("td");
        const vBadgeCls = vText === "permit" ? "badge-live" : (vText === "needs_confirm" ? "badge-confirm" : (vText === "reject" ? "badge-danger" : "badge-neutral"));
        vTd.appendChild(el("span", "badge " + vBadgeCls, vText));
        tr.appendChild(vTd);
        tr.appendChild(el("td", "mono-cell", Number(d.latency_ms || 0) + "ms"));
        const rcTd = el("td");
        if (d.receipt_sha256) rcTd.appendChild(makeHashPill(d.receipt_sha256, ""));
        tr.appendChild(rcTd);
        tbody.appendChild(tr);
      }
      table.appendChild(tbody);
      wrap.appendChild(table);
      decCard.appendChild(wrap);
    }
    dom.jevContent.appendChild(decCard);

    const receipts = Array.isArray(jev.receipt_entries) ? jev.receipt_entries : [];
    const recCard = el("div", "glass-card");
    recCard.appendChild(el("h3", "card-title", t("evolveReceipts") + " (" + receipts.length + ")"));
    if (receipts.length === 0) {
      recCard.appendChild(el("div", "empty-state", t("evolveNoReceipts")));
    } else {
      const list = el("div", "audit-list");
      for (let i = 0; i < Math.min(receipts.length, 10); i += 1) {
        const r = receipts[i];
        const detail = r.detail || {};
        const row = el("div", "audit-row");
        const top = el("div", "audit-row-top");
        const left = el("div", "confirm-card-idline");
        left.appendChild(el("span", "mono-cell", safeStr(r.action)));
        if (detail.lane) left.appendChild(el("span", "meta-pill", safeStr(detail.lane)));
        if (detail.backend) left.appendChild(el("span", "meta-pill", safeStr(detail.backend)));
        if (detail.verdict) left.appendChild(el("span", "badge badge-neutral", safeStr(detail.verdict)));
        top.appendChild(left);
        top.appendChild(el("span", "task-time", formatTimestamp(r.created_at, false)));
        row.appendChild(top);
        if (detail.receipt_sha256) row.appendChild(makeHashPill(detail.receipt_sha256, t("evolveHashReceipt")));
        list.appendChild(row);
      }
      recCard.appendChild(list);
    }
    recCard.appendChild(el("div", "rattle-note", t("evolveRattleNote")));
    dom.jevContent.appendChild(recCard);
  }

  function renderCuaView(ev) {
    clearNode(dom.cuaContent);
    if (!ev || ev.error) {
      dom.cuaStatusBadge.textContent = t("evolveCuaDisabled");
      dom.cuaStatusBadge.className = "badge badge-neutral";
      dom.cuaContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }
    const cua = ev.cua || {};
    const enabled = Boolean(cua.enabled);
    dom.cuaStatusBadge.textContent = enabled ? t("evolveCuaEnabledBadge") : t("evolveCuaDisabled");
    dom.cuaStatusBadge.className = "badge " + (enabled ? "badge-live" : "badge-confirm");

    const heroCard = el("div", "glass-card " + (enabled ? "is-hero-ok" : "is-hero-warn"));
    const hero = el("div", "cua-hero");
    const left = el("div", "cua-hero-left");
    const shieldBox = el("div", "cua-shield-box" + (enabled ? " is-enabled" : ""));
    shieldBox.appendChild(makeSvgIcon("shield", ""));
    left.appendChild(shieldBox);
    const copy = el("div");
    copy.appendChild(el("h3", "cua-hero-title", enabled ? t("evolveCuaEnabledHero") : t("evolveCuaDisabledHero")));
    copy.appendChild(el("p", "cua-hero-desc", enabled ? t("evolveCuaEnabledDesc") : t("evolveCuaDisabledDesc")));
    left.appendChild(copy);
    hero.appendChild(left);
    hero.appendChild(el("span", "meta-pill", t("evolveCuaLimits") + ": " + Number(cua.max_actions_per_min || 0) + "/min · steps " + Number(cua.max_steps || 0) + " · repeat " + Number(cua.max_repeats || 0)));
    heroCard.appendChild(hero);
    dom.cuaContent.appendChild(heroCard);

    const kpi = el("div", "kpi-grid");
    const covVal = (cua.receipt_coverage_pct === null || cua.receipt_coverage_pct === undefined)
      ? (Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0))
      : (Number(cua.receipt_coverage_pct) + "%");
    kpi.appendChild(makeStatCard(t("evolveCuaCoverage"), covVal, Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0), "is-accent"));
    kpi.appendChild(makeStatCard(t("evolveCuaAllowed"), Number(cua.allowed_count || 0), "", Number(cua.allowed_count || 0) > 0 ? "is-ok" : ""));
    kpi.appendChild(makeStatCard(t("evolveCuaDenied"), Number(cua.denied_count || 0), "", Number(cua.denied_count || 0) > 0 ? "is-danger" : ""));
    kpi.appendChild(makeStatCard(t("evolveCuaConfirm"), Number(cua.needs_confirm_count || 0), "", Number(cua.needs_confirm_count || 0) > 0 ? "is-confirm" : ""));
    dom.cuaContent.appendChild(kpi);

    if (cua.receipt_coverage_pct !== null && cua.receipt_coverage_pct !== undefined) {
      const covBarCard = el("div", "glass-card");
      const covHead = el("div", "card-head");
      covHead.appendChild(el("span", "card-title", t("evolveCuaCoverage")));
      covHead.appendChild(el("span", "meta-pill", Number(cua.receipt_coverage_pct) + "%"));
      covBarCard.appendChild(covHead);
      covBarCard.appendChild(makeMeter(Number(cua.receipt_coverage_pct), 100, Number(cua.receipt_coverage_pct) >= 100 ? "is-ok" : "is-warn", t("evolveCuaCoverage")));
      dom.cuaContent.appendChild(covBarCard);
    }

    const denials = Array.isArray(cua.recent_denials) ? cua.recent_denials : [];
    const denCard = el("div", "glass-card");
    denCard.appendChild(el("h3", "card-title", t("evolveDenials") + " (" + denials.length + ")"));
    if (denials.length === 0) {
      denCard.appendChild(el("div", "empty-state", t("evolveNoDenials")));
    } else {
      const list = el("div", "audit-list");
      for (let i = 0; i < Math.min(denials.length, 15); i += 1) {
        const d = denials[i];
        const row = el("div", "audit-row is-deny");
        const top = el("div", "audit-row-top");
        const tags = el("div", "confirm-card-idline");
        tags.appendChild(el("span", "mono-cell", safeStr(d.action || "action")));
        tags.appendChild(el("span", "meta-pill", safeStr(d.stage || "opt_in")));
        if (d.tier) tags.appendChild(el("span", "badge badge-danger", safeStr(d.tier)));
        top.appendChild(tags);
        top.appendChild(el("span", "task-time", formatTimestamp(d.created_at, false)));
        row.appendChild(top);
        row.appendChild(el("div", "audit-row-reason", safeStr(d.reason || "")));
        if (d.receipt_sha256) row.appendChild(makeHashPill(d.receipt_sha256, t("evolveHashReceipt")));
        list.appendChild(row);
      }
      denCard.appendChild(list);
    }
    dom.cuaContent.appendChild(denCard);
  }

  /* Composer Role & Coding Plan */
  function syncComposerRoleUi() {
    const sess = getActiveSession();
    const isRoom = Boolean((sess && sess.kind === "room") || (!sess && state.activeRoomDetail));
    const isCoding = !isRoom && state.composerRole === "coding";
    dom.composerRoleSwitch.hidden = isRoom;
    dom.composerOptionsToggle.hidden = isRoom;
    dom.resetChatBtn.hidden = isRoom || Boolean(sess);
    dom.composerSelectors.hidden = isRoom;
    dom.roleChatBtn.classList.toggle("is-active", !isCoding);
    dom.roleChatBtn.setAttribute("aria-pressed", isCoding ? "false" : "true");
    dom.roleCodingBtn.classList.toggle("is-active", isCoding);
    dom.roleCodingBtn.setAttribute("aria-pressed", isCoding ? "true" : "false");
    dom.codingWorkspaceBar.hidden = !isCoding;
    if (isRoom) {
      const room = (sess && getRoomById(sess.room_id)) || (state.activeRoomDetail && state.activeRoomDetail.room);
      dom.promptInput.setAttribute("placeholder", tf("roomComposerPlaceholder", { bot: roomCallExample(room) }));
      dom.sendBtn.textContent = state.composerBusy ? t("sending") : t("roomSendBtn");
    } else if (isCoding) {
      dom.promptInput.setAttribute("placeholder", t("codingComposerPlaceholder"));
      dom.sendBtn.textContent = state.composerBusy ? t("codingRunning") : t("codingSend");
      syncCodingWorkspaceDefault();
    } else {
      const leads = state.selectedBot && state.selectedBot === teamHostSlug() && teamUi.live.auto_delegate;
      const inChannel = Boolean(sess) && (sess.kind === "discord" || sess.kind === "slack");
      dom.promptInput.setAttribute("placeholder", inChannel || leads
        ? tf(inChannel ? "composerPlaceholderChannel" : "composerPlaceholderHost", { bot: botName(state.selectedBot) })
        : t("composerPlaceholder"));
      dom.sendBtn.textContent = state.composerBusy ? t("sending") : t("send");
    }
    const readOnly = Boolean(sess && sess.status === "archived");
    if (readOnly) dom.promptInput.setAttribute("placeholder", t("sessionArchivedReadOnly"));
    dom.promptInput.readOnly = readOnly;
    dom.sendBtn.disabled = readOnly || state.composerBusy;
    dom.composerForm.classList.toggle("is-options-open", !isRoom && state.composerOptionsOpen);
    dom.composerOptionsToggle.setAttribute("aria-expanded", state.composerOptionsOpen ? "true" : "false");
    dom.composerOptionsToggle.textContent = state.composerOptionsOpen ? t("chatOptionsHide") : t("chatOptionsToggle");
    renderCodingPlanCard();
  }

  // The server sends redacted paths, so a default is shown in the input but never posted back.
  function defaultCodingWorkspace(bot) {
    const sess = getComposerSession();
    return safeStr((sess && sess.workspace) || bot.coding_workspace || bot.workspace || "").trim();
  }

  function syncCodingWorkspaceDefault() {
    const bot = getSelectedBotObj();
    if (!bot) return;
    const defaultWs = defaultCodingWorkspace(bot);
    const sess = getComposerSession();
    const owner = bot.slug + "|" + (sess ? sess.id : "");
    const curVal = dom.codingWorkspaceInput.value.trim();
    const prevDefault = safeStr(dom.codingWorkspaceInput.dataset.defaultWs || "").trim();
    const ownerChanged = dom.codingWorkspaceInput.dataset.owner !== owner;
    if (!curVal || curVal === prevDefault || ownerChanged) dom.codingWorkspaceInput.value = defaultWs;
    dom.codingWorkspaceInput.dataset.defaultWs = defaultWs;
    dom.codingWorkspaceInput.dataset.owner = owner;
  }

  function renderCodingPlanCard() {
    clearNode(dom.codingPlanCard);
    if (!state.lastCodingPlan || state.composerRole !== "coding") {
      dom.codingPlanCard.hidden = true;
      return;
    }
    const info = state.lastCodingPlan;
    const plan = info.plan || {};
    dom.codingPlanCard.hidden = false;

    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(el("span", "badge badge-dry", "dry-run"));
    left.appendChild(el("span", "card-title", t("codingPlanTitle")));
    head.appendChild(left);
    const closeBtn = el("button", "btn btn-ghost btn-xs", t("codingPlanClose"));
    closeBtn.type = "button";
    closeBtn.addEventListener("click", function () { state.lastCodingPlan = null; renderCodingPlanCard(); });
    head.appendChild(closeBtn);
    dom.codingPlanCard.appendChild(head);

    const grid = el("div", "coding-plan-grid");
    addKv(grid, t("codingPlanRoute"), safeStr(plan.provider) + " / " + safeStr(plan.model));
    addKv(grid, t("codingPlanWorkspace"), safeStr(plan.workspace));
    addKv(grid, t("codingPlanThinking"), safeStr(plan.thinking));
    dom.codingPlanCard.appendChild(grid);

    if (Array.isArray(plan.command_preview) && plan.command_preview.length > 0) {
      dom.codingPlanCard.appendChild(el("div", "hash-label", t("codingPlanCmd")));
      dom.codingPlanCard.appendChild(el("pre", "code-block", plan.command_preview.join(" ")));
    }
    if (info.receipt_sha256) dom.codingPlanCard.appendChild(makeHashPill(info.receipt_sha256, t("codingPlanReceipt")));
  }

  /* Providers & Agents Section */
  function saveProviderDraft(provId, patch) {
    if (!provId || !patch || typeof patch !== "object") return;
    const key = String(provId);
    const prev = state.providerDrafts[key] || {};
    state.providerDrafts[key] = {
      model: Object.prototype.hasOwnProperty.call(patch, "model") ? String(patch.model) : prev.model,
      auth_source: Object.prototype.hasOwnProperty.call(patch, "auth_source") ? String(patch.auth_source) : prev.auth_source,
      api_key_env: Object.prototype.hasOwnProperty.call(patch, "api_key_env") ? String(patch.api_key_env) : prev.api_key_env,
      base_url: Object.prototype.hasOwnProperty.call(patch, "base_url") ? String(patch.base_url) : prev.base_url
    };
  }

  function clearProviderDraft(provId) {
    if (!provId) return;
    delete state.providerDrafts[String(provId)];
  }

  function updateProviderBusyButtons() {
    if (!dom.agentsRouterSection) return;
    const cards = dom.agentsRouterSection.querySelectorAll(".provider-api-card");
    for (let i = 0; i < cards.length; i += 1) {
      const card = cards[i];
      const isAvail = card.getAttribute("data-provider-available") === "1";
      const hasBot = Boolean(getSelectedBotObj());
      const saveBtn = card.querySelector("[data-provider-action='save']");
      if (saveBtn) { saveBtn.disabled = state.providersBusy; saveBtn.textContent = state.providersBusy ? t("providersSaving") : t("providersSaveBtn"); }
      const testBtn = card.querySelector("[data-provider-action='test']");
      if (testBtn) { testBtn.disabled = state.providersBusy; testBtn.textContent = state.providersBusy ? t("providersTesting") : t("providersTestBtn"); }
      const useBotBtn = card.querySelector("[data-provider-action='use-bot']");
      if (useBotBtn) useBotBtn.disabled = state.providersBusy || !isAvail || !hasBot;
      const primaryBtn = card.querySelector("[data-provider-action='primary']");
      if (primaryBtn) primaryBtn.disabled = state.providersBusy || !isAvail;
      const rmBtn = card.querySelector("[data-provider-action='remove']");
      if (rmBtn) { rmBtn.disabled = state.providersBusy; rmBtn.textContent = state.providersBusy ? t("providersRemoving") : t("providersRemoveBtn"); }
    }
  }

  function renderAgentsSection(opts) {
    const forceAll = Boolean(opts && opts.forceAll);
    const forceCard = opts && opts.forceCard ? String(opts.forceCard) : "";
    const snap = state.agents;

    let headerSlot = dom.agentsRouterSection.querySelector(".providers-header-slot");
    let apiSlot = dom.agentsRouterSection.querySelector(".providers-api-slot");
    let oauthSlot = dom.agentsRouterSection.querySelector(".providers-oauth-slot");
    const activeEl = document.activeElement;
    const composingInsideAgents = Boolean(state.isComposing && activeEl && dom.agentsRouterSection.contains(activeEl));
    if (forceAll && composingInsideAgents) {
      state.providersRenderDeferred = true;
      state.dirty.jev = true;
    }
    if ((forceAll && !composingInsideAgents) || !headerSlot || !apiSlot || !oauthSlot) {
      clearNode(dom.agentsRouterSection);
      headerSlot = el("div", "providers-header-slot");
      apiSlot = el("div", "providers-api-slot");
      oauthSlot = el("div", "providers-oauth-slot");
      dom.agentsRouterSection.appendChild(headerSlot);
      dom.agentsRouterSection.appendChild(apiSlot);
      dom.agentsRouterSection.appendChild(oauthSlot);
    }

    clearNode(headerSlot);

    const headerCard = el("div", "glass-card");
    const head = el("div", "card-head");
    const titleWrap = el("div", "agents-head-copy");
    titleWrap.appendChild(el("h3", "card-title", t("agentsSectionTitle")));
    titleWrap.appendChild(el("p", "view-subtitle", t("agentsSectionSubtitle")));
    head.appendChild(titleWrap);

    const actions = el("div", "agents-head-actions");
    if (snap) {
      actions.appendChild(el("span", "badge " + (snap.orca_available ? "badge-live" : "badge-neutral"), snap.orca_available ? t("agentsOrcaReady") : t("agentsOrcaOffline")));
    }
    const refreshBtn = el("button", "btn btn-ghost btn-sm", state.agentsBusy ? t("agentsRefreshing") : t("agentsRefreshBtn"));
    refreshBtn.type = "button";
    refreshBtn.disabled = state.agentsBusy;
    refreshBtn.addEventListener("click", refreshAgents);
    actions.appendChild(refreshBtn);

    const syncBtn = el("button", "btn btn-primary btn-sm", state.agentsBusy ? t("agentsSyncing") : t("agentsSyncBtn"));
    syncBtn.type = "button";
    syncBtn.disabled = state.agentsBusy;
    syncBtn.addEventListener("click", syncAgentsRouter);
    actions.appendChild(syncBtn);
    head.appendChild(actions);
    headerCard.appendChild(head);

    if (!snap) {
      headerCard.appendChild(el("div", "empty-state", t("agentsLoading")));
      headerSlot.appendChild(headerCard);
      clearNode(apiSlot);
      return;
    }

    const agentsList = Array.isArray(snap.agents) ? snap.agents : [];
    const loggedInCount = Array.isArray(snap.logged_in_agents) ? snap.logged_in_agents.length : 0;
    const apiList = Array.isArray(state.apiProviders) ? state.apiProviders : [];
    const readyApiCount = apiList.filter(function (p) { return p && p.available; }).length;
    const summaryRow = el("div", "agents-summary-row");
    summaryRow.appendChild(el("span", "meta-pill is-bot", loggedInCount + " / " + agentsList.length + " " + t("providersSummaryOauth")));
    summaryRow.appendChild(el("span", "meta-pill", readyApiCount + " / " + apiList.length + " " + t("providersSummaryApi")));
    summaryRow.appendChild(el("span", "meta-pill", Number(snap.total_available_models || 0) + " " + t("agentsSummaryAvailable")));
    if (Array.isArray(snap.ready_router_profiles) && snap.ready_router_profiles.length > 0) {
      summaryRow.appendChild(el("span", "meta-pill", t("agentsReadyProfiles") + ": " + snap.ready_router_profiles.join(", ")));
    }
    headerCard.appendChild(summaryRow);
    headerSlot.appendChild(headerCard);

    const composingInsideApi = Boolean(state.isComposing && activeEl && apiSlot.contains(activeEl));
    if (state.providersVaultError) {
      if (composingInsideApi) {
        state.providersRenderDeferred = true;
        state.dirty.jev = true;
      } else {
        clearNode(apiSlot);
        const apiSubErr = el("div", "providers-subhead");
        apiSubErr.appendChild(el("h4", "providers-subhead-title", t("providersApiSubhead")));
        apiSubErr.appendChild(el("span", "badge badge-danger", t("providersVaultErrorBadge")));
        apiSlot.appendChild(apiSubErr);
        const banner = el("div", "alert-banner is-danger providers-vault-error");
        banner.setAttribute("role", "alert");
        banner.appendChild(el("strong", "", t("providersVaultErrorTitle")));
        banner.appendChild(el("div", "providers-vault-error-msg", safeStr(state.providersVaultError)));
        banner.appendChild(el("div", "providers-vault-error-hint", t("providersVaultErrorHint")));
        apiSlot.appendChild(banner);
      }
    } else if (apiList.length > 0) {
      let apiSub = apiSlot.querySelector(".providers-subhead");
      let apiGrid = apiSlot.querySelector(".providers-api-grid");
      if (!apiSub || !apiGrid) {
        clearNode(apiSlot);
        apiSub = el("div", "providers-subhead");
        apiGrid = el("div", "providers-api-grid");
        apiSlot.appendChild(apiSub);
        apiSlot.appendChild(apiGrid);
      }
      clearNode(apiSub);
      apiSub.appendChild(el("h4", "providers-subhead-title", t("providersApiSubhead")));
      apiSub.appendChild(el("span", "badge badge-neutral", readyApiCount + " / " + apiList.length));
      patchApiProvidersGrid(apiGrid, apiList, forceAll, forceCard);
    } else if (composingInsideApi) {
      state.providersRenderDeferred = true;
      state.dirty.jev = true;
    } else {
      clearNode(apiSlot);
    }

    let oauthSub = oauthSlot.querySelector(".providers-subhead");
    let oauthEmpty = oauthSlot.querySelector(".empty-state");
    let oauthGrid = oauthSlot.querySelector(".agents-grid");
    if (!oauthSub) {
      oauthSub = el("div", "providers-subhead");
      oauthSlot.insertBefore(oauthSub, oauthSlot.firstChild);
    }
    clearNode(oauthSub);
    oauthSub.appendChild(el("h4", "providers-subhead-title", t("providersOauthSubhead")));
    oauthSub.appendChild(el("span", "badge badge-neutral", loggedInCount + " / " + agentsList.length));

    if (agentsList.length === 0) {
      if (oauthGrid && oauthGrid.parentNode === oauthSlot) oauthSlot.removeChild(oauthGrid);
      if (!oauthEmpty) {
        oauthEmpty = el("div", "empty-state", t("agentsEmpty"));
        oauthSlot.appendChild(oauthEmpty);
      } else {
        oauthEmpty.textContent = t("agentsEmpty");
      }
      return;
    }

    if (oauthEmpty && oauthEmpty.parentNode === oauthSlot) oauthSlot.removeChild(oauthEmpty);
    if (!oauthGrid) {
      oauthGrid = el("div", "agents-grid");
      oauthSlot.appendChild(oauthGrid);
    }
    patchOAuthAgentsGrid(oauthGrid, agentsList, snap, forceAll, forceCard);
  }

  function buildOAuthAgentCard(ag, snap) {
      const card = el("div", "glass-card agent-card" + (ag.logged_in ? " is-online" : ""));
      card.setAttribute("data-agent-card", safeStr(ag.agent));
      const cHead = el("div", "agent-card-head");
      const nameWrap = el("div", "agent-title-wrap");
      nameWrap.appendChild(el("span", "badge badge-neutral", t("providersOauthBadge")));
      nameWrap.appendChild(el("strong", "agent-name", safeStr(ag.display_name || ag.agent)));
      nameWrap.appendChild(el("span", "mono-cell agent-slug", safeStr(ag.agent)));
      cHead.appendChild(nameWrap);

      let badgeCls = "badge-neutral";
      let badgeTxt = t("agentsNotInstalled");
      if (ag.logged_in) { badgeCls = "badge-live"; badgeTxt = t("agentsLoggedIn"); }
      else if (ag.installed) { badgeCls = "badge-confirm"; badgeTxt = t("agentsSignedOut"); }
      cHead.appendChild(el("span", "badge " + badgeCls, badgeTxt));
      card.appendChild(cHead);

      const meta = el("div", "agent-meta-row");
      if (ag.auth_source) meta.appendChild(el("span", "meta-pill", safeStr(ag.auth_source)));
      if (ag.account_label) meta.appendChild(el("span", "meta-pill is-bot", safeStr(ag.account_label)));
      if (ag.version) meta.appendChild(el("span", "meta-pill", truncate(ag.version, 22)));
      const models = Array.isArray(ag.models) ? ag.models : [];
      const availModels = models.filter(function (m) { return m && m.available; });
      const lockedCount = models.length - availModels.length;
      const discCount = availModels.filter(function (m) { return m.source === "discovered"; }).length;
      const catCount = availModels.length - discCount;
      meta.appendChild(el(
        "span",
        "meta-pill",
        availModels.length + " " + t("agentsModelsCount") +
          (availModels.length > 0 ? " (" + discCount + " " + t("agentsDiscoveredTag") + " / " + catCount + " " + t("agentsCatalogTag") + ")" : "") +
          (lockedCount > 0 ? " · " + lockedCount + " " + t("agentsLockedCount") : "")
      ));
      card.appendChild(meta);

      if (ag.logged_in && availModels.length > 0) {
        const modelRow = el("div", "agent-select-row");
        const modelSel = el("select", "select-input agent-select");
        modelSel.setAttribute("aria-label", ag.agent + " " + t("agentsDefaultModelLabel"));
        for (let m = 0; m < availModels.length; m += 1) {
          const item = availModels[m];
          const srcTag = item.source === "discovered" ? t("agentsDiscoveredTag") : t("agentsCatalogTag");
          const opt = el("option", "", item.id + " [" + srcTag + "]");
          opt.value = item.id;
          if (item.id === ag.default_model || item.is_default) opt.selected = true;
          modelSel.appendChild(opt);
        }
        modelRow.appendChild(modelSel);

        const setBtn = el("button", "btn btn-ghost btn-xs", t("agentsSetDefault"));
        setBtn.type = "button";
        setBtn.disabled = state.agentsBusy;
        setBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { selectAgentOption({ agent: agentId, model: selEl.value, role: "both" }); };
        })(ag.agent, modelSel));
        modelRow.appendChild(setBtn);

        const useBtn = el("button", "btn btn-primary btn-xs", t("agentsUseNow"));
        useBtn.type = "button";
        useBtn.disabled = !getSelectedBotObj();
        useBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { updateBotConfig({ mode: "agent:" + agentId + "/" + selEl.value }); };
        })(ag.agent, modelSel));
        modelRow.appendChild(useBtn);
        card.appendChild(modelRow);
      } else if (ag.logged_in) {
        card.appendChild(el("div", "agent-orca-note", t("agentsNoModelsReady")));
      }

      const managedAccounts = Array.isArray(ag.managed_accounts) ? ag.managed_accounts : [];
      if (managedAccounts.length > 0) {
        const mgWrap = el("div", "agent-managed-box");
        const mgHead = el("div", "agent-box-head");
        mgHead.appendChild(el("span", "compact-label", t("agentsManagedAccountLabel")));
        mgHead.appendChild(el("span", "badge badge-live", t("agentsDirectCliBadge")));
        mgWrap.appendChild(mgHead);
        const mgRow = el("div", "agent-select-row");
        const mgSel = el("select", "select-input agent-select");
        mgSel.setAttribute("aria-label", ag.agent + " " + t("agentsManagedAccountLabel"));
        for (let mIdx = 0; mIdx < managedAccounts.length; mIdx += 1) {
          const ma = managedAccounts[mIdx];
          const baseLbl = ma.is_system ? t("agentsSystemDefault") : safeStr(ma.label || ma.id);
          const provTag = ma.jeo_provider ? " [" + safeStr(ma.jeo_provider) + "]" : "";
          const countTag = ma.logged_in ? " (" + Number(ma.model_count || 0) + ")" : "";
          const opt = el("option", "", baseLbl + provTag + countTag);
          opt.value = safeStr(ma.id);
          if (ma.active || ma.id === ag.active_managed_account) opt.selected = true;
          mgSel.appendChild(opt);
        }
        mgRow.appendChild(mgSel);
        const switchBtn = el("button", "btn btn-primary btn-xs", state.agentsBusy ? t("agentsSwitchingAccount") : t("agentsSwitchAccountBtn"));
        switchBtn.type = "button";
        switchBtn.disabled = state.agentsBusy;
        switchBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { switchManagedAccount(agentId, selEl.value); };
        })(ag.agent, mgSel));
        mgRow.appendChild(switchBtn);
        mgWrap.appendChild(mgRow);
        mgWrap.appendChild(el("div", "agent-orca-note", t("agentsManagedNote")));
        card.appendChild(mgWrap);
      }

      const orcaAccounts = Array.isArray(ag.orca_accounts) ? ag.orca_accounts : [];
      if (snap.orca_available && orcaAccounts.length > 0) {
        const orcaWrap = el("div", "agent-orca-box");
        const orcaHead = el("div", "agent-box-head");
        orcaHead.appendChild(el("span", "compact-label", t("agentsOrcaAccountLabel")));
        orcaHead.appendChild(el("span", "badge badge-neutral", t("agentsOrcaHostBadge")));
        orcaWrap.appendChild(orcaHead);
        const orcaRow = el("div", "agent-select-row");
        const acctSel = el("select", "select-input agent-select");
        acctSel.setAttribute("aria-label", ag.agent + " " + t("agentsOrcaAccountLabel"));
        for (let a = 0; a < orcaAccounts.length; a += 1) {
          const acct = orcaAccounts[a];
          const opt = el("option", "", safeStr(acct.masked_label || acct.id));
          opt.value = safeStr(acct.selector || acct.id);
          if (acct.active || acct.selected) opt.selected = true;
          acctSel.appendChild(opt);
        }
        orcaRow.appendChild(acctSel);
        const applyBtn = el("button", "btn btn-ghost btn-xs", t("agentsApplyOrca"));
        applyBtn.type = "button";
        applyBtn.disabled = state.agentsBusy;
        applyBtn.addEventListener("click", (function (agentId, selEl) {
          return function () { selectAgentOption({ agent: agentId, account: selEl.value }); };
        })(ag.agent, acctSel));
        orcaRow.appendChild(applyBtn);
        orcaWrap.appendChild(orcaRow);
        orcaWrap.appendChild(el("div", "agent-orca-note", t("agentsOrcaNote")));
        card.appendChild(orcaWrap);
      }

      const addHint = safeStr(ag.account_add_hint || "");
      if (addHint || (!ag.logged_in && ag.login_hint)) {
        const cmdBox = el("div", "agent-cmd-box");
        if (addHint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsAddAccountHintLabel")));
          const addRow = el("div", "agent-cmd-row");
          addRow.appendChild(el("code", "agent-cmd-code", addHint));
          const addCopy = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          addCopy.type = "button";
          addCopy.addEventListener("click", (function (cmd) { return function () { copyText(cmd); }; })(addHint));
          addRow.appendChild(addCopy);
          cmdBox.appendChild(addRow);
        }
        if (!ag.logged_in && ag.login_hint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsLoginCmdLabel")));
          const cmdRow = el("div", "agent-cmd-row");
          cmdRow.appendChild(el("code", "agent-cmd-code", safeStr(ag.login_hint)));
          const copyBtn = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          copyBtn.type = "button";
          copyBtn.addEventListener("click", (function (cmd) { return function () { copyText(cmd); }; })(safeStr(ag.login_hint)));
          cmdRow.appendChild(copyBtn);
          cmdBox.appendChild(cmdRow);
        }
        if (ag.orca_add_hint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsOrcaAddLabel")));
          const oRow = el("div", "agent-cmd-row");
          oRow.appendChild(el("code", "agent-cmd-code", safeStr(ag.orca_add_hint)));
          const oCopy = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          oCopy.type = "button";
          oCopy.addEventListener("click", (function (cmd) { return function () { copyText(cmd); }; })(safeStr(ag.orca_add_hint)));
          oRow.appendChild(oCopy);
          cmdBox.appendChild(oRow);
        }
        card.appendChild(cmdBox);
      }
      return card;
  }

  function patchOAuthAgentsGrid(grid, agentsList, snap, forceAll, forceAgent) {
    const existingByAgent = Object.create(null);
    const oldChildren = Array.prototype.slice.call(grid.children);
    for (let i = 0; i < oldChildren.length; i += 1) {
      const aid = oldChildren[i].getAttribute("data-agent-card");
      if (aid) existingByAgent[aid] = oldChildren[i];
    }
    const desiredIds = new Set();
    const activeEl = document.activeElement;
    for (let i = 0; i < agentsList.length; i += 1) {
      const ag = agentsList[i];
      const aid = safeStr(ag.agent);
      desiredIds.add(aid);
      const existing = existingByAgent[aid] || null;
      const isFocused = Boolean(existing && activeEl && existing.contains(activeEl));
      const wantsForce = Boolean(forceAll || forceAgent === aid);
      if (existing && isFocused && state.isComposing) {
        if (wantsForce) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
        }
        continue;
      }
      if (existing && isFocused && !wantsForce) continue;
      const nextCard = buildOAuthAgentCard(ag, snap);
      if (existing) grid.replaceChild(nextCard, existing);
      else grid.appendChild(nextCard);
    }
    for (let i = 0; i < oldChildren.length; i += 1) {
      const aid = oldChildren[i].getAttribute("data-agent-card");
      if (aid && !desiredIds.has(aid) && oldChildren[i].parentNode === grid) {
        if (state.isComposing && activeEl && oldChildren[i].contains(activeEl)) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
          continue;
        }
        grid.removeChild(oldChildren[i]);
      }
    }
  }

  function buildApiProviderCard(ap) {
    const isLocal = ap.kind === "local";
    const supportsApiKey = ap.supports_api_key !== false && ap.provider !== "ollama";
    const supportsKeylessLocal = ap.supports_keyless_local === true || isLocal;
    const provKey = safeStr(ap.provider);
    const draft = state.providerDrafts[provKey] || {};
    const effectiveModel = typeof draft.model === "string" ? draft.model : safeStr(ap.default_model);
    const effectiveBase = typeof draft.base_url === "string" ? draft.base_url : safeStr(ap.base_url || "");
    const effectiveEnv = typeof draft.api_key_env === "string" ? draft.api_key_env : safeStr(ap.api_key_env || "");
    let effectiveAuth = "local";
    if (!supportsApiKey) {
      effectiveAuth = "local";
    } else if (supportsKeylessLocal) {
      effectiveAuth = typeof draft.auth_source === "string"
        ? draft.auth_source
        : (ap.has_stored_key ? "stored_key" : (ap.auth_source === "env_var" || ap.env_key_present ? "env_var" : "local"));
    } else {
      effectiveAuth = typeof draft.auth_source === "string"
        ? draft.auth_source
        : ((ap.auth_source === "stored_key" || !ap.env_key_present) ? "stored_key" : "env_var");
    }

    const card = el("div", "glass-card provider-api-card" + (ap.available ? " is-online" : ""));
    card.setAttribute("data-provider-card", provKey);
    card.setAttribute("data-provider-available", ap.available ? "1" : "0");

    const cHead = el("div", "agent-card-head");
    const nameWrap = el("div", "agent-title-wrap");
    nameWrap.appendChild(el("span", "badge " + (isLocal ? "badge-neutral" : "badge-bot"), isLocal ? t("providersLocalBadge") : t("providersApiBadge")));
    nameWrap.appendChild(el("strong", "agent-name", safeStr(ap.display_name || ap.provider)));
    nameWrap.appendChild(el("span", "mono-cell agent-slug", provKey));
    cHead.appendChild(nameWrap);

    let statusCls = "badge-neutral";
    let statusTxt = t("providersNotConfigured");
    if (ap.has_stored_key) { statusCls = "badge-live"; statusTxt = t("providersStoredKeyBadge"); }
    else if (ap.available && !isLocal) { statusCls = "badge-live"; statusTxt = t("providersEnvReadyBadge"); }
    else if (ap.available) { statusCls = "badge-live"; statusTxt = t("providersConfigured"); }
    else if (ap.configured) { statusCls = "badge-confirm"; statusTxt = t("providersConfigured"); }
    cHead.appendChild(el("span", "badge " + statusCls, statusTxt));
    card.appendChild(cHead);

    const form = el("div", "provider-form-grid");
    const modelField = el("div", "provider-field");
    modelField.appendChild(el("span", "compact-label", t("providersModelLabel")));
    const modelSel = el("select", "select-input");
    modelSel.setAttribute("aria-label", provKey + " model preset");
    const curated = Array.isArray(ap.models) && ap.models.length > 0 ? ap.models : [ap.default_model];
    for (let m = 0; m < curated.length; m += 1) {
      const opt = el("option", "", safeStr(curated[m]));
      opt.value = safeStr(curated[m]);
      if (safeStr(curated[m]) === effectiveModel) opt.selected = true;
      modelSel.appendChild(opt);
    }
    const modelInput = el("input", "text-input");
    modelInput.type = "text";
    modelInput.autocomplete = "off";
    modelInput.spellcheck = false;
    modelInput.value = effectiveModel;
    modelInput.placeholder = t("providersModelCustomPlaceholder");
    modelInput.setAttribute("aria-label", provKey + " custom model id");
    modelSel.addEventListener("change", (function (pId, inp) {
      return function () { inp.value = this.value; saveProviderDraft(pId, { model: this.value }); };
    })(provKey, modelInput));
    modelInput.addEventListener("input", (function (pId) {
      return function () { saveProviderDraft(pId, { model: this.value }); };
    })(provKey));
    modelField.appendChild(modelSel);
    modelField.appendChild(modelInput);
    form.appendChild(modelField);

    let authSel = null;
    let keyInput = null;
    let envInput = null;

    if (supportsApiKey) {
      const authField = el("div", "provider-field");
      authField.appendChild(el("span", "compact-label", t("providersAuthSourceLabel")));
      authSel = el("select", "select-input");
      authSel.setAttribute("aria-label", provKey + " auth source");
      if (supportsKeylessLocal) {
        const optLocal = el("option", "", t("providersAuthLocalOption"));
        optLocal.value = "local";
        if (effectiveAuth === "local") optLocal.selected = true;
        authSel.appendChild(optLocal);
      }
      const optStored = el("option", "", t("providersAuthStoredKey"));
      optStored.value = "stored_key";
      const optEnv = el("option", "", t("providersAuthEnvVar"));
      optEnv.value = "env_var";
      if (effectiveAuth === "env_var") optEnv.selected = true;
      else if (effectiveAuth === "stored_key" || !supportsKeylessLocal) optStored.selected = true;
      authSel.appendChild(optStored);
      authSel.appendChild(optEnv);
      authField.appendChild(authSel);
      form.appendChild(authField);

      const keyField = el("div", "provider-field");
      keyField.appendChild(el("span", "compact-label", t("providersApiKeyLabel")));
      keyInput = el("input", "text-input");
      keyInput.type = "password";
      keyInput.autocomplete = "new-password";
      keyInput.spellcheck = false;
      keyInput.placeholder = ap.has_stored_key ? t("providersApiKeyReplacePlaceholder") : t("providersApiKeyPlaceholder");
      keyInput.setAttribute("aria-label", provKey + " api key");
      keyField.appendChild(keyInput);
      form.appendChild(keyField);

      const envField = el("div", "provider-field");
      envField.appendChild(el("span", "compact-label", t("providersEnvVarLabel")));
      envInput = el("input", "text-input");
      envInput.type = "text";
      envInput.autocomplete = "off";
      envInput.spellcheck = false;
      envInput.value = effectiveEnv;
      envInput.setAttribute("aria-label", provKey + " env var name");
      envInput.addEventListener("input", (function (pId) {
        return function () { saveProviderDraft(pId, { api_key_env: this.value }); };
      })(provKey));
      envField.appendChild(envInput);
      form.appendChild(envField);

      const syncAuthVisibility = function () {
        keyField.hidden = authSel.value !== "stored_key";
        envField.hidden = authSel.value !== "env_var";
      };
      authSel.addEventListener("change", (function (pId) {
        return function () { saveProviderDraft(pId, { auth_source: this.value }); syncAuthVisibility(); };
      })(provKey));
      syncAuthVisibility();
    } else {
      form.appendChild(el("div", "agent-orca-note", t("providersAuthLocal")));
    }

    const baseField = el("div", "provider-field");
    baseField.appendChild(el("span", "compact-label", t("providersBaseUrlLabel")));
    const baseInput = el("input", "text-input");
    baseInput.type = "text";
    baseInput.autocomplete = "off";
    baseInput.spellcheck = false;
    baseInput.value = effectiveBase;
    baseInput.placeholder = safeStr(ap.default_base_url || "");
    baseInput.setAttribute("aria-label", provKey + " base url");
    baseInput.addEventListener("input", (function (pId) {
      return function () { saveProviderDraft(pId, { base_url: this.value }); };
    })(provKey));
    baseField.appendChild(baseInput);
    form.appendChild(baseField);
    card.appendChild(form);

    const actions = el("div", "provider-actions-row");
    const saveBtn = el("button", "btn btn-primary btn-xs", state.providersBusy ? t("providersSaving") : t("providersSaveBtn"));
    saveBtn.type = "button";
    saveBtn.setAttribute("data-provider-action", "save");
    saveBtn.disabled = state.providersBusy;
    saveBtn.addEventListener("click", (function (provId, mInp, aSel, kInp, eInp, bInp, hasKey, apiKeyFlag) {
      return function () {
        const body = {
          provider: provId,
          model: mInp.value.trim() || undefined,
          base_url: bInp.value.trim(),
          sync_router: true
        };
        const draftPatch = { model: mInp.value, base_url: bInp.value };
        if (!apiKeyFlag) {
          body.auth_source = "local";
          draftPatch.auth_source = "local";
        } else {
          const src = aSel.value;
          body.auth_source = src;
          draftPatch.auth_source = src;
          if (src === "stored_key") {
            const kv = kInp.value.trim();
            if (!kv && !hasKey) { showToast(t("providersKeyRequired"), "warn"); return; }
            if (kv) body.api_key = kv;
          } else if (src === "env_var") {
            body.api_key_env = eInp.value.trim();
            draftPatch.api_key_env = eInp.value;
          }
        }
        saveProviderDraft(provId, draftPatch);
        configureApiProvider(body, kInp);
      };
    })(provKey, modelInput, authSel, keyInput, envInput, baseInput, ap.has_stored_key === true, supportsApiKey));
    actions.appendChild(saveBtn);

    const testBtn = el("button", "btn btn-ghost btn-xs", state.providersBusy ? t("providersTesting") : t("providersTestBtn"));
    testBtn.type = "button";
    testBtn.setAttribute("data-provider-action", "test");
    testBtn.disabled = state.providersBusy;
    testBtn.addEventListener("click", (function (provId) { return function () { testApiProvider(provId); }; })(provKey));
    actions.appendChild(testBtn);

    const useBotBtn = el("button", "btn btn-ghost btn-xs", t("providersUseBotBtn"));
    useBotBtn.type = "button";
    useBotBtn.setAttribute("data-provider-action", "use-bot");
    useBotBtn.disabled = state.providersBusy || !ap.available || !getSelectedBotObj();
    useBotBtn.addEventListener("click", (function (provId, mInp) {
      return function () {
        selectUnifiedProvider({ provider: provId, model: mInp.value.trim() || undefined, bot: state.selectedBot, sync_router: false });
      };
    })(provKey, modelInput));
    actions.appendChild(useBotBtn);

    const primaryBtn = el("button", "btn btn-ghost btn-xs", t("providersSetPrimaryBtn"));
    primaryBtn.type = "button";
    primaryBtn.setAttribute("data-provider-action", "primary");
    primaryBtn.disabled = state.providersBusy || !ap.available;
    primaryBtn.addEventListener("click", (function (provId, mInp) {
      return function () {
        selectUnifiedProvider({ provider: provId, model: mInp.value.trim() || undefined, sync_router: true });
      };
    })(provKey, modelInput));
    actions.appendChild(primaryBtn);

    if (ap.configured) {
      const rmBtn = el("button", "btn btn-ghost btn-xs", state.providersBusy ? t("providersRemoving") : t("providersRemoveBtn"));
      rmBtn.type = "button";
      rmBtn.setAttribute("data-provider-action", "remove");
      rmBtn.disabled = state.providersBusy;
      rmBtn.addEventListener("click", (function (provId) { return function () { removeApiProvider(provId); }; })(provKey));
      actions.appendChild(rmBtn);
    }
    card.appendChild(actions);
    return card;
  }

  function patchApiProvidersGrid(grid, apiList, forceAll, forceCard) {
    const existingByProvider = Object.create(null);
    const oldChildren = Array.prototype.slice.call(grid.children);
    for (let i = 0; i < oldChildren.length; i += 1) {
      const pid = oldChildren[i].getAttribute("data-provider-card");
      if (pid) existingByProvider[pid] = oldChildren[i];
    }
    const desiredIds = new Set();
    const activeEl = document.activeElement;
    for (let i = 0; i < apiList.length; i += 1) {
      const ap = apiList[i];
      const pid = safeStr(ap.provider);
      desiredIds.add(pid);
      const existing = existingByProvider[pid] || null;
      const isFocused = Boolean(existing && activeEl && existing.contains(activeEl));
      const wantsForce = Boolean(forceAll || forceCard === pid);
      if (existing && isFocused && state.isComposing) {
        if (wantsForce) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
        }
        continue;
      }
      if (existing && isFocused && !wantsForce) continue;
      const nextCard = buildApiProviderCard(ap);
      if (existing) grid.replaceChild(nextCard, existing);
      else grid.appendChild(nextCard);
    }
    for (let i = 0; i < oldChildren.length; i += 1) {
      const pid = oldChildren[i].getAttribute("data-provider-card");
      if (pid && !desiredIds.has(pid) && oldChildren[i].parentNode === grid) {
        if (state.isComposing && activeEl && oldChildren[i].contains(activeEl)) {
          state.providersRenderDeferred = true;
          state.dirty.jev = true;
          continue;
        }
        grid.removeChild(oldChildren[i]);
      }
    }
  }

  function applyProvidersPayload(data, opts) {
    if (!data || typeof data !== "object") return;
    state.providersVaultError = (typeof data.vault_error === "string" && data.vault_error) ? data.vault_error : null;
    if (data.oauth_providers && typeof data.oauth_providers === "object") {
      state.agents = data.oauth_providers;
    } else if (Array.isArray(data.oauth_agents)) {
      state.agents = {
        agents: data.oauth_agents.slice(),
        logged_in_agents: data.oauth_agents.filter(function (a) { return a && a.logged_in; }).map(function (a) { return a.agent; }),
        orca_available: false,
        total_available_models: 0,
        ready_router_profiles: []
      };
    }
    if (Array.isArray(data.api_providers)) state.apiProviders = data.api_providers.slice();
    else if (state.providersVaultError) state.apiProviders = [];
    if (data.router && typeof data.router === "object") state.router = data.router;
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection(opts);
    renderSidebar();
    renderStartSteps();
  }

  async function loadProviders(forceRefresh, opts) {
    const force = Boolean(forceRefresh || (opts && (opts.force || opts.forceCard || opts.forceAll)));
    if (!force) {
      if (state.providersInFlight) return state.providersInFlight;
      if (!state.providersStale && state.agents && state.lastProvidersAt > 0 && Date.now() - state.lastProvidersAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.providersFetchSeq;
    const query = forceRefresh ? "?refresh=1" : "";
    const p = (async function () {
      const res = await apiFetch("/api/ui/providers" + query);
      if (seq !== state.providersFetchSeq) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) {
        const errMsg = extractErrMsg(res.data, res.status);
        showToast(errMsg, "error");
        if (res.data && typeof res.data === "object" && (res.data.vault_error || res.data.oauth_providers || Array.isArray(res.data.oauth_agents))) {
          applyProvidersPayload(Object.assign({}, res.data, { vault_error: safeStr(res.data.vault_error || errMsg), api_providers: [] }), opts);
        } else if (!state.agents) {
          state.providersVaultError = errMsg;
          state.apiProviders = [];
          state.agents = { agents: [], logged_in_agents: [], orca_available: false, total_available_models: 0, ready_router_profiles: [] };
          renderAgentsSection(opts);
        }
        return;
      }
      state.lastProvidersAt = Date.now();
      state.providersStale = false;
      applyProvidersPayload(res.data, opts);
    })();
    state.providersInFlight = p;
    try {
      await p;
    } finally {
      if (seq === state.providersFetchSeq) state.providersInFlight = null;
    }
  }

  async function configureApiProvider(payload, keyInputEl) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/configure", { method: "POST", body: payload });
    } finally {
      state.providersBusy = false;
      if (keyInputEl) keyInputEl.value = "";
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    clearProviderDraft(payload.provider);
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers, { forceCard: payload.provider });
    else await loadProviders(false, { forceCard: payload.provider });
    showToast(t("providersToastSaved") + safeStr(payload.provider), "success");
  }

  async function removeApiProvider(providerId) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/remove", { method: "POST", body: { provider: providerId, sync_router: true } });
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    clearProviderDraft(providerId);
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers, { forceCard: providerId });
    else await loadProviders(false, { forceCard: providerId });
    showToast(t("providersToastRemoved") + safeStr(providerId), "success");
  }

  async function testApiProvider(providerId) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/test", { method: "POST", body: { provider: providerId, timeout_ms: 3000 } });
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers, { forceCard: providerId });
    else await loadProviders(false, { forceCard: providerId });
    const testRes = res.data && res.data.result ? res.data.result : null;
    const msg = testRes && testRes.message ? safeStr(testRes.message) : safeStr(providerId);
    showToast(t(res.data && res.data.ok === true ? "providersToastTestOk" : "providersToastTestFail") + msg, res.data && res.data.ok === true ? "success" : "error");
  }

  async function selectUnifiedProvider(payload) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/select", { method: "POST", body: payload });
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    if (res.data && Array.isArray(res.data.bots)) setBots(res.data.bots);
    if (res.data && res.data.providers) applyProvidersPayload(res.data.providers);
    else await loadProviders(false, { force: true });
    const sel = res.data && res.data.selection ? res.data.selection : payload;
    showToast(t("providersToastSelected") + safeStr(sel.provider) + "/" + safeStr(sel.model || ""), "success");
    if (payload.bot) checkChannelsOf(payload.bot);
  }

  async function refreshAgents() {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers?refresh=1");
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    applyProvidersPayload(res.data);
    showToast(t("agentsToastRefreshed"), "success");
  }

  async function syncAgentsRouter() {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/agents/sync-router", { method: "POST", body: {} });
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    if (res.data && res.data.agents) state.agents = res.data.agents;
    if (res.data && res.data.router) state.router = res.data.router;
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsToastSynced"), "success");
  }

  async function selectAgentOption(payload) {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/agents/select", { method: "POST", body: payload });
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    if (res.data && res.data.agents) state.agents = res.data.agents;
    if (res.data && res.data.router) state.router = res.data.router;
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsToastSelected"), "success");
  }

  async function switchManagedAccount(agentId, accountId) {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/accounts/select", { method: "POST", body: { agent: agentId, account: accountId } });
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderAgentsSection(); return; }
    if (res.data && res.data.agents) {
      state.agents = res.data.agents;
      if (res.data.agents.router) state.router = res.data.agents.router;
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsAccountSwitched"), "success");
  }

  /* Evolve API Actions */
  async function loadEvolveOverview(opts) {
    const force = Boolean(opts && opts.force);
    const targetBot = state.selectedBot;
    if (!force) {
      if (state.evolveInFlight && state.evolveInFlightBot === targetBot) return state.evolveInFlight;
      if (state.evolve && (!targetBot || state.evolve.bot === targetBot) && state.lastEvolveAt > 0 && Date.now() - state.lastEvolveAt < STALE_AFTER_MS) {
        return;
      }
    }
    const seq = ++state.evolveFetchSeq;
    const query = targetBot ? "?bot=" + encodeURIComponent(targetBot) : "";
    const p = (async function () {
      const res = await apiFetch("/api/ui/evolve/overview" + query);
      if (seq !== state.evolveFetchSeq || targetBot !== state.selectedBot) return;
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) {
        state.evolve = null;
        scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
        showToast(extractErrMsg(res.data, res.status), "error");
        return;
      }
      if (targetBot && res.data && res.data.bot && res.data.bot !== targetBot) return;
      state.evolve = res.data;
      state.lastEvolveAt = Date.now();
      scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
    })();
    state.evolveInFlight = p;
    state.evolveInFlightBot = targetBot;
    try {
      await p;
    } finally {
      if (seq === state.evolveFetchSeq) {
        state.evolveInFlight = null;
        state.evolveInFlightBot = "";
      }
    }
  }

  async function submitSkillDecision(botSlug, skillName, expectedSha, action, key) {
    if (!state.evolveOwnerChecks.get(key)) { showToast(t("evolveOwnerConfirmRequired"), "warn"); return; }
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderSkillsView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/decision", {
        method: "POST",
        body: { bot: botSlug, skill: skillName, action: action, owner_confirmed: true, expected_content_sha256: expectedSha }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderSkillsView(state.evolve); return; }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastSkillDone") + skillName + " (" + action + ")", "success");
    await loadEvolveOverview({ force: true });
  }

  async function submitSkillRestore(botSlug, batchId, expectedSha, key) {
    if (!state.evolveOwnerChecks.get(key)) { showToast(t("evolveOwnerConfirmRequired"), "warn"); return; }
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderSkillsView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/restore", {
        method: "POST",
        body: { bot: botSlug, batch_id: batchId, owner_confirmed: true, expected_content_sha256: expectedSha }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderSkillsView(state.evolve); return; }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastRestored") + batchId, "success");
    await loadEvolveOverview({ force: true });
  }

  async function submitOntologyRollback(botSlug, version, key) {
    if (state.evolveBusy.has(key)) return;
    state.evolveBusy.add(key);
    renderOntologyView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/ontology/rollback", { method: "POST", body: { bot: botSlug, version: version } });
    } finally {
      state.evolveBusy.delete(key);
      state.pendingRollbackConfirmKey = null;
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); renderOntologyView(state.evolve); return; }
    showToast(t("evolveToastRollback") + version, "success");
    await loadEvolveOverview({ force: true });
  }

  /* Task Actions */
  async function selectTask(taskId) {
    state.selectedTaskId = taskId;
    const seq = ++state.taskDetailFetchSeq;
    markDirty({ detail: state.inspectorOpen, tasks: true, chat: true });
    flushRender();
    const res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)));
    if (seq !== state.taskDetailFetchSeq || state.selectedTaskId !== taskId) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      if (isTaskGone(res)) { dropTask(taskId); renderAll(false); }
      return;
    }
    if (res.data && res.data.task) upsertTask(res.data.task);
    if (res.data && Array.isArray(res.data.events)) state.taskEventsById.set(taskId, res.data.events);
    scheduleRender({ detail: state.inspectorOpen, tasks: true, chat: true });
  }

  async function confirmTask(taskId, choiceIndex) {
    if (state.pendingConfirm.has(taskId)) return;
    state.pendingConfirm.add(taskId);
    renderThread(false);
    renderTaskList();
    renderDetail();
    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/confirm", {
        method: "POST",
        body: { choice_index: choiceIndex }
      });
    } finally {
      state.pendingConfirm.delete(taskId);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      if (isTaskGone(res)) dropTask(taskId);
      renderAll(false);
      return;
    }
    if (res.data && res.data.task) upsertTask(res.data.task);
    applyCounts(null);
    showToast(t("toastConfirmSent") + taskId, "success");
    renderAll(false);
    if (state.selectedTaskId === taskId) selectTask(taskId);
  }

  async function cancelTask(taskId) {
    if (state.pendingCancel.has(taskId)) return;
    state.pendingCancel.add(taskId);
    renderThread(false);
    renderTaskList();
    renderDetail();
    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/cancel", {
        method: "POST",
        body: { reason: t("reasonCancelledUi") }
      });
    } finally {
      state.pendingCancel.delete(taskId);
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      if (isTaskGone(res)) dropTask(taskId);
      renderAll(false);
      return;
    }
    if (res.data && res.data.task) upsertTask(res.data.task);
    applyCounts(null);
    showToast(t("toastTaskCancelled") + taskId, "success");
    renderAll(false);
  }

  function updateBotConfig(patch) {
    const bot = getSelectedBotObj();
    if (!bot) return Promise.resolve(false);
    const targetSlug = bot.slug;
    const run = async function () {
      const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(targetSlug) + "/config", { method: "POST", body: patch });
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); syncSelectors(); return false; }
      const data = res.data || {};
      if (data.bot && typeof data.bot === "object") {
        for (let i = 0; i < state.bots.length; i += 1) {
          if (state.bots[i].slug === targetSlug) { state.bots[i] = data.bot; break; }
        }
      } else {
        for (let i = 0; i < state.bots.length; i += 1) {
          if (state.bots[i].slug === targetSlug) {
            if (data.execution_mode !== undefined) state.bots[i].execution_mode = data.execution_mode;
            if (data.effective_thinking !== undefined) state.bots[i].effective_thinking = data.effective_thinking;
            if (data.thinking_source !== undefined) state.bots[i].thinking_source = data.thinking_source;
            if (patch.thinking !== undefined) state.bots[i].thinking = patch.thinking;
            break;
          }
        }
      }
      state.modeSelectSig = "";
      state.thinkingSelectSig = "";
      syncSelectors();
      renderSidebar();
      renderTopbar();
      showToast(t("toastConfigUpdated"), "success");
      if (patch.mode !== undefined) checkChannelsOf(targetSlug);
      return true;
    };
    return queueConfigUpdate(run);
  }

  // Mode and thinking picked in the composer belong to the open session, or to the bot without one.
  function updateComposerConfig(patch) {
    const sess = getComposerSession();
    if (!sess) return updateBotConfig(patch);
    return queueConfigUpdate(async function () {
      const ok = await updateSession(sess.id, patch);
      if (!ok) syncSelectors();
      return ok;
    });
  }

  // Run config writes one at a time; submitPrompt waits for the queue to drain.
  function queueConfigUpdate(run) {
    state.pendingConfigCount += 1;
    const next = state.pendingConfigPromise.then(run, run);
    state.pendingConfigPromise = next.then(
      function () { state.pendingConfigCount = Math.max(0, state.pendingConfigCount - 1); },
      function () { state.pendingConfigCount = Math.max(0, state.pendingConfigCount - 1); }
    );
    return next;
  }

  async function resetChat() {
    const bot = getSelectedBotObj();
    if (!bot) return;
    dom.resetChatBtn.disabled = true;
    let res = null;
    try {
      res = await apiFetch("/api/ui/bots/" + encodeURIComponent(bot.slug) + "/reset-chat", { method: "POST", body: {} });
    } finally {
      dom.resetChatBtn.disabled = !getSelectedBotObj();
    }
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    bot.reset_after_task_id = res.data && res.data.reset_after_task_id !== undefined ? Number(res.data.reset_after_task_id) : 0;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    renderThread(false);
    showToast(t("toastChatReset") + bot.reset_after_task_id, "success");
  }

  async function submitPrompt() {
    if (state.composerBusy) return;
    const prompt = dom.promptInput.value.trim();
    if (!prompt) { showToast(t("toastEmptyPrompt"), "warn"); return; }

    const activeSess = getActiveSession();
    if (activeSess && activeSess.status === "archived") { showToast(t("sessionArchivedReadOnly"), "warn"); return; }
    const isRoom = Boolean((activeSess && activeSess.kind === "room") || (!activeSess && state.activeRoomDetail));
    if (isRoom) {
      const targetRoomId = (activeSess && activeSess.room_id) || (state.activeRoomDetail && state.activeRoomDetail.room && state.activeRoomDetail.room.id);
      if (!targetRoomId) return;
      state.composerBusy = true;
      dom.sendBtn.disabled = true;
      const ok = await postRoomMessage(targetRoomId, prompt);
      state.composerBusy = false;
      dom.sendBtn.disabled = false;
      if (ok) dom.promptInput.value = "";
      dom.promptInput.focus();
      return;
    }

    const initialBot = getSelectedBotObj();
    if (!initialBot) { showToast(t("toastNoBot"), "warn"); return; }

    state.composerBusy = true;
    dom.sendBtn.disabled = true;
    const isCoding = state.composerRole === "coding";
    dom.sendBtn.textContent = isCoding ? t("codingRunning") : t("sending");

    let res = null;
    try {
      while (state.pendingConfigCount > 0) await state.pendingConfigPromise;
      if (!state.authenticated) return;
      const bot = getSelectedBotObj();
      if (!bot) { showToast(t("toastNoBot"), "warn"); return; }

      if (isCoding) {
        const ws = dom.codingWorkspaceInput.value.trim();
        const defaultWs = defaultCodingWorkspace(bot);
        if (!ws && !defaultWs) {
          showToast(t("codingWorkspaceRequired"), "warn");
          dom.codingWorkspaceInput.focus();
          return;
        }
        const codePayload = {
          bot: bot.slug,
          prompt: prompt,
          dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked)
        };
        if (activeSess) codePayload.session_id = activeSess.id;
        if (ws && ws !== defaultWs) codePayload.workspace = ws;
        const parentId = resolveComposerParentId();
        if (parentId !== null) codePayload.parent_task_id = parentId;
        if (dom.thinkingSelect.value) codePayload.thinking = dom.thinkingSelect.value;
        const modeVal = (state.customPinnedOpen ? composerMode() : dom.modeSelect.value) || safeStr(bot.execution_mode);
        if (modeVal && modeVal.indexOf("agent:") === 0) {
          const rest = modeVal.slice(6);
          const slashIdx = rest.indexOf("/");
          if (slashIdx > 0) { codePayload.agent = rest.slice(0, slashIdx); codePayload.model = rest.slice(slashIdx + 1); }
          else if (rest) codePayload.agent = rest;
        }
        res = await apiFetch("/api/ui/code", { method: "POST", body: codePayload });
      } else {
        const payload = {
          bot: bot.slug,
          prompt: prompt,
          dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked)
        };
        if (activeSess) payload.session_id = activeSess.id;
        const parentId = resolveComposerParentId();
        if (parentId !== null) payload.parent_task_id = parentId;
        // Only an answer picked by the owner keeps the team out of this message.
        payload.auto_parent = state.replyParentId === null;
        if (dom.thinkingSelect.value) payload.thinking = dom.thinkingSelect.value;
        const modeVal = (state.customPinnedOpen ? composerMode() : dom.modeSelect.value) || safeStr(bot.execution_mode);
        // The bot's own mode needs no mention; sending it would look like a choice for this message.
        if (modeVal && modeVal !== CUSTOM_PINNED_VALUE && modeVal !== "auto" && modeVal !== "router:default" && modeVal !== safeStr(bot.execution_mode)) {
          payload.mode = modeVal;
        }
        if (dom.requireConfirmCheckbox.checked) payload.require_confirm = true;
        res = await apiFetch("/api/ui/tasks", { method: "POST", body: payload });
      }
    } finally {
      state.composerBusy = false;
      dom.sendBtn.disabled = false;
      syncComposerRoleUi();
    }

    if (!res) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return; }
    dom.promptInput.value = "";
    state.replyParentId = null;
    state.parentCleared = false;
    if (isCoding) {
      if (res.data && res.data.task) {
        upsertTask(res.data.task);
        state.selectedTaskId = res.data.task.id;
        state.lastCodingPlan = null;
        applyCounts(null);
        showToast(t("codingNeedsConfirmToast") + res.data.task.id, "warn");
      } else if (res.data && res.data.dry_run && res.data.result) {
        state.lastCodingPlan = res.data.result;
        showToast(t("codingDryRunToast"), "success");
      } else {
        state.lastCodingPlan = null;
        showToast(t("codingDoneToast"), "success");
      }
    } else if (res.data && res.data.run) {
      keepRun(res.data.run);
      showToast(t("teamRunStarted"), "success");
    } else if (res.data && res.data.task) {
      upsertTask(res.data.task);
      state.selectedTaskId = res.data.task.id;
      applyCounts(null);
      showToast(res.data.notice || t("toastTaskCreated") + res.data.task.id, res.data.notice ? "warn" : "success");
    }
    renderAll(true);
    dom.promptInput.focus();
  }

  function openCustomPinned() {
    state.customPinnedOpen = true;
    const cur = composerMode();
    dom.customPinnedInput.value = cur.indexOf("pinned:") === 0 ? cur.slice(7) : "";
    dom.customPinnedWrap.hidden = false;
    dom.customPinnedInput.focus();
  }

  function closeCustomPinned() {
    state.customPinnedOpen = false;
    dom.customPinnedWrap.hidden = true;
    if (composerMode() || getComposerSession()) dom.modeSelect.value = composerMode();
  }

  async function applyCustomPinned() {
    let raw = dom.customPinnedInput.value.trim();
    if (raw.indexOf("pinned:") === 0) raw = raw.slice(7).trim();
    const slashIdx = raw.indexOf("/");
    if (!raw || /\s/.test(raw) || slashIdx <= 0 || slashIdx >= raw.length - 1) {
      showToast(t("customPinnedInvalid"), "warn");
      dom.customPinnedInput.focus();
      return;
    }
    dom.customPinnedApply.disabled = true;
    let ok = false;
    try { ok = await updateComposerConfig({ mode: "pinned:" + raw }); }
    finally { dom.customPinnedApply.disabled = false; }
    if (ok) { state.customPinnedOpen = false; dom.customPinnedWrap.hidden = true; }
  }

  function markDirty(flags) {
    if (!flags || typeof flags !== "object") return;
    const d = state.dirty;
    if (flags.sidebar) d.sidebar = true;
    if (flags.topbar) d.topbar = true;
    if (flags.sessions) d.sessions = true;
    if (flags.channels) d.channels = true;
    if (flags.chat) d.chat = true;
    if (flags.tasks) d.tasks = true;
    if (flags.detail) d.detail = true;
    if (flags.jev) d.jev = true;
    if (flags.skills) d.skills = true;
    if (flags.ontology) d.ontology = true;
    if (flags.cua) d.cua = true;
    if (flags.team) d.team = true;
    if (flags.forceScrollThread) d.forceScrollThread = true;
  }

  function flushRender() {
    if (state.renderRafId !== null && typeof window.cancelAnimationFrame === "function") {
      window.cancelAnimationFrame(state.renderRafId);
      state.renderRafId = null;
    }
    const d = state.dirty;
    const active = state.activeView;
    const isComposingInside = function (container) {
      return Boolean(state.isComposing && container && document.activeElement && container.contains(document.activeElement));
    };
    const topbarEl = dom.topbarTitle && typeof dom.topbarTitle.closest === "function" ? dom.topbarTitle.closest("header") : null;
    if (d.sidebar && !isComposingInside(dom.navSidebar)) { d.sidebar = false; renderSidebar(); }
    if (d.topbar && !isComposingInside(topbarEl)) { d.topbar = false; renderTopbar(); }
    if (d.sessions && active === "sessions" && !isComposingInside(dom.viewSessions)) { d.sessions = false; renderSessionsView(); }
    if (d.channels && active === "channels" && !isComposingInside(dom.viewChannels)) { d.channels = false; renderChannelsView(); }
    if (d.chat && active === "chat" && !isComposingInside(dom.viewChat)) {
      const forceScroll = d.forceScrollThread;
      d.chat = false;
      d.forceScrollThread = false;
      renderThread(forceScroll);
      renderCodingPlanCard();
    }
    if (d.tasks && active === "tasks" && !isComposingInside(dom.viewTasks)) { d.tasks = false; renderTaskList(); }
    if (d.detail && state.inspectorOpen && !isComposingInside(dom.inspectorDrawer)) { d.detail = false; renderDetail(); }
    if (d.jev && active === "jev" && !isComposingInside(dom.viewJev)) {
      d.jev = false;
      const replayProviders = state.providersRenderDeferred;
      state.providersRenderDeferred = false;
      if (state.authenticated && state.providersStale && !state.providersInFlight) {
        state.providersStale = false;
        loadProviders(false, { force: true });
      }
      renderAgentsSection(replayProviders ? { forceAll: true } : undefined);
      renderJevView(state.evolve);
    }
    if (d.skills && active === "skills" && !isComposingInside(dom.viewSkills)) { d.skills = false; renderSkillsView(state.evolve); }
    if (d.ontology && active === "ontology" && !isComposingInside(dom.viewOntology)) { d.ontology = false; renderOntologyView(state.evolve); }
    if (d.cua && active === "cua" && !isComposingInside(dom.viewCua)) { d.cua = false; renderCuaView(state.evolve); }
    if (d.team && active === "team" && !isComposingInside(dom.viewTeam)) { d.team = false; renderTeamView(); }
  }

  function scheduleRender(flags) {
    markDirty(flags);
    if (state.renderRafId !== null) return;
    if (typeof window.requestAnimationFrame === "function") {
      state.renderRafId = window.requestAnimationFrame(function () {
        state.renderRafId = null;
        flushRender();
      });
    } else {
      state.renderRafId = window.setTimeout(function () {
        state.renderRafId = null;
        flushRender();
      }, 16);
    }
  }

  function renderOrchDependentViews() {
    markDirty({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true });
    flushRender();
  }

  function renderEvolveViews() {
    markDirty({ jev: true, skills: true, ontology: true, cua: true });
    flushRender();
  }

  function renderAll(forceScrollThread) {
    markDirty({
      sidebar: true,
      topbar: true,
      sessions: true,
      channels: true,
      chat: true,
      tasks: true,
      detail: state.inspectorOpen,
      jev: true,
      skills: true,
      ontology: true,
      cua: true,
      team: true,
      forceScrollThread: forceScrollThread === true
    });
    flushRender();
  }

  /* ===== Team: begin ===== */
  /* The Team page, run cards (also shown in chat), bot avatars and the bot editor. */

  const TEAM_I18N = {
    en: {
      navTeam: "Team",
      teamSubtitle: "One bot leads. It hands each part of a request to the bot that fits best.",
      teamLoading: "Loading the team…",
      teamLoadFailed: "The team could not be loaded.",
      teamRetry: "Try again",
      teamOn: "Use the team",
      teamOnHint: "On: the host may bring in other bots. Off: every bot answers alone.",
      teamOffWarn: "Saving this cancels all open runs ({n}).",
      teamHost: "Host",
      teamHostHint: "The bot you talk to. It plans the work and writes the final answer.",
      teamHostNone: "Choose a bot",
      teamHostPaused: "{bot} is paused, so the team cannot start anything.",
      teamNoAi: "No AI is connected yet, so no bot can answer. Sign in to one, add an API key or use a local model.",
      teamNoAiGo: "Connect an AI",
      teamNotRouted: "An AI is connected, but the router does not use it, so no bot can answer. Press \"Set default\" or \"Set Primary\" on the card of that AI.",
      teamNotRoutedGo: "Choose an AI",
      teamAuto: "Let the host bring in the team during chat",
      teamAutoHint: "Off: the team works only when you start it on this page or in the terminal.",
      teamJev: "JEV helps pick",
      teamJevHint: "JEV runs on this computer. If you set it up to use an online model, your request is sent there.",
      teamJevWorking: "Working, {ms} ms",
      teamJevReady: "On. Not asked since JeoBts was started.",
      teamJevDown: "Not reachable. Word rules are used.",
      teamJevOff: "Off. Word rules are used.",
      teamJevElsewhere: "JEV is off on the Providers page. The team uses its own switch.",
      teamApproval: "Ask me first",
      teamApproval_coding_only: "Only before files are changed",
      teamApproval_plan: "Before every plan starts",
      teamApproval_every_item: "Before every single step",
      teamApprovalHint: "Changing files always needs your OK.",
      teamMembers: "Members",
      teamMembersCount: "{n} on the team",
      teamMembersEmpty: "No one is on the team yet. Add starter bots or one of your own.",
      teamStReady: "Ready",
      teamStBusy: "Busy",
      teamStResting: "Resting until {time}",
      teamStRestingOpen: "Resting",
      teamStCooling: "Sign-in or provider trouble, next try {time}",
      teamStCoolingOpen: "Sign-in needed",
      teamStOff: "Off in the team",
      teamStPaused: "Paused",
      teamStGone: "This bot no longer exists",
      teamStNew: "Not saved yet",
      teamStBlocked: "Not available",
      teamSkills: "Good at",
      teamSkillsHint: "Words from a request that point to this bot. Press Enter after each one.",
      teamSkillAdd: "Add a word",
      teamBorrowed: "Suggested from its description. In use until you add your own.",
      teamUseThese: "Use these",
      teamNoSkills: "No words yet. Its description is compared instead.",
      teamChipRemove: "Remove {word}",
      teamMoreWords: "+{n}",
      teamMemberOn: "Gets work",
      teamMayChange: "May change files",
      teamMayChangeHint: "You confirm each part once, before it starts.",
      teamNeed_access: "Not ready yet: this bot is read-only.",
      teamNeed_folder: "Not ready yet: this bot has no project folder.",
      teamNeed_both: "Not ready yet: this bot is read-only and has no project folder.",
      teamNeed_gone: "Not ready yet: the project folder of this bot cannot be used any more.",
      teamSetUp: "Set it up",
      teamSetUpThere: "Set it up on the computer that runs JeoBts.",
      teamMoreSettings: "More settings",
      teamTitleField: "Job title",
      teamUseWhen: "Ask this bot when",
      teamAvoidWhen: "Do not ask it when",
      teamPriority: "Priority (0 to 10)",
      teamPriorityHint: "Higher wins when bots fit equally well and are equally busy.",
      teamParallel: "Tasks at the same time",
      teamRemove: "Remove from team",
      teamRemoveAlso: "Also removed, because nothing was left in them: {list}",
      teamEditBot: "Edit bot",
      teamAddBot: "Add one of your bots",
      teamAddBotPick: "Choose a bot",
      teamStarter: "Starter bots",
      teamStarterHint: "Ready-made bots with a job each. They are normal bots, and you can change everything later.",
      teamStarterAdd: "Add the chosen bots ({n})",
      teamStarterAdded: "Bots added",
      teamStarterUnsaved: "Your other edits are still unsaved.",
      teamTry: "Try it",
      teamTryHint: "See who would take a request. Nothing runs, and unsaved settings count.",
      teamTryLabel: "Request",
      teamTryPlaceholder: "Write a reply to a customer who is waiting for a refund",
      teamTryButton: "Show who takes it",
      teamTrying: "Checking…",
      teamRunButton: "Run with the team",
      teamRunNeedsOn: "Turn the team on and save to run this.",
      teamRunUsesSaved: "A run uses the saved settings.",
      teamRunNoEngine: "This page only watches. Runs start when JeoBts runs with its task engine.",
      teamRunStarted: "The team is on it",
      teamShape_direct: "The host answers this itself",
      teamShape_team: "The host plans it for the team",
      teamGate_explicit: "You started the team yourself.",
      teamGate_mention: "You named a bot.",
      teamGate_small_talk: "Small talk stays with the host.",
      teamGate_list: "Every line of your list becomes one part.",
      teamGate_several_jobs: "There is more than one job in it.",
      teamGate_one_job: "It is one job.",
      teamGate_rule: "One of your rules fits.",
      teamGate_nobody_matches: "No bot on the team fits, so the host does it.",
      teamGate_jev: "JEV found one job only.",
      teamGate_may_change_files: "Files may have to change, so the host plans it first.",
      teamGate_limit: "Too many runs are open, so the host answers alone.",
      teamGateParts: "JEV: {p}% sure that these are several jobs.",
      teamEveryone: "How every bot compares",
      teamReasonFit: "Words fit {p}%",
      teamReasonTried: "Already tried",
      teamReasonLogin: "Sign-in trouble, waiting a little",
      teamReasonProvider: "Its model is not known",
      teamReasonApp: "Its app is not installed",
      teamReasonKey: "Its API key is missing",
      teamReasonBroken: "Its settings cannot be read",
      teamReasonNoAi: "No AI is connected",
      teamReasonNotRouted: "The router does not use the connected AI",
      teamReasonNoSkill: "No word matches",
      teamReasonHost: "Leads the team",
      teamReasonNotMember: "Not on the team",
      teamReasonReadOnly: "May not change files",
      teamReasonBusy: "Busy",
      teamWhyMention: "You asked for {bot}.",
      teamWhySkills: "Picked {bot}: matches {words}.",
      teamWhySkillsPlain: "Picked {bot}: its words fit best.",
      teamWhyProfile: "Picked {bot}: its description fits.",
      teamWhyProfileWords: "Picked {bot}: its description matches {words}.",
      teamWhyPlan: "Picked {bot}: the host suggested it.",
      teamWhyHostPick: "Picked {bot}: the host chose it.",
      teamWhyJev: "Picked {bot}: JEV was {p}% sure.",
      teamWhyJevNobody: "Word rules found nobody.",
      teamWhyJevOther: "Word rules would have picked {other}.",
      teamWhyLeastBusy: "{bot} was the least busy.",
      teamWhyRoundRobin: "It was {bot}'s turn.",
      teamWhyLeastBad: "Every bot that fits is resting. {bot} is back first.",
      teamWhyFallback: "No team bot could take it, so the host {bot} does it.",
      teamWhyNoFit: "No bot on the team fits, so the host {bot} does it.",
      teamWhyAskedAway: "You asked for {asked}, but it cannot take work now ({why}), so the host {bot} does it.",
      teamWhyAskedAwayAll: "You asked for {asked}, but they cannot take work now, so the host {bot} does it.",
      teamWhyAskedOne: "{bot} ({why})",
      teamWhyAway: "{away} fits best, but it cannot take work now ({why}), so the host {bot} does it.",
      teamWhyMoved: "Moved from {bots}, which gave no answer.",
      teamWhyRule: "Your rule '{rule}' sends this to {to}.",
      teamWhyRulePlain: "Your rule '{rule}' applies.",
      teamWhyRuleHost: "No bot in your rule '{rule}' could take it, so the host {bot} does it.",
      teamWhyJevHost: "JEV was {p}% sure that no bot fits, so the host {bot} does it.",
      teamWhyOther: "Picked {bot}.",
      teamJevAgreed: "JEV agreed ({p}%).",
      teamJevOutvoted: "JEV preferred {pick} ({p}%), which was not enough.",
      teamJevNone: "JEV found that nobody fits ({p}%), which was not enough.",
      teamJevUnsure: "JEV was not sure.",
      teamJevNotAvailable: "JEV preferred {pick}, but it cannot take work now.",
      teamJevWatched: "JEV only watched. It would have picked {pick}.",
      teamJevNoAnswer: "JEV did not answer, so word rules decided.",
      teamFlag_rerouted: "Another bot had it first.",
      teamFlag_coding_as_text: "It may not change files, so it answers in text.",
      teamFlag_panic: "Too many bots are resting, so rests were ignored.",
      teamFlag_unknown_suggestion: "The host named a bot that is not on the team.",
      teamFlag_nobody: "No bot may take it right now.",
      teamToHost: "the host",
      teamToAll: "the whole team",
      teamRuns: "Runs",
      teamRunsEmpty: "No runs yet.",
      teamRunsMore: "Show all {n}",
      teamRunsLess: "Show fewer",
      teamStepRequest: "Request",
      teamStepJev: "JEV",
      teamStepRule: "Rule",
      teamStepGroup: "Group",
      teamStepBot: "Bot",
      teamStepParts: "Parts",
      teamStepAnswer: "Answer",
      teamStepNotAsked: "not asked",
      teamStepNoAnswer: "no answer",
      teamStepNone: "none",
      teamStepWhole: "whole team",
      teamStepMany: "{n} bots",
      teamStepOf: "{done} of {all}",
      teamStepPlanning: "planning",
      teamRun_planning: "Planning",
      teamRun_awaiting_approval: "Waiting for you",
      teamRun_running: "Working",
      teamRun_synthesizing: "Writing the answer",
      teamRun_done: "Done",
      teamRun_partial: "Partly done",
      teamRun_failed: "Not finished",
      teamRun_cancelled: "Cancelled",
      teamItem_waiting: "Waiting",
      teamItem_queued: "In line",
      teamItem_running: "Working",
      teamItem_needs_confirm: "Needs your OK",
      teamItem_needs_owner: "Needs your answer",
      teamItem_done: "Done",
      teamItem_failed: "Not finished",
      teamItem_cancelled: "Cancelled",
      teamItem_skipped: "Skipped",
      teamItemAfter: "Starts after {list}",
      teamItemTry: "Try {n}",
      teamItemResult: "Result",
      teamItemBrief: "What it is asked to do",
      teamItemDoneWhen: "Done when: {list}",
      teamChecks_holds: "Checks passed",
      teamChecks_does_not_hold: "Checks not passed",
      teamChecks_unverified: "Not checked",
      teamItemPart: "Part {n}: {title}",
      teamItemNoBot: "No bot yet",
      teamShould: "Should have been",
      teamShouldPick: "Choose…",
      teamShouldSaved: "Saved. It counts in the report.",
      teamShouldSavedTest: "Saved. Test runs do not count in the report.",
      teamApprove: "Start this plan",
      teamCancelRun: "Cancel run",
      teamCancelSure: "Cancel it for good",
      teamCancelKeep: "Keep going",
      teamCancelReason: "cancelled by the owner",
      teamAskReported: "Reported: {text}",
      teamAskOutcome: "It is unclear whether this worked, and files may have changed. Please look before you decide.",
      teamAskNoBot: "This part changes files, and no bot may do that right now.",
      teamAnswerDone: "It worked",
      teamAnswerRetry: "Try again",
      teamAnswerStop: "Leave it",
      teamShowAll: "Show everything",
      teamSeeTask: "See the question",
      teamDry: "test run",
      teamAnswer: "Final answer",
      teamAdvanced: "Advanced",
      teamAdvancedHint: "Rules, groups, limits, instructions and the report. The defaults work well.",
      teamJevMode: "How JEV counts",
      teamJevMode_shadow: "Watch only",
      teamJevMode_advisory: "Assist",
      teamJevMode_enforce: "Strict",
      teamJevModeHint_shadow: "JEV is asked, but its answer changes nothing. Good for a first comparison.",
      teamJevModeHint_advisory: "JEV adds points to bots that already qualify. Your rules always win.",
      teamJevModeHint_enforce: "A clear JEV answer decides among the bots your rules allow.",
      teamJevStrictNote: "Works like Assist until this JEV model is calibrated.",
      teamJevMin: "Lowest JEV confidence that counts (%)",
      teamRules: "Rules",
      teamRulesHint: "Checked from top to bottom. The first one that fits decides.",
      teamRulesEmpty: "No rules. The best fit in the whole team is chosen.",
      teamRuleAdd: "Add a rule",
      teamRuleNew: "Rule {n}",
      teamRuleName: "Name",
      teamRuleOn: "Use this rule",
      teamRuleOnFor: "Use the rule {name}",
      teamRuleUp: "Move {name} up",
      teamRuleDown: "Move {name} down",
      teamRuleWhen: "When the request",
      teamRuleWhenHint: "Everything you fill in must fit. What you leave empty does not count.",
      teamRuleWords: "contains one of these words",
      teamRuleSkills: "needs one of these skills",
      teamRuleFiles: "File changes",
      teamRuleFiles_any: "Does not matter",
      teamRuleFiles_yes: "Files have to change",
      teamRuleFiles_no: "Text only",
      teamRuleLang: "Language",
      teamRuleLang_any: "Any",
      teamRuleLang_ko: "Korean",
      teamRuleLang_other: "Not Korean",
      teamRuleTo: "Send it to, in this order",
      teamRuleToAdd: "Add another choice",
      teamRuleToRemove: "Remove choice {n}",
      teamRuleAlways: "No condition, so it always fits. Keep it last.",
      teamRuleReads: "If {when}: {to}",
      teamRuleReadsAlways: "Always: {to}",
      teamRuleReadsWords: "it contains {words}",
      teamRuleReadsSkills: "it needs {words}",
      teamRuleReadsFiles: "files have to change",
      teamRuleReadsText: "no files change",
      teamRuleReadsKo: "it is Korean",
      teamRuleReadsOther: "it is not Korean",
      teamAnd: " and ",
      teamThen: ", then ",
      teamDelete: "Delete",
      teamDeleteNamed: "Delete {name}",
      teamGroups: "Groups",
      teamGroupsHint: "A name for bots that do the same job. Rules can send work to a group.",
      teamGroupsEmpty: "No groups.",
      teamGroupAdd: "Add a group",
      teamGroupNew: "Group {n}",
      teamGroupMembers: "Bots in it",
      teamShare: "Who gets the work",
      teamShare_auto: "The best fit, then the least busy",
      teamShare_host_pick: "The host's suggestion",
      teamShare_least_busy: "The least busy",
      teamShare_round_robin: "Everyone in turn",
      teamLimits: "Limits and planning",
      teamMaxItems: "Parts per request",
      teamMaxParallel: "Parts at the same time",
      teamMaxRetries: "Extra tries per part",
      teamTimeout: "Seconds per part",
      teamRestAfter: "Rest after failures in a row",
      teamRestAfterHint: "0 means never.",
      teamRestSecs: "Seconds of rest",
      teamPlanner: "Who splits the request",
      teamPlanner_llm: "The host bot writes a plan",
      teamPlanner_rules: "Only lists are split, without a model",
      teamPlannerRulesHint: "With this choice no part may change files. For code, let the host bot write the plan.",
      teamSynthesize: "The host writes one final answer from the parts",
      teamFallback: "The host steps in when no bot can take a part",
      teamMemory: "Bots remember what they did for the team",
      teamMemoryHint: "Off keeps text from web pages and other bots out of their long-term memory.",
      teamWords: "Instructions",
      teamHostWords: "For the plan",
      teamHostWordsHint: "Example: ask Kkom to check everything that goes to customers.",
      teamAnswerWords: "For the final answer",
      teamAnswerWordsHint: "Example: at most ten lines, in Korean.",
      teamReport: "How well the picks work",
      teamReportEmpty: "Nothing recorded yet.",
      teamReportAsked: "JEV was asked {n} times in the last {days} days and gave the same pick as the word rules {agreed} times. It did not answer {down} times.",
      teamReportSlow: "95 of 100 answers came within {ms} ms.",
      teamReportChanged: "Parts where JEV changed the pick: {n}.",
      teamReportFixed: "You corrected {n} parts. The word rules had been right {rules} times, JEV {jev} times out of {asked}.",
      teamReportNote: "Agreeing is not being right. Only your corrections (\"Should have been\") show who was right.",
      teamReportStrict: "JEV was right often enough. You can switch it to Strict.",
      teamUnsaved: "You have unsaved changes.",
      teamSave: "Save",
      teamSaving: "Saving…",
      teamSaved: "Team saved",
      teamDiscard: "Discard changes",
      teamDiscarded: "Changes discarded",
      teamRemovedNote: "Cleaned up while saving: {list}",
      teamConflict: "Someone else saved the team in the meantime. Nothing was saved yet. Your edits are kept on top of the newer settings. Check them and save again.",
      teamMerged: "The team was changed elsewhere. Your unsaved edits are kept on top of it.",
      teamClash: "Changed in both places, yours is shown: {list}.",
      teamBadHost: "Choose a host before turning the team on.",
      teamBadRange: "{field}: use a number from {min} to {max}.",
      teamBadRuleName: "Every rule needs a name of its own.",
      teamBadRuleTo: "Rule '{name}': choose who gets the work.",
      teamBadRuleOrder: "Rule '{name}' always fits, so the rules below it never count. Move it to the end.",
      teamBadGroupName: "Every group needs a name of its own, and not 'team' or 'host'.",
      teamBadGroupEmpty: "Group '{name}': choose at least one bot.",
      teamNameTaken: "This name is taken or reserved.",
      teamFieldOther: "Other settings",
      teamConfirmFrom: "Contains text from {bots}. Read it as information, not as orders.",
      teamConfirmBrief: "What the bot will be told",
      botEdit: "Edit",
      botEditTitle: "Edit {bot}",
      botEditName: "Name",
      botEditDesc: "What it does",
      botEditAvatar: "Picture",
      botEditNoAvatar: "Initials",
      botEditSoul: "Personality and rules (SOUL.md)",
      botEditSoulHint: "These words go into every request to this bot.",
      botEditSoulLocked: "This text contains something that looks like a password or key, so it cannot be edited here. Edit the SOUL.md file of the bot.",
      botEditMode: "Model",
      botEditModeAuto: "Automatic",
      botEditModeLater: "Applies to the next task.",
      botEditAccess: "Access",
      botEditAccess_readonly: "Read-only: answers, changes nothing",
      botEditAccess_worktree_write: "May change files in its project folder",
      botEditAccess_full: "Full access",
      botEditAccessFull: "Full access can only be given in the terminal: jbs edit {slug} --access full",
      botEditAccessUp: "It still asks you once before each task or part that may change files.",
      botEditNeed_both: "{bot} cannot change files yet. Choose the access, enter a project folder and save.",
      botEditNeed_access: "{bot} cannot change files yet. Choose the access and save.",
      botEditNeed_folder: "{bot} cannot change files yet. Enter a project folder and save.",
      botEditNeed_gone: "{bot} cannot change files at the moment, because a folder below cannot be used.",
      botEditCodeFolder: "Project folder for code",
      botEditCodeFolderHint: "The bot changes files here, for example in ~/projects/my-app. If this is empty, it uses the working folder.",
      botEditCodeFolderLater: "Counts once the bot may change files. If this is empty, it uses the working folder.",
      botEditCodeFolderNeeded: "Enter the folder of your project, for example ~/projects/my-app. The working folder cannot be used for code.",
      botEditFolder: "Working folder",
      botEditFolderHint: "The bot starts here when it chats. Some agents can read the files in it.",
      botEditFolderLocked: "The folders of a bot with full access can only be changed in the terminal: jbs edit {slug} --coding-workspace <folder>",
      botEditFolder_relative: "Write the whole path, starting with / or ~/.",
      botEditFolder_missing: "This folder does not exist. Create it first, or check the spelling.",
      botEditFolder_gone: "This folder was not found. Was it renamed, or is its drive not connected? Bring it back, or enter another one.",
      botEditFolder_not_a_folder: "This is a file, not a folder.",
      botEditFolder_empty: "A bot needs a working folder.",
      botEditFolder_protected: "This folder is protected. Choose a project folder. Your home folder itself, hidden folders, ~/Library, system folders and the folder of JeoBts are not possible.",
      botEditTools: "Tools",
      botEditSkills: "Skills",
      botEditInherit: "Default (no limit of its own)",
      botEditToolsHint: "Counts for tools that JeoBts runs, such as connected tools (MCP). The tools inside an agent like Claude or Codex follow the access above.",
      botEditOnly: "Only these",
      botEditNone: "None",
      botEditToolAdd: "Add a tool",
      botEditSkillAdd: "Add a skill",
      botEditFolders: "Extra skill folders",
      botEditFoldersClear: "Stop using these folders",
      botEditFoldersCleared: "The folders are removed when you save.",
      botEditMcp: "May use connected tools (MCP) while read-only",
      botEditMcpHint: "These tools can change things in other apps, even while the bot is read-only.",
      botEditSaved: "Bot saved",
      botEditClose: "Close",
      botEditAsk: "Close without saving?",
      botEditKeep: "Keep editing",
      botEditDrop: "Do not save"
    },
    ko: {
      navTeam: "팀",
      teamSubtitle: "대표 봇이 요청을 나눠, 가장 잘하는 봇에게 맡깁니다.",
      teamLoading: "팀을 불러오는 중…",
      teamLoadFailed: "팀을 불러오지 못했습니다.",
      teamRetry: "다시 시도",
      teamOn: "팀 사용",
      teamOnHint: "켜면 대표 봇이 다른 봇을 부를 수 있습니다. 끄면 봇마다 혼자 답합니다.",
      teamOffWarn: "저장하면 진행 중인 작업 {n}건이 취소됩니다.",
      teamHost: "대표 봇",
      teamHostHint: "대화를 받는 봇입니다. 일을 나누고 마지막 답을 씁니다.",
      teamHostNone: "봇을 고르세요",
      teamHostPaused: "{bot} 봇이 일시정지 상태라 팀이 일을 시작할 수 없습니다.",
      teamNoAi: "아직 연결된 AI가 없어 봇이 답할 수 없습니다. AI 서비스에 로그인하거나 API 키를 넣거나 로컬 모델을 연결하세요.",
      teamNoAiGo: "AI 연결하기",
      teamNotRouted: "연결된 AI가 있지만 라우터가 그 AI를 쓰지 않아 봇이 답할 수 없습니다. 그 AI의 카드에서 \"기본 지정\" 또는 \"기본 라우트\"를 누르세요.",
      teamNotRoutedGo: "AI 고르기",
      teamAuto: "채팅 중에도 대표 봇이 팀을 부르기",
      teamAutoHint: "끄면 이 화면이나 터미널에서 시작할 때만 팀이 움직입니다.",
      teamJev: "봇을 고를 때 JEV 참고하기",
      teamJevHint: "JEV는 이 컴퓨터에서 작동합니다. 온라인 모델을 쓰도록 설정했다면 요청 내용이 그곳으로 전송됩니다.",
      teamJevWorking: "작동 중, {ms}ms",
      teamJevReady: "켜져 있습니다. JeoBts를 시작한 뒤로는 아직 묻지 않았습니다.",
      teamJevDown: "연결되지 않아 단어 규칙으로 고릅니다.",
      teamJevOff: "꺼져 있어 단어 규칙으로 고릅니다.",
      teamJevElsewhere: "'프로바이더 · JEV' 화면의 JEV는 꺼져 있지만, 팀은 이 스위치만 따릅니다.",
      teamApproval: "먼저 물어볼 때",
      teamApproval_coding_only: "파일을 바꾸기 전에만",
      teamApproval_plan: "계획을 시작할 때마다",
      teamApproval_every_item: "단계를 시작할 때마다",
      teamApprovalHint: "파일 변경은 항상 승인을 받습니다.",
      teamMembers: "팀원",
      teamMembersCount: "{n}명",
      teamMembersEmpty: "아직 팀원이 없습니다. 기본 봇이나 내 봇을 추가하세요.",
      teamStReady: "준비됨",
      teamStBusy: "작업 중",
      teamStResting: "{time}까지 쉬는 중",
      teamStRestingOpen: "쉬는 중",
      teamStCooling: "로그인 또는 서비스 문제, {time}에 다시 시도",
      teamStCoolingOpen: "로그인 필요",
      teamStOff: "팀에서 꺼짐",
      teamStPaused: "일시정지됨",
      teamStGone: "없어진 봇입니다",
      teamStNew: "아직 저장 안 됨",
      teamStBlocked: "맡길 수 없음",
      teamSkills: "잘하는 일",
      teamSkillsHint: "요청에 이 단어가 있으면 이 봇에게 갑니다. 하나씩 입력하고 Enter를 누르세요.",
      teamSkillAdd: "단어 추가",
      teamBorrowed: "소개를 보고 추천한 단어입니다. 직접 추가하기 전까지 쓰입니다.",
      teamUseThese: "이대로 쓰기",
      teamNoSkills: "등록한 단어가 없어 소개 글로 비교합니다.",
      teamChipRemove: "{word} 지우기",
      teamMoreWords: "+{n}",
      teamMemberOn: "일 받기",
      teamMayChange: "파일 변경 허용",
      teamMayChangeHint: "부분마다 시작하기 전에 한 번 승인합니다.",
      teamNeed_access: "아직 준비되지 않았습니다. 이 봇은 읽기 전용입니다.",
      teamNeed_folder: "아직 준비되지 않았습니다. 이 봇에는 프로젝트 폴더가 없습니다.",
      teamNeed_both: "아직 준비되지 않았습니다. 이 봇은 읽기 전용이고 프로젝트 폴더도 없습니다.",
      teamNeed_gone: "아직 준비되지 않았습니다. 이 봇의 프로젝트 폴더를 더는 쓸 수 없습니다.",
      teamSetUp: "설정하기",
      teamSetUpThere: "JeoBts가 실행 중인 컴퓨터에서 설정하세요.",
      teamMoreSettings: "추가 설정",
      teamTitleField: "맡은 일",
      teamUseWhen: "이럴 때 맡기기",
      teamAvoidWhen: "이럴 때는 맡기지 않기",
      teamPriority: "우선순위 (0~10)",
      teamPriorityHint: "똑같이 맞고 똑같이 바쁘면 높은 봇이 맡습니다.",
      teamParallel: "동시에 맡는 작업 수",
      teamRemove: "팀에서 빼기",
      teamRemoveAlso: "남은 봇이 없어 함께 지웠습니다: {list}",
      teamEditBot: "봇 편집",
      teamAddBot: "내 봇 추가",
      teamAddBotPick: "봇을 고르세요",
      teamStarter: "기본 봇",
      teamStarterHint: "역할이 정해진 봇입니다. 보통 봇과 같아서 나중에 모두 바꿀 수 있습니다.",
      teamStarterAdd: "고른 봇 추가 ({n})",
      teamStarterAdded: "봇을 추가했습니다",
      teamStarterUnsaved: "다른 변경 사항은 아직 저장하지 않았습니다.",
      teamTry: "미리 보기",
      teamTryHint: "요청을 누가 맡을지 보여 줍니다. 실제로 실행하지 않으며, 저장 전 설정도 반영합니다.",
      teamTryLabel: "요청",
      teamTryPlaceholder: "환불을 기다리는 고객에게 보낼 답장을 써줘",
      teamTryButton: "누가 맡을지 보기",
      teamTrying: "확인 중…",
      teamRunButton: "팀으로 실행",
      teamRunNeedsOn: "실행하려면 팀을 켜고 저장하세요.",
      teamRunUsesSaved: "실행할 때는 저장된 설정을 씁니다.",
      teamRunNoEngine: "이 화면은 보기 전용입니다. 작업 엔진과 함께 JeoBts를 켜면 실행이 시작됩니다.",
      teamRunStarted: "팀이 시작했습니다",
      teamShape_direct: "대표 봇이 직접 답합니다",
      teamShape_team: "대표 봇이 계획해서 팀에 나눠 줍니다",
      teamGate_explicit: "직접 팀을 시작했습니다.",
      teamGate_mention: "봇을 지정했습니다.",
      teamGate_small_talk: "가벼운 대화는 대표 봇이 합니다.",
      teamGate_list: "목록의 한 줄이 한 부분이 됩니다.",
      teamGate_several_jobs: "할 일이 여러 개입니다.",
      teamGate_one_job: "할 일이 하나입니다.",
      teamGate_rule: "내 규칙에 맞는 요청입니다.",
      teamGate_nobody_matches: "맞는 팀원이 없어 대표 봇이 합니다.",
      teamGate_jev: "JEV가 할 일이 하나라고 보았습니다.",
      teamGate_may_change_files: "파일이 바뀔 수 있어 대표 봇이 먼저 계획합니다.",
      teamGate_limit: "진행 중인 작업이 많아 대표 봇이 혼자 답합니다.",
      teamGateParts: "JEV 판단: 할 일이 여러 개일 확률 {p}%.",
      teamEveryone: "모든 봇 비교",
      teamReasonFit: "단어 일치 {p}%",
      teamReasonTried: "이미 해 봄",
      teamReasonLogin: "로그인 문제로 잠시 쉼",
      teamReasonProvider: "모르는 모델",
      teamReasonApp: "앱이 설치되지 않음",
      teamReasonKey: "API 키 없음",
      teamReasonBroken: "설정을 읽을 수 없음",
      teamReasonNoAi: "연결된 AI 없음",
      teamReasonNotRouted: "라우터가 연결된 AI를 쓰지 않음",
      teamReasonNoSkill: "맞는 단어 없음",
      teamReasonHost: "팀의 대표 봇",
      teamReasonNotMember: "팀원이 아님",
      teamReasonReadOnly: "파일을 바꿀 수 없음",
      teamReasonBusy: "작업 중",
      teamWhyMention: "{bot} 봇을 직접 지정했습니다.",
      teamWhySkills: "{bot} 선택. 맞는 단어: {words}.",
      teamWhySkillsPlain: "{bot} 선택. 단어가 가장 잘 맞습니다.",
      teamWhyProfile: "{bot} 선택. 소개 글이 요청과 맞습니다.",
      teamWhyProfileWords: "{bot} 선택. 소개 글과 맞는 단어: {words}.",
      teamWhyPlan: "{bot} 선택. 대표 봇이 추천했습니다.",
      teamWhyHostPick: "{bot} 선택. 대표 봇이 골랐습니다.",
      teamWhyJev: "{bot} 선택. JEV가 {p}% 확신했습니다.",
      teamWhyJevNobody: "단어 규칙으로는 맞는 봇이 없었습니다.",
      teamWhyJevOther: "단어 규칙이라면 {other} 봇이었습니다.",
      teamWhyLeastBusy: "{bot} 봇이 가장 한가했습니다.",
      teamWhyRoundRobin: "{bot} 봇의 차례입니다.",
      teamWhyLeastBad: "맞는 봇이 모두 쉬고 있어, 가장 먼저 돌아오는 {bot} 봇이 맡습니다.",
      teamWhyFallback: "지금 맡을 수 있는 팀원이 없어 대표 봇({bot})이 합니다.",
      teamWhyNoFit: "맞는 팀원이 없어 대표 봇({bot})이 합니다.",
      teamWhyAskedAway: "{asked} 봇을 지정했지만 지금은 맡을 수 없어({why}) 대표 봇({bot})이 합니다.",
      teamWhyAskedAwayAll: "{asked} 봇을 지정했지만 지금은 모두 맡을 수 없어 대표 봇({bot})이 합니다.",
      teamWhyAskedOne: "{bot}({why})",
      teamWhyAway: "{away} 봇이 가장 잘 맞지만 지금은 맡을 수 없어({why}) 대표 봇({bot})이 합니다.",
      teamWhyMoved: "{bots} 봇이 답하지 못해 다른 봇에게 넘겼습니다.",
      teamWhyRule: "'{rule}' 규칙에 맞는 요청입니다. 맡는 곳: {to}.",
      teamWhyRulePlain: "'{rule}' 규칙이 적용됐습니다.",
      teamWhyRuleHost: "'{rule}' 규칙에 있는 봇이 모두 맡을 수 없어 대표 봇({bot})이 합니다.",
      teamWhyJevHost: "JEV가 맞는 팀원이 없다고 {p}% 확신해 대표 봇({bot})이 합니다.",
      teamWhyOther: "{bot} 선택.",
      teamJevAgreed: "JEV도 같은 의견입니다({p}%).",
      teamJevOutvoted: "JEV는 {pick} 봇을 골랐지만({p}%) 뒤집기에는 부족했습니다.",
      teamJevNone: "JEV는 맞는 봇이 없다고 봤지만({p}%) 뒤집기에는 부족했습니다.",
      teamJevUnsure: "JEV는 확신하지 못했습니다.",
      teamJevNotAvailable: "JEV는 {pick} 봇을 골랐지만 지금은 맡을 수 없습니다.",
      teamJevWatched: "JEV는 지켜보기만 했습니다. {pick} 봇을 골랐을 것입니다.",
      teamJevNoAnswer: "JEV가 답하지 않아 단어 규칙으로 정했습니다.",
      teamFlag_rerouted: "다른 봇이 먼저 맡았던 일입니다.",
      teamFlag_coding_as_text: "파일을 바꿀 수 없어 글로 답합니다.",
      teamFlag_panic: "쉬는 봇이 너무 많아 휴식을 무시했습니다.",
      teamFlag_unknown_suggestion: "대표 봇이 팀에 없는 봇을 추천했습니다.",
      teamFlag_nobody: "지금 맡을 수 있는 봇이 없습니다.",
      teamToHost: "대표 봇",
      teamToAll: "팀 전체",
      teamRuns: "실행 기록",
      teamRunsEmpty: "아직 실행한 작업이 없습니다.",
      teamRunsMore: "{n}건 모두 보기",
      teamRunsLess: "간단히 보기",
      teamStepRequest: "요청",
      teamStepJev: "JEV",
      teamStepRule: "규칙",
      teamStepGroup: "그룹",
      teamStepBot: "봇",
      teamStepParts: "부분",
      teamStepAnswer: "답변",
      teamStepNotAsked: "묻지 않음",
      teamStepNoAnswer: "응답 없음",
      teamStepNone: "없음",
      teamStepWhole: "팀 전체",
      teamStepMany: "{n}명",
      teamStepOf: "{all}개 중 {done}개",
      teamStepPlanning: "계획 중",
      teamRun_planning: "계획 중",
      teamRun_awaiting_approval: "확인 필요",
      teamRun_running: "진행 중",
      teamRun_synthesizing: "답변 작성 중",
      teamRun_done: "완료",
      teamRun_partial: "일부 완료",
      teamRun_failed: "끝내지 못함",
      teamRun_cancelled: "취소됨",
      teamItem_waiting: "대기",
      teamItem_queued: "순서 대기",
      teamItem_running: "진행 중",
      teamItem_needs_confirm: "승인 필요",
      teamItem_needs_owner: "답변 필요",
      teamItem_done: "완료",
      teamItem_failed: "끝내지 못함",
      teamItem_cancelled: "취소됨",
      teamItem_skipped: "건너뜀",
      teamItemAfter: "먼저 끝나야 할 부분: {list}",
      teamItemTry: "{n}번째 시도",
      teamItemResult: "결과",
      teamItemBrief: "맡길 내용",
      teamItemDoneWhen: "완료 기준: {list}",
      teamChecks_holds: "검사 통과",
      teamChecks_does_not_hold: "검사 통과 못 함",
      teamChecks_unverified: "검사 안 함",
      teamItemPart: "{n}번: {title}",
      teamItemNoBot: "봇 미정",
      teamShould: "맡았어야 할 봇",
      teamShouldPick: "고르기…",
      teamShouldSaved: "저장했습니다. 통계에 반영됩니다.",
      teamShouldSavedTest: "저장했습니다. 시험 실행은 통계에 넣지 않습니다.",
      teamApprove: "이 계획 시작",
      teamCancelRun: "작업 취소",
      teamCancelSure: "정말 취소",
      teamCancelKeep: "계속 진행",
      teamCancelReason: "사용자가 취소함",
      teamAskReported: "전달받은 내용: {text}",
      teamAskOutcome: "제대로 끝났는지 알 수 없고 파일이 바뀌었을 수 있습니다. 확인한 뒤 골라 주세요.",
      teamAskNoBot: "파일을 바꾸는 일인데, 지금 맡을 수 있는 봇이 없습니다.",
      teamAnswerDone: "잘 끝났음",
      teamAnswerRetry: "다시 시도",
      teamAnswerStop: "그대로 두기",
      teamShowAll: "전체 보기",
      teamSeeTask: "질문 보기",
      teamDry: "시험 실행",
      teamAnswer: "최종 답변",
      teamAdvanced: "고급 설정",
      teamAdvancedHint: "규칙, 그룹, 제한, 지시 사항, 통계입니다. 기본값으로도 충분합니다.",
      teamJevMode: "JEV 반영 방식",
      teamJevMode_shadow: "지켜보기만",
      teamJevMode_advisory: "돕기",
      teamJevMode_enforce: "엄격하게",
      teamJevModeHint_shadow: "JEV에 묻지만 결과는 바뀌지 않습니다. 먼저 비교해 볼 때 좋습니다.",
      teamJevModeHint_advisory: "맡을 수 있는 봇들에게 점수를 더해 줍니다. 내 규칙이 항상 먼저입니다.",
      teamJevModeHint_enforce: "JEV 답이 분명하면, 규칙이 허용한 봇 중에서 JEV가 정합니다.",
      teamJevStrictNote: "이 JEV 모델을 보정하기 전까지는 '돕기'와 똑같이 작동합니다.",
      teamJevMin: "반영할 최소 JEV 확신도 (%)",
      teamRules: "규칙",
      teamRulesHint: "위에서부터 차례로 봅니다. 처음 맞는 규칙이 정합니다.",
      teamRulesEmpty: "규칙이 없습니다. 팀 전체에서 가장 잘 맞는 봇을 고릅니다.",
      teamRuleAdd: "규칙 추가",
      teamRuleNew: "규칙 {n}",
      teamRuleName: "이름",
      teamRuleOn: "이 규칙 사용",
      teamRuleOnFor: "{name} 규칙 사용",
      teamRuleUp: "{name} 위로",
      teamRuleDown: "{name} 아래로",
      teamRuleWhen: "이런 요청일 때",
      teamRuleWhenHint: "채운 조건이 모두 맞아야 합니다. 비워 둔 칸은 보지 않습니다.",
      teamRuleWords: "이 단어 중 하나가 있음",
      teamRuleSkills: "이 능력 중 하나가 필요함",
      teamRuleFiles: "파일 변경",
      teamRuleFiles_any: "상관없음",
      teamRuleFiles_yes: "파일을 바꿔야 함",
      teamRuleFiles_no: "글로만 답함",
      teamRuleLang: "언어",
      teamRuleLang_any: "모두",
      teamRuleLang_ko: "한국어",
      teamRuleLang_other: "한국어 아님",
      teamRuleTo: "맡길 곳 (순서대로)",
      teamRuleToAdd: "다음 후보 추가",
      teamRuleToRemove: "{n}번 후보 지우기",
      teamRuleAlways: "조건이 없어 항상 맞습니다. 맨 아래에 두세요.",
      teamRuleReads: "{when}: {to}",
      teamRuleReadsAlways: "항상: {to}",
      teamRuleReadsWords: "{words} 단어가 있을 때",
      teamRuleReadsSkills: "{words} 능력이 필요할 때",
      teamRuleReadsFiles: "파일을 바꿀 때",
      teamRuleReadsText: "글로만 답할 때",
      teamRuleReadsKo: "한국어일 때",
      teamRuleReadsOther: "한국어가 아닐 때",
      teamAnd: ", ",
      teamThen: ", 안 되면 ",
      teamDelete: "삭제",
      teamDeleteNamed: "{name} 삭제",
      teamGroups: "그룹",
      teamGroupsHint: "같은 일을 하는 봇들의 이름입니다. 규칙에서 그룹에 일을 맡길 수 있습니다.",
      teamGroupsEmpty: "그룹이 없습니다.",
      teamGroupAdd: "그룹 추가",
      teamGroupNew: "그룹 {n}",
      teamGroupMembers: "속한 봇",
      teamShare: "맡을 봇 고르는 방법",
      teamShare_auto: "가장 잘 맞는 봇, 비슷하면 한가한 봇",
      teamShare_host_pick: "대표 봇의 추천",
      teamShare_least_busy: "가장 한가한 봇",
      teamShare_round_robin: "돌아가면서",
      teamLimits: "제한과 계획",
      teamMaxItems: "요청 하나를 나누는 최대 수",
      teamMaxParallel: "동시에 진행하는 수",
      teamMaxRetries: "부분별 추가 시도",
      teamTimeout: "부분별 제한 시간 (초)",
      teamRestAfter: "연속으로 몇 번 실패하면 쉴지",
      teamRestAfterHint: "0이면 쉬지 않습니다.",
      teamRestSecs: "쉬는 시간 (초)",
      teamPlanner: "요청을 나누는 방법",
      teamPlanner_llm: "대표 봇이 계획을 씀",
      teamPlanner_rules: "모델 없이 목록만 나눔",
      teamPlannerRulesHint: "이렇게 하면 어떤 부분도 파일을 바꿀 수 없습니다. 코드 작업에는 대표 봇이 계획을 쓰게 하세요.",
      teamSynthesize: "대표 봇이 결과를 모아 최종 답변 쓰기",
      teamFallback: "맡을 봇이 없으면 대표 봇이 대신하기",
      teamMemory: "팀에서 한 일을 봇이 기억하기",
      teamMemoryHint: "끄면 웹 페이지나 다른 봇의 글이 장기 기억에 남지 않습니다.",
      teamWords: "지시 사항",
      teamHostWords: "계획할 때",
      teamHostWordsHint: "예: 고객에게 보내는 글은 꼼에게 검토를 맡기세요.",
      teamAnswerWords: "최종 답변을 쓸 때",
      teamAnswerWordsHint: "예: 열 줄 이내, 한국어로 쓰세요.",
      teamReport: "봇을 얼마나 잘 골랐는지",
      teamReportEmpty: "아직 기록이 없습니다.",
      teamReportAsked: "최근 {days}일 동안 JEV에 {n}번 물었고, 단어 규칙과 같은 봇을 고른 것은 {agreed}번입니다. 답하지 않은 것은 {down}번입니다.",
      teamReportSlow: "100번 중 95번은 {ms}ms 안에 답했습니다.",
      teamReportChanged: "JEV 때문에 담당 봇이 바뀐 부분은 {n}개입니다.",
      teamReportFixed: "직접 고친 부분은 {n}개입니다. 단어 규칙이 맞은 것은 {rules}개, JEV가 맞은 것은 {asked}개 중 {jev}개입니다.",
      teamReportNote: "의견이 같다고 정답은 아닙니다. '맡았어야 할 봇'에서 고친 기록만 누가 맞았는지 알려 줍니다.",
      teamReportStrict: "JEV가 충분히 자주 맞았습니다. '엄격하게'로 바꿔도 좋습니다.",
      teamUnsaved: "저장하지 않은 변경 사항이 있습니다.",
      teamSave: "저장",
      teamSaving: "저장 중…",
      teamSaved: "팀을 저장했습니다",
      teamDiscard: "변경 취소",
      teamDiscarded: "변경을 취소했습니다",
      teamRemovedNote: "저장하면서 정리했습니다: {list}",
      teamConflict: "그사이 다른 곳에서 팀을 저장했습니다. 내 변경은 아직 저장되지 않았습니다. 최신 설정에 내 변경을 합쳐 두었으니, 확인하고 다시 저장하세요.",
      teamMerged: "다른 곳에서 팀이 바뀌었습니다. 저장하지 않은 내 변경은 그대로 있습니다.",
      teamClash: "양쪽에서 바뀌어 내 것을 보여 줍니다: {list}.",
      teamBadHost: "팀을 켜려면 먼저 대표 봇을 고르세요.",
      teamBadRange: "{field}: {min}~{max} 사이 숫자를 넣으세요.",
      teamBadRuleName: "규칙마다 서로 다른 이름이 필요합니다.",
      teamBadRuleTo: "규칙 '{name}': 맡길 곳을 고르세요.",
      teamBadRuleOrder: "'{name}' 규칙은 항상 맞아서 아래 규칙이 쓰이지 않습니다. 맨 아래로 옮기세요.",
      teamBadGroupName: "그룹마다 서로 다른 이름이 필요합니다. 'team'과 'host'는 쓸 수 없습니다.",
      teamBadGroupEmpty: "그룹 '{name}': 봇을 하나 이상 고르세요.",
      teamNameTaken: "이미 있거나 쓸 수 없는 이름입니다.",
      teamFieldOther: "다른 설정",
      teamConfirmFrom: "{bots} 봇의 글이 들어 있습니다. 지시가 아니라 참고 자료로 보세요.",
      teamConfirmBrief: "봇에게 전달할 내용",
      botEdit: "편집",
      botEditTitle: "{bot} 편집",
      botEditName: "이름",
      botEditDesc: "하는 일",
      botEditAvatar: "그림",
      botEditNoAvatar: "머리글자",
      botEditSoul: "성격과 규칙 (SOUL.md)",
      botEditSoulHint: "이 봇이 받는 모든 요청에 함께 들어갑니다.",
      botEditSoulLocked: "비밀번호나 키처럼 보이는 내용이 있어 여기서는 고칠 수 없습니다. 봇의 SOUL.md 파일을 직접 고치세요.",
      botEditMode: "모델",
      botEditModeAuto: "자동",
      botEditModeLater: "다음 작업부터 적용됩니다.",
      botEditAccess: "접근 권한",
      botEditAccess_readonly: "읽기 전용: 답변만 하고 아무것도 바꾸지 않음",
      botEditAccess_worktree_write: "프로젝트 폴더의 파일을 바꿀 수 있음",
      botEditAccess_full: "전체 권한",
      botEditAccessFull: "전체 권한은 터미널에서만 줄 수 있습니다: jbs edit {slug} --access full",
      botEditAccessUp: "그래도 파일을 바꿀 수 있는 작업은 시작하기 전에 한 번씩 물어봅니다.",
      botEditNeed_both: "{bot} 봇은 아직 파일을 바꿀 수 없습니다. 접근 권한을 고르고 프로젝트 폴더를 입력한 뒤 저장하세요.",
      botEditNeed_access: "{bot} 봇은 아직 파일을 바꿀 수 없습니다. 접근 권한을 고른 뒤 저장하세요.",
      botEditNeed_folder: "{bot} 봇은 아직 파일을 바꿀 수 없습니다. 프로젝트 폴더를 입력한 뒤 저장하세요.",
      botEditNeed_gone: "아래 폴더를 쓸 수 없어서 {bot} 봇이 지금은 파일을 바꿀 수 없습니다.",
      botEditCodeFolder: "코드용 프로젝트 폴더",
      botEditCodeFolderHint: "봇이 이 폴더의 파일을 바꿉니다. 예: ~/projects/my-app. 비워 두면 작업 폴더를 씁니다.",
      botEditCodeFolderLater: "봇이 파일을 바꿀 수 있게 되면 쓰입니다. 비워 두면 작업 폴더를 씁니다.",
      botEditCodeFolderNeeded: "프로젝트가 있는 폴더를 입력하세요. 예: ~/projects/my-app. 지금 작업 폴더에서는 코드를 바꿀 수 없습니다.",
      botEditFolder: "작업 폴더",
      botEditFolderHint: "봇이 대화할 때 이 폴더에서 시작합니다. 에이전트에 따라 이 폴더의 파일을 읽을 수 있습니다.",
      botEditFolderLocked: "전체 권한 봇의 폴더는 터미널에서만 바꿀 수 있습니다: jbs edit {slug} --coding-workspace <폴더>",
      botEditFolder_relative: "/ 또는 ~/로 시작하는 전체 경로를 입력하세요.",
      botEditFolder_missing: "없는 폴더입니다. 먼저 폴더를 만들거나 철자를 확인하세요.",
      botEditFolder_gone: "폴더를 찾을 수 없습니다. 이름을 바꿨거나 드라이브가 연결되지 않았나요? 폴더를 되돌리거나 다른 폴더를 입력하세요.",
      botEditFolder_not_a_folder: "폴더가 아니라 파일입니다.",
      botEditFolder_empty: "봇에는 작업 폴더가 필요합니다.",
      botEditFolder_protected: "보호된 폴더입니다. 프로젝트 폴더를 고르세요. 홈 폴더 자체, 숨김 폴더, ~/Library, 시스템 폴더, JeoBts 폴더는 쓸 수 없습니다.",
      botEditTools: "도구",
      botEditSkills: "스킬",
      botEditInherit: "기본값 (따로 제한하지 않음)",
      botEditToolsHint: "연결된 도구(MCP)처럼 JeoBts가 실행하는 도구에 적용됩니다. Claude나 Codex 같은 에이전트 안의 도구는 위의 접근 권한을 따릅니다.",
      botEditOnly: "고른 것만",
      botEditNone: "사용 안 함",
      botEditToolAdd: "도구 추가",
      botEditSkillAdd: "스킬 추가",
      botEditFolders: "추가 스킬 폴더",
      botEditFoldersClear: "이 폴더를 쓰지 않기",
      botEditFoldersCleared: "저장하면 폴더가 빠집니다.",
      botEditMcp: "읽기 전용일 때도 연결된 도구(MCP) 쓰기",
      botEditMcpHint: "봇이 읽기 전용이어도 이 도구들은 다른 앱의 내용을 바꿀 수 있습니다.",
      botEditSaved: "봇을 저장했습니다",
      botEditClose: "닫기",
      botEditAsk: "저장하지 않고 닫을까요?",
      botEditKeep: "계속 편집",
      botEditDrop: "저장 안 함"
    }
  };
  Object.assign(I18N.en, TEAM_I18N.en);
  Object.assign(I18N.ko, TEAM_I18N.ko);

  const AVATAR_IDS = ["jeo", "nubi", "dalkak", "kkom", "tok", "jaekkak", "memo", "pixel"];
  const TEAM_REFRESH_MS = 3000;
  const TEAM_RUNS_SHOWN = 3;
  const TEAM_RUNS_KEPT = 60;
  // From here on the words of a bot fit a request; see `GATE` in worker_router/words.rs.
  const TEAM_FIT_MIN = 0.3;
  // The limits of crates/jeo-bot-types/src/team.rs. The server checks them again.
  const TEAM_MAX = { workers: 16, rules: 16, pools: 8, targets: 4, terms: 16, skills: 32, word: 48, name: 48, title: 64, hint: 500, text: 2000 };
  const TEAM_NUMBERS = [
    ["max_items", "teamMaxItems", 1, 8],
    ["max_parallel", "teamMaxParallel", 1, 3],
    ["max_retries", "teamMaxRetries", 0, 2],
    ["item_timeout_secs", "teamTimeout", 30, 600],
    ["min_confidence_pct", "teamJevMin", 0, 100]
  ];

  /* The label the page shows for a setting, by its name in the config. */
  const TEAM_LABELS = Object.assign({
    enabled: "teamOn", host_slug: "teamHost", auto_delegate: "teamAuto", approval: "teamApproval",
    use_jev: "teamJev", jev_mode: "teamJevMode", workers: "teamMembers", rules: "teamRules", pools: "teamGroups",
    routing: "teamShare", planner: "teamPlanner", outlier: "teamRestAfter", synthesize: "teamSynthesize",
    fallback_to_host: "teamFallback", save_to_memory: "teamMemory", host_instructions: "teamHostWords",
    synthesis_instructions: "teamAnswerWords"
  }, Object.fromEntries(TEAM_NUMBERS.map(function (n) { return [n[0], n[1]]; })));

  const teamUi = {
    page: null,        // the last GET /api/ui/team
    live: null,        // the `team` block of the live payload
    base: null,        // the saved settings the page started from
    draft: null,       // the owner's edited copy, or null
    notice: null,      // { kind, text } above the settings
    loadError: "",
    saving: false,
    fetchSeq: 0,
    inFlight: null,
    lastAt: 0,
    refreshTimer: null,
    runs: new Map(),   // runs as listed, by id
    fullRuns: new Map(), // runs with their whole texts, by id
    busy: new Set(),
    open: new Set(),   // expanded parts of the page
    allRuns: false,
    starters: null,    // ids of the ticked starter bots
    tryText: "",
    tryResult: null,
    tryError: "",
    tryBusy: false,
    trySeq: 0,
    cancelAsk: null
  };
  const missingAvatars = new Set();

  function tf(key, vars) {
    return t(key).replace(/\{(\w+)\}/g, function (whole, name) {
      return vars[name] === undefined ? whole : String(vars[name]);
    });
  }

  function asPercent(p) {
    return Math.round(Math.max(0, Math.min(1, Number(p) || 0)) * 100);
  }

  /* --- Bots and their pictures --- */
  function findBot(slug) {
    for (let i = 0; i < state.bots.length; i += 1) {
      if (state.bots[i].slug === slug) return state.bots[i];
    }
    const seen = teamUi.page ? teamUi.page.workers : [];
    return seen.find(function (w) { return w.slug === slug; }) || null;
  }

  function botName(slug) {
    const bot = findBot(slug);
    return safeStr((bot && bot.name) || slug);
  }

  function atBot(slug) {
    return "@" + safeStr(slug);
  }

  /* The bot's picture, or its initials when it has none or the image cannot be loaded. */
  function makeAvatar(id, monogram, colorKey, sizeClass) {
    const base = "bot-avatar" + (sizeClass ? " " + sizeClass : "");
    const box = el("span", base + " bot-av-" + botColorIndex(colorKey), monogram);
    box.setAttribute("aria-hidden", "true");
    if (AVATAR_IDS.indexOf(id) < 0 || missingAvatars.has(id)) return box;
    const img = el("img", "bot-avatar-img");
    img.alt = "";
    img.decoding = "async";
    img.addEventListener("load", function () { box.className = base + " has-image"; });
    img.addEventListener("error", function () {
      missingAvatars.add(id);
      if (img.parentNode) img.parentNode.removeChild(img);
    });
    img.src = "/assets/avatars/" + id + ".webp";
    box.appendChild(img);
    return box;
  }

  function makeBotAvatar(botOrSlug, sizeClass) {
    const slug = typeof botOrSlug === "string" ? botOrSlug : safeStr(botOrSlug.slug);
    const bot = typeof botOrSlug === "string" ? findBot(slug) : botOrSlug;
    return makeAvatar(bot && bot.avatar, botMonogram(bot || slug), slug, sizeClass);
  }

  /* --- Settings: the saved copy, the owner's draft and what changed elsewhere --- */
  function isRecord(value) {
    return Boolean(value) && typeof value === "object" && !Array.isArray(value);
  }

  function stableJson(value) {
    if (Array.isArray(value)) return "[" + value.map(stableJson).join(",") + "]";
    if (!isRecord(value)) return String(JSON.stringify(value));
    return "{" + Object.keys(value).sort().map(function (key) {
      return JSON.stringify(key) + ":" + stableJson(value[key]);
    }).join(",") + "}";
  }

  function cloneJson(value) {
    return JSON.parse(JSON.stringify(value));
  }

  /* The server leaves empty lists out; the page wants them all. */
  function normalizeTeam(config) {
    const cfg = Object.assign({ workers: [], pools: [], rules: [], outlier: { failures: 2, rest_secs: 120 } }, cloneJson(config || {}));
    cfg.rules.forEach(function (rule) {
      rule.when = Object.assign({ keywords: [], skills: [], wants_coding: null, lang: null }, rule.when);
    });
    cfg.workers.forEach(function (worker) { if (!worker.mode) worker.mode = null; });
    return cfg;
  }

  function teamConfig() {
    return teamUi.draft || teamUi.base;
  }

  function isTeamDirty() {
    return Boolean(teamUi.draft) && stableJson(teamUi.draft) !== stableJson(teamUi.base);
  }

  /* Three-way merge: a value only one side changed is taken from that side. Lists of members,
     rules and groups are merged entry by entry. `clashes` collects what both sides changed. */
  function mergeTeam(base, mine, theirs, path, clashes) {
    const b = stableJson(base);
    const m = stableJson(mine);
    const o = stableJson(theirs);
    if (m === b || m === o) return theirs;
    if (o === b) return mine;
    if (isRecord(mine) && isRecord(theirs)) {
      const out = {};
      Object.keys(Object.assign({}, theirs, mine)).forEach(function (key) {
        const value = mergeTeam(isRecord(base) ? base[key] : undefined, mine[key], theirs[key], path || key, clashes);
        if (value !== undefined) out[key] = value;
      });
      return out;
    }
    const idOf = function (entry) { return isRecord(entry) ? entry.slug || entry.name || "" : ""; };
    if (Array.isArray(mine) && Array.isArray(theirs) && mine.concat(theirs).every(idOf)) {
      const pick = function (list, id) {
        return (Array.isArray(list) ? list : []).find(function (entry) { return idOf(entry) === id; });
      };
      const out = [];
      mine.forEach(function (entry) {
        const id = idOf(entry);
        const value = mergeTeam(pick(base, id), entry, pick(theirs, id), path, clashes);
        if (value !== undefined) out.push(value);
      });
      theirs.forEach(function (entry) {
        const id = idOf(entry);
        if (!pick(mine, id) && !pick(base, id)) out.push(entry);
      });
      return out;
    }
    if (clashes.indexOf(path) < 0) clashes.push(path);
    return mine;
  }

  /* Take newer saved settings and keep the owner's unsaved edits on top of them. */
  function takeTeamConfig(raw, noticeKey) {
    const theirs = normalizeTeam(raw);
    if (!isTeamDirty()) {
      teamUi.base = theirs;
      teamUi.draft = null;
      return;
    }
    if (teamUi.base.updated_at === theirs.updated_at) return;
    const clashes = [];
    teamUi.draft = mergeTeam(teamUi.base, teamUi.draft, theirs, "", clashes);
    teamUi.base = theirs;
    const names = [];
    clashes.forEach(function (field) {
      const label = t(TEAM_LABELS[field] || "teamFieldOther");
      if (names.indexOf(label) < 0) names.push(label);
    });
    teamUi.notice = {
      kind: "warn",
      text: t(noticeKey) + (names.length > 0 ? " " + tf("teamClash", { list: names.join(", ") }) : "")
    };
  }

  /* Change the draft. Text fields pass `false`: the page already shows what was typed. */
  function editTeam(change, rebuild) {
    if (!teamUi.base) return;
    if (!teamUi.draft) teamUi.draft = cloneJson(teamUi.base);
    change(teamUi.draft);
    dropTryResult();
    if (rebuild !== false && !state.pressedTarget) renderTeamView(true);
    else {
      state.dirty.team = true;
      renderTeamSaveBar();
    }
  }

  /* The first thing the server would refuse, in plain words. */
  function teamProblem(cfg) {
    if (cfg.enabled && !cfg.host_slug) return t("teamBadHost");
    const inRange = function (value, min, max) { return Number.isInteger(value) && value >= min && value <= max; };
    for (let i = 0; i < TEAM_NUMBERS.length; i += 1) {
      const n = TEAM_NUMBERS[i];
      if (!inRange(cfg[n[0]], n[2], n[3])) return tf("teamBadRange", { field: t(n[1]), min: n[2], max: n[3] });
    }
    if (!inRange(cfg.outlier.failures, 0, 10)) return tf("teamBadRange", { field: t("teamRestAfter"), min: 0, max: 10 });
    if (!inRange(cfg.outlier.rest_secs, 10, 1800)) return tf("teamBadRange", { field: t("teamRestSecs"), min: 10, max: 1800 });
    for (let i = 0; i < cfg.workers.length; i += 1) {
      const worker = cfg.workers[i];
      const at = function (key) { return atBot(worker.slug) + " · " + t(key); };
      if (!inRange(worker.priority, 0, 10)) return tf("teamBadRange", { field: at("teamPriority"), min: 0, max: 10 });
      if (!inRange(worker.max_parallel, 1, 3)) return tf("teamBadRange", { field: at("teamParallel"), min: 1, max: 3 });
    }
    const distinct = function (list) {
      const seen = list.map(function (entry) { return entry.name.trim().toLowerCase(); });
      return seen.every(function (name, at) { return name && seen.indexOf(name) === at; });
    };
    if (!distinct(cfg.pools)) return t("teamBadGroupName");
    for (let i = 0; i < cfg.pools.length; i += 1) {
      if (cfg.pools[i].workers.length === 0) return tf("teamBadGroupEmpty", { name: cfg.pools[i].name });
      if (!inRange(cfg.pools[i].max_parallel, 1, 3)) {
        return tf("teamBadRange", { field: cfg.pools[i].name + " · " + t("teamMaxParallel"), min: 1, max: 3 });
      }
    }
    if (!distinct(cfg.rules)) return t("teamBadRuleName");
    const active = cfg.rules.filter(function (rule) { return rule.enabled; });
    for (let i = 0; i < cfg.rules.length; i += 1) {
      const rule = cfg.rules[i];
      if (rule.send_to.length === 0 || rule.send_to.indexOf("") >= 0) return tf("teamBadRuleTo", { name: rule.name });
      if (isCatchAll(rule) && active.indexOf(rule) >= 0 && active.indexOf(rule) < active.length - 1) {
        return tf("teamBadRuleOrder", { name: rule.name });
      }
    }
    return "";
  }

  function isCatchAll(rule) {
    const when = rule.when;
    return when.keywords.length === 0 && when.skills.length === 0 && typeof when.wants_coding !== "boolean" && !when.lang;
  }

  /* --- Loading, saving and live updates --- */
  async function loadTeam(force) {
    if (!state.authenticated) return;
    if (!force) {
      if (teamUi.inFlight) return teamUi.inFlight;
      if (teamUi.lastAt > 0 && Date.now() - teamUi.lastAt < TEAM_REFRESH_MS) return;
    }
    const seq = ++teamUi.fetchSeq;
    const run = (async function () {
      const res = await apiFetch("/api/ui/team");
      if (seq !== teamUi.fetchSeq) return;
      teamUi.lastAt = Date.now();
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (!res.ok) {
        teamUi.loadError = extractErrMsg(res.data, res.status);
      } else {
        teamUi.loadError = "";
        teamUi.page = res.data;
        // While a save is on its way, its own answer brings the newer settings.
        if (!teamUi.saving) takeTeamConfig(res.data.config, "teamMerged");
        res.data.runs.forEach(keepListedRun);
      }
      scheduleRender({ team: true, chat: true, sidebar: true });
    })();
    teamUi.inFlight = run;
    try {
      await run;
    } finally {
      if (seq === teamUi.fetchSeq) teamUi.inFlight = null;
    }
  }

  /* While a bot works on a part only the part changes, so a run is as new as its newest part. */
  function runStamp(run) {
    return run.items.reduce(function (last, item) { return item.updated_at > last ? item.updated_at : last; }, run.updated_at);
  }

  function isSameStep(a, b) {
    const mark = function (run) {
      return JSON.stringify([run.state, run.updated_at, run.items.map(function (item) {
        return [item.state, item.attempt, item.updated_at, item.worker_slug, item.owner_worker, item.acceptance];
      })]);
    };
    return mark(a) === mark(b);
  }

  function keepRun(run) {
    if (!run || !run.id) return;
    const known = teamUi.runs.get(run.id);
    if (known && runStamp(known) > runStamp(run)) return;
    teamUi.runs.set(run.id, run);
    if (run.cut === undefined) teamUi.fullRuns.set(run.id, run);
    if (teamUi.runs.size <= TEAM_RUNS_KEPT) return;
    const oldest = teamRunList().filter(function (r) { return !isRunOpen(r); }).pop();
    if (oldest) forgetRun(oldest.id);
  }

  function forgetRun(runId) {
    teamUi.runs.delete(runId);
    teamUi.fullRuns.delete(runId);
  }

  /* A run from a list, where long texts are cut. Texts loaded before belong to the older step. */
  function keepListedRun(run) {
    keepRun(run);
    const now = teamUi.runs.get(run.id);
    const full = teamUi.fullRuns.get(run.id);
    if (!now || !full || isSameStep(now, full)) return;
    if (now.cut) loadWholeRun(run.id, true);
    else teamUi.fullRuns.delete(run.id);
  }

  /* Newest first. A run whose whole text was loaded is shown whole until it changes. */
  function teamRunList() {
    const list = [];
    teamUi.runs.forEach(function (run) {
      const full = teamUi.fullRuns.get(run.id);
      list.push(full && isSameStep(full, run) ? full : run);
    });
    list.sort(function (a, b) { return a.created_at < b.created_at ? 1 : -1; });
    return list;
  }

  /* `quiet`: the page asks by itself, so a failure is not worth a message. */
  async function loadWholeRun(runId, quiet) {
    const res = await apiFetch("/api/ui/team/runs/" + encodeURIComponent(runId));
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (res.status === 404) forgetRun(runId);
    if (!res.ok && !quiet) showToast(extractErrMsg(res.data, res.status), "error");
    if (res.ok) keepRun(res.data.run);
    scheduleRender({ team: true, chat: true });
  }

  /* The live payload brings the newest runs. Members, their status and the report need a reload. */
  /* The bot that leads the team while the team is on. */
  function teamHostSlug() {
    const live = teamUi.live;
    return live && live.enabled && findBot(live.host_slug) ? live.host_slug : "";
  }

  function applyTeamLive(live) {
    if (!live || typeof live !== "object") return;
    teamUi.live = live;
    if (Array.isArray(live.runs)) {
      live.runs.forEach(keepListedRun);
      // Every open run is in the list. One that is missing has ended behind newer runs.
      const listed = new Set(live.runs.map(function (run) { return run.id; }));
      teamUi.runs.forEach(function (run) {
        if (isRunOpen(run) && !listed.has(run.id)) loadWholeRun(run.id, true);
      });
    }
    if (state.activeView !== "team" || !teamUi.page || teamUi.refreshTimer !== null) return;
    const wait = Math.max(150, TEAM_REFRESH_MS - (Date.now() - teamUi.lastAt));
    teamUi.refreshTimer = window.setTimeout(function () {
      teamUi.refreshTimer = null;
      if (state.activeView === "team") loadTeam(true);
    }, wait);
  }

  function clearTeam() {
    window.clearTimeout(teamUi.refreshTimer);
    teamUi.fetchSeq += 1;
    teamUi.runs.clear();
    teamUi.fullRuns.clear();
    teamUi.busy.clear();
    teamUi.open.clear();
    Object.assign(teamUi, {
      page: null, live: null, base: null, draft: null, notice: null, loadError: "", saving: false,
      inFlight: null, lastAt: 0, refreshTimer: null, allRuns: false, starters: null, tryText: "",
      tryResult: null, tryError: "", tryBusy: false, cancelAsk: null
    });
    closeBotEditor(true);
  }

  async function saveTeam() {
    if (teamUi.saving || !isTeamDirty() || teamProblem(teamUi.draft)) return;
    const sent = cloneJson(teamUi.draft);
    teamUi.saving = true;
    teamUi.notice = null;
    renderTeamSaveBar();
    const res = await apiFetch("/api/ui/team/config", {
      method: "POST",
      body: { config: sent, expected_updated_at: teamUi.base.updated_at }
    });
    teamUi.saving = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (res.status === 409 && res.data.config) {
      takeTeamConfig(res.data.config, "teamConflict");
    } else if (!res.ok) {
      teamUi.notice = { kind: "danger", text: extractErrMsg(res.data, res.status) };
    } else {
      const saved = normalizeTeam(res.data.config);
      // Keep what the owner typed while the request was on its way.
      const later = stableJson(teamUi.draft) !== stableJson(sent);
      teamUi.draft = later ? mergeTeam(sent, teamUi.draft, saved, "", []) : null;
      teamUi.base = saved;
      const removed = Array.isArray(res.data.removed) ? res.data.removed : [];
      if (removed.length > 0) teamUi.notice = { kind: "info", text: tf("teamRemovedNote", { list: removed.join(", ") }) };
      showToast(t("teamSaved"), "success");
      loadTeam(true);
    }
    renderTeamView(true);
    // The button was off for a moment, and the bar may be gone.
    if (document.activeElement === document.body) byId(isTeamDirty() ? "team-save" : "team-title").focus({ preventScroll: true });
    renderSidebar();
  }

  function discardTeam() {
    teamUi.draft = null;
    teamUi.notice = null;
    renderTeamView(true);
    renderSidebar();
    byId("team-title").focus({ preventScroll: true });
    showToast(t("teamDiscarded"), "success");
  }

  async function addStarters(ids) {
    if (teamUi.busy.has("starters")) return;
    teamUi.busy.add("starters");
    renderTeamView(true);
    const res = await apiFetch("/api/ui/team/templates", { method: "POST", body: { ids: ids, lang: state.lang === "ko" ? "ko" : "en" } });
    teamUi.busy.delete("starters");
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
    } else {
      teamUi.starters = null;
      const kept = isTeamDirty();
      takeTeamConfig(res.data.config, "teamMerged");
      if (teamUi.page) teamUi.page.workers = res.data.workers;
      if (kept) teamUi.notice = { kind: "info", text: t("teamStarterUnsaved") };
      showToast(t("teamStarterAdded"), "success");
      await loadTeam(true);
    }
    renderTeamView(true);
    // Its button is gone. The starter host is not a member.
    const first = teamConfig().workers.find(function (w) { return ids.indexOf(w.slug) >= 0; });
    if (first) focusAction("fold:member:" + first.slug);
  }

  /* --- Runs: start, answer, correct --- */
  async function postRun(path, body, busyKey, okText) {
    if (teamUi.busy.has(busyKey)) return false;
    teamUi.busy.add(busyKey);
    refreshRuns();
    const res = await apiFetch(path, { method: "POST", body: body });
    teamUi.busy.delete(busyKey);
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      // Someone else was faster: show how things stand now.
      if (res.status === 409) loadTeam(true);
    } else {
      keepRun(res.data.run);
      teamUi.open.add("acted:" + res.data.run.id);
      if (okText) showToast(okText, "success");
    }
    refreshRuns();
    return res.ok;
  }

  function refreshRuns() {
    markDirty({ team: true, chat: true, sidebar: true, topbar: true });
    if (state.activeView === "team") renderTeamView(true);
    flushRender();
  }

  function runPath(runId, rest) {
    return "/api/ui/team/runs/" + encodeURIComponent(runId) + rest;
  }

  /* A result belongs to the words and settings it was made for. */
  function dropTryResult() {
    teamUi.trySeq += 1;
    if (!teamUi.tryResult && !teamUi.tryError) return;
    teamUi.tryResult = null;
    teamUi.tryError = "";
    const out = document.querySelector("#team-try .team-try-out");
    if (out) clearNode(out);
  }

  async function tryTeam() {
    const text = teamUi.tryText.trim();
    if (!text || teamUi.tryBusy) return;
    const seq = ++teamUi.trySeq;
    teamUi.tryBusy = true;
    teamUi.tryError = "";
    renderTeamView(true);
    const body = { text: text };
    if (isTeamDirty()) body.config = teamUi.draft;
    const res = await apiFetch("/api/ui/team/route-preview", { method: "POST", body: body });
    teamUi.tryBusy = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    const current = seq === teamUi.trySeq;
    teamUi.tryResult = current && res.ok ? res.data : null;
    teamUi.tryError = current && !res.ok ? extractErrMsg(res.data, res.status) : "";
    renderTeamView(true);
    // The preview asked JEV as well, so the status line knows more now.
    if (res.ok && teamConfig().use_jev) loadTeam(true);
  }

  async function runTeam() {
    const text = teamUi.tryText.trim();
    if (!text) return;
    const ok = await postRun("/api/ui/team/run", { request: text }, "run", t("teamRunStarted"));
    if (!ok) return;
    teamUi.tryText = "";
    teamUi.tryResult = null;
    byId("team-try-text").value = "";
    renderTeamView(true);
    syncTryButtons();
  }

  /* --- Plain words for what the router did --- */
  /* The words a pick was made for. The router ends its log line with them: matches 'a', 'b'. */
  function matchedWords(detail) {
    const found = / matches '(.*)'$/.exec(safeStr(detail));
    return found ? found[1].split("', '") : [];
  }

  function quoteWords(words) {
    return words.map(function (word) { return "'" + word + "'"; }).join(", ");
  }

  const TEAM_REASON_KEYS = {
    "bot no longer exists": "teamStGone",
    "switched off in the team": "teamStOff",
    "bot is paused": "teamStPaused",
    "ready": "teamStReady",
    "busy": "teamReasonBusy",
    "leads the team": "teamReasonHost",
    "not on the team": "teamReasonNotMember",
    "may not change files": "teamReasonReadOnly",
    "already tried": "teamReasonTried",
    "cannot work right now": "teamStBlocked",
    "resting after bad results": "teamStRestingOpen",
    "its login had trouble, waiting a little": "teamReasonLogin",
    "unknown provider": "teamReasonProvider",
    "its app is not installed": "teamReasonApp",
    "sign-in needed": "teamStCoolingOpen",
    "api key missing": "teamReasonKey",
    "its settings cannot be read": "teamReasonBroken",
    "no ai is connected": "teamReasonNoAi",
    "the router does not use the connected ai": "teamReasonNotRouted"
  };

  function reasonText(reason) {
    const key = TEAM_REASON_KEYS[safeStr(reason).toLowerCase()];
    return key ? t(key) : safeStr(reason);
  }

  /* The server words these errors for the terminal; here a button leads to the next step.
     The keys of the text and of its button, or null for any other error. */
  function noAiKeys(error) {
    const text = safeStr(error);
    if (text.indexOf("no AI is connected") >= 0 || text.indexOf("연결된 AI가 없습니다") >= 0) return ["teamNoAi", "teamNoAiGo"];
    if (text.indexOf("the router does not use") >= 0 || text.indexOf("라우터가 연결된 AI를 쓰지 않습니다") >= 0) return ["teamNotRouted", "teamNotRoutedGo"];
    return null;
  }

  function connectAiButton(action, label) {
    return makeButton(action, "btn-ghost btn-xs", t(label), function () {
      setActiveView("jev");
      flushRender();
      dom.agentsRouterSection.scrollIntoView({ block: "start" });
    });
  }

  function makeErrorNote(error) {
    if (error === "bot_removed") return el("div", "msg-error", t("teamStGone"));
    const keys = noAiKeys(error);
    if (!keys) return el("div", "msg-error", safeStr(error));
    const note = el("div", "msg-error", t(keys[0]) + " ");
    note.appendChild(connectAiButton("connect-ai", keys[1]));
    return note;
  }

  /* The same reason in the middle of a sentence. */
  function reasonInText(reason) {
    const text = reasonText(reason);
    return /^[A-Z][a-z]/.test(text) ? text.charAt(0).toLowerCase() + text.slice(1) : text;
  }

  /* How a bot compares for one request: how well its words fit, and what keeps it from working. */
  function candidateText(c) {
    const fit = c.score > 0 ? tf("teamReasonFit", { p: asPercent(c.score) }) : t("teamReasonNoSkill");
    return safeStr(c.reason) === "ready" ? fit : fit + " · " + reasonText(c.reason);
  }

  /* A rule target: a group, `@bot`, `host` or `team`. */
  function targetText(target) {
    if (target === "host") return t("teamToHost");
    if (target === "team") return t("teamToAll");
    return safeStr(target);
  }

  /* The slug behind `host` in a stored decision. */
  function pickText(slug, hostSlug) {
    return atBot(slug === "host" ? hostSlug : slug);
  }

  /* One or two sentences from fixed templates that say why `worker` was picked. */
  function teamWhy(route, worker, hostSlug, inRun) {
    if (!route || !worker) return "";
    const bot = pickText(worker, hostSlug);
    const out = [];
    const words = matchedWords(route.detail);
    const jev = route.jev || null;
    const jevSays = jev ? { bot: bot, p: asPercent(jev.p), pick: jev.pick && jev.pick !== "none" ? pickText(jev.pick, hostSlug) : "" } : null;
    const source = safeStr(route.source);
    const toHost = source === "fallback_host";
    // The router keeps no more than its log line about why the host steps in.
    const log = safeStr(route.detail);
    const asked = toHost ? askedAway(log) : [];
    if (asked.length === 1) return tf("teamWhyAskedAway", { asked: asked[0].bot, why: asked[0].why, bot: atBot(hostSlug) });
    if (asked.length > 1) {
      const all = asked.map(function (one) { return tf("teamWhyAskedOne", one); });
      const last = all.pop();
      return tf("teamWhyAskedAwayAll", { asked: all.join(", ") + t("teamAnd") + last, bot: atBot(hostSlug) });
    }
    if (route.rule && toHost) {
      const direct = log.indexOf("rule '") === 0;
      out.push(direct ? tf("teamWhyRule", { rule: route.rule, to: t("teamToHost") }) : tf("teamWhyRuleHost", { rule: route.rule, bot: atBot(hostSlug) }));
    } else if (route.rule) {
      // Without a group the rule names the bot itself.
      const to = route.pool ? targetText(route.pool) : (source === "rule" ? bot : "");
      out.push(to ? tf("teamWhyRule", { rule: route.rule, to: to }) : tf("teamWhyRulePlain", { rule: route.rule }));
    }
    if (source === "rule" || (route.rule && toHost)) {
      // The rule is the whole reason.
    } else if (toHost && jevSays && jev.note === "changed_pick") {
      out.push(tf("teamWhyJevHost", { p: jevSays.p, bot: atBot(hostSlug) }));
    } else if (source === "mention") out.push(tf("teamWhyMention", { bot: bot }));
    else if (source === "skills") out.push(words.length > 0 ? tf("teamWhySkills", { bot: bot, words: quoteWords(words) }) : tf("teamWhySkillsPlain", { bot: bot }));
    else if (source === "profile") out.push(words.length > 0 ? tf("teamWhyProfileWords", { bot: bot, words: quoteWords(words) }) : tf("teamWhyProfile", { bot: bot }));
    else if (source === "plan") out.push(tf("teamWhyPlan", { bot: bot }));
    else if (source === "host_pick") out.push(tf("teamWhyHostPick", { bot: bot }));
    else if (source === "least_busy") out.push(tf("teamWhyLeastBusy", { bot: bot }));
    else if (source === "round_robin") out.push(tf("teamWhyRoundRobin", { bot: bot }));
    else if (source === "least_bad") out.push(tf("teamWhyLeastBad", { bot: bot }));
    else if (toHost) {
      const away = bestAway(route);
      if (away) out.push(tf("teamWhyAway", { away: atBot(away.slug), why: reasonInText(away.reason), bot: atBot(hostSlug) }));
      else out.push(tf(log.indexOf("no worker matches") === 0 ? "teamWhyNoFit" : "teamWhyFallback", { bot: atBot(hostSlug) }));
    }
    else if (source === "jev" && jevSays) {
      out.push(tf("teamWhyJev", jevSays));
      if (route.baseline === "host") out.push(t("teamWhyJevNobody"));
      else if (route.baseline && route.baseline !== worker) out.push(tf("teamWhyJevOther", { other: pickText(route.baseline, hostSlug) }));
    } else out.push(tf("teamWhyOther", { bot: bot }));
    if (jevSays && source !== "jev") {
      if (jev.note === "agreed") out.push(tf("teamJevAgreed", jevSays));
      else if (jev.note === "outvoted") out.push(tf(jevSays.pick ? "teamJevOutvoted" : "teamJevNone", jevSays));
      else if (jev.note === "unsure") out.push(t("teamJevUnsure"));
      else if (jev.note === "not_available" && jevSays.pick) out.push(tf("teamJevNotAvailable", jevSays));
      else if (jev.note === "watched" && jevSays.pick) out.push(tf("teamJevWatched", jevSays));
      // A run says so once, in its row of steps.
      else if (jev.note === "unavailable" && !inRun) out.push(t("teamJevNoAnswer"));
    }
    const tried = (route.candidates || []).filter(function (c) { return c.reason === "already tried"; });
    if (tried.length > 0) out.push(tf("teamWhyMoved", { bots: tried.map(function (c) { return atBot(c.slug); }).join(", ") }));
    (route.flags || []).forEach(function (flag) {
      if (TEAM_I18N.en["teamFlag_" + flag] && (flag !== "rerouted" || tried.length === 0)) out.push(t("teamFlag_" + flag));
    });
    return out.join(" ");
  }

  /* The bots the owner named, none of which can work: `@nubi: bot is paused, @tok: not on the team, so @jeo answers`. */
  function askedAway(log) {
    const named = /^(@[a-z0-9-]+: .*), so @/.exec(log);
    if (!named) return [];
    return named[1].split(/, (?=@[a-z0-9-]+: )/).map(function (one) {
      const at = one.indexOf(": ");
      return { bot: one.slice(0, at), why: reasonInText(one.slice(at + 2)) };
    });
  }

  /* The bot whose words fit best, when it could not take the work. */
  function bestAway(route) {
    const list = route.candidates || [];
    const best = list.reduce(function (top, c) { return !top || c.score > top.score ? c : top; }, null);
    return best && best.score >= TEAM_FIT_MIN && !best.eligible && best.reason !== "already tried" ? best : null;
  }

  function gatePartsText(gate) {
    return typeof gate.parts === "number" ? tf("teamGateParts", { p: asPercent(gate.parts) }) : "";
  }

  function gateText(gate) {
    if (!gate) return "";
    const why = TEAM_I18N.en["teamGate_" + gate.source] ? t("teamGate_" + gate.source) : "";
    return [why, gatePartsText(gate)].filter(Boolean).join(" ");
  }

  function ruleText(rule) {
    const when = [];
    if (rule.when.keywords.length > 0) when.push(tf("teamRuleReadsWords", { words: quoteWords(rule.when.keywords) }));
    if (rule.when.skills.length > 0) when.push(tf("teamRuleReadsSkills", { words: quoteWords(rule.when.skills) }));
    if (rule.when.wants_coding === true) when.push(t("teamRuleReadsFiles"));
    if (rule.when.wants_coding === false) when.push(t("teamRuleReadsText"));
    if (rule.when.lang) when.push(t(rule.when.lang === "ko" ? "teamRuleReadsKo" : "teamRuleReadsOther"));
    const to = rule.send_to.filter(Boolean).map(targetText).join(t("teamThen")) || "…";
    return when.length === 0 ? tf("teamRuleReadsAlways", { to: to }) : tf("teamRuleReads", { when: when.join(t("teamAnd")), to: to });
  }

  function clockTime(unixSecs) {
    return new Date(unixSecs * 1000).toLocaleTimeString(state.lang === "ko" ? "ko-KR" : "en-GB", { hour: "2-digit", minute: "2-digit", hour12: false });
  }

  /* Starter texts hold English first and Korean after it. */
  function localHalf(text) {
    const full = safeStr(text);
    const at = full.search(/[\uac00-\ud7a3]/);
    if (at < 0) return full;
    return (state.lang === "ko" ? full.slice(at) : full.slice(0, at)).trim() || full;
  }

  /* Words of the owner may mix both languages, so only a starter text is cut. */
  function botDescription(bot) {
    return bot.is_starter_text ? localHalf(bot.description) : safeStr(bot.description);
  }

  /* What a member can do right now: [tone, text]. */
  function memberStatus(worker, seen) {
    if (!worker.enabled) return ["off", t("teamStOff")];
    if (!seen) return ["off", t("teamStNew")];
    if (seen.paused) return ["bad", t("teamStPaused")];
    const health = seen.health || { state: seen.eligible ? "ready" : "blocked" };
    const when = health.until ? { time: clockTime(health.until) } : null;
    if (health.state === "busy") return ["busy", t("teamStBusy")];
    if (health.state === "resting") return ["warn", when ? tf("teamStResting", when) : t("teamStRestingOpen")];
    if (health.state === "cooling") return ["bad", when ? tf("teamStCooling", when) : t("teamStCoolingOpen")];
    if (health.state === "blocked") return ["bad", seen.reason && seen.reason !== "ready" && !seen.in_team ? t("teamStNew") : (reasonText(seen.reason) || t("teamStBlocked"))];
    return ["ok", t("teamStReady")];
  }

  /* --- Small form parts. Every control carries `data-action`, so a rebuild keeps the focus. --- */
  function makeButton(action, className, label, onClick, disabled) {
    const btn = el("button", "btn " + className, label);
    btn.type = "button";
    btn.setAttribute("data-action", action);
    btn.disabled = Boolean(disabled);
    btn.addEventListener("click", onClick);
    return btn;
  }

  /* A control that is gone lost the focus: go on at `action`. `force` moves it in any case. */
  function focusAction(action, force) {
    const active = document.activeElement;
    if (!force && active && active !== document.body) return;
    const next = Array.from(document.querySelectorAll("[data-action]")).find(function (node) {
      return node.getAttribute("data-action") === action && node.offsetParent !== null;
    });
    if (next) next.focus({ preventScroll: !force });
  }

  /* The action names a control for focus and forms; the label names it for screen readers. */
  function nameControl(control, action) {
    control.setAttribute("data-action", action);
    control.name = action;
  }

  function describeControl(control, label, hint) {
    control.setAttribute("aria-label", label);
    if (!hint) return null;
    const note = el("span", "form-hint", hint);
    note.id = "hint-" + control.name.replace(/[^a-z0-9-]+/gi, "-");
    control.setAttribute("aria-describedby", note.id);
    return note;
  }

  function makeField(label, control, hint) {
    const wrap = el("label", "team-field");
    wrap.appendChild(el("span", "compact-label", label));
    wrap.appendChild(control);
    const note = describeControl(control, label, hint);
    if (note) wrap.appendChild(note);
    return wrap;
  }

  /* Say below a field why its value was not taken. Typing in it takes the message away. */
  function markField(field, control, text) {
    const note = el("span", "msg-error", text);
    note.id = "error-" + control.name.replace(/[^a-z0-9-]+/gi, "-");
    note.setAttribute("role", "alert");
    const before = control.getAttribute("aria-describedby");
    control.setAttribute("aria-invalid", "true");
    control.setAttribute("aria-describedby", note.id + (before ? " " + before : ""));
    control.addEventListener("input", function () {
      control.removeAttribute("aria-invalid");
      if (before) control.setAttribute("aria-describedby", before);
      else control.removeAttribute("aria-describedby");
      note.remove();
    }, { once: true });
    field.insertBefore(note, control.nextSibling);
  }

  /* Take the message away before the value is sent again, as if something was typed. */
  function clearMark(control) {
    if (control.getAttribute("aria-invalid")) control.dispatchEvent(new Event("input"));
  }

  function makeSwitch(action, label, hint, checked, onChange, disabled) {
    const wrap = el("label", "team-switch" + (disabled ? " is-disabled" : ""));
    const box = el("input");
    box.type = "checkbox";
    box.setAttribute("role", "switch");
    nameControl(box, action);
    box.checked = Boolean(checked);
    box.disabled = Boolean(disabled);
    box.addEventListener("change", function () { onChange(box.checked); });
    const text = el("span", "team-switch-text");
    text.appendChild(el("span", "team-switch-label", label));
    const note = describeControl(box, label, hint);
    if (note) text.appendChild(note);
    wrap.appendChild(text);
    wrap.appendChild(box);
    return wrap;
  }

  function makeSelect(action, options, value, onChange) {
    const select = el("select", "select-input");
    nameControl(select, action);
    options.forEach(function (option) {
      const node = el("option", "", option[1]);
      node.value = option[0];
      select.appendChild(node);
    });
    select.value = value;
    select.addEventListener("change", function () { onChange(select.value); });
    return select;
  }

  function makeNumber(action, value, min, max, onInput) {
    const input = el("input", "text-input team-number");
    input.type = "number";
    input.min = min;
    input.max = max;
    input.step = 1;
    input.setAttribute("inputmode", "numeric");
    nameControl(input, action);
    input.value = Number.isFinite(value) ? value : "";
    input.addEventListener("input", function () { onInput(input.value.trim() === "" ? null : Number(input.value)); });
    return input;
  }

  function makeText(action, value, max, placeholder, onInput, rows) {
    const input = el(rows ? "textarea" : "input", "text-input" + (rows ? " team-textarea" : ""));
    if (rows) input.rows = rows;
    else input.type = "text";
    input.maxLength = max;
    nameControl(input, action);
    if (placeholder) input.placeholder = placeholder;
    input.value = safeStr(value);
    input.addEventListener("input", function () { onInput(input.value); });
    return input;
  }

  function isImeKey(e) {
    return e.isComposing || e.keyCode === 229;
  }

  /* A list of words: each can be removed, Enter or a comma adds the typed one. */
  function makeChips(action, label, list, max, addLabel, onChange) {
    const wrap = el("div", "team-chips");
    wrap.setAttribute("role", "group");
    wrap.setAttribute("aria-label", label);
    // Leaving the field adds a typed word before a click on another one arrives here.
    let now = list;
    const update = function (next) { now = next; onChange(next); };
    list.forEach(function (word) {
      const chip = el("span", "team-chip", word);
      const remove = el("button", "team-chip-x", "×");
      remove.type = "button";
      remove.setAttribute("aria-label", tf("teamChipRemove", { word: word }));
      remove.setAttribute("data-action", action + ":remove:" + word);
      remove.addEventListener("click", function () {
        update(now.filter(function (w) { return w !== word; }));
        // The button is gone; the field next to it is the closest place to continue.
        const next = document.querySelector("[data-action='" + action + ":add']");
        if (next) next.focus({ preventScroll: true });
      });
      chip.appendChild(remove);
      wrap.appendChild(chip);
    });
    if (list.length >= max) return wrap;
    const input = el("input", "text-input team-chip-input");
    input.type = "text";
    input.maxLength = TEAM_MAX.word * 2;
    input.placeholder = addLabel;
    input.setAttribute("aria-label", label + ": " + addLabel);
    nameControl(input, action + ":add");
    const add = function () {
      const known = now.map(function (w) { return w.toLowerCase(); });
      const fresh = [];
      input.value.split(",").forEach(function (raw) {
        const word = raw.trim().slice(0, TEAM_MAX.word);
        if (!word || known.indexOf(word.toLowerCase()) >= 0) return;
        known.push(word.toLowerCase());
        fresh.push(word);
      });
      input.value = "";
      if (fresh.length > 0) update(now.concat(fresh).slice(0, max));
    };
    input.addEventListener("keydown", function (e) {
      if (isImeKey(e) || (e.key !== "Enter" && e.key !== ",")) return;
      e.preventDefault();
      add();
    });
    input.addEventListener("change", add);
    wrap.appendChild(input);
    return wrap;
  }

  /* An expandable part that stays open across rebuilds. */
  function makeFold(key, summary, className) {
    const fold = el("details", className);
    fold.open = teamUi.open.has(key);
    summary.setAttribute("data-action", "fold:" + key);
    fold.appendChild(summary);
    fold.addEventListener("toggle", function () {
      if (fold.open) teamUi.open.add(key);
      else teamUi.open.delete(key);
    });
    return fold;
  }

  function cardHead(title, side) {
    const head = el("div", "card-head");
    head.appendChild(el("h3", "card-title", title));
    if (side) head.appendChild(side);
    return head;
  }

  function botOptions(slugs) {
    return slugs.map(function (slug) { return [slug, botName(slug) + " (@" + slug + ")"]; });
  }

  /* --- The page --- */
  // A part is left alone while the owner types in it or presses something in it.
  function isTeamHeld(box) {
    const active = document.activeElement;
    if (active && box.contains(active) && /^(TEXTAREA|INPUT)$/.test(active.tagName) && active.type !== "checkbox") return true;
    return Boolean(state.pressedTarget && box.contains(state.pressedTarget));
  }

  function renderTeamPart(id, sig, mine, build) {
    const box = byId(id);
    const full = state.lang + JSON.stringify(sig);
    if (renderedSigs.get(box) === full) return;
    if (!mine && isTeamHeld(box)) { state.dirty.team = true; return; }
    const restoreFocus = captureActionFocus(box);
    clearNode(box);
    build(box);
    renderedSigs.set(box, full);
    restoreFocus();
  }

  /* `mine` marks a change the owner just made, which must show at once. */
  function renderTeamView(mine) {
    const cfg = teamConfig();
    const page = teamUi.page;
    byId("team-title").textContent = t("navTeam");
    byId("team-subtitle").textContent = t("teamSubtitle");
    byId("team-layout").hidden = !page;
    byId("team-advanced").hidden = !page || cfg.workers.length === 0;
    byId("team-activity").hidden = !page || cfg.workers.length === 0;
    renderTeamPart("team-notice", [teamUi.notice, teamUi.loadError, Boolean(page)], true, buildTeamNotice);
    renderTeamSaveBar();
    if (!page) return;
    const bots = state.bots.map(function (b) { return [b.slug, b.name, b.avatar, b.access_mode, b.paused]; });
    const openRuns = teamUi.live ? teamUi.live.active_runs : 0;
    renderTeamPart("team-settings", [cfg.enabled, teamUi.base.enabled, cfg.host_slug, cfg.auto_delegate, cfg.use_jev, cfg.jev_mode, cfg.approval, page.jev, page.jev_elsewhere_off, bots, openRuns, teamNoAiKeys()], mine, buildTeamSettings);
    renderTeamPart("team-members", [cfg.workers, cfg.host_slug, page.workers, page.no_coding_folder, bots, Array.from(teamUi.starters || [0]), teamUi.busy.has("starters")], mine, buildTeamMembers);
    renderTeamPart("team-try", [teamUi.tryResult, teamUi.tryError, teamUi.tryBusy, teamUi.busy.has("run"), teamUi.base.enabled, isTeamDirty(), page.executor_live, bots], mine, buildTeamTry);
    renderTeamRuns(mine);
    byId("team-advanced-title").textContent = t("teamAdvanced");
    byId("team-advanced-hint").textContent = t("teamAdvancedHint");
    renderTeamPart("team-adv-jev", [cfg.use_jev, cfg.jev_mode, cfg.min_confidence_pct, page.jev], mine, buildTeamJev);
    renderTeamPart("team-adv-rules", [cfg.rules, cfg.pools, cfg.workers, cfg.host_slug, bots], mine, buildTeamRules);
    renderTeamPart("team-adv-groups", [cfg.pools, cfg.workers, bots], mine, buildTeamGroups);
    renderTeamPart("team-adv-limits", [cfg.routing, cfg.max_items, cfg.max_parallel, cfg.max_retries, cfg.item_timeout_secs, cfg.outlier, cfg.planner, cfg.synthesize, cfg.fallback_to_host, cfg.save_to_memory], mine, buildTeamLimits);
    renderTeamPart("team-adv-words", [cfg.host_instructions, cfg.synthesis_instructions], mine, buildTeamWords);
    renderTeamPart("team-adv-report", [page.route_report], mine, buildTeamReport);
  }

  function buildTeamNotice(box) {
    const banner = function (kind, text, button) {
      const node = el("div", "alert-banner is-" + kind + " team-banner");
      node.appendChild(el("span", "", text));
      if (button) node.appendChild(button);
      box.appendChild(node);
    };
    const retry = makeButton("team-retry", "btn-ghost btn-xs", t("teamRetry"), function () { loadTeam(true); });
    if (teamUi.loadError) banner("danger", t("teamLoadFailed") + " " + teamUi.loadError, retry);
    else if (!teamUi.page) box.appendChild(el("div", "empty-state", t("teamLoading")));
    if (teamUi.notice) banner(teamUi.notice.kind, teamUi.notice.text);
  }

  function renderTeamSaveBar() {
    const bar = byId("team-savebar");
    const dirty = isTeamDirty();
    bar.hidden = !dirty;
    if (!dirty) return;
    const problem = teamProblem(teamUi.draft);
    const text = byId("team-savebar-text");
    const words = problem || t("teamUnsaved");
    if (text.textContent !== words) text.textContent = words;
    text.classList.toggle("is-problem", Boolean(problem));
    const save = byId("team-save");
    save.textContent = teamUi.saving ? t("teamSaving") : t("teamSave");
    save.disabled = teamUi.saving || Boolean(problem);
    const discard = byId("team-discard");
    discard.textContent = t("teamDiscard");
    discard.disabled = teamUi.saving;
  }

  /* Whether JEV is really helping, in one line: [tone, text]. */
  function jevStatus(cfg) {
    const jev = teamUi.page.jev || {};
    if (!cfg.use_jev || cfg.jev_mode === "off") return ["off", t("teamJevOff")];
    if (jev.reachable === false) return ["bad", t("teamJevDown")];
    if (jev.reachable === true) return ["ok", tf("teamJevWorking", { ms: Math.round(jev.latency_ms || 0) })];
    return ["off", t("teamJevReady")];
  }

  function toneLine(status) {
    return el("span", "team-tone is-" + status[0], status[1]);
  }

  function resumeButton(action, slug, next) {
    return makeButton(action, "btn-ghost btn-xs", t("botResume"), async function () {
      await toggleBotPause(slug, false);
      await loadTeam(true);
      flushRender();
      focusAction(next);
    });
  }

  function teamNoAiKeys() {
    const found = teamUi.page.workers.find(function (w) { return w.in_team && noAiKeys(w.reason); });
    return found ? noAiKeys(found.reason) : null;
  }

  function buildTeamSettings(box) {
    const cfg = teamConfig();
    box.appendChild(makeSwitch("team-enabled", t("teamOn"), t("teamOnHint"), cfg.enabled, function (on) {
      editTeam(function (c) { c.enabled = on; });
    }));
    const openRuns = teamUi.live ? teamUi.live.active_runs : 0;
    if (!cfg.enabled && teamUi.base.enabled && openRuns > 0) {
      box.appendChild(el("div", "alert-banner is-warn", tf("teamOffWarn", { n: openRuns })));
    }
    const slugs = state.bots.map(function (b) { return b.slug; });
    if (cfg.host_slug && slugs.indexOf(cfg.host_slug) < 0) slugs.unshift(cfg.host_slug);
    const hostRow = el("div", "team-host");
    if (cfg.host_slug) hostRow.appendChild(makeBotAvatar(cfg.host_slug, "is-lg"));
    hostRow.appendChild(makeField(t("teamHost"), makeSelect("team-host", [["", t("teamHostNone")]].concat(botOptions(slugs)), cfg.host_slug || "", function (slug) {
      editTeam(function (c) {
        if (slug) c.host_slug = slug;
        else delete c.host_slug;
        // The host leads, so it cannot also be a member.
        if (slug) dropMember(c, slug);
      });
    }), t("teamHostHint")));
    box.appendChild(hostRow);
    if ((findBot(cfg.host_slug) || {}).paused) {
      const note = el("div", "alert-banner is-warn team-banner");
      note.appendChild(el("span", "", tf("teamHostPaused", { bot: botName(cfg.host_slug) })));
      note.appendChild(resumeButton("team-host-resume", cfg.host_slug, "team-host"));
      box.appendChild(note);
    }
    const noAi = teamNoAiKeys();
    if (noAi) {
      const note = el("div", "alert-banner is-warn team-banner");
      note.appendChild(el("span", "", t(noAi[0])));
      note.appendChild(connectAiButton("team-connect-ai", noAi[1]));
      box.appendChild(note);
    }
    box.appendChild(makeSwitch("team-auto", t("teamAuto"), t("teamAutoHint"), cfg.auto_delegate, function (on) {
      editTeam(function (c) { c.auto_delegate = on; });
    }));
    const jevOn = cfg.use_jev && cfg.jev_mode !== "off";
    const jevRow = el("div", "team-jev-row");
    jevRow.appendChild(makeSwitch("team-jev", t("teamJev"), t("teamJevHint"), jevOn, function (on) {
      editTeam(function (c) {
        c.use_jev = on;
        if (on && c.jev_mode === "off") c.jev_mode = "advisory";
      });
    }));
    jevRow.appendChild(toneLine(jevStatus(cfg)));
    if (jevOn && teamUi.page.jev_elsewhere_off) jevRow.appendChild(el("span", "form-hint", t("teamJevElsewhere")));
    box.appendChild(jevRow);
    box.appendChild(makeField(t("teamApproval"), makeSelect("team-approval", ["coding_only", "plan", "every_item"].map(function (v) {
      return [v, t("teamApproval_" + v)];
    }), cfg.approval, function (value) {
      editTeam(function (c) { c.approval = value; });
    }), t("teamApprovalHint")));
  }

  /* --- Members --- */
  function newMember(slug, extra) {
    return Object.assign({
      slug: slug, enabled: true, title: "", skills: [], use_when: "", avoid_when: "",
      priority: 5, max_parallel: 1, allow_coding: false, mode: null
    }, extra);
  }

  /* Take a bot off the team, out of the groups and out of the rules, as the server would. */
  function dropMember(cfg, slug) {
    if (!cfg.workers.some(function (w) { return w.slug === slug; })) return;
    const gone = [];
    cfg.workers = cfg.workers.filter(function (w) { return w.slug !== slug; });
    cfg.pools.forEach(function (pool) {
      pool.workers = pool.workers.filter(function (w) { return w !== slug; });
      if (pool.workers.length === 0) gone.push(pool.name);
    });
    cfg.pools = cfg.pools.filter(function (pool) { return pool.workers.length > 0; });
    cfg.rules.forEach(function (rule) {
      rule.send_to = rule.send_to.filter(function (to) { return to !== atBot(slug) && gone.indexOf(to) < 0; });
    });
    const emptied = cfg.rules.filter(function (rule) { return rule.send_to.length === 0; });
    cfg.rules = cfg.rules.filter(function (rule) { return rule.send_to.length > 0; });
    emptied.forEach(function (rule) { gone.push(rule.name); });
    if (gone.length > 0) teamUi.notice = { kind: "info", text: tf("teamRemoveAlso", { list: gone.join(", ") }) };
  }

  function isKorean(word) {
    return /[\uac00-\ud7a3]/.test(word);
  }

  function editMember(slug, change, rebuild) {
    editTeam(function (cfg) {
      const worker = cfg.workers.find(function (w) { return w.slug === slug; });
      if (worker) change(worker);
    }, rebuild);
  }

  function buildTeamMembers(box) {
    const cfg = teamConfig();
    const count = el("span", "group-count-pill", tf("teamMembersCount", { n: cfg.workers.length }));
    box.appendChild(cardHead(t("teamMembers"), count));
    if (cfg.workers.length === 0) box.appendChild(el("p", "form-hint", t("teamMembersEmpty")));
    const list = el("div", "team-member-list");
    cfg.workers.forEach(function (worker) { list.appendChild(buildMember(worker)); });
    if (cfg.workers.length > 0) box.appendChild(list);

    const free = state.bots.filter(function (b) {
      return b.slug !== cfg.host_slug && !cfg.workers.some(function (w) { return w.slug === b.slug; });
    });
    if (cfg.workers.length < TEAM_MAX.workers && free.length > 0) {
      box.appendChild(makeField(t("teamAddBot"), makeSelect("team-add-bot", [["", t("teamAddBotPick")]].concat(botOptions(free.map(function (b) { return b.slug; }))), "", function (slug) {
        if (slug) editTeam(function (c) { c.workers.push(newMember(slug)); });
      })));
    }
    buildStarters(box, cfg);
  }

  /* The job title. An unchanged one of a starter bot is shown in the language of the page. */
  function memberTitle(worker) {
    const starter = teamUi.page.templates.find(function (p) {
      return p.id === worker.slug && (worker.title === p.title_en || worker.title === p.title_ko);
    });
    if (!starter) return worker.title;
    return state.lang === "ko" ? starter.title_ko : starter.title_en;
  }

  /* What a bot still needs before it can change files: the end of a text key, or "".
     `gap` comes from the server: no project folder yet ("none"), or one that cannot be used ("gone"). */
  function missingForCode(readOnly, gap) {
    if (readOnly) return gap === "none" ? "both" : "access";
    return gap === "none" ? "folder" : safeStr(gap);
  }

  function buildMember(worker) {
    const slug = worker.slug;
    const seen = teamUi.page.workers.find(function (w) { return w.slug === slug; }) || null;
    const starter = teamUi.page.templates.find(function (p) { return seen && p.id === seen.borrowed_role; });
    const borrowed = worker.skills.length === 0 && starter ? starter.skills : [];
    const words = worker.skills.length > 0 ? worker.skills : borrowed;

    const summary = el("summary", "team-member-head");
    summary.appendChild(makeBotAvatar(slug, "is-lg"));
    const main = el("span", "team-member-main");
    const name = el("span", "team-member-name");
    name.appendChild(el("strong", "", botName(slug)));
    name.appendChild(el("span", "team-member-title", memberTitle(worker) || atBot(slug)));
    main.appendChild(name);
    const chips = el("span", "team-chips is-preview");
    // Words in the language of the page come first; the rest only counts.
    const own = words.filter(function (word) { return isKorean(word) === (state.lang === "ko"); });
    own.concat(words.filter(function (word) { return own.indexOf(word) < 0; })).slice(0, 4).forEach(function (word) {
      chips.appendChild(el("span", "team-chip" + (borrowed.length > 0 ? " is-borrowed" : ""), word));
    });
    if (words.length > 4) chips.appendChild(el("span", "team-chip is-more", tf("teamMoreWords", { n: words.length - 4 })));
    main.appendChild(chips);
    summary.appendChild(main);
    const side = el("span", "team-member-side");
    side.appendChild(toneLine(memberStatus(worker, seen)));
    const access = (findBot(slug) || {}).access_mode || (seen && seen.access);
    const missing = missingForCode(access === "readonly", teamUi.page.no_coding_folder[slug]);
    if (worker.allow_coding && !missing) side.appendChild(el("span", "meta-pill", t("teamMayChange")));
    summary.appendChild(side);

    const card = makeFold("member:" + slug, summary, "team-member" + (worker.enabled ? "" : " is-off"));
    const body = el("div", "team-member-body");
    const act = "member:" + slug + ":";
    const toggles = el("div", "team-toggles");
    toggles.appendChild(makeSwitch(act + "on", t("teamMemberOn"), "", worker.enabled, function (on) {
      editMember(slug, function (w) { w.enabled = on; });
    }));
    const setUp = function () { openBotEditor(slug, missing === "folder" || missing === "gone" ? "coding_workspace" : "access_mode", true); };
    toggles.appendChild(makeSwitch(act + "code", t("teamMayChange"), t("teamMayChangeHint"), worker.allow_coding, function (on) {
      editMember(slug, function (w) { w.allow_coding = on; });
      // The switch alone would do nothing, so go on where the rest is set.
      if (on && missing && state.isOwner) setUp();
    }));
    body.appendChild(toggles);
    if (worker.allow_coding && missing) {
      const note = el("div", "alert-banner is-warn team-banner");
      // A paired device may not change a bot, so it is told where that works.
      note.appendChild(el("span", "", t("teamNeed_" + missing) + (state.isOwner ? "" : " " + t("teamSetUpThere"))));
      if (state.isOwner) note.appendChild(makeButton(act + "access", "btn-ghost btn-xs", t("teamSetUp"), setUp));
      body.appendChild(note);
    }

    const skills = el("div", "team-field");
    skills.appendChild(el("span", "compact-label", t("teamSkills")));
    if (borrowed.length > 0) {
      const lent = el("div", "team-chips");
      borrowed.forEach(function (word) { lent.appendChild(el("span", "team-chip is-borrowed", word)); });
      skills.appendChild(lent);
      const row = el("div", "team-borrow");
      row.appendChild(el("span", "form-hint", t("teamBorrowed")));
      row.appendChild(makeButton(act + "borrow", "btn-ghost btn-xs", t("teamUseThese"), function () {
        editMember(slug, function (w) { w.skills = borrowed.slice(0, TEAM_MAX.skills); });
      }));
      skills.appendChild(row);
    }
    skills.appendChild(makeChips(act + "skill", t("teamSkills"), worker.skills, TEAM_MAX.skills, t("teamSkillAdd"), function (list) {
      editMember(slug, function (w) { w.skills = list; });
    }));
    skills.appendChild(el("span", "form-hint", words.length === 0 ? t("teamNoSkills") : t("teamSkillsHint")));
    body.appendChild(skills);

    const more = makeFold("member-more:" + slug, el("summary", "team-fold-head", t("teamMoreSettings")), "team-fold");
    const grid = el("div", "team-stack");
    const text = function (key, label, max, rows) {
      grid.appendChild(makeField(t(label), makeText(act + key, worker[key], max, "", function (value) {
        editMember(slug, function (w) { w[key] = rows ? value : value.trim(); }, false);
      }, rows)));
    };
    text("title", "teamTitleField", TEAM_MAX.title, 0);
    text("use_when", "teamUseWhen", TEAM_MAX.hint, 2);
    text("avoid_when", "teamAvoidWhen", TEAM_MAX.hint, 2);
    const pair = el("div", "form-grid-2");
    pair.appendChild(makeField(t("teamPriority"), makeNumber(act + "priority", worker.priority, 0, 10, function (value) {
      editMember(slug, function (w) { w.priority = value; }, false);
    }), t("teamPriorityHint")));
    pair.appendChild(makeField(t("teamParallel"), makeNumber(act + "parallel", worker.max_parallel, 1, 3, function (value) {
      editMember(slug, function (w) { w.max_parallel = value; }, false);
    })));
    grid.appendChild(pair);
    more.appendChild(grid);
    body.appendChild(more);

    const actions = el("div", "creator-actions");
    if (seen && seen.paused) actions.appendChild(resumeButton(act + "resume", slug, "fold:member:" + slug));
    actions.appendChild(makeButton(act + "edit", "btn-ghost btn-sm", t("teamEditBot"), function () { openBotEditor(slug); }));
    actions.appendChild(makeButton(act + "remove", "btn-danger btn-sm", t("teamRemove"), function () {
      editTeam(function (c) { dropMember(c, slug); });
      focusAction("team-add-bot");
    }));
    body.appendChild(actions);
    card.appendChild(body);
    return card;
  }

  function buildStarters(box, cfg) {
    const taken = function (id) {
      return id === cfg.host_slug || cfg.workers.some(function (w) { return w.slug === id; });
    };
    const open = teamUi.page.templates.filter(function (p) { return !taken(p.id); });
    if (open.length === 0) return;
    if (cfg.workers.length === 0) teamUi.open.add("starters");
    const chosen = teamUi.starters || new Set(cfg.workers.length === 0 ? open.map(function (p) { return p.id; }) : []);
    const ids = open.map(function (p) { return p.id; }).filter(function (id) { return chosen.has(id); });
    const fold = makeFold("starters", el("summary", "team-fold-head", t("teamStarter")), "team-fold");
    fold.appendChild(el("p", "form-hint", t("teamStarterHint")));
    const grid = el("div", "team-starters");
    open.forEach(function (p) {
      const row = el("label", "team-starter");
      const tick = el("input");
      tick.type = "checkbox";
      tick.checked = chosen.has(p.id);
      nameControl(tick, "starter:" + p.id);
      tick.addEventListener("change", function () {
        const next = new Set(ids);
        if (tick.checked) next.add(p.id);
        else next.delete(p.id);
        teamUi.starters = next;
        renderTeamView(true);
      });
      row.appendChild(tick);
      const name = state.lang === "ko" ? p.name_ko : p.name_en;
      row.appendChild(makeAvatar(p.avatar, botMonogram(p.name_en), p.id, "is-lg"));
      const text = el("span", "team-starter-text");
      const head = el("span", "team-member-name");
      head.appendChild(el("strong", "", name));
      head.appendChild(el("span", "team-member-title", state.lang === "ko" ? p.title_ko : p.title_en));
      text.appendChild(head);
      text.appendChild(el("span", "form-hint", localHalf(p.description)));
      row.appendChild(text);
      grid.appendChild(row);
    });
    fold.appendChild(grid);
    fold.appendChild(makeButton("starters-add", "btn-primary btn-sm team-inline-btn", tf("teamStarterAdd", { n: ids.length }), function () {
      addStarters(ids);
    }, ids.length === 0 || teamUi.busy.has("starters")));
    box.appendChild(fold);
  }

  /* --- Try it --- */
  function buildTeamTry(box) {
    const hint = el("p", "form-hint", t("teamTryHint"));
    box.appendChild(cardHead(t("teamTry")));
    box.appendChild(hint);
    const input = makeText("team-try-text", teamUi.tryText, 20000, t("teamTryPlaceholder"), function (value) {
      teamUi.tryText = value;
      dropTryResult();
      syncTryButtons();
    }, 3);
    input.id = "team-try-text";
    input.setAttribute("aria-label", t("teamTryLabel"));
    input.addEventListener("keydown", function (e) {
      if (isImeKey(e) || e.key !== "Enter" || e.shiftKey) return;
      e.preventDefault();
      tryTeam();
    });
    box.appendChild(input);
    const row = el("div", "creator-actions");
    const check = makeButton("team-try", "btn-primary btn-sm", teamUi.tryBusy ? t("teamTrying") : t("teamTryButton"), tryTeam);
    check.id = "team-try-btn";
    row.appendChild(check);
    const run = makeButton("team-run", "btn-ghost btn-sm", t("teamRunButton"), runTeam);
    run.id = "team-run-btn";
    row.appendChild(run);
    box.appendChild(row);
    if (!teamUi.base.enabled) box.appendChild(el("p", "form-hint", t("teamRunNeedsOn")));
    else if (isTeamDirty()) box.appendChild(el("p", "form-hint", t("teamRunUsesSaved")));
    if (!teamUi.page.executor_live) box.appendChild(el("p", "form-hint", t("teamRunNoEngine")));
    const out = el("div", "team-try-out");
    out.setAttribute("aria-live", "polite");
    if (teamUi.tryError) out.appendChild(el("div", "msg-error", teamUi.tryError));
    if (teamUi.tryResult) buildTryResult(out, teamUi.tryResult);
    box.appendChild(out);
    syncTryButtons();
  }

  function syncTryButtons() {
    const empty = !teamUi.tryText.trim();
    byId("team-try-btn").disabled = empty || teamUi.tryBusy;
    byId("team-run-btn").disabled = empty || !teamUi.base.enabled || teamUi.busy.has("run");
  }

  function buildTryResult(out, result) {
    const cfg = teamConfig();
    const gate = result.gate || {};
    const route = gate.route || result.route || {};
    const list = route.candidates || [];
    // The pick leads the list, unless the host answers or nobody may.
    const nobody = (route.flags || []).indexOf("nobody") >= 0;
    const pick = route.source === "fallback_host" || nobody || list.length === 0 ? cfg.host_slug : list[0].slug;
    const onlyHost = gate.shape === "direct";
    const card = el("div", "team-pick");
    const byHost = onlyHost || gate.shape === "team";
    card.appendChild(makeBotAvatar(byHost ? cfg.host_slug : pick, "is-lg"));
    const text = el("div", "team-pick-text");
    text.appendChild(el("strong", "", byHost ? t("teamShape_" + gate.shape) : botName(pick)));
    // The reason of the pick names the rule or the mention, so the gate's sentence adds nothing.
    // When nobody can take it, or the one that fits is resting, only the route knows why.
    const named = gate.source === "rule" || gate.source === "mention";
    const steppedIn = onlyHost && route.source === "fallback_host" && (named || gate.source === "nobody_matches" || gate.source === "one_job");
    const why = [steppedIn || (named && !byHost) ? gatePartsText(gate) : gateText(gate)];
    if (!byHost || steppedIn) why.push(teamWhy(route, pick, cfg.host_slug));
    text.appendChild(el("p", "team-why", why.filter(Boolean).join(" ")));
    card.appendChild(text);
    out.appendChild(card);
    if (list.length === 0) return;
    const fold = makeFold("try-all", el("summary", "team-fold-head", t("teamEveryone")), "team-fold");
    const rows = el("ul", "team-compare");
    list.forEach(function (c) {
      const row = el("li", c.eligible ? "" : "is-out");
      row.appendChild(makeBotAvatar(c.slug, "is-sm"));
      row.appendChild(el("span", "team-compare-name", botName(c.slug)));
      row.appendChild(el("span", "team-why", candidateText(c)));
      rows.appendChild(row);
    });
    fold.appendChild(rows);
    out.appendChild(fold);
  }

  /* --- Advanced --- */
  function buildTeamJev(box) {
    const cfg = teamConfig();
    const on = cfg.use_jev && cfg.jev_mode !== "off";
    const mode = on ? cfg.jev_mode : "advisory";
    const pick = makeSelect("team-jev-mode", ["shadow", "advisory", "enforce"].map(function (v) {
      return [v, t("teamJevMode_" + v)];
    }), mode, function (value) {
      editTeam(function (c) { c.jev_mode = value; });
    });
    pick.disabled = !on;
    box.appendChild(makeField(t("teamJevMode"), pick, t("teamJevModeHint_" + mode)));
    // The status knows only the saved mode, so an unsaved switch to Strict gets the note as well.
    if (on && mode === "enforce" && teamUi.page.jev.effective !== "enforce") {
      box.appendChild(el("div", "alert-banner is-warn", t("teamJevStrictNote")));
    }
    const least = makeNumber("team-jev-min", cfg.min_confidence_pct, 0, 100, function (value) {
      editTeam(function (c) { c.min_confidence_pct = value; }, false);
    });
    least.disabled = !on;
    box.appendChild(makeField(t("teamJevMin"), least));
  }

  function moveEntry(list, from, to) {
    list.splice(to, 0, list.splice(from, 1)[0]);
  }

  function freshName(key, list) {
    let n = list.length + 1;
    const taken = list.map(function (entry) { return entry.name; });
    while (taken.indexOf(tf(key, { n: n })) >= 0) n += 1;
    return tf(key, { n: n });
  }

  function buildTeamRules(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamRules")));
    box.appendChild(el("p", "form-hint", cfg.rules.length === 0 ? t("teamRulesEmpty") : t("teamRulesHint")));
    const list = el("ol", "team-rule-list");
    cfg.rules.forEach(function (rule, at) { list.appendChild(buildRule(cfg, rule, at)); });
    if (cfg.rules.length > 0) box.appendChild(list);
    box.appendChild(makeButton("rule-add", "btn-ghost btn-sm team-inline-btn", t("teamRuleAdd"), function () {
      let place = 0;
      editTeam(function (c) {
        const name = freshName("teamRuleNew", c.rules);
        const rule = { name: name, enabled: true, when: { keywords: [], skills: [], wants_coding: null, lang: null }, send_to: [""] };
        // A rule that always fits stays last.
        const last = c.rules.length > 0 && isCatchAll(c.rules[c.rules.length - 1]) ? c.rules.length - 1 : c.rules.length;
        c.rules.splice(last, 0, rule);
        teamUi.open.add("rule:" + name);
        place = last;
      });
      focusAction("rule-fold:" + place, true);
    }, cfg.rules.length >= TEAM_MAX.rules));
  }

  function buildRule(cfg, rule, at) {
    const act = "rule:" + at + ":";
    const edit = function (change, rebuild) { editTeam(function (c) { change(c.rules[at], c); }, rebuild); };
    const item = el("li", "team-rule" + (rule.enabled ? "" : " is-off"));
    const bar = el("div", "team-rule-bar");
    const use = el("input");
    use.type = "checkbox";
    use.checked = rule.enabled;
    use.title = t("teamRuleOn");
    use.setAttribute("aria-label", tf("teamRuleOnFor", { name: rule.name }));
    use.setAttribute("role", "switch");
    nameControl(use, act + "on");
    use.addEventListener("change", function () { edit(function (r) { r.enabled = use.checked; }); });
    bar.appendChild(use);
    const arrow = function (key, sign, to) {
      const btn = makeButton(act + key, "btn-ghost btn-xs team-arrow", sign, function () {
        editTeam(function (c) { moveEntry(c.rules, at, to); });
        // Follow the rule to its new place.
        const moved = document.querySelector("[data-action='rule:" + to + ":" + key + "']");
        if (moved && !moved.disabled) moved.focus();
      }, to < 0 || to >= cfg.rules.length);
      btn.setAttribute("aria-label", tf(key === "up" ? "teamRuleUp" : "teamRuleDown", { name: rule.name }));
      return btn;
    };
    bar.appendChild(arrow("up", "↑", at - 1));
    bar.appendChild(arrow("down", "↓", at + 1));

    const summary = el("summary", "team-rule-head");
    summary.appendChild(el("strong", "", rule.name || "…"));
    summary.appendChild(el("span", "team-why", ruleText(rule)));
    const fold = makeFold("rule:" + rule.name, summary, "team-rule-fold");
    const body = el("div", "team-stack");
    const oldName = rule.name;
    body.appendChild(makeField(t("teamRuleName"), makeText(act + "name", rule.name, TEAM_MAX.name, "", function (value) {
      edit(function (r) {
        teamUi.open.delete("rule:" + r.name);
        r.name = value.trim();
        if (fold.open) teamUi.open.add("rule:" + r.name);
      }, false);
    })));
    if (oldName) summary.setAttribute("data-action", "rule-fold:" + at);
    body.appendChild(el("span", "section-label", t("teamRuleWhen")));
    body.appendChild(el("span", "form-hint", t("teamRuleWhenHint")));
    const words = function (key, label) {
      const wrap = el("div", "team-field");
      wrap.appendChild(el("span", "compact-label", t(label)));
      wrap.appendChild(makeChips(act + key, t(label), rule.when[key], TEAM_MAX.terms, t("teamSkillAdd"), function (next) {
        edit(function (r) { r.when[key] = next; });
      }));
      body.appendChild(wrap);
    };
    words("keywords", "teamRuleWords");
    words("skills", "teamRuleSkills");
    const pair = el("div", "form-grid-2");
    const files = typeof rule.when.wants_coding === "boolean" ? (rule.when.wants_coding ? "yes" : "no") : "any";
    pair.appendChild(makeField(t("teamRuleFiles"), makeSelect(act + "files", ["any", "yes", "no"].map(function (v) {
      return [v, t("teamRuleFiles_" + v)];
    }), files, function (value) {
      edit(function (r) { r.when.wants_coding = value === "any" ? null : value === "yes"; });
    })));
    pair.appendChild(makeField(t("teamRuleLang"), makeSelect(act + "lang", ["any", "ko", "other"].map(function (v) {
      return [v, t("teamRuleLang_" + v)];
    }), rule.when.lang || "any", function (value) {
      edit(function (r) { r.when.lang = value === "any" ? null : value; });
    })));
    body.appendChild(pair);
    if (isCatchAll(rule)) body.appendChild(el("p", "form-hint", t("teamRuleAlways")));

    body.appendChild(el("span", "section-label", t("teamRuleTo")));
    const targets = el("ol", "team-targets");
    const all = [["", t("teamHostNone")], ["team", t("teamToAll")], ["host", t("teamToHost")]]
      .concat(cfg.pools.map(function (p) { return [p.name, t("teamStepGroup") + ": " + p.name]; }))
      .concat(cfg.workers.map(function (w) { return [atBot(w.slug), botName(w.slug) + " (@" + w.slug + ")"]; }));
    rule.send_to.forEach(function (target, n) {
      const row = el("li", "team-target");
      const free = all.filter(function (option) { return option[0] === target || rule.send_to.indexOf(option[0]) < 0; });
      const select = makeSelect(act + "to:" + n, free, target, function (value) {
        edit(function (r) { r.send_to[n] = value; });
      });
      select.setAttribute("aria-label", t("teamRuleTo") + " " + (n + 1));
      row.appendChild(select);
      if (rule.send_to.length > 1) {
        const drop = makeButton(act + "to-remove:" + n, "btn-ghost btn-xs", "×", function () {
          edit(function (r) { r.send_to.splice(n, 1); });
          focusAction(act + "to-add", true);
        });
        drop.setAttribute("aria-label", tf("teamRuleToRemove", { n: n + 1 }));
        row.appendChild(drop);
      }
      targets.appendChild(row);
    });
    body.appendChild(targets);
    const actions = el("div", "creator-actions");
    actions.appendChild(makeButton(act + "to-add", "btn-ghost btn-xs", t("teamRuleToAdd"), function () {
      edit(function (r) { r.send_to.push(""); });
    }, rule.send_to.length >= TEAM_MAX.targets || rule.send_to.indexOf("") >= 0));
    const remove = makeButton(act + "delete", "btn-danger btn-xs", t("teamDelete"), function () {
      editTeam(function (c) { c.rules.splice(at, 1); });
      // The next rule has this number now, and a second press must not delete it as well.
      focusAction("rule-add", true);
    });
    remove.setAttribute("aria-label", tf("teamDeleteNamed", { name: rule.name }));
    actions.appendChild(remove);
    body.appendChild(actions);
    fold.appendChild(body);
    item.appendChild(fold);
    item.appendChild(bar);
    return item;
  }

  function buildTeamGroups(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamGroups")));
    box.appendChild(el("p", "form-hint", cfg.pools.length === 0 ? t("teamGroupsEmpty") + " " + t("teamGroupsHint") : t("teamGroupsHint")));
    cfg.pools.forEach(function (pool, at) { box.appendChild(buildGroup(cfg, pool, at)); });
    box.appendChild(makeButton("group-add", "btn-ghost btn-sm team-inline-btn", t("teamGroupAdd"), function () {
      let place = 0;
      editTeam(function (c) {
        const name = freshName("teamGroupNew", c.pools);
        place = c.pools.push({ name: name, workers: [], lb: "auto", max_parallel: 3 }) - 1;
        teamUi.open.add("group:" + name);
      });
      focusAction("group-fold:" + place, true);
    }, cfg.pools.length >= TEAM_MAX.pools || cfg.workers.length === 0));
  }

  function buildGroup(cfg, pool, at) {
    const act = "group:" + at + ":";
    const edit = function (change, rebuild) { editTeam(function (c) { change(c.pools[at], c); }, rebuild); };
    const summary = el("summary", "team-group-head");
    summary.appendChild(el("strong", "", pool.name));
    const faces = el("span", "team-faces");
    pool.workers.forEach(function (slug) { faces.appendChild(makeBotAvatar(slug, "is-sm")); });
    summary.appendChild(faces);
    const fold = makeFold("group:" + pool.name, summary, "team-group");
    summary.setAttribute("data-action", "group-fold:" + at);
    const body = el("div", "team-stack");
    // Rules name the group, so a new name is taken over in one step when the field is left.
    const name = makeText(act + "name", pool.name, TEAM_MAX.name, "", function () {});
    name.addEventListener("change", function () {
      const next = name.value.trim();
      const taken = ["team", "host"].concat(cfg.pools.filter(function (p) { return p !== pool; }).map(function (p) { return p.name.toLowerCase(); }));
      if (!next || next.charAt(0) === "@" || taken.indexOf(next.toLowerCase()) >= 0) {
        showToast(t("teamNameTaken"), "warn");
        name.value = pool.name;
        return;
      }
      const old = pool.name;
      if (teamUi.open.delete("group:" + old)) teamUi.open.add("group:" + next);
      edit(function (p, c) {
        p.name = next;
        c.rules.forEach(function (rule) {
          rule.send_to = rule.send_to.map(function (to) { return to === old ? next : to; });
        });
      });
    });
    body.appendChild(makeField(t("teamRuleName"), name));
    const members = el("fieldset", "team-checks");
    members.appendChild(el("legend", "compact-label", t("teamGroupMembers")));
    cfg.workers.forEach(function (worker) {
      const slug = worker.slug;
      const label = el("label", "team-check");
      const tick = el("input");
      tick.type = "checkbox";
      tick.checked = pool.workers.indexOf(slug) >= 0;
      nameControl(tick, act + "member:" + slug);
      tick.addEventListener("change", function () {
        edit(function (p, c) {
          // Keep the order of the team, so the list does not depend on the order of clicks.
          p.workers = c.workers.map(function (w) { return w.slug; }).filter(function (s) {
            return s === slug ? tick.checked : p.workers.indexOf(s) >= 0;
          });
        });
      });
      label.appendChild(tick);
      label.appendChild(makeBotAvatar(slug, "is-sm"));
      label.appendChild(el("span", "", botName(slug)));
      members.appendChild(label);
    });
    body.appendChild(members);
    const pair = el("div", "form-grid-2");
    pair.appendChild(makeField(t("teamShare"), sharingSelect(act + "lb", pool.lb, function (value) {
      edit(function (p) { p.lb = value; });
    })));
    pair.appendChild(makeField(t("teamMaxParallel"), makeNumber(act + "parallel", pool.max_parallel, 1, 3, function (value) {
      edit(function (p) { p.max_parallel = value; }, false);
    })));
    body.appendChild(pair);
    const remove = makeButton(act + "delete", "btn-danger btn-xs team-inline-btn", t("teamDelete"), function () {
      editTeam(function (c) {
        const name = c.pools[at].name;
        c.pools.splice(at, 1);
        c.rules.forEach(function (rule) {
          rule.send_to = rule.send_to.filter(function (to) { return to !== name; });
          // Keep the rule and let the owner choose a new target.
          if (rule.send_to.length === 0) rule.send_to.push("");
        });
      });
      focusAction("group-add", true);
    });
    remove.setAttribute("aria-label", tf("teamDeleteNamed", { name: pool.name }));
    body.appendChild(remove);
    fold.appendChild(body);
    return fold;
  }

  function sharingSelect(action, value, onChange) {
    return makeSelect(action, ["auto", "host_pick", "least_busy", "round_robin"].map(function (v) {
      return [v, t("teamShare_" + v)];
    }), value, onChange);
  }

  function buildTeamLimits(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamLimits")));
    box.appendChild(makeField(t("teamShare"), sharingSelect("team-routing", cfg.routing, function (value) {
      editTeam(function (c) { c.routing = value; });
    })));
    box.appendChild(makeField(t("teamPlanner"), makeSelect("team-planner", ["llm", "rules"].map(function (v) {
      return [v, t("teamPlanner_" + v)];
    }), cfg.planner, function (value) {
      editTeam(function (c) { c.planner = value; });
    }), cfg.planner === "rules" ? t("teamPlannerRulesHint") : ""));
    const grid = el("div", "form-grid-2");
    TEAM_NUMBERS.slice(0, 4).forEach(function (n) {
      grid.appendChild(makeField(t(n[1]), makeNumber("team-" + n[0], cfg[n[0]], n[2], n[3], function (value) {
        editTeam(function (c) { c[n[0]] = value; }, false);
      })));
    });
    grid.appendChild(makeField(t("teamRestAfter"), makeNumber("team-rest-after", cfg.outlier.failures, 0, 10, function (value) {
      editTeam(function (c) { c.outlier.failures = value; }, false);
    }), t("teamRestAfterHint")));
    grid.appendChild(makeField(t("teamRestSecs"), makeNumber("team-rest-secs", cfg.outlier.rest_secs, 10, 1800, function (value) {
      editTeam(function (c) { c.outlier.rest_secs = value; }, false);
    })));
    box.appendChild(grid);
    [["synthesize", "teamSynthesize", ""], ["fallback_to_host", "teamFallback", ""], ["save_to_memory", "teamMemory", "teamMemoryHint"]].forEach(function (s) {
      box.appendChild(makeSwitch("team-" + s[0], t(s[1]), s[2] ? t(s[2]) : "", cfg[s[0]], function (on) {
        editTeam(function (c) { c[s[0]] = on; });
      }));
    });
  }

  function buildTeamWords(box) {
    const cfg = teamConfig();
    box.appendChild(cardHead(t("teamWords")));
    [["host_instructions", "teamHostWords"], ["synthesis_instructions", "teamAnswerWords"]].forEach(function (w) {
      box.appendChild(makeField(t(w[1]), makeText("team-" + w[0], cfg[w[0]], TEAM_MAX.text, t(w[1] + "Hint"), function (value) {
        editTeam(function (c) { c[w[0]] = value; }, false);
      }, 3)));
    });
  }

  function buildTeamReport(box) {
    const r = teamUi.page.route_report || {};
    box.appendChild(cardHead(t("teamReport")));
    const lines = [];
    if (r.decisions > 0) {
      lines.push(tf("teamReportAsked", { n: r.decisions, days: r.days, agreed: r.agreed, down: r.unavailable }));
      if (r.p95_ms) lines.push(tf("teamReportSlow", { ms: r.p95_ms }));
    }
    if (r.changed_picks > 0) lines.push(tf("teamReportChanged", { n: r.changed_picks }));
    if (r.corrected > 0) lines.push(tf("teamReportFixed", { n: r.corrected, rules: r.rules_right, jev: r.jev_right, asked: r.corrected_with_jev }));
    if (lines.length === 0) lines.push(t("teamReportEmpty"));
    lines.forEach(function (line) { box.appendChild(el("p", "team-report-line", line)); });
    box.appendChild(el("p", "form-hint", t("teamReportNote")));
    if (r.suggest_strict) box.appendChild(el("div", "alert-banner is-info", t("teamReportStrict")));
  }

  /* --- Runs --- */
  const OPEN_RUN_STATES = ["planning", "awaiting_approval", "running", "synthesizing"];
  // Parts still ahead. One that needs an OK shows its whole request in the question itself.
  const TEAM_OPEN_ITEMS = ["waiting", "queued", "running", "needs_owner"];
  // Which existing status color a run or item state borrows.
  const TEAM_PILL = {
    planning: "running", awaiting_approval: "needs_confirm", synthesizing: "running", partial: "queued",
    waiting: "queued", skipped: "cancelled", needs_owner: "needs_confirm"
  };

  function makeTeamPill(key, value) {
    const tone = TEAM_PILL[value] || value;
    const pill = el("span", "status-pill status-" + tone);
    if (tone === "running") {
      const spin = el("span", "spinner");
      spin.setAttribute("aria-hidden", "true");
      pill.appendChild(spin);
    }
    const known = TEAM_I18N.en[key + "_" + value];
    pill.appendChild(document.createTextNode(known ? t(key + "_" + value) : safeStr(value)));
    return pill;
  }

  function isRunOpen(run) {
    return OPEN_RUN_STATES.indexOf(run.state) >= 0;
  }

  /* Tasks the coordinator created. They belong to a run card, not to a bot's own chat. */
  function isTeamTask(task) {
    return Boolean(task && task.execution_options && task.execution_options.delegation);
  }

  function renderTeamRuns(mine) {
    byId("team-runs-title").textContent = t("teamRuns");
    const runs = teamRunList();
    const box = byId("team-runs");
    if (!mine && isTeamHeld(box)) { state.dirty.team = true; return; }
    const empty = byId("team-runs-empty");
    empty.hidden = runs.length > 0;
    empty.textContent = t("teamRunsEmpty");
    // Open runs, and runs the owner just acted on, are never hidden behind "Show all".
    const shown = teamUi.allRuns ? runs : runs.filter(function (run, at) {
      return at < TEAM_RUNS_SHOWN || isRunOpen(run) || teamUi.open.has("acted:" + run.id);
    });
    reconcileChildren(box, shown, function (run) { return "run:" + run.id; }, function (run) { return runSig(run, "team"); }, function (run) {
      return buildRunCard(run, "team");
    });
    const more = byId("team-runs-more");
    more.hidden = !teamUi.allRuns && shown.length === runs.length;
    more.textContent = teamUi.allRuns ? t("teamRunsLess") : tf("teamRunsMore", { n: runs.length });
  }

  /* The host's own question while it writes the plan or the final answer, if it has one. */
  function hostQuestion(run) {
    const id = { planning: run.plan_task_id, synthesizing: run.synthesis_task_id }[run.state];
    const task = id ? state.tasksById.get(id) : null;
    return task && task.state === "needs_confirm" ? task : null;
  }

  function runWaits(run) {
    return run.state === "awaiting_approval" || Boolean(hostQuestion(run)) || (isRunOpen(run) && run.items.some(function (item) {
      return item.state === "needs_owner" || item.state === "needs_confirm";
    }));
  }

  /* The bots that were on the team when the run started, or are now when the list left that out. */
  function runRoster(run) {
    const cfg = run.config || teamConfig();
    return cfg ? cfg.workers.map(function (w) { return w.slug; }) : [];
  }

  function runSig(run, where) {
    const ids = run.items.map(function (item) { return item.task_id; }).concat(run.plan_task_id, run.synthesis_task_id);
    const tasks = ids.map(function (id) {
      const task = id ? state.tasksById.get(id) : null;
      return task ? [task.state, state.pendingConfirm.has(task.id), state.pendingCancel.has(task.id)] : null;
    });
    const busy = Array.from(teamUi.busy).filter(function (key) { return key.indexOf(run.id) === 0; });
    // The bots on the card, and those offered as "Should have been".
    const slugs = [run.host_slug].concat(run.items.map(function (item) { return item.worker_slug; }), runRoster(run));
    const faces = slugs.map(function (slug) {
      const bot = slug ? findBot(slug) : null;
      return bot ? [slug, bot.name, bot.avatar] : slug;
    });
    return JSON.stringify([state.lang, where, run, tasks, busy, faces, teamUi.cancelAsk === run.id]);
  }

  function unique(list) {
    return list.filter(function (value, at) { return value && list.indexOf(value) === at; });
  }

  /* What happened at each stop between the request and the answer: [name, value, tone]. */
  function runSteps(run) {
    const routes = run.items.map(function (item) { return item.route; }).filter(Boolean);
    const jevs = routes.map(function (route) { return route.jev; }).filter(Boolean);
    const sure = jevs.filter(function (jev) { return jev.note !== "unavailable"; }).map(function (jev) { return Number(jev.p) || 0; });
    if (run.gate && typeof run.gate.parts === "number") sure.push(run.gate.parts);
    // Until the plan exists nothing is known about the parts.
    const planning = run.items.length === 0 && isRunOpen(run);
    const jev = sure.length > 0 ? asPercent(Math.max.apply(null, sure)) + "%" : (jevs.length > 0 ? t("teamStepNoAnswer") : (planning ? "" : t("teamStepNotAsked")));
    const rules = unique(routes.map(function (route) { return route.rule; }));
    const groups = unique(routes.map(function (route) { return route.pool; })).filter(function (pool) {
      return pool !== "team" && pool !== "host" && pool.charAt(0) !== "@";
    });
    const bots = unique(run.items.map(function (item) { return item.worker_slug; }));
    const count = run.items.length;
    const done = run.items.filter(function (item) { return item.state === "done"; }).length;
    const over = !isRunOpen(run);
    const waits = runWaits(run);
    const steps = [["teamStepRequest", "", "done"]];
    steps.push(["teamStepJev", jev, sure.length > 0 ? "done" : "off"]);
    steps.push(["teamStepRule", rules.join(", ") || (planning ? "" : t("teamStepNone")), rules.length > 0 ? "done" : "off"]);
    steps.push(["teamStepGroup", groups.join(", ") || (planning ? "" : t("teamStepWhole")), groups.length > 0 ? "done" : "off"]);
    const names = bots.length > 2 ? tf("teamStepMany", { n: bots.length }) : bots.map(botName).join(", ");
    steps.push(["teamStepBot", names || (over ? t("teamStepNone") : t("teamStepPlanning")), names ? "done" : (over ? "off" : "now")]);
    steps.push(["teamStepParts", count > 0 ? tf("teamStepOf", { done: done, all: count }) : "", count === 0 ? "off" : (done === count ? "done" : (over ? "bad" : (waits ? "you" : "now")))]);
    const answerTone = { done: "done", synthesizing: "now", failed: "bad", cancelled: "off" }[run.state] || "off";
    const answer = run.state === "done" ? (run.partial ? "partial" : "done") : run.state;
    steps.push(["teamStepAnswer", over || run.state === "synthesizing" ? t("teamRun_" + answer) : "", answerTone]);
    return steps;
  }

  function buildRunCard(run, where) {
    const over = !isRunOpen(run);
    const waits = runWaits(run);
    const card = el("article", "team-run" + (waits ? " is-waiting" : ""));
    card.setAttribute("tabindex", "-1");
    card.setAttribute("data-action", "run:" + run.id);
    const head = el("div", "team-run-head");
    const title = el(where === "chat" ? "span" : "h4", "team-run-title", where === "chat" ? t("navTeam") : run.request);
    head.appendChild(title);
    const side = el("div", "team-run-side");
    if (run.dry_run) side.appendChild(el("span", "meta-pill is-dry", t("teamDry")));
    side.appendChild(el("span", "task-time", formatTimestamp(run.created_at, true)));
    const shown = run.state === "done" && run.partial ? "partial" : (waits ? "awaiting_approval" : run.state);
    side.appendChild(makeTeamPill("teamRun", shown));
    head.appendChild(side);
    card.appendChild(head);

    const steps = el("ol", "team-steps");
    runSteps(run).forEach(function (step) {
      const item = el("li", "team-step is-" + step[2]);
      item.appendChild(el("span", "team-step-name", t(step[0])));
      if (step[1]) {
        const value = el("span", "team-step-value", step[1]);
        value.title = step[1];
        item.appendChild(value);
      }
      steps.appendChild(item);
    });
    card.appendChild(steps);
    const gate = gateText(run.gate);
    if (gate) card.appendChild(el("p", "team-why", gate));

    const question = hostQuestion(run);
    if (question) card.appendChild(buildConfirmCard(question, false));

    if (run.items.length > 0) {
      const list = el("ol", "team-items");
      run.items.forEach(function (item) { list.appendChild(buildRunItem(run, item)); });
      card.appendChild(list);
    }
    if (run.result) {
      const answer = el("div", "team-answer");
      answer.appendChild(el("span", "section-label", t("teamAnswer")));
      answer.appendChild(el("div", "msg-body", run.result));
      card.appendChild(answer);
    }
    // A reason that a part already shows is not repeated.
    const said = run.items.some(function (item) { return item.error === run.error; });
    if (run.error && !said) card.appendChild(run.state === "cancelled" ? el("div", "team-why", run.error) : makeErrorNote(run.error));

    const actions = el("div", "creator-actions");
    const busy = teamUi.busy.has(run.id);
    if (run.state === "awaiting_approval") {
      actions.appendChild(makeButton("run-approve:" + run.id, "btn-primary btn-sm", t("teamApprove"), function () {
        postRun(runPath(run.id, "/approve"), {}, run.id, "");
      }, busy));
    }
    if (!over) {
      const asked = teamUi.cancelAsk === run.id;
      actions.appendChild(makeButton("run-cancel:" + run.id, (asked ? "btn-danger" : "btn-ghost") + " btn-sm", t(asked ? "teamCancelSure" : "teamCancelRun"), function () {
        if (!asked) { teamUi.cancelAsk = run.id; refreshRuns(); return; }
        teamUi.cancelAsk = null;
        postRun(runPath(run.id, "/cancel"), { reason: t("teamCancelReason") }, run.id, "");
      }, busy));
      if (asked) {
        actions.appendChild(makeButton("run-keep:" + run.id, "btn-ghost btn-sm", t("teamCancelKeep"), function () {
          teamUi.cancelAsk = null;
          const view = this.closest(".view-pane");
          refreshRuns();
          const back = view.querySelector("[data-action='run-cancel:" + run.id + "']");
          if (back) back.focus();
        }));
      }
    }
    if (run.cut) {
      actions.appendChild(makeButton("run-all:" + run.id, "btn-ghost btn-sm", t("teamShowAll"), async function () {
        await loadWholeRun(run.id);
        flushRender();
        focusAction("run:" + run.id);
      }));
    }
    if (actions.childNodes.length > 0) card.appendChild(actions);
    return card;
  }

  function buildRunItem(run, item) {
    const row = el("li", "team-item");
    const slug = item.worker_slug;
    row.appendChild(slug ? makeBotAvatar(slug, "") : el("span", "bot-avatar team-no-bot", "?"));
    const main = el("div", "team-item-main");
    const head = el("div", "team-item-head");
    head.appendChild(el("strong", "", slug ? botName(slug) : t("teamItemNoBot")));
    head.appendChild(makeTeamPill("teamItem", item.state));
    if (item.attempt > 1) head.appendChild(el("span", "meta-pill", tf("teamItemTry", { n: item.attempt })));
    if (item.acceptance) head.appendChild(el("span", "meta-pill" + (item.acceptance === "does_not_hold" ? " is-fallback" : ""), t("teamChecks_" + item.acceptance)));
    main.appendChild(head);
    main.appendChild(el("div", "team-item-title", item.title));
    const why = teamWhy(item.route, slug, run.host_slug, true);
    if (why) main.appendChild(el("p", "team-why", why));
    const before = item.depends_on.filter(function (n) {
      const other = run.items.find(function (i) { return i.ordinal === n; });
      return other && other.state !== "done";
    });
    if (item.state === "waiting" && before.length > 0 && isRunOpen(run)) {
      const names = before.map(function (n) {
        return "'" + run.items.find(function (i) { return i.ordinal === n; }).title + "'";
      });
      main.appendChild(el("p", "team-why", tf("teamItemAfter", { list: names.join(", ") })));
    }
    if (TEAM_OPEN_ITEMS.indexOf(item.state) >= 0) appendItemBrief(main, item);
    // With a result the correction sits below it, out of the way of the answer.
    let correctIn = main;
    if (item.result && item.state !== "needs_owner") {
      const fold = makeFold("result:" + item.id, el("summary", "team-fold-head", t("teamItemResult")), "team-fold");
      fold.appendChild(el("div", "msg-body", item.result));
      main.appendChild(fold);
      correctIn = fold;
    }
    if (item.error) main.appendChild(makeErrorNote(item.error));

    if (item.state === "needs_confirm" && item.task_id) {
      const task = state.tasksById.get(item.task_id);
      if (task && task.state === "needs_confirm") main.appendChild(buildConfirmCard(task, false));
      else main.appendChild(makeButton("item-task:" + item.id, "btn-confirm btn-sm team-inline-btn", t("teamSeeTask"), function () { openInspector(item.task_id); }));
    }
    if (item.state === "needs_owner") main.appendChild(buildOwnerQuestion(run, item));
    if (slug && item.route && ["done", "failed", "skipped", "cancelled"].indexOf(item.state) >= 0) correctIn.appendChild(buildCorrection(run, item));
    row.appendChild(main);
    return row;
  }

  /* What the bot is asked to do, to read before a plan starts. Some parts are only their title. */
  function appendItemBrief(box, item) {
    const text = safeStr(item.prompt).trim();
    const checks = item.done_when || [];
    if ((!text || text === safeStr(item.title).trim()) && checks.length === 0) return;
    const fold = makeFold("ask:" + item.id, el("summary", "team-fold-head", t("teamItemBrief")), "team-fold");
    fold.appendChild(el("div", "msg-body", text));
    if (checks.length > 0) fold.appendChild(el("p", "team-why", tf("teamItemDoneWhen", { list: checks.join("; ") })));
    box.appendChild(fold);
  }

  function buildOwnerQuestion(run, item) {
    const box = el("div", "team-ask");
    const unknown = item.ask_owner === "outcome_unknown";
    box.appendChild(el("p", "", t(unknown ? "teamAskOutcome" : "teamAskNoBot")));
    const task = unknown && item.task_id ? state.tasksById.get(item.task_id) : null;
    if (task && task.error_text) box.appendChild(el("p", "team-why", tf("teamAskReported", { text: safeStr(task.error_text) })));
    const row = el("div", "confirm-choices");
    const key = run.id + ":" + item.ordinal;
    const answer = function (action, label, className) {
      const btn = makeButton("answer:" + key + ":" + action, className, t(label), function () {
        postRun(runPath(run.id, "/items/" + item.ordinal + "/resolve"), { action: action }, key, "");
      }, teamUi.busy.has(key));
      row.appendChild(btn);
    };
    if (unknown) answer("done", "teamAnswerDone", "btn-primary btn-sm");
    answer("retry", "teamAnswerRetry", "btn-ghost btn-sm");
    answer("stop", "teamAnswerStop", "btn-ghost btn-sm");
    box.appendChild(row);
    return box;
  }

  /* "Should have been ...": teaches the report, and runs nothing again. */
  function buildCorrection(run, item) {
    const own = item.worker_slug === run.host_slug ? "host" : item.worker_slug;
    const options = [["", t("teamShouldPick")], ["host", botName(run.host_slug) + " (" + t("teamToHost") + ")"]]
      .concat(botOptions(runRoster(run)))
      .filter(function (option) { return option[0] !== own; });
    if (item.owner_worker && !options.some(function (o) { return o[0] === item.owner_worker; })) {
      options.push([item.owner_worker, botName(item.owner_worker)]);
    }
    const label = el("label", "team-correct");
    label.appendChild(el("span", "", t("teamShould")));
    const key = run.id + ":" + item.ordinal;
    const select = makeSelect("correct:" + key, options, item.owner_worker || "", function (slug) {
      if (slug) postRun(runPath(run.id, "/items/" + item.ordinal + "/worker"), { slug: slug }, key, t(run.dry_run ? "teamShouldSavedTest" : "teamShouldSaved"));
    });
    select.disabled = teamUi.busy.has(key);
    label.appendChild(select);
    return label;
  }

  /* --- Runs inside the host's chat --- */
  /* The turns of a thread with the runs of that chat between them, oldest first. */
  function withTeamRuns(turns, bot, sess, resetAfter) {
    if (teamUi.live && teamUi.live.host_slug === bot.slug && !teamUi.page && !teamUi.loadError) loadTeam();
    const runs = teamRunList().filter(function (run) {
      if (run.host_slug !== bot.slug) return false;
      if (sess) return String(run.session_id || "") === String(sess.id);
      if (run.session_id) return false;
      // "Reset chat" hides finished runs together with the turns around them.
      const ids = run.items.map(function (item) { return Number(item.task_id || 0); }).filter(Boolean);
      return isRunOpen(run) || ids.length === 0 || Math.max.apply(null, ids) > resetAfter;
    });
    if (runs.length === 0) return turns;
    return turns.concat(runs).sort(function (a, b) {
      return a.created_at === b.created_at ? 0 : (a.created_at < b.created_at ? -1 : 1);
    });
  }

  function isTeamRun(entry) {
    return Array.isArray(entry.items);
  }

  function buildRunTurn(run) {
    const turn = el("div", "thread-turn");
    const userRow = el("div", "msg-row is-user");
    const bubble = el("div", "msg-bubble");
    const head = el("div", "msg-head");
    head.appendChild(el("span", "msg-author", t("youLabel")));
    head.appendChild(el("span", "task-time", formatTimestamp(run.created_at, true)));
    bubble.appendChild(head);
    bubble.appendChild(el("div", "msg-body", run.request));
    userRow.appendChild(bubble);
    turn.appendChild(userRow);
    const botRow = el("div", "msg-row is-assistant team-run-row");
    const box = el("div", "msg-bubble team-run-bubble");
    box.appendChild(buildRunCard(run, "chat"));
    botRow.appendChild(box);
    turn.appendChild(withAvatar(run.host_slug, botRow));
    return turn;
  }

  function withAvatar(slug, row) {
    const wrap = el("div", "msg-row-with-avatar");
    wrap.appendChild(makeBotAvatar(slug, "is-sm"));
    wrap.appendChild(row);
    return wrap;
  }

  /* Bots whose text is quoted in a brief. */
  function quotedBots(prompt) {
    const found = [];
    const tag = /<team-result from="@([a-z0-9-]+)"/g;
    for (let hit = tag.exec(safeStr(prompt)); hit; hit = tag.exec(safeStr(prompt))) found.push(hit[1]);
    return unique(found);
  }

  /* For a team task the owner sees everything the bot will be told, and whose text is in it. */
  function appendTeamBrief(card, task) {
    if (!isTeamTask(task)) return;
    const quoted = quotedBots(task.prompt);
    if (quoted.length > 0) card.appendChild(el("p", "msg-confirm-note", tf("teamConfirmFrom", { bots: quoted.map(atBot).join(", ") })));
    const fold = makeFold("brief:" + task.id, el("summary", "team-fold-head", t("teamConfirmBrief")), "team-fold");
    fold.appendChild(el("pre", "code-block is-text", task.prompt));
    card.appendChild(fold);
  }

  /* Runs that wait for the owner without a task in "Tasks & Queue": plans and open questions. */
  function teamQuestions() {
    let n = 0;
    teamUi.runs.forEach(function (run) {
      if (!isRunOpen(run)) return;
      if (run.state === "awaiting_approval" || run.items.some(function (item) { return item.state === "needs_owner"; })) n += 1;
    });
    return n;
  }

  function renderTeamBadge() {
    const badge = byId("nav-team-badge");
    const waiting = teamUi.live ? teamUi.live.waiting_runs : 0;
    const dirty = isTeamDirty();
    badge.hidden = waiting === 0 && !dirty;
    badge.className = "nav-badge" + (waiting > 0 ? " is-confirm" : "");
    badge.textContent = waiting > 0 ? String(waiting) : "•";
    badge.title = waiting > 0 ? t("teamRun_awaiting_approval") : t("teamUnsaved");
    badge.setAttribute("aria-label", badge.title + (waiting > 0 ? ": " + waiting : ""));
    byId("nav-team-label").textContent = t("navTeam");
  }

  function bindTeam() {
    byId("team-save").addEventListener("click", saveTeam);
    byId("team-discard").addEventListener("click", discardTeam);
    byId("team-runs-more").addEventListener("click", function () {
      teamUi.allRuns = !teamUi.allRuns;
      renderTeamRuns(true);
    });
    window.addEventListener("beforeunload", function (e) {
      if (isTeamDirty() || isBotEditorDirty()) e.preventDefault();
    });
    bindBotEditor();
  }

  /* --- Bot editor --- */
  // `forCode`: opened to let the bot change files. `refused`: the field the server did not take.
  const botEditor = { slug: "", saved: null, draft: null, detail: null, forCode: false, refused: null, saving: false, asking: false, pressed: false, seq: 0, trigger: null };

  function botEditorDialog() {
    return byId("bot-editor");
  }

  function isBotEditorDirty() {
    return Boolean(botEditor.draft) && stableJson(botEditor.draft) !== stableJson(botEditor.saved);
  }

  async function openBotEditor(slug, focusField, forCode) {
    const dialog = botEditorDialog();
    Object.assign(botEditor, { slug: slug, saved: null, draft: null, detail: null, forCode: Boolean(forCode), refused: null, saving: false, asking: false, trigger: document.activeElement });
    const seq = ++botEditor.seq;
    byId("bot-editor-title").textContent = tf("botEditTitle", { bot: botName(slug) });
    const body = byId("bot-editor-body");
    clearNode(body);
    body.appendChild(el("div", "empty-state", t("teamLoading")));
    showEditorError("");
    renderEditorBar();
    if (!dialog.open) dialog.showModal();
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug));
    if (seq !== botEditor.seq || !dialog.open) return;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) { clearNode(body); showEditorError(extractErrMsg(res.data, res.status)); return; }
    const d = res.data;
    botEditor.detail = d;
    botEditor.saved = {
      name: safeStr(d.bot.name),
      // Changing it replaces both languages of a starter text.
      description: botDescription(d.bot),
      avatar: d.bot.avatar || null,
      soul: safeStr(d.soul),
      mode: safeStr(d.bot.execution_mode) || "auto",
      access_mode: d.bot.access_mode,
      tools_allow: d.tools_allow || null,
      skills_allow: d.skills_allow || null,
      skills_dirs: d.skills_dirs || null,
      allow_mcp_in_readonly: Boolean(d.allow_mcp_in_readonly)
    };
    if (d.folders) {
      botEditor.saved.coding_workspace = safeStr(d.folders.coding_workspace);
      botEditor.saved.workspace = safeStr(d.folders.workspace);
    }
    botEditor.draft = cloneJson(botEditor.saved);
    buildBotEditor();
    // On a paired device nothing can be changed, and the note at the top says so.
    if (!state.isOwner) { byId("bot-editor-cancel").focus(); return; }
    // Nothing can be saved while the working folder is gone, so that comes first.
    const field = focusField === "coding_workspace" && d.folders && d.folders.problems.workspace ? "workspace" : focusField;
    if (!field || !focusEditorField(field)) body.querySelector("input").focus();
  }

  function focusEditorField(key) {
    const target = byId("bot-editor-body").querySelector("[data-action='bot-edit:" + key + "']");
    if (!target) return false;
    target.focus();
    target.scrollIntoView({ block: "center" });
    return true;
  }

  /* The two folders, for the owner at the computer with JeoBts. Elsewhere the server leaves them out. */
  function buildFolderFields(body) {
    const folders = botEditor.detail.folders;
    if (!folders) return;
    const d = botEditor.draft;
    const fromChat = folders.gap === "none" && d.workspace === botEditor.saved.workspace;
    const add = function (key, label, hint, placeholder) {
      const input = makeText("bot-edit:" + key, d[key], 1024, placeholder, function (value) {
        botEditor.refused = null;
        editBot(key, value);
      });
      input.classList.add("mono-input");
      input.spellcheck = false;
      input.setAttribute("autocapitalize", "off");
      input.readOnly = folders.locked;
      const field = makeField(t(label), input, hint);
      const refused = botEditor.refused;
      const stored = d[key] === botEditor.saved[key] ? folders.problems[key] : null;
      if (refused && refused.field === key) markField(field, input, refused.text);
      else if (stored) markField(field, input, t("botEditFolder_" + (stored === "missing" ? "gone" : stored)));
      body.appendChild(field);
    };
    const codeHint = d.access_mode === "readonly" ? "botEditCodeFolderLater" : (fromChat && !d.coding_workspace.trim() ? "botEditCodeFolderNeeded" : "botEditCodeFolderHint");
    add("coding_workspace", "botEditCodeFolder", folders.locked ? tf("botEditFolderLocked", { slug: botEditor.slug }) : t(codeHint), "~/projects/my-app");
    add("workspace", "botEditFolder", t("botEditFolderHint"), "");
  }

  function editBot(key, value, rebuild) {
    botEditor.draft[key] = value;
    botEditor.asking = false;
    if (rebuild) rebuildBotEditor();
    renderEditorBar();
  }

  /* Leaving a word field adds the word. The button pressed to leave it must stay until the click. */
  function rebuildBotEditor() {
    if (!botEditor.draft) return;
    if (botEditor.pressed) window.setTimeout(rebuildBotEditor, 50);
    else buildBotEditor();
  }

  function showEditorError(text) {
    const box = byId("bot-editor-error");
    box.textContent = text;
    box.hidden = !text;
  }

  function buildBotEditor() {
    const body = byId("bot-editor-body");
    const restoreFocus = captureActionFocus(body);
    const top = body.scrollTop;
    const d = botEditor.draft;
    const act = "bot-edit:";
    clearNode(body);
    if (!state.isOwner) body.appendChild(el("div", "alert-banner is-warn", t("hostOwnerOnly")));
    const pair = el("div", "form-grid-2");
    pair.appendChild(makeField(t("botEditName"), makeText(act + "name", d.name, 64, "", function (v) { editBot("name", v); })));
    pair.appendChild(makeField(t("botEditDesc"), makeText(act + "description", d.description, 500, "", function (v) { editBot("description", v); })));
    body.appendChild(pair);

    const faces = el("fieldset", "team-faces-pick");
    faces.appendChild(el("legend", "compact-label", t("botEditAvatar")));
    [null].concat(AVATAR_IDS).forEach(function (id) {
      const label = el("label", "team-face" + (d.avatar === id ? " is-chosen" : ""));
      const radio = el("input", "sr-only");
      radio.type = "radio";
      radio.name = "bot-edit-avatar";
      radio.checked = d.avatar === id;
      radio.setAttribute("data-action", act + "avatar:" + (id || "none"));
      radio.setAttribute("aria-label", id || t("botEditNoAvatar"));
      radio.addEventListener("change", function () { editBot("avatar", id, true); });
      label.appendChild(radio);
      label.appendChild(makeAvatar(id, id ? botMonogram(id) : botMonogram(d.name || botEditor.slug), id || botEditor.slug, "is-xl"));
      label.appendChild(el("span", "team-face-name", id || t("botEditNoAvatar")));
      faces.appendChild(label);
    });
    body.appendChild(faces);

    const soul = makeText(act + "soul", d.soul, 100000, "", function (v) { editBot("soul", v); }, 8);
    soul.readOnly = !botEditor.detail.soul_editable;
    soul.classList.add("team-soul");
    body.appendChild(makeField(t("botEditSoul"), soul, t(soul.readOnly ? "botEditSoulLocked" : "botEditSoulHint")));

    const mode = makeSelect(act + "mode", [["auto", t("botEditModeAuto")]], "auto", function (v) { editBot("mode", v); });
    copyModeOptions(mode, d.mode);
    body.appendChild(makeField(t("botEditMode"), mode, t("botEditModeLater")));

    const folders = botEditor.detail.folders;
    if (botEditor.forCode && folders) {
      const missing = missingForCode(botEditor.saved.access_mode === "readonly", folders.gap);
      if (missing) body.appendChild(el("div", "alert-banner is-info", tf("botEditNeed_" + missing, { bot: botName(botEditor.slug) })));
    }
    const was = botEditor.saved.access_mode;
    const levels = ["readonly", "worktree-write"].concat(was === "full" ? ["full"] : []);
    const access = makeSelect(act + "access_mode", levels.map(function (v) {
      return [v, t("botEditAccess_" + v.replace("-", "_"))];
    }), d.access_mode, function (v) { editBot("access_mode", v, true); });
    const raised = was === "readonly" && d.access_mode !== "readonly";
    body.appendChild(makeField(t("botEditAccess"), access, raised ? t("botEditAccessUp") : (was === "full" ? "" : tf("botEditAccessFull", { slug: botEditor.slug }))));
    buildFolderFields(body);
    if (d.access_mode === "readonly") {
      body.appendChild(makeSwitch(act + "mcp", t("botEditMcp"), t("botEditMcpHint"), d.allow_mcp_in_readonly, function (on) { editBot("allow_mcp_in_readonly", on); }));
    }
    buildAllowList(body, "tools_allow", "botEditTools", "botEditToolAdd", botEditor.detail.tools_known, t("botEditToolsHint"));
    buildAllowList(body, "skills_allow", "botEditSkills", "botEditSkillAdd", botEditor.detail.skills_known);
    if (botEditor.saved.skills_dirs) {
      const box = el("div", "team-field");
      box.appendChild(el("span", "compact-label", t("botEditFolders")));
      if (d.skills_dirs) {
        d.skills_dirs.forEach(function (dir) { box.appendChild(el("span", "mono-cell", dir)); });
        box.appendChild(makeButton(act + "dirs", "btn-ghost btn-xs team-inline-btn", t("botEditFoldersClear"), function () { editBot("skills_dirs", null, true); }));
      } else box.appendChild(el("span", "form-hint", t("botEditFoldersCleared")));
      body.appendChild(box);
    }
    if (!state.isOwner) body.querySelectorAll("input, textarea, select, button").forEach(function (c) { c.disabled = true; });
    body.scrollTop = top;
    restoreFocus();
  }

  /* The choices of the composer's model menu, without the ones that belong to an open session. */
  function copyModeOptions(select, current) {
    const seen = ["auto"];
    dom.modeSelect.querySelectorAll("optgroup").forEach(function (group) {
      if (group.label === t("groupCurrent")) return;
      select.appendChild(group.cloneNode(true));
      for (let i = 0; i < group.children.length; i += 1) seen.push(group.children[i].value);
    });
    if (seen.indexOf(current) < 0) {
      const own = el("option", "", current);
      own.value = current;
      select.insertBefore(own, select.children[1] || null);
    }
    select.value = current;
  }

  /* `null` follows the default, a list allows only its entries, an empty list allows none. */
  function buildAllowList(body, key, title, addLabel, known, hint) {
    const list = botEditor.draft[key];
    const box = el("div", "team-field");
    const kind = list === null ? "inherit" : (list.length === 0 && !teamUi.open.has("only:" + key) ? "none" : "only");
    const select = makeSelect("bot-edit:" + key, [["inherit", t("botEditInherit")], ["only", t("botEditOnly")], ["none", t("botEditNone")]], kind, function (v) {
      if (v === "only") teamUi.open.add("only:" + key);
      else teamUi.open.delete("only:" + key);
      editBot(key, v === "inherit" ? null : (v === "none" ? [] : (botEditor.saved[key] || known || []).slice()), true);
    });
    box.appendChild(makeField(t(title), select, hint));
    if (kind === "only") {
      box.appendChild(makeChips("bot-edit:" + key + ":word", t(title), list, 64, t(addLabel), function (next) { editBot(key, next, true); }));
    }
    body.appendChild(box);
  }

  function renderEditorBar() {
    const ask = botEditor.asking && isBotEditorDirty();
    byId("bot-editor-ask").textContent = ask ? t("botEditAsk") : "";
    const close = byId("bot-editor-cancel");
    close.textContent = ask ? t("botEditKeep") : t(isBotEditorDirty() ? "cancel" : "botEditClose");
    const drop = byId("bot-editor-drop");
    drop.textContent = t("botEditDrop");
    drop.hidden = !ask;
    const save = byId("bot-editor-save");
    save.textContent = botEditor.saving ? t("teamSaving") : t("teamSave");
    save.disabled = botEditor.saving || !state.isOwner || !isBotEditorDirty() || !botEditor.draft.name.trim();
  }

  /* `force` closes without asking, for example when the session ended. */
  function closeBotEditor(force) {
    const dialog = botEditorDialog();
    if (!dialog.open) return;
    if (!force && isBotEditorDirty()) {
      botEditor.asking = true;
      renderEditorBar();
      byId("bot-editor-cancel").focus();
      return;
    }
    const trigger = botEditor.trigger;
    Object.assign(botEditor, { saved: null, draft: null, detail: null, trigger: null, seq: botEditor.seq + 1 });
    dialog.close();
    if (!trigger) return;
    // A rebuild may have replaced the button that opened the editor.
    const action = trigger.getAttribute("data-action");
    const again = trigger.isConnected ? trigger : (action ? document.querySelector("[data-action='" + action + "']") : null);
    if (again) again.focus();
  }

  async function saveBotEditor() {
    if (botEditor.saving || !isBotEditorDirty()) return;
    const slug = botEditor.slug;
    const patch = {};
    Object.keys(botEditor.draft).forEach(function (key) {
      if (stableJson(botEditor.draft[key]) !== stableJson(botEditor.saved[key])) patch[key] = botEditor.draft[key];
    });
    if (typeof patch.name === "string") patch.name = patch.name.trim();
    botEditor.saving = true;
    showEditorError("");
    renderEditorBar();
    const res = await apiFetch("/api/ui/bots/" + encodeURIComponent(slug) + "/config", { method: "POST", body: patch });
    botEditor.saving = false;
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
    if (!res.ok) {
      const field = safeStr(res.data && res.data.field);
      if (field && field in botEditor.draft) {
        const key = "botEditFolder_" + res.data.reason;
        botEditor.refused = { field: field, text: TEAM_I18N.en[key] ? t(key) : extractErrMsg(res.data, res.status) };
        buildBotEditor();
        focusEditorField(field);
      } else showEditorError(extractErrMsg(res.data, res.status));
      renderEditorBar();
      return;
    }
    if (res.data.bot) {
      state.bots = state.bots.map(function (b) { return b.slug === slug ? res.data.bot : b; });
    }
    state.modeSelectSig = "";
    syncSelectors();
    closeBotEditor(true);
    showToast(t("botEditSaved"), "success");
    renderAll(false);
    if ("mode" in patch) checkChannelsOf(slug);
    if (state.activeView === "team") loadTeam(true);
  }

  function bindBotEditor() {
    const dialog = botEditorDialog();
    dialog.addEventListener("cancel", function (e) {
      e.preventDefault();
      if (botEditor.asking) { botEditor.asking = false; renderEditorBar(); }
      else closeBotEditor(false);
    });
    dialog.addEventListener("keydown", function (e) {
      // Page shortcuts must not act behind the dialog.
      e.stopPropagation();
      if (e.key !== "Escape" || e.isComposing) return;
      // Without this, browsers close a dialog on the second Escape and the edits are lost.
      e.preventDefault();
      if (botEditor.asking) { botEditor.asking = false; renderEditorBar(); }
      else closeBotEditor(false);
    });
    byId("bot-editor-body").addEventListener("pointerdown", function (e) { botEditor.pressed = e.button === 0 && Boolean(e.target.closest("button")); });
    // The click comes right after the release, so the parts are rebuilt behind it.
    ["pointerup", "pointercancel"].forEach(function (name) {
      document.addEventListener(name, function () { window.setTimeout(function () { botEditor.pressed = false; }, 0); }, true);
    });
    byId("bot-editor-form").addEventListener("submit", function (e) { e.preventDefault(); saveBotEditor(); });
    byId("bot-editor-cancel").addEventListener("click", function () {
      if (botEditor.asking) { botEditor.asking = false; renderEditorBar(); }
      else closeBotEditor(false);
    });
    byId("bot-editor-drop").addEventListener("click", function () { closeBotEditor(true); });
  }
  /* ===== Team: end ===== */

  /* SSE */
  function handleSseJson(eventName, rawData) {
    let payload = null;
    try { payload = JSON.parse(rawData); } catch (_err) { return; }
    if (eventName === "snapshot") {
      applySnapshot(payload, true);
      if (!Array.isArray(payload.tasks) && !state.hasTasksSnapshot) loadTasksInitial();
      // The stream replays nothing written while it was down, so refetch what the snapshot leaves out.
      if (state.activeView === "chat") reloadActiveRoom();
      if (state.inspectorOpen && state.selectedTaskId !== null) selectTask(state.selectedTaskId);
      return;
    }
    if (eventName === "task_update" || eventName === "needs_confirm") {
      if (payload.task) upsertTask(payload.task);
      if (payload.task && payload.event) appendTaskEvent(payload.task.id, payload.event);
      if (payload.counts) applyCounts(payload.counts);
      else applyCounts(null);
      if (eventName === "needs_confirm" && payload.task && !state.notifiedConfirmIds.has(payload.task.id)) {
        state.notifiedConfirmIds.add(payload.task.id);
        showToast(t("toastNeedsConfirm") + payload.task.id, "warn");
      }
      scheduleRender({
        sidebar: true,
        topbar: true,
        sessions: true,
        chat: true,
        tasks: true,
        team: true,
        detail: Boolean(payload.task && payload.task.id === state.selectedTaskId)
      });
      return;
    }
    if (eventName === "bot_update") {
      applySnapshot(payload, false);
      state.providersStale = true;
      if (state.activeView === "jev" || state.activeView === "chat") loadProviders(false, { force: true });
      return;
    }
    if (eventName === "orch_update") {
      state.lastOrchAt = Date.now();
      applyOrchPayload(payload);
      syncSelectors();
      syncFormOptions();
      scheduleRender({ sidebar: true, topbar: true, sessions: true, channels: true, chat: true, team: true });
      if (state.activeView === "chat") reloadActiveRoom();
      return;
    }
    if (eventName === "evolve_update") {
      if (state.selectedBot && payload && payload.bot !== state.selectedBot) {
        return;
      }
      state.evolve = payload;
      state.lastEvolveAt = Date.now();
      scheduleRender({ sidebar: true, topbar: true, jev: true, skills: true, ontology: true, cua: true });
      return;
    }
    if (eventName === "ping") {
      if (state.sseStatus !== "live") updateSseBadge("live");
    }
  }

  function markSseActivity() {
    state.lastSseActivityAt = Date.now();
  }

  function scheduleSseReconnect() {
    if (!state.authenticated || state.sseForbidden || state.sseRetryTimer !== null) return;
    const exp = Math.min(SSE_MAX_BACKOFF_MS, SSE_BASE_BACKOFF_MS * Math.pow(2, state.sseAttempt));
    const jitter = Math.floor(Math.random() * 400);
    state.sseAttempt += 1;
    state.sseRetryTimer = window.setTimeout(function () {
      state.sseRetryTimer = null;
      if (state.authenticated && !state.sseForbidden) connectSse();
    }, exp + jitter);
  }

  async function probeStateAfterSseError() {
    if (state.sseProbing || !state.authenticated) return;
    state.sseProbing = true;
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (res.status === 403) {
        closeSse();
        updateSseBadge("disconnected");
        if (!state.sseForbidden) {
          state.sseForbidden = true;
          showToast(extractErrMsg(res.data, 403), "error");
        }
        return;
      }
      if (res.ok && res.data) applySnapshot(res.data, false);
      if (!state.hasTasksSnapshot) loadTasksInitial();
      scheduleSseReconnect();
    } catch (_err) {
      scheduleSseReconnect();
    } finally {
      state.sseProbing = false;
    }
  }

  function connectSse() {
    closeSse();
    if (!state.authenticated || state.sseForbidden) return;
    updateSseBadge(state.sseAttempt > 0 ? "reconnecting" : "connecting");
    const sseUrl = state.selectedBot
      ? ("/api/ui/events?bot=" + encodeURIComponent(state.selectedBot))
      : "/api/ui/events";
    const source = new EventSource(sseUrl);
    state.sseSource = source;
    markSseActivity();

    state.sseWatchdogTimer = window.setInterval(function () {
      if (!state.authenticated || state.sseForbidden) {
        closeSse();
        return;
      }
      if (state.sseSource === source && Date.now() - state.lastSseActivityAt > SSE_WATCHDOG_MS) {
        state.sseAttempt = 0;
        connectSse();
      }
    }, Math.min(10000, Math.floor(SSE_WATCHDOG_MS / 3)));

    source.addEventListener("open", function () {
      if (state.sseSource !== source) return;
      state.sseAttempt = 0;
      markSseActivity();
      updateSseBadge("live");
    });

    ["snapshot", "task_update", "needs_confirm", "bot_update", "orch_update", "evolve_update", "ping"].forEach(function (evtName) {
      source.addEventListener(evtName, function (e) {
        if (state.sseSource !== source) return;
        markSseActivity();
        if (typeof e.data === "string") handleSseJson(evtName, e.data);
      });
    });

    source.addEventListener("error", function () {
      if (state.sseSource !== source) return;
      closeSse();
      updateSseBadge("reconnecting");
      probeStateAfterSseError();
    });
  }

  async function loadTasksInitial() {
    const res = await apiFetch("/api/ui/tasks?limit=150");
    if (res.status === 401) { showAuthOverlay(t("authErr401")); return false; }
    if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); return true; }
    if (res.data && Array.isArray(res.data.tasks)) {
      state.hasTasksSnapshot = true;
      state.tasksById.clear();
      for (let i = 0; i < res.data.tasks.length; i += 1) upsertTask(res.data.tasks[i], true);
      pruneTerminalTasks();
    }
    if (res.data && res.data.counts) applyCounts(res.data.counts);
    renderAll(true);
    return true;
  }

  async function bootstrapSession() {
    state.hasTasksSnapshot = false;
    updateSseBadge("connecting");
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) { showAuthOverlay(""); return; }
      if (!res.ok) { showToast(extractErrMsg(res.data, res.status), "error"); updateSseBadge("disconnected"); return; }
      // The cookie is valid but this browser has no token for changes.
      if (!readCsrfToken()) { showAuthOverlay(""); return; }
      hideAuthOverlay();
      applySnapshot(res.data, false);
      if (state.authenticated) {
        connectSse();
        loadProviders(false);
        if (state.activeView === "jev" || state.activeView === "channels") loadHosting();
        if (state.sessionFilter === "archived") loadArchivedSessions();
      }
    } catch (_err) {
      updateSseBadge("disconnected");
      showToast(t("toastLoadFailed"), "error");
    }
  }

  function isEditableElement(target) {
    if (!target || !target.tagName) return false;
    const tag = target.tagName.toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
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

    // Primary Navigation
    const navButtons = [
      dom.navSessions, dom.navChannels, dom.navChat, dom.navTasks,
      dom.navJev, dom.navSkills, dom.navOntology, dom.navCua, dom.navTeam
    ];
    for (let i = 0; i < navButtons.length; i += 1) {
      navButtons[i].addEventListener("click", function () {
        setActiveView(this.getAttribute("data-view"));
      });
    }

    // Mobile Bottom Navigation
    [dom.mobNavSessions, dom.mobNavChannels, dom.mobNavChat, dom.mobNavTasks].forEach(function (btn) {
      btn.addEventListener("click", function () { setActiveView(this.getAttribute("data-mob-view")); });
    });
    dom.mobNavMore.addEventListener("click", openDrawer);

    // Topbar Bot Pill opens sidebar drawer on mobile / scrolls switcher on desktop
    dom.topbarBotPill.addEventListener("click", function () {
      if (window.innerWidth < 1024) openDrawer();
      else dom.botSwitcher.scrollIntoView({ behavior: "smooth", block: "nearest" });
    });

    dom.mobileMenuBtn.addEventListener("click", function () {
      if (state.drawerOpen) closeDrawer();
      else openDrawer();
    });
    dom.sidebarCloseBtn.addEventListener("click", closeDrawer);
    dom.sidebarBackdrop.addEventListener("click", closeDrawer);
    dom.inspectorCloseBtn.addEventListener("click", closeInspector);
    dom.inspectorBackdrop.addEventListener("click", closeInspector);

    // Theme 3-way segmented control
    [dom.themeOptLight, dom.themeOptDark, dom.themeOptSystem].forEach(function (btn) {
      btn.addEventListener("click", function () {
        applyThemeMode(this.getAttribute("data-theme-mode"), true);
      });
    });

    // Design mode toggle (framed | compact)
    dom.designToggle.addEventListener("click", function () {
      applyDesignMode(state.designMode === "compact" ? "framed" : "compact", true);
    });

    dom.langToggle.addEventListener("click", function () {
      state.lang = state.lang === "en" ? "ko" : "en";
      safeStorageSet(STORAGE_LANG_KEY, state.lang);
      applyStaticI18n();
      renderAll(false);
      renderAgentsSection({ forceAll: true });
    });

    // Bot Creator
    const toggleBotForm = function (open) {
      const next = open !== undefined ? open : dom.botCreateForm.hidden;
      dom.botCreateForm.hidden = !next;
      dom.botCreateToggle.setAttribute("aria-expanded", next ? "true" : "false");
      if (next) { clearMark(dom.botCreateSlug); syncFormOptions(); dom.botCreateName.focus(); }
    };
    dom.botCreateToggle.addEventListener("click", function () { toggleBotForm(); });
    dom.fleetBotAddBtn.addEventListener("click", function () {
      if (window.innerWidth < 1024) openDrawer();
      toggleBotForm(true);
    });
    dom.botCreateCancel.addEventListener("click", function () { toggleBotForm(false); });
    dom.botCreateCancelTop.addEventListener("click", function () { toggleBotForm(false); });
    dom.botCreateForm.addEventListener("submit", createBot);

    dom.sidebarSessionAdd.addEventListener("click", function () {
      setActiveView("sessions");
      dom.sessionCreateCard.hidden = false;
      dom.sessionCreateToggle.setAttribute("aria-expanded", "true");
      syncFormOptions();
      dom.scTitle.focus();
    });

    // Session Creator
    const toggleSessionForm = function (open) {
      const next = open !== undefined ? open : dom.sessionCreateCard.hidden;
      dom.sessionCreateCard.hidden = !next;
      dom.sessionCreateToggle.setAttribute("aria-expanded", next ? "true" : "false");
      if (next) { syncFormOptions(); dom.scTitle.focus(); }
    };
    dom.sessionCreateToggle.addEventListener("click", function () { toggleSessionForm(); });
    dom.sessionCreateClose.addEventListener("click", function () { toggleSessionForm(false); });
    dom.sessionCreateCancel.addEventListener("click", function () { toggleSessionForm(false); });
    dom.scKind.addEventListener("change", function () { syncFormOptions(); syncSessionCreateKindFields(); });
    dom.scRoomSelect.addEventListener("change", syncSessionCreateKindFields);
    dom.sessionCreateForm.addEventListener("submit", createSession);

    // Room Creator
    const toggleRoomForm = function (open) {
      const next = open !== undefined ? open : dom.roomCreateCard.hidden;
      dom.roomCreateCard.hidden = !next;
      dom.roomCreateToggle.setAttribute("aria-expanded", next ? "true" : "false");
      if (next) { syncFormOptions(); dom.rcName.focus(); }
    };
    dom.roomCreateToggle.addEventListener("click", function () { toggleRoomForm(); });
    dom.roomCreateClose.addEventListener("click", function () { toggleRoomForm(false); });
    dom.roomCreateCancel.addEventListener("click", function () { toggleRoomForm(false); });
    dom.roomCreateForm.addEventListener("submit", createRoom);

    // Channel Creator
    dom.channelCreateToggle.addEventListener("click", function () {
      if (dom.channelCreateCard.hidden || state.editingChannelName) openChannelCreateForm(null);
      else { dom.channelCreateCard.hidden = true; dom.channelCreateToggle.setAttribute("aria-expanded", "false"); }
    });
    const closeChannelForm = function () {
      state.editingChannelName = null;
      dom.ccName.disabled = false;
      dom.channelCreateCard.hidden = true;
      dom.channelCreateToggle.setAttribute("aria-expanded", "false");
    };
    dom.channelCreateClose.addEventListener("click", closeChannelForm);
    dom.channelCreateCancel.addEventListener("click", closeChannelForm);
    dom.ccKindDiscord.addEventListener("click", function () { state.channelCreateKind = "discord"; syncChannelCreateKindFields(); });
    dom.ccKindSlack.addEventListener("click", function () { state.channelCreateKind = "slack"; syncChannelCreateKindFields(); });
    dom.channelCreateForm.addEventListener("submit", saveChannel);

    // Chat Session Bar & Composer Options Toggle
    dom.chatSessionSelect.addEventListener("change", function () {
      const val = dom.chatSessionSelect.value;
      if (!val) {
        state.selectedSessionId = null;
        leaveRoom();
        closeCustomPinned();
        syncSelectors();
        syncCodingWorkspaceDefault();
        renderThread(true);
      } else if (val.indexOf("room:") === 0) {
        openRoomInChat(val.slice(5));
      } else {
        openSessionInChat(val);
      }
    });
    dom.chatNewSessionBtn.addEventListener("click", function () {
      setActiveView("sessions");
      toggleSessionForm(true);
    });
    dom.composerOptionsToggle.addEventListener("click", function () {
      state.composerOptionsOpen = !state.composerOptionsOpen;
      syncComposerRoleUi();
    });

    dom.needsYouBtn.addEventListener("click", function () {
      const pendingSkills = (state.evolve && state.evolve.skills && Array.isArray(state.evolve.skills.pending_confirm))
        ? state.evolve.skills.pending_confirm.length
        : 0;
      if (Number(state.counts.needs_confirm || 0) > 0) { state.filter = "needs_confirm"; setActiveView("tasks"); renderTaskList(); }
      else if (teamQuestions() > 0) setActiveView("team");
      else if (pendingSkills > 0) setActiveView("skills");
      else showToast(t("toastNoPending"), "warn");
    });

    dom.globalRefreshBtn.addEventListener("click", async function () {
      if (!state.authenticated) return;
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) { showAuthOverlay(t("authErr401")); return; }
      if (res.ok && res.data) {
        applySnapshot(res.data, false);
        if (!state.sseSource) {
          state.sseForbidden = false;
          state.sseAttempt = 0;
          connectSse();
        }
      }
      const jobs = [loadTasksInitial(), loadOrch({ force: true }), loadEvolveOverview({ force: true })];
      if (state.activeView === "jev" || state.activeView === "chat") jobs.push(loadProviders(false, { force: true }));
      else state.providersStale = true;
      if (state.activeView === "chat") jobs.push(reloadActiveRoom());
      await Promise.all(jobs);
      if (state.inspectorOpen && state.selectedTaskId !== null) selectTask(state.selectedTaskId);
    });

    dom.modeSelect.addEventListener("change", function () {
      const val = dom.modeSelect.value;
      if (val === CUSTOM_PINNED_VALUE) { openCustomPinned(); return; }
      state.customPinnedOpen = false;
      dom.customPinnedWrap.hidden = true;
      if (val || getComposerSession()) updateComposerConfig({ mode: val || null });
    });

    dom.customPinnedApply.addEventListener("click", applyCustomPinned);
    dom.customPinnedCancel.addEventListener("click", closeCustomPinned);
    dom.customPinnedInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter") { e.preventDefault(); applyCustomPinned(); }
      else if (e.key === "Escape") { e.preventDefault(); closeCustomPinned(); }
    });

    dom.thinkingSelect.addEventListener("change", function () {
      updateComposerConfig({ thinking: dom.thinkingSelect.value ? dom.thinkingSelect.value : null });
    });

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

    const bindRovingTablist = function (container) {
      if (!container) return;
      container.addEventListener("keydown", function (e) {
        const tabs = Array.prototype.slice.call(container.querySelectorAll("[role='tab']"));
        if (tabs.length === 0) return;
        const curIdx = tabs.indexOf(document.activeElement);
        let nextIdx = -1;
        if (e.key === "ArrowRight") nextIdx = curIdx < 0 ? 0 : (curIdx + 1) % tabs.length;
        else if (e.key === "ArrowLeft") nextIdx = curIdx < 0 ? tabs.length - 1 : (curIdx - 1 + tabs.length) % tabs.length;
        else if (e.key === "Home") nextIdx = 0;
        else if (e.key === "End") nextIdx = tabs.length - 1;
        if (nextIdx < 0) return;
        e.preventDefault();
        tabs[nextIdx].click();
        const rebuilt = container.querySelectorAll("[role='tab']");
        if (rebuilt[nextIdx] && typeof rebuilt[nextIdx].focus === "function") rebuilt[nextIdx].focus();
      });
    };
    bindRovingTablist(dom.sessionsFilterBar);
    bindRovingTablist(dom.tasksKpiBar);

    dom.botSwitcher.addEventListener("keydown", function (e) {
      const opts = Array.prototype.slice.call(dom.botSwitcher.querySelectorAll("[role='option']"));
      if (opts.length === 0) return;
      const curIdx = opts.indexOf(document.activeElement);
      let nextIdx = -1;
      if (e.key === "ArrowDown") nextIdx = curIdx < 0 ? 0 : (curIdx + 1) % opts.length;
      else if (e.key === "ArrowUp") nextIdx = curIdx < 0 ? opts.length - 1 : (curIdx - 1 + opts.length) % opts.length;
      else if (e.key === "Home") nextIdx = 0;
      else if (e.key === "End") nextIdx = opts.length - 1;
      if (nextIdx < 0) return;
      e.preventDefault();
      const targetSlug = opts[nextIdx].getAttribute("data-bot-slug") || "";
      opts[nextIdx].click();
      if (targetSlug) {
        const rebuilt = dom.botSwitcher.querySelectorAll("[role='option']");
        for (let i = 0; i < rebuilt.length; i += 1) {
          if (rebuilt[i].getAttribute("data-bot-slug") === targetSlug && typeof rebuilt[i].focus === "function") {
            rebuilt[i].focus();
            break;
          }
        }
      }
    });

    dom.roleChatBtn.addEventListener("click", function () {
      state.composerRole = "chat";
      state.modeSelectSig = "";
      syncSelectors();
      syncComposerRoleUi();
    });

    dom.roleCodingBtn.addEventListener("click", function () {
      state.composerRole = "coding";
      if (window.innerWidth <= 768) state.composerOptionsOpen = true;
      state.modeSelectSig = "";
      syncSelectors();
      syncComposerRoleUi();
    });

    dom.composerParentClear.addEventListener("click", function () {
      let maxId = 0;
      const bot = getSelectedBotObj();
      if (bot) {
        state.tasksById.forEach(function (task) {
          if (task && task.bot_slug === bot.slug) {
            const tid = Number(task.id || 0);
            if (tid > maxId) maxId = tid;
          }
        });
      }
      state.replyParentId = null;
      state.parentCleared = true;
      state.parentClearedAfterId = maxId;
      renderComposerParentBar();
    });

    dom.composerForm.addEventListener("submit", function (e) { e.preventDefault(); submitPrompt(); });
    dom.promptInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submitPrompt(); }
    });
    dom.resetChatBtn.addEventListener("click", resetChat);

    let resizeRafId = null;
    window.addEventListener("resize", function () {
      if (resizeRafId !== null) return;
      const runResize = function () {
        resizeRafId = null;
        if (window.innerWidth >= 1024 && state.drawerOpen) closeDrawer();
        else syncModalInert();
        if (maxChatCards() !== state.lastMaxChatCards) {
          state.lastMaxChatCards = maxChatCards();
          if (state.activeView === "chat") renderThread(false);
          else state.dirty.chat = true;
        }
      };
      if (typeof window.requestAnimationFrame === "function") {
        resizeRafId = window.requestAnimationFrame(runResize);
      } else {
        resizeRafId = window.setTimeout(runResize, 16);
      }
    });

    window.addEventListener("pagehide", closeSse);
    window.addEventListener("online", function () {
      if (state.authenticated && !state.sseForbidden && !state.sseSource) {
        state.sseAttempt = 0;
        connectSse();
      }
    });
    document.addEventListener("visibilitychange", function () {
      if (document.visibilityState === "visible" && state.authenticated && !state.sseForbidden) {
        if (!state.sseSource || Date.now() - state.lastSseActivityAt > SSE_WATCHDOG_MS) {
          state.sseAttempt = 0;
          connectSse();
        }
      }
    });
    // Cards skipped by isCardHeld stay dirty; render them once the user is done with them.
    const flushHeldCards = function () {
      window.setTimeout(function () {
        if (state.pressedTarget) return;
        if (state.dirty.sessions || state.dirty.channels || state.dirty.team) scheduleRender({});
      }, 0);
    };
    document.addEventListener("pointerdown", function (e) { state.pressedTarget = e.target; }, true);
    // Space presses a button from keydown to keyup. Any other key ends a press whose pointerup never came.
    document.addEventListener("keydown", function (e) { state.pressedTarget = e.key === " " ? e.target : null; }, true);
    // A context menu or a native select popup swallows pointerup.
    ["pointerup", "pointercancel", "keyup", "contextmenu", "change"].forEach(function (evtName) {
      document.addEventListener(evtName, function () {
        if (!state.pressedTarget) return;
        state.pressedTarget = null;
        flushHeldCards();
      }, true);
    });
    // Only an edited field holds a card. Rebuilding a card also takes focus from its buttons, and
    // reacting to that would render in a loop for as long as another card is held.
    [dom.sessionsGrid, dom.channelsGrid, dom.viewTeam].forEach(function (grid) {
      grid.addEventListener("focusout", function (e) { if (isEditableElement(e.target)) flushHeldCards(); });
    });
    bindTeam();
    document.addEventListener("compositionstart", function () {
      state.isComposing = true;
    }, true);
    document.addEventListener("compositionend", function () {
      state.isComposing = false;
      const flushAfterCompose = function () {
        if (state.isComposing) return;
        if (state.providersRenderDeferred) state.dirty.jev = true;
        const d = state.dirty;
        if (
          d.sidebar || d.topbar || d.sessions || d.channels || d.chat ||
          d.tasks || d.detail || d.jev || d.skills || d.ontology || d.cua || d.team
        ) {
          flushRender();
        }
      };
      if (typeof window.requestAnimationFrame === "function") {
        window.requestAnimationFrame(flushAfterCompose);
      } else {
        window.setTimeout(flushAfterCompose, 0);
      }
    }, true);

    document.addEventListener("keydown", function (e) {
      if (!dom.authOverlay.hidden) {
        if (e.key === "Tab") trapModalTab(e, dom.authOverlay.querySelector(".auth-card") || dom.authOverlay);
        return;
      }
      if (e.key === "Tab") {
        if (state.inspectorOpen) trapModalTab(e, dom.inspectorDrawer);
        else if (state.drawerOpen && window.innerWidth < 1024) trapModalTab(e, dom.navSidebar);
        return;
      }
      if (e.key === "Escape") {
        if (state.customPinnedOpen) closeCustomPinned();
        else if (state.pendingRollbackConfirmKey) { state.pendingRollbackConfirmKey = null; renderOntologyView(state.evolve); }
        else if (state.pendingConfirmKey) { state.pendingConfirmKey = null; renderOrchDependentViews(); }
        else if (state.inspectorOpen) closeInspector();
        else if (state.drawerOpen) closeDrawer();
        return;
      }
      if (state.inspectorOpen || state.drawerOpen || state.customPinnedOpen) return;
      if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || isEditableElement(e.target)) return;
      const idx = ["1", "2", "3", "4", "5", "6", "7", "8", "9"].indexOf(e.key);
      if (idx >= 0) {
        e.preventDefault();
        setActiveView(VIEWS[idx]);
      }
    });
    syncModalInert();
  }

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

  /* --- Section in "Providers & JEV" --- */
  async function loadHosting() {
    hostingUi.fetchSeq += 1;
    const seq = hostingUi.fetchSeq;
    const res = await apiFetch("/api/ui/hosting");
    if (seq !== hostingUi.fetchSeq) return;
    if (res.status === 401) { showAuthOverlay(t("hostSignInAgain")); return; }
    hostingUi.failed = !res.ok;
    if (res.ok) hostingUi.data = res.data;
    renderHosting();
    if (state.activeView === "channels") renderChannelsView();
  }

  function openHostingAddress() {
    setActiveView("jev");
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
    } else if (left % 5 === 0 && state.activeView === "jev" && !document.hidden) {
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

  mountStaticIcons();
  initTheme();
  initDesignMode();
  initHosting();
  initLang();
  bindEvents();
  bootstrapSession();
})();
